//! One daemon observer per server. It feeds every page's single event stream and
//! decides when a consented device gets a push notification.
//! ^ The browser never polls. This thread uses wsxd's long-poll and, while a page is
//! connected, compares transcript file stamps so new history reaches the page.
use crate::{
    chat::{self, exchange_view, session_view},
    push::{Subscription, Switch},
    App,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use ts_rs::TS;
use wsx_core::runtime::{self, AgentState, Request, Response, TuiClientPresence};

// Below the runtime client's 5 s read timeout.
const POLL_MS: u64 = 2_000;
// While an agent works and a page is open: a new tool line shows within about a second.
const WORKING_POLL_MS: u64 = 800;
// How often the server reads whether an upgrade of the running wsxd failed.
const UPGRADE_CHECK: Duration = Duration::from_secs(30);
// How often the server drops the subscription of a device revoked by the CLI.
const REVOKED_CHECK: Duration = Duration::from_secs(5);

/// The `workspace` event: the granted projects and sessions.
#[derive(Serialize, TS)]
pub struct Workspace {
    projects: Vec<chat::ProjectView>,
    sessions: Vec<WorkspaceSession>,
    build: String,
}

#[derive(Serialize, TS)]
struct WorkspaceSession {
    #[serde(flatten)]
    session: chat::SessionView,
    /// What a working agent does now.
    activity: Option<String>,
}

/// A named server-sent event with a JSON body.
#[derive(Clone)]
pub struct Message {
    pub event: Arc<str>,
    pub data: Arc<str>,
}

/// The events of `GET api/events`, each by its name with the body it carries: the page reads
/// them in `web/api.js` `openEvents` by the same names and types (`web-types/replies.d.ts`).
#[derive(Serialize, TS)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum ServerEvent {
    Workspace(Workspace),
    History(HistoryChanged),
    Exchange(chat::ExchangeView),
    Daemon(DaemonState),
    Tasks(Box<crate::tasks::Overview>),
    Task(TaskChanged),
    Manager(ManagerChanged),
    /// A quiet stream says so every 10 s.
    Ping(Empty),
    /// The page missed events: it reads its state again.
    Resync(Empty),
    /// The device was revoked.
    Revoked(Empty),
}

/// A body with nothing in it.
#[derive(Serialize, TS)]
pub struct Empty {}

/// A session's timeline, including its queue, changed.
#[derive(Serialize, TS)]
pub struct HistoryChanged {
    session_id: u64,
}

/// Whether wsxd answers, and why an upgrade of it failed.
#[derive(Serialize, TS)]
pub struct DaemonState {
    available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upgrade_failed: Option<String>,
}

impl DaemonState {
    /// What a page that opens before the first look is told.
    pub fn stopped() -> Self {
        Self {
            available: false,
            upgrade_failed: None,
        }
    }
}

/// A file of a task's folder changed.
#[derive(Serialize, TS)]
pub struct TaskChanged {
    pub project: u64,
    pub task: u32,
}

/// A file of a chat's folder changed (the first chat's: no `chat`).
#[derive(Serialize, TS)]
pub struct ManagerChanged {
    pub project: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
}

impl From<ServerEvent> for Message {
    fn from(event: ServerEvent) -> Self {
        let mut value = serde_json::to_value(&event).unwrap_or_default();
        let name = value["event"].as_str().unwrap_or_default().to_owned();
        Message {
            event: name.into(),
            data: value["data"].take().to_string().into(),
        }
    }
}

pub fn spawn(app: Arc<App>) {
    thread::Builder::new()
        .name("wsx-web-events".into())
        .spawn(move || observe(app))
        .expect("spawn event observer");
}

fn observe(app: Arc<App>) {
    let app = &app;
    let mut revision = 0;
    // ^ The first look after a connect: the poll answers at once and wsxd's version is read.
    let mut first = true;
    // ^ Whether this server has taken one full look. A reconnect after a failed poll is not a
    // start: the remembered `states` still tell what changed while wsxd was away.
    let mut started = false;
    let mut available = true;
    let mut last_upgrade_check = Instant::now();
    let mut states: HashMap<u64, AgentState> = HashMap::new();
    // ^ Whether each session's agent was attached at the last look, for the conversation lines.
    let mut attached: HashMap<u64, bool> = HashMap::new();
    let mut watching = false;
    let mut stamps: HashMap<u64, Option<(std::path::PathBuf, u64, i64)>> = HashMap::new();
    let mut exchange_revisions: HashMap<u64, u64> = HashMap::new();
    let mut workspace = String::new();
    let mut tasks = crate::tasks::Watch::default();
    // What each working session does now, read again only when its transcript changed.
    let mut activities: HashMap<u64, String> = HashMap::new();
    // The screen stamp of each blocked session's question, while a page is open.
    let mut questions: HashMap<u64, Option<String>> = HashMap::new();
    // Sessions whose agent began to need the owner, for "An agent needs me".
    let mut agents: Pending<u64> = Pending::default();
    let mut last_revoked_check = Instant::now();
    let mut listed_before: Vec<u64> = Vec::new();
    // ^ docs/daemon-live-upgrade.md: wsxd takes a poll without presence for an old TUI
    // and defers every upgrade. This server reconnects by itself, so it says at which
    // protocol. The identity is this executable's; the server never replaces wsxd.
    let presence = std::env::current_exe()
        .and_then(|path| runtime::binary_identity(&path))
        .ok()
        .map(|target_binary_id| TuiClientPresence {
            instance_id: runtime::new_client_id(),
            version: runtime::WSX_VERSION.to_string(),
            target_binary_id,
            target_daemon_revision: runtime::DAEMON_REVISION,
            max_protocol: runtime::PROTOCOL_VERSION,
            // It cannot re-execute into an installed wsx, and needs no exemption:
            // it reconnects at the daemon's own protocol.
            follows: false,
        });
    loop {
        let changed = match app.client.call(&Request::Poll {
            after_revision: revision,
            // A message that waits for an editor to turn idle is tried again soon.
            timeout_ms: if watching || app.queue.waiting() {
                WORKING_POLL_MS
            } else {
                POLL_MS
            },
            tui: presence.clone(),
        }) {
            Ok(Response::Events {
                revision: next,
                events,
            }) => {
                let changed = first || next != revision || !events.is_empty();
                revision = next;
                changed
            }
            _ => {
                // wsxd is stopped or being replaced. Say so once, then wait for it.
                if available {
                    available = false;
                    workspace.clear();
                    // A page that opens now must not start from the last session list.
                    *crate::locked(&app.workspace) = None;
                    publish(
                        app,
                        ServerEvent::Daemon(DaemonState {
                            available: false,
                            upgrade_failed: None,
                        }),
                    );
                }
                revision = 0;
                first = true;
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        // ^ docs/daemon-live-upgrade.md "A failed automatic upgrade": another wsx tried to
        // upgrade the running wsxd into this build and it rolled back. Read on each connect
        // and every 30 s; pages hear of a change.
        let mut failure_changed = false;
        if first || last_upgrade_check.elapsed() >= UPGRADE_CHECK {
            last_upgrade_check = Instant::now();
            let failed = runtime::upgrade_failure(&app.client);
            let mut known = crate::locked(&app.upgrade_failed);
            if *known != failed {
                *known = failed;
                failure_changed = true;
            }
        }
        if !available || failure_changed {
            available = true;
            let failed = crate::locked(&app.upgrade_failed).clone();
            publish(
                app,
                ServerEvent::Daemon(DaemonState {
                    available: true,
                    upgrade_failed: failed,
                }),
            );
        }
        let Ok(snapshot) = chat::snapshot(&app.client) else {
            continue;
        };
        let targets = chat::targets(&snapshot, &app.site.access);
        // ^ What needs the owner across projects, as the page counts it: each push carries it
        // for the app badge (docs/web-client.md "PWA and push").
        crate::tasks::watch(app, &snapshot, &mut tasks);
        let badge = chat::blocked_count(&targets) + tasks.needs();
        crate::tasks::flush(app, &mut tasks, badge);
        if changed {
            if let Ok(exchanges) = chat::exchanges(&app.client, None) {
                for exchange in exchanges.iter().filter(|exchange| {
                    targets
                        .iter()
                        .any(|target| target.pane.id == exchange.pane_id)
                }) {
                    if exchange_revisions.insert(exchange.id.0, exchange.revision)
                        != Some(exchange.revision)
                        && started
                    {
                        publish(app, ServerEvent::Exchange(exchange_view(exchange)));
                    }
                }
            }
        }
        for target in &targets {
            let session = target.session_id.0;
            let state = target
                .pane
                .agent
                .as_ref()
                .filter(|agent| agent.attached)
                .map_or(AgentState::Unknown, |agent| agent.state);
            let transition = states
                .insert(session, state)
                .is_some_and(|previous| previous != state);
            // A transition is the only trigger: the first sight of a session, or a
            // server restart, never notifies. An agent that finished never does. A session
            // that blocked while wsxd was away is a transition from its remembered state.
            if transition && started && chat::needs_owner(target).is_some() {
                agents.add(session);
            }
            let mut history_changed = transition;
            history_changed |= app
                .chat
                .follow_conversation(app, target, &mut attached, !started);
            if app.events.receiver_count() > 0 {
                let stamp = chat::history_stamp(target.pane);
                history_changed |= stamps
                    .insert(session, stamp.clone())
                    .is_some_and(|previous| previous != stamp);
            }
            // A dialog that changed on the screen is a changed question for the page.
            if state == AgentState::Blocked
                && app.events.receiver_count() > 0
                && app.site.allows(crate::site::Capability::ChatAnswer)
            {
                let stamp = crate::question::stamp(&app.client, target.pane.id);
                history_changed |= questions
                    .insert(session, stamp.clone())
                    .is_some_and(|previous| previous != stamp);
            } else {
                questions.remove(&session);
            }
            if state != AgentState::Working {
                activities.remove(&session);
            } else if history_changed || !activities.contains_key(&session) {
                activities.insert(session, chat::activity(target));
            }
            // The agent reached a wait boundary: the oldest waiting message goes next.
            history_changed |= app.chat.deliver_queued(app, target);
            if history_changed {
                self::history_changed(app, session);
            }
        }
        // The session list, with what a working agent does.
        let sessions: Vec<WorkspaceSession> = targets
            .iter()
            .map(|target| {
                let mut session = session_view(target);
                // ^ The chat outlives the agent while its conversation is remembered.
                session.conversation =
                    Some(!app.queue.conversations(target.session_id.0).is_empty());
                WorkspaceSession {
                    session,
                    activity: activities.get(&target.session_id.0).cloned(),
                }
            })
            .collect();
        // The build lets a page of an older build offer a reload (docs/web-client.md "Build").
        let view = Workspace {
            projects: chat::projects_view(&snapshot, &app.site.access),
            sessions,
            build: app.assets.build.clone(),
        };
        let text = serde_json::to_string(&view).unwrap_or_default();
        if text != workspace {
            workspace = text;
            publish(app, ServerEvent::Workspace(view));
        }
        if let Some(new) = agents.due(Duration::from_secs(app.site.notify.agents.merge_seconds)) {
            notify_agents(app, &targets, &new, badge);
        }
        if last_revoked_check.elapsed() >= REVOKED_CHECK {
            last_revoked_check = Instant::now();
            if let (Some(push), Some(paired)) = (&app.push, paired(app)) {
                push.devices(&paired);
            }
        }
        // ^ docs/web-client-chat.md "Queue and Stop": only a session wsxd no longer lists is forgotten. What
        // the grant reaches is not asked: a config that does not parse grants nothing for a
        // moment, and that must not delete the queue. A snapshot of a fresh connection, or one
        // without sessions, may be wsxd still starting, so it prunes nothing.
        let listed: Vec<u64> = snapshot
            .sessions
            .iter()
            .map(|session| session.id.0)
            .collect();
        if !first && !listed.is_empty() {
            if listed != listed_before {
                if let Some(push) = &app.push {
                    push.retain_muted(&listed);
                }
                listed_before = listed.clone();
            }
            app.queue.retain(&listed);
        }
        states.retain(|session, _| targets.iter().any(|target| target.session_id.0 == *session));
        activities.retain(|session, _| states.contains_key(session));
        watching = app.events.receiver_count() > 0
            && states
                .values()
                .any(|state| matches!(state, AgentState::Working | AgentState::Blocked));
        stamps.retain(|session, _| states.contains_key(session));
        attached.retain(|session, _| states.contains_key(session));
        questions.retain(|session, _| states.contains_key(session));
        first = false;
        started = true;
    }
}

/// Tell every open page that a session's timeline, including its queue, changed.
pub fn history_changed(app: &App, session: u64) {
    publish(
        app,
        ServerEvent::History(HistoryChanged {
            session_id: session,
        }),
    );
}

/// Send an event to every open page.
pub fn publish(app: &App, event: ServerEvent) {
    let message = Message::from(event);
    if &*message.event == "workspace" {
        *crate::locked(&app.workspace) = Some(message.clone());
    }
    // No receiver is not an error: no page is open.
    let _ = app.events.send(message);
}

/// New items of one switch that wait for its merge window (docs/web-client.md "Notifications").
pub struct Pending<K> {
    first: Option<Instant>,
    new: Vec<K>,
}

impl<K> Default for Pending<K> {
    fn default() -> Self {
        Self {
            first: None,
            new: Vec::new(),
        }
    }
}

impl<K: PartialEq> Pending<K> {
    pub fn add(&mut self, key: K) {
        self.first.get_or_insert_with(Instant::now);
        if !self.new.contains(&key) {
            self.new.push(key);
        }
    }

    /// The new items once `merge` passed since the first of them; they are taken.
    pub fn due(&mut self, merge: Duration) -> Option<Vec<K>> {
        if self.first?.elapsed() < merge {
            return None;
        }
        self.first = None;
        Some(std::mem::take(&mut self.new))
    }
}

/// The "An agent needs me" push: one for each session that needs input or stopped with an error
/// and is new to the device (not muted there), `<project> › <branch>: <label>` over its state and
/// one line of its turn. A tap opens the session's chat; its tag lets a later push of the same
/// session replace this one (docs/web-client.md "Notifications").
fn notify_agents(app: &Arc<App>, targets: &[chat::Target], new: &[u64], badge: usize) {
    if app.push.is_none() {
        return;
    }
    let clip = |text: &str, chars| wsx_core::task::view::clip(text, chars);
    for target in targets
        .iter()
        .filter(|target| new.contains(&target.session_id.0))
    {
        let Some(state) = chat::needs_owner(target) else {
            continue;
        };
        let words = match state {
            AgentState::Blocked => "Needs your input",
            _ => "Stopped with an error",
        };
        let body = match chat::notice_line(target, state) {
            Some(line) => format!("{words}: {line}"),
            None => words.to_owned(),
        };
        let title = format!(
            "{} › {}: {}",
            clip(&target.project.name, 60),
            clip(target.branch, 60),
            clip(target.label, 60)
        );
        let session = target.session_id.0;
        let payload = agent_payload(&app.site.id, session, &title, &body, badge);
        deliver(app, Switch::Agents, |device| {
            (!device.muted.contains(&session)).then(|| payload.clone())
        });
    }
}

/// The payload of one session's push; its `url` is the session's chat (`#/s/<id>/chat`).
pub(crate) fn agent_payload(
    site: &str,
    session: u64,
    title: &str,
    body: &str,
    badge: usize,
) -> Value {
    json!({
        "kind": "agents", "title": title, "body": body, "url": format!("#/s/{session}/chat"),
        "tag": format!("wsx-{site}-agent-{session}"), "badge": badge,
    })
}

/// The ids of the paired devices: a revoked device gets nothing.
fn paired(app: &App) -> Option<Vec<String>> {
    let devices = app.devices.list().ok()?;
    Some(devices.into_iter().map(|device| device.id).collect())
}

/// Push to each paired device with `switch` on what `payload_for` builds for it, if anything.
pub fn deliver(
    app: &Arc<App>,
    switch: Switch,
    payload_for: impl Fn(&Subscription) -> Option<Value>,
) {
    let Some(push) = &app.push else {
        return;
    };
    let Some(paired) = paired(app) else {
        return;
    };
    let sends = push
        .devices(&paired)
        .iter()
        .filter(|device| device.wants(switch))
        .filter_map(|device| {
            let payload = device.sounding(switch, payload_for(device)?);
            Some((device.device_id.clone(), payload))
        })
        .collect();
    send(app, sends);
}

fn send(app: &Arc<App>, sends: Vec<(String, Value)>) {
    if sends.is_empty() {
        return;
    }
    // A slow push service must not hold back the event stream.
    let app = app.clone();
    thread::spawn(move || {
        if let Some(push) = &app.push {
            for (device, payload) in sends {
                push.notify(&device, &payload);
            }
        }
    });
}
