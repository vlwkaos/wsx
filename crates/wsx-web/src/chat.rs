//! Chat over the provider-neutral exchange broker and provider-native history.
//! ^ docs/agent-orchestration.md: PTY delivery is not acceptance, and pane lifecycle
//! is not proof that the request was completed. This module never reads terminal output; the one
//! reader of a pane's screen is `question.rs`, for a blocked agent's dialog.
use crate::queue::{Round, Settled};
use crate::{
    sandbox::Root,
    site::{Access, Capability, Site},
    App,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use ts_rs::TS;
use wsx_core::{
    integration::memory::{Item, ItemKind, Reader, ToolCall, ToolStatus},
    media::ATTACHMENT_HEADER,
    media_store::Media,
    runtime::{
        AgentExchange, AgentExchangeAccess, AgentExchangeEvidence, AgentExchangeState,
        AgentSessionRefKind, AgentState, Client, Pane, PaneId, Project, Request, Response,
        SessionId, Snapshot, WorktreeId,
    },
    workspace::now_unix_ms,
};

const TIMELINE_ITEMS: usize = 400;
const TIMELINE_BYTES: usize = 256 * 1024;
const EXCHANGE_TIMEOUT_MS: u64 = 60 * 60 * 1000;
const MAX_PROMPT_BYTES: usize = 60 * 1024;
const MAX_ATTACHMENTS: usize = 8;

/// An HTTP-shaped failure: status, stable code, message for the person.
#[derive(Debug)]
pub struct Fault(pub u16, pub &'static str, pub String);

impl Fault {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self(status, code, message.into())
    }
    pub fn forbidden(what: &str) -> Self {
        Self::new(
            403,
            "capability_denied",
            format!("this site does not allow {what}"),
        )
    }
    pub fn not_found() -> Self {
        Self::new(404, "not_found", "not found in this site's projects")
    }
    /// wsxd answered with a response the request never gets.
    pub fn protocol(what: &str) -> Self {
        Self::new(502, "daemon_protocol", what)
    }
}

pub type Outcome<T> = Result<T, Fault>;

/// One daemon call. Never starts or replaces wsxd.
pub fn call(client: &Client, request: &Request) -> Outcome<Response> {
    match client.call(request) {
        Ok(Response::Error(error)) => {
            let status = match error.code.as_str() {
                "not_found" => 404,
                "invalid_prompt" | "invalid_timeout" | "invalid_claim" => 400,
                _ => 409,
            };
            Err(Fault(
                status,
                "daemon_refused",
                format!("{}: {}", error.code, error.message),
            ))
        }
        Ok(response) => Ok(response),
        Err(error) => Err(Fault::new(
            503,
            "daemon_unavailable",
            format!("wsxd is not reachable: {error}"),
        )),
    }
}

pub fn snapshot(client: &Client) -> Outcome<Snapshot> {
    match call(client, &Request::Snapshot)? {
        Response::Snapshot(snapshot) => Ok(snapshot),
        _ => Err(Fault::protocol("unexpected snapshot response")),
    }
}

/// A session of a granted project, with the pane that carries its agent.
pub struct Target<'a> {
    pub project: &'a Project,
    pub session_id: SessionId,
    pub label: &'a str,
    pub pane: &'a Pane,
    pub worktree: &'a Path,
    pub worktree_id: WorktreeId,
    pub branch: &'a str,
}

/// The projects of wsxd that the site may reach. This and `targets` are the only
/// place that maps daemon state to the grant; nothing else may widen it.
/// ^ Only projects in the wsx config, as the TUI lists: wsxd keeps an unregistered project
/// while a session stands on it. An unreadable config hides none.
pub fn projects<'a>(snapshot: &'a Snapshot, access: &Access) -> Vec<&'a Project> {
    let grant = access.grant();
    let registered = crate::site::global_config();
    snapshot
        .projects
        .iter()
        .filter(|project| grant.grants(&project.path))
        .filter(|project| {
            registered.as_ref().is_none_or(|config| {
                config
                    .projects
                    .iter()
                    .any(|entry| entry.path == project.path)
            })
        })
        .collect()
}

pub fn project<'a>(snapshot: &'a Snapshot, access: &Access, id: u64) -> Outcome<&'a Project> {
    projects(snapshot, access)
        .into_iter()
        .find(|project| project.id.0 == id)
        .ok_or_else(Fault::not_found)
}

/// The path of one granted project.
pub fn project_path(app: &App, id: u64) -> Outcome<PathBuf> {
    let snapshot = snapshot(&app.client)?;
    Ok(project(&snapshot, &app.site.access, id)?.path.clone())
}

/// Every session whose worktree belongs to a granted project.
pub fn targets<'a>(snapshot: &'a Snapshot, access: &Access) -> Vec<Target<'a>> {
    let projects = projects(snapshot, access);
    snapshot
        .sessions
        .iter()
        .filter_map(|session| {
            let worktree = snapshot
                .worktrees
                .iter()
                .find(|worktree| worktree.id == session.worktree_id)?;
            let project = *projects
                .iter()
                .find(|project| project.id == worktree.project_id)?;
            let panes = || {
                session
                    .panes
                    .iter()
                    .filter_map(|id| snapshot.panes.iter().find(|pane| pane.id == *id))
            };
            let pane = panes()
                .find(|pane| pane.agent.is_some())
                .or_else(|| panes().find(|pane| pane.id == session.primary_pane))?;
            Some(Target {
                project,
                session_id: session.id,
                label: &session.label,
                pane,
                worktree: &worktree.path,
                worktree_id: worktree.id,
                branch: &worktree.branch,
            })
        })
        .collect()
}

pub fn target<'a>(snapshot: &'a Snapshot, access: &Access, session: u64) -> Outcome<Target<'a>> {
    targets(snapshot, access)
        .into_iter()
        .find(|target| target.session_id.0 == session)
        .ok_or_else(Fault::not_found)
}

/// A session as the page lists it.
#[derive(Serialize, TS)]
pub struct SessionView {
    id: SessionId,
    label: String,
    project: ProjectRef,
    worktree: WorktreeId,
    branch: String,
    pane_id: PaneId,
    exited: bool,
    // ^ A task's or a chat's own session: the lists leave it out (wsx-core `is_task_session`).
    task_session: bool,
    // ^ wsxd's time, so a restart of this server does not reset it (null before revision 28).
    state_since_unix_ms: Option<u64>,
    agent: Option<SessionAgent>,
    /// Set by a timeline: whether the session has had a conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<bool>,
}

#[derive(Serialize, TS)]
struct ProjectRef {
    id: wsx_core::runtime::ProjectId,
    name: String,
}

#[derive(Serialize, TS)]
struct SessionAgent {
    provider: String,
    state: AgentState,
    attached: bool,
    prompt: bool,
}

pub fn session_view(target: &Target) -> SessionView {
    SessionView {
        id: target.session_id,
        label: target.label.to_string(),
        project: ProjectRef {
            id: target.project.id,
            name: target.project.name.clone(),
        },
        worktree: target.worktree_id,
        branch: target.branch.to_string(),
        pane_id: target.pane.id,
        exited: target.pane.exited,
        task_session: is_task_session(target),
        state_since_unix_ms: target
            .pane
            .agent
            .as_ref()
            .and_then(|agent| agent.state_since_unix_ms),
        agent: target.pane.agent.as_ref().map(|agent| SessionAgent {
            provider: agent.provider.clone(),
            state: agent.state,
            attached: agent.attached,
            prompt: agent.capabilities.prompt,
        }),
        conversation: None,
    }
}

/// Plain words for each evidence level, so the page never overstates delivery.
pub fn exchange_view(exchange: &AgentExchange) -> ExchangeView {
    let delivery = match exchange.evidence {
        AgentExchangeEvidence::IntentPersisted => "saved, not delivered to the agent",
        AgentExchangeEvidence::PtyDelivery => {
            "typed into the agent's terminal; the agent has not confirmed it"
        }
        AgentExchangeEvidence::PaneLifecycle => {
            "the agent changed state after delivery; not confirmed for this message"
        }
    };
    ExchangeView {
        id: exchange.id,
        pane_id: exchange.pane_id,
        session_id: exchange.session_id,
        round: exchange.round,
        state: exchange.state,
        evidence: exchange.evidence,
        delivery,
        access: exchange.access,
        active: !exchange.state.is_terminal(),
        failure: exchange.failure.clone(),
        updated_unix_ms: exchange.updated_unix_ms,
    }
}

/// One agent exchange, with plain words for how far the message got.
#[derive(Serialize, TS)]
pub struct ExchangeView {
    id: wsx_core::runtime::AgentExchangeId,
    pane_id: PaneId,
    session_id: SessionId,
    round: u32,
    state: AgentExchangeState,
    evidence: AgentExchangeEvidence,
    delivery: &'static str,
    access: AgentExchangeAccess,
    active: bool,
    failure: Option<String>,
    updated_unix_ms: u64,
}

pub fn exchanges(client: &Client, pane: Option<PaneId>) -> Outcome<Vec<AgentExchange>> {
    match call(client, &Request::AgentExchangeList { pane_id: pane })? {
        Response::AgentExchanges(list) => Ok(list),
        _ => Err(Fault::protocol("unexpected exchange list")),
    }
}

fn latest_exchange(client: &Client, pane: PaneId) -> Outcome<Option<AgentExchange>> {
    Ok(exchanges(client, Some(pane))?
        .into_iter()
        .max_by_key(|exchange| exchange.updated_unix_ms))
}

#[derive(Clone, Serialize, TS)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub image: bool,
    /// Relative to the site base: `media/<sha256>.<ext>`.
    pub url: String,
    pub hash: String,
    /// A video's compact copy is still being made (`Media::prepare`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preparing: bool,
    /// A file a message names: the path of `files/<path>`, or `task/<n>/<path>`, which the page matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    /// A video's poster, the image beside it with the same name: `media/<sha256>.jpg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
}

impl From<wsx_core::media_store::Entry> for Attachment {
    fn from(entry: wsx_core::media_store::Entry) -> Self {
        Self {
            url: format!("media/{}", entry.file_name()),
            image: entry.is_image(),
            name: entry.name,
            mime: entry.mime,
            size: entry.size,
            hash: entry.hash,
            preparing: entry.preparing,
            src: None,
            poster: None,
        }
    }
}

/// (path, mtime, size, only pictures and videos) of a project file already copied into the
/// media store.
type ProducedKey = (PathBuf, i64, u64, bool);

pub struct Chat {
    /// Project files already copied into the media store, by `ProducedKey`.
    /// `None` records a file the store refused, so it is not copied again on every read.
    produced: Mutex<HashMap<ProducedKey, Option<String>>>,
    /// One delivery at a time: the page's send and the event observer must not both send
    /// the same waiting message.
    delivering: Mutex<()>,
    /// Sessions whose agent this server started again for a message, and since when.
    resuming: Mutex<HashMap<u64, u64>>,
    /// Sessions with a `!` command from the chat running: one at a time per session.
    shells: Mutex<HashSet<u64>>,
}

impl Chat {
    pub fn new() -> Self {
        Self {
            produced: Mutex::new(HashMap::new()),
            delivering: Mutex::new(()),
            resuming: Mutex::new(HashMap::new()),
            shells: Mutex::new(HashSet::new()),
        }
    }

    /// The typed timeline of the provider's saved conversation, the latest exchange
    /// for the pane, and what the agent is doing now (docs/web-client-chat.md "Timeline").
    /// `from` is the id and time of an item the page has. When that item is still in
    /// the timeline the answer starts there and names it in `from`: everything before
    /// it is unchanged on the page. A record without its own id is named by position,
    /// so the time must match too.
    pub fn timeline(
        &self,
        app: &App,
        session: u64,
        from: Option<(&str, u64)>,
    ) -> Outcome<Timeline> {
        let (client, site, media) = (&app.client, &app.site, &app.media);
        let snapshot = snapshot(client)?;
        let target = target(&snapshot, &site.access, session)?;
        // Agent output is looked up in the session's own worktree, which wsxd lists
        // under the granted project and which may live outside the main checkout.
        let root = std::fs::canonicalize(target.worktree)
            .ok()
            .and_then(|path| Root::pin(&path).ok());
        // ^ The pane's agent, or the conversation it last had when the agent is gone, so the chat
        // outlives the agent (docs/web-client-chat.md "Conversations").
        let conversations = app.queue.conversations(session);
        let remembered = conversations.last();
        let (provider, session_ref) = match target.pane.agent.as_ref() {
            Some(agent) if agent.session_ref.is_some() || remembered.is_none() => {
                (Some(agent.provider.clone()), agent.session_ref.clone())
            }
            _ => (
                remembered.map(|known| known.provider.clone()),
                remembered.map(|known| known.session_ref.clone()),
            ),
        };
        let timeline = provider.as_deref().map(|provider| {
            Reader::default().read_timeline(
                provider,
                session_ref.as_ref(),
                TIMELINE_ITEMS,
                TIMELINE_BYTES,
            )
        });
        let start = from.and_then(|(id, at)| {
            timeline
                .iter()
                .flat_map(|timeline| &timeline.items)
                .position(|item| item.id == id && item.at_unix_ms == Some(at))
        });
        let item_view = |item: &wsx_core::integration::memory::Item| {
            let (text, attachments) = match (&item.text, item.kind) {
                (Some(text), ItemKind::User) => {
                    let (text, attachments) = sent_message(text, media);
                    (Some(text), attachments)
                }
                (Some(text), ItemKind::Summary) => (Some(text.clone()), Vec::new()),
                (Some(text), _) => {
                    let files = root
                        .as_ref()
                        .filter(|_| site.allows(Capability::MediaDownload))
                        .map(|root| self.produced_files(text, root, media))
                        .unwrap_or_default();
                    (Some(text.clone()), files)
                }
                (None, _) => (None, Vec::new()),
            };
            // ^ `quote`: the line a quote of this message carries, cut once in core.
            let quote = text.as_deref().and_then(quote_line);
            TimelineItem {
                id: item.id.clone(),
                kind: item.kind.into(),
                at_unix_ms: item.at_unix_ms,
                text,
                attachments,
                tool: item.tool.clone(),
                quote,
            }
        };
        let mut items: Vec<TimelineItem> = timeline
            .iter()
            .flat_map(|timeline| &timeline.items)
            .skip(start.unwrap_or(0))
            .map(item_view)
            .collect();
        // ^ A full answer starts with the end of the conversation before this one, so the
        // earlier one stays readable above its "New conversation" line.
        let earlier = conversations.iter().rev().find(|known| {
            session_ref
                .as_ref()
                .is_some_and(|current| current.value != known.session_ref.value)
        });
        if let (None, Some(earlier)) = (start, earlier) {
            let read = Reader::default().read_timeline(
                &earlier.provider,
                Some(&earlier.session_ref),
                EARLIER_ITEMS,
                TIMELINE_BYTES,
            );
            let mut before: Vec<TimelineItem> = read
                .items
                .iter()
                .map(item_view)
                .map(|mut item| {
                    item.id = format!("earlier-{}", item.id);
                    item
                })
                .collect();
            before.append(&mut items);
            items = before;
        }
        let items = with_notices(items, app.queue.notices(session), start.is_some());
        // Only wsxd decides that the agent works; the transcript says at what.
        let working = target
            .pane
            .agent
            .as_ref()
            .filter(|agent| agent.attached && agent.state == AgentState::Working)
            .map(|agent| {
                let activity =
                    activity_of(agent, timeline.iter().flat_map(|timeline| &timeline.items));
                Working {
                    since_unix_ms: agent.state_since_unix_ms,
                    activity,
                }
            });
        let exchange = latest_exchange(client, target.pane.id)?;
        // What a blocked agent asks, for a site that may answer it from the chat.
        let question = target
            .pane
            .agent
            .as_ref()
            .filter(|agent| {
                agent.attached
                    && agent.state == AgentState::Blocked
                    && site.allows(Capability::ChatAnswer)
            })
            .and_then(|_| {
                let last = timeline.as_ref().and_then(|timeline| timeline.items.last());
                crate::question::view(client, target.pane.id, last)
            });
        // ^ A hold the chat cannot name shows the end of the screen: a blocked agent without a
        // readable question, an agent in error (its reason is on the screen), or a message that
        // waits for more than HELD_MS.
        let blocked = target
            .pane
            .agent
            .as_ref()
            .is_some_and(|agent| agent.attached && agent.state == AgentState::Blocked);
        let now = now_unix_ms();
        let held = app.queue.list(session).iter().any(|queued| {
            queued.failed.is_none()
                && queued.delivered_unix_ms.is_none()
                && now.saturating_sub(queued.at_unix_ms) > HELD_MS
        });
        let errored = target
            .pane
            .agent
            .as_ref()
            .is_some_and(|agent| agent.attached && agent.state == AgentState::Error);
        let screen = (((blocked && question.is_none()) || held || errored)
            && site.allows(Capability::TerminalView))
        .then(|| crate::question::tail(client, target.pane.id, HELD_ROWS))
        .flatten();
        // A delivered queued message leaves the queue once the conversation shows it.
        let shown: Vec<(&str, Option<u64>)> = items
            .iter()
            .filter(|item| item.kind == TimelineKind::User)
            .filter_map(|item| Some((item.text.as_deref()?.trim(), item.at_unix_ms)))
            .collect();
        app.queue.settle(session, &shown);
        let mut session_value = session_view(&target);
        session_value.conversation = Some(!conversations.is_empty());
        Ok(Timeline {
            session: session_value,
            status: timeline
                .as_ref()
                .map_or("no_agent", |timeline| timeline.status),
            truncated: timeline.as_ref().is_some_and(|timeline| timeline.truncated),
            model: timeline
                .as_ref()
                .and_then(|timeline| timeline.model.clone()),
            context_tokens: timeline
                .as_ref()
                .and_then(|timeline| timeline.context_tokens),
            context_window: timeline
                .as_ref()
                .and_then(|timeline| timeline.model.as_deref())
                .zip(target.pane.agent.as_ref())
                .and_then(|(model, agent)| wsx_core::provider::for_model(&agent.provider, model))
                .map(|provider| provider.context_window),
            items,
            from: start.and(from).map(|(id, _)| id.to_owned()),
            exchange: exchange.as_ref().map(exchange_view),
            queue: queue_of(app, session),
            working,
            question,
            screen,
        })
    }

    /// Find project files named in an assistant message and copy allowed ones into
    /// the media store. Text comes from native history, never from the terminal.
    fn produced_files(&self, text: &str, root: &Root, media: &Media) -> Vec<Attachment> {
        let mut found: Vec<Attachment> = Vec::new();
        let separators =
            |character: char| character.is_whitespace() || "`()[]<>\"'*,;".contains(character);
        for token in text.split(separators) {
            let token = token.trim_end_matches(['.', ':', '!', '?']);
            let named = Path::new(token)
                .extension()
                .is_some_and(|extension| (1..=5).contains(&extension.len()));
            if !named || token.len() > 1024 || token.contains("://") {
                continue;
            }
            let Some(relative) = root.relative(Path::new(token)) else {
                continue;
            };
            // An old file would restart its TTL on every read; only fresh output is offered.
            let Some(entry) = self.grant(&relative, root, media, true, false) else {
                continue;
            };
            if !found.iter().any(|existing| existing.hash == entry.hash) {
                found.push(entry.into());
            }
            if found.len() == MAX_ATTACHMENTS {
                break;
            }
        }
        found
    }

    /// The pictures and videos that a message links or shows (`![](files/<path>)`,
    /// `[name](files/<path>)`) in `root`, and (`![](task/<n>/<path>)`) in the working copy that
    /// `task_root` gives open task `n`, as attachments that name what the message named (`src`: the path, or `task/<n>/<path>`); a video
    /// also names the jpg beside it as its poster. The rule is `grant`'s, and a file outside its
    /// root, a secret, another type or a task that is not open is left out, so the page shows its
    /// alt text. A file of any age, and no cap: the message chose each link. ref: docs/web-client.md "Media"
    #[allow(dead_code)]
    pub fn granted_files(
        &self,
        text: &str,
        root: &Root,
        task_root: &dyn Fn(u32) -> Option<Root>,
        media: &Media,
    ) -> Vec<Attachment> {
        let main = wsx_core::workspace::linked_files(text)
            .into_iter()
            .map(|path| (path.clone(), None, path));
        let tasks = wsx_core::workspace::linked_task_files(text)
            .into_iter()
            .map(|(task, path)| (format!("task/{task}/{path}"), Some(task), path));
        let mut found: Vec<Attachment> = Vec::new();
        for (address, task, path) in main.chain(tasks) {
            let copy = task.and_then(task_root);
            let Some(root) = copy.as_ref().or(task.is_none().then_some(root)) else {
                continue;
            };
            let Some(mut file) = self.granted_file(&path, root, media) else {
                continue;
            };
            file.src = Some(address);
            if !found.iter().any(|existing| existing.hash == file.hash) {
                found.push(file);
            }
        }
        found
    }

    /// One file of `root` that a message names (`granted_files` for a single path): a picture,
    /// video or sound by its name and its content, else none.
    #[allow(dead_code)]
    pub fn granted_file(&self, path: &str, root: &Root, media: &Media) -> Option<Attachment> {
        let relative = PathBuf::from(path);
        wsx_core::media::Kind::of(path)?;
        let entry = self.grant(&relative, root, media, false, true)?;
        let poster = if entry.mime.starts_with("video/") {
            self.grant(&relative.with_extension("jpg"), root, media, false, true)
                .filter(|poster| poster.is_image())
                .map(|poster| format!("media/{}", poster.file_name()))
        } else {
            None
        };
        let mut file = Attachment::from(entry);
        file.poster = poster;
        Some(file)
    }

    /// One project file, copied into the media store (once per version): the one rule of what
    /// the web client hands out of a project. Inside `root` without a symlink (`open_file`), not
    /// a secret (`private_name`), within the size limit and, with `fresh`, newer than the TTL;
    /// `only_shown` takes only a picture, video or sound, by content signature.
    fn grant(
        &self,
        relative: &Path,
        root: &Root,
        media: &Media,
        fresh: bool,
        only_shown: bool,
    ) -> Option<wsx_core::media_store::Entry> {
        if private_name(relative) {
            return None;
        }
        let file = root.open_file(relative).ok()?;
        let metadata = file.metadata().ok()?;
        let age = crate::devices::now_unix().saturating_sub(metadata.mtime().max(0) as u64);
        if metadata.len() > media.max_file_bytes() || (fresh && age >= media.ttl_seconds()) {
            return None;
        }
        let key = (
            root.path().join(relative),
            metadata.mtime(),
            metadata.len(),
            only_shown,
        );
        let known = crate::locked(&self.produced).get(&key).cloned();
        match known {
            Some(None) => return None,
            Some(Some(hash)) => {
                if let Some(entry) = media.by_hash(&hash) {
                    return Some(entry);
                }
            }
            None => {}
        }
        let name = relative.file_name().unwrap_or_default().to_string_lossy();
        let entry = media
            .ingest(file, &name, |mime| {
                !only_shown || wsx_core::media_store::shows_inline(mime)
            })
            .ok();
        crate::locked(&self.produced).insert(key, entry.as_ref().map(|entry| entry.hash.clone()));
        entry
    }

    /// Take one message from the page into the session's queue, and deliver the oldest
    /// waiting one now when the agent can take it. Every message goes through the queue, so
    /// the server keeps it until the conversation shows it and sends it again once when the
    /// agent did not take it (docs/web-client-chat.md "Queue and Stop").
    pub fn submit(
        &self,
        app: &Arc<App>,
        session: u64,
        text: &str,
        attachments: &[String],
    ) -> Outcome<Submitted> {
        let (client, site, media) = (&app.client, &app.site, &app.media);
        prompt_of(site, media, text, attachments)?;
        let shell = crate::shell::command(text).filter(|_| attachments.is_empty());
        if shell.is_some() && !site.allows(Capability::TerminalInput) {
            return Err(Fault::forbidden("running a command from the chat"));
        }
        let snapshot = snapshot(client)?;
        let target = target(&snapshot, &site.access, session)?;
        match attached_agent(&target) {
            Err(fault) if fault.1 == "no_agent" => self.resume(app, &snapshot, &target)?,
            attached => drop(attached?),
        }
        if let Some(command) = shell {
            return self.run_shell(app, session, target.worktree, command);
        }
        let queued = self.enqueue(app, session, text, attachments)?;
        self.deliver_queued(app, &target);
        crate::events::history_changed(app, session);
        let now = app
            .queue
            .list(session)
            .into_iter()
            .find(|current| current.id == queued.id)
            .unwrap_or(queued);
        // ^ Delivered now: the exchange it went out in, with its evidence level.
        let exchange = now.round.and_then(|sent| {
            exchanges(client, Some(target.pane.id))
                .ok()?
                .into_iter()
                .find(|exchange| exchange.id.0 == sent.exchange)
        });
        Ok(Submitted::Queued {
            queued: Box::new(queued_view(&now, media)),
            exchange: exchange.as_ref().map(exchange_view),
        })
    }

    fn enqueue(
        &self,
        app: &App,
        session: u64,
        text: &str,
        attachments: &[String],
    ) -> Outcome<crate::queue::Queued> {
        app.queue.push(session, text, attachments).ok_or_else(|| {
            Fault::new(
                409,
                "queue_full",
                "five messages already wait for this agent; remove one first",
            )
        })
    }

    /// Run a `!` line in the session's worktree; when it ends, its output goes to the agent
    /// as the person's next message (docs/web-client-chat.md "Shell lines"). Answers at once:
    /// the chat shows a notice now and the message when the command ends.
    fn run_shell(
        &self,
        app: &Arc<App>,
        session: u64,
        dir: &Path,
        command: &str,
    ) -> Outcome<Submitted> {
        if !crate::locked(&self.shells).insert(session) {
            return Err(Fault::new(
                409,
                "shell_busy",
                "a command from the chat already runs in this session",
            ));
        }
        app.queue.notice(session, format!("Running `{command}`"));
        crate::events::history_changed(app, session);
        let (app, dir, command) = (Arc::clone(app), dir.to_owned(), command.to_owned());
        std::thread::spawn(move || {
            let text = match crate::shell::run(&command, &dir) {
                Ok(ran) => crate::shell::message(&command, &dir, &ran),
                Err(error) => format!(
                    "I tried to run this in the shell in {}, but it did not start: {error}\n\n$ {command}",
                    dir.display()
                ),
            };
            crate::locked(&app.chat.shells).remove(&session);
            app.chat.relay(&app, session, &command, &text);
        });
        Ok(Submitted::Shell { ok: true })
    }

    /// Queue a finished command's message and deliver it when the agent can take it.
    fn relay(&self, app: &App, session: u64, command: &str, text: &str) {
        if let Err(fault) = self.enqueue(app, session, text, &[]) {
            app.queue.notice(
                session,
                format!("The output of `{command}` was not sent: {}", fault.2),
            );
        } else if let Ok(snapshot) = snapshot(&app.client) {
            if let Ok(target) = target(&snapshot, &app.site.access, session) {
                self.deliver_queued(app, &target);
            }
        }
        crate::events::history_changed(app, session);
    }

    /// Answer the dialog of a blocked agent with one key or one line of text.
    pub fn answer(
        &self,
        app: &App,
        session: u64,
        answer: &crate::question::Answer,
    ) -> Outcome<crate::question::Sent> {
        if !app.site.allows(Capability::ChatAnswer) {
            return Err(Fault::forbidden("answering the agent from the chat"));
        }
        let snapshot = snapshot(&app.client)?;
        let target = target(&snapshot, &app.site.access, session)?;
        let blocked = target
            .pane
            .agent
            .as_ref()
            .is_some_and(|agent| agent.attached && agent.state == AgentState::Blocked);
        if !blocked {
            return Err(Fault::new(
                409,
                "not_blocked",
                "the agent is not waiting for an answer",
            ));
        }
        let sent = crate::question::answer(&app.client, target.pane.id, answer)?;
        crate::events::history_changed(app, session);
        Ok(sent)
    }

    /// Remove a waiting message, or let a failed one be delivered again.
    pub fn edit_queue(&self, app: &App, session: u64, id: u64, retry: bool) -> Outcome<Queue> {
        if !app.site.allows(Capability::ChatSend) {
            return Err(Fault::forbidden("sending messages"));
        }
        let snapshot = snapshot(&app.client)?;
        let target = target(&snapshot, &app.site.access, session)?;
        let changed = if retry {
            app.queue.retry(session, id)
        } else {
            app.queue.remove(session, id)
        };
        if !changed {
            return Err(Fault::new(
                404,
                "not_found",
                "this message is no longer waiting",
            ));
        }
        // ^ Sent again at once when the agent can take it, as a new message is.
        if retry {
            self.deliver_queued(app, &target);
        }
        crate::events::history_changed(app, session);
        Ok(Queue {
            queue: queue_of(app, session),
        })
    }

    /// Type a waiting message into the working Claude now: it takes the message at its next
    /// step (docs/web-client-chat.md "Queue and Stop"). It then leaves the queue as a
    /// delivered message does without a round, when the conversation shows its words.
    pub fn steer(&self, app: &App, session: u64, id: u64) -> Outcome<Queue> {
        let _one = crate::locked(&self.delivering);
        let snapshot = snapshot(&app.client)?;
        if !snapshot.capabilities.agent_steer {
            return Err(Fault::new(
                409,
                "daemon_upgrade_required",
                "wsxd must be upgraded before a message can be sent during a turn",
            ));
        }
        let target = target(&snapshot, &app.site.access, session)?;
        let queued = app
            .queue
            .list(session)
            .into_iter()
            .find(|queued| {
                queued.id == id && queued.failed.is_none() && queued.delivered_unix_ms.is_none()
            })
            .ok_or_else(|| Fault::new(404, "not_found", "this message is no longer waiting"))?;
        let text = prompt_of(&app.site, &app.media, &queued.text, &queued.attachments)?;
        match call(
            &app.client,
            &Request::AgentSteer {
                pane_id: target.pane.id,
                text,
                takeover: true,
            },
        )? {
            Response::Ack { .. } => app.queue.delivered(session, id, None),
            _ => return Err(Fault::protocol("unexpected steer response")),
        };
        crate::events::history_changed(app, session);
        Ok(Queue {
            queue: queue_of(app, session),
        })
    }

    /// Settle the rounds that carried delivered messages once each round is over. A taken one
    /// leaves the queue when the agent reports prompt receipts (its words may never show, as
    /// after a compaction), else it stops being watched and waits for the conversation to show
    /// it. One the agent did not take sends its message again once, then keeps it failed.
    /// Runs before every delivery, while the round is still the exchange's current one.
    /// Returns whether the queue changed. ref: docs/agent-orchestration.md "Taken, not typed"
    fn settle_rounds(&self, app: &App, target: &Target) -> bool {
        let session = target.session_id.0;
        let sent: Vec<_> = app
            .queue
            .list(session)
            .into_iter()
            .filter_map(|queued| Some((queued.id, queued.round?)))
            .collect();
        if sent.is_empty() {
            return false;
        }
        let Ok(exchanges) = exchanges(&app.client, Some(target.pane.id)) else {
            return false;
        };
        let agent = target.pane.agent.as_ref();
        let provider = agent.map_or("The agent".to_string(), |agent| {
            provider_name(&agent.provider)
        });
        let receipts = agent.is_some_and(|agent| agent.capabilities.prompt_receipts);
        let mut changed = false;
        for (id, sent) in sent {
            let Some(exchange) = exchanges
                .iter()
                .find(|exchange| exchange.id.0 == sent.exchange)
            else {
                continue;
            };
            // ^ A round that still runs keeps its message as sent, also once the agent took it:
            // Claude's prompt hook reports the turn before Claude saves the prompt, and the
            // message leaves when the conversation shows it (`Queue::settle`). A later round of
            // the exchange means this one was over.
            if exchange.round == sent.round && !exchange.state.is_terminal() {
                continue;
            }
            let not_taken = exchange.round == sent.round
                && exchange.state == AgentExchangeState::DeliveryFailed
                && exchange
                    .failure
                    .as_deref()
                    .is_some_and(|failure| failure.starts_with("not_taken:"));
            let outcome = if not_taken {
                Round::NotTaken {
                    reason: format!("not_taken: {provider} did not take this message"),
                }
            } else {
                Round::Taken { remove: receipts }
            };
            let settled = app.queue.settle_round(session, id, sent, outcome);
            if let Some(Settled::SentAgain) = settled {
                app.queue.notice(
                    session,
                    format!("Sent again: {provider} did not take it the first time."),
                );
            }
            changed |= settled.is_some();
        }
        changed
    }

    /// The pane's agent is gone: type the provider's resume command for the conversation the
    /// pane last had into its idle shell, so a message goes to the same conversation once the
    /// agent reports again. At most once a minute per session. ref:
    /// docs/web-client-chat.md "Conversations"
    fn resume(&self, app: &App, snapshot: &Snapshot, target: &Target) -> Outcome<()> {
        let session = target.session_id.0;
        let refuse = |message: &str| Fault::new(409, "no_agent", message.to_string());
        let (provider, session_ref) = target
            .pane
            .agent
            .as_ref()
            .and_then(|agent| Some((agent.provider.clone(), agent.session_ref.clone()?)))
            .or_else(|| {
                app.queue
                    .conversations(session)
                    .last()
                    .map(|known| (known.provider.clone(), known.session_ref.clone()))
            })
            .ok_or_else(|| refuse("no agent is attached to this session"))?;
        let plan =
            wsx_core::integration::resume::plan(&provider, &session_ref).ok_or_else(|| {
                refuse("no agent is attached, and its conversation cannot be resumed")
            })?;
        if target.pane.exited {
            return Err(refuse("the session's program ended; start it again in wsx"));
        }
        if snapshot
            .pane_activity
            .iter()
            .any(|activity| activity.pane_id == target.pane.id && activity.foreground_job)
        {
            return Err(refuse(
                "the terminal runs another program; open the terminal",
            ));
        }
        let now = now_unix_ms();
        {
            let mut resuming = crate::locked(&self.resuming);
            if resuming
                .get(&session)
                .is_some_and(|since| now.saturating_sub(*since) < RESUME_WAIT_MS)
            {
                return Ok(());
            }
            resuming.insert(session, now);
        }
        // ^ Ctrl+U first: a line half typed at the prompt must not run with it.
        let line = format!("\u{15}{}\r", shell_words(&plan.argv));
        let typed = crate::question::with_lease(&app.client, target.pane.id, |client_id| {
            call(
                &app.client,
                &Request::TerminalInput {
                    pane_id: target.pane.id,
                    client_id,
                    bytes: line.into_bytes(),
                },
            )
            .map(drop)
        });
        if let Err(fault) = typed {
            crate::locked(&self.resuming).remove(&session);
            return Err(fault);
        }
        app.queue.notice(
            session,
            format!(
                "Resumed {} in the same conversation.",
                provider_name(&provider)
            ),
        );
        Ok(())
    }

    /// Remember the conversation of the session's agent and say in the chat when it ends or
    /// changes: "Claude exited.", "Same conversation, continued", "New conversation". A server
    /// that just started (`first`) only remembers. Returns whether the chat changed.
    /// ref: docs/web-client-chat.md "Conversations"
    pub fn follow_conversation(
        &self,
        app: &App,
        target: &Target,
        attached: &mut HashMap<u64, bool>,
        first: bool,
    ) -> bool {
        let session = target.session_id.0;
        let agent = target.pane.agent.as_ref();
        let now = agent.is_some_and(|agent| agent.attached);
        let before = attached.insert(session, now);
        let word = agent.map_or("The agent".to_string(), |agent| {
            provider_name(&agent.provider)
        });
        let Some((agent, session_ref)) = agent
            .filter(|agent| agent.attached)
            .and_then(|agent| Some((agent, agent.session_ref.as_ref()?)))
        else {
            if before == Some(true) && !first && !app.queue.conversations(session).is_empty() {
                app.queue.notice(session, format!("{word} exited."));
                return true;
            }
            return false;
        };
        let resumed = crate::locked(&self.resuming).remove(&session).is_some();
        let line = match app
            .queue
            .see_conversation(session, &agent.provider, session_ref)
        {
            _ if first => None,
            crate::queue::Seen::New => Some(NEW_CONVERSATION.to_string()),
            crate::queue::Seen::Same if before == Some(false) && !resumed => {
                Some("Same conversation, continued".to_string())
            }
            _ => None,
        };
        line.map(|line| app.queue.notice(session, line)).is_some()
    }

    /// Deliver the oldest waiting message of a session when the agent can take it.
    /// Returns whether the queue changed.
    pub fn deliver_queued(&self, app: &App, target: &Target) -> bool {
        let _one = crate::locked(&self.delivering);
        let session = target.session_id.0;
        let settled = self.settle_rounds(app, target);
        let Some(queued) = app.queue.next(session) else {
            return settled;
        };
        let ready = target.pane.agent.as_ref().is_some_and(|agent| {
            agent.attached && !matches!(agent.state, AgentState::Working | AgentState::Blocked)
        });
        if !ready {
            // ^ An agent started again for this message that never reported fails it, with why.
            let mut resuming = crate::locked(&self.resuming);
            let stale = resuming
                .get(&session)
                .is_some_and(|since| now_unix_ms().saturating_sub(*since) >= RESUME_WAIT_MS);
            if stale {
                resuming.remove(&session);
                app.queue.fail(
                    session,
                    queued.id,
                    "resume_failed: the agent did not start again within 60 s",
                );
                return true;
            }
            return settled;
        }
        match self.send(
            &app.client,
            &app.site,
            &app.media,
            session,
            &queued.text,
            &queued.attachments,
        ) {
            // ^ wsxd answers a failed delivery with the exchange, not an error. The
            // message must stay, failed with the reason, or it is lost without a word.
            Ok(exchange) if exchange.state == AgentExchangeState::DeliveryFailed => {
                let reason = exchange
                    .failure
                    .as_deref()
                    .unwrap_or("not delivered to the agent");
                app.queue.fail(session, queued.id, reason);
                true
            }
            Ok(exchange) => {
                let round = Some(crate::queue::SentRound {
                    exchange: exchange.id.0,
                    round: exchange.round,
                });
                app.queue.delivered(session, queued.id, round)
            }
            // Not at a wait boundary yet, such as Claude's editor that is drawn idle a moment
            // after the turn ends: try again soon, and fail with the reason after a while.
            Err(fault) if busy(&fault) => {
                let since = app.queue.not_yet(session, queued.id);
                if now_unix_ms().saturating_sub(since) < NOT_YET_MS {
                    return settled;
                }
                app.queue.fail(session, queued.id, &fault.2);
                true
            }
            Err(fault) => {
                app.queue.fail(session, queued.id, &fault.2);
                true
            }
        }
    }

    /// Deliver one message. Returns the exchange with its truthful evidence level.
    pub fn send(
        &self,
        client: &Client,
        site: &Site,
        media: &Media,
        session: u64,
        text: &str,
        attachments: &[String],
    ) -> Outcome<AgentExchange> {
        let prompt = prompt_of(site, media, text, attachments)?;
        let snapshot = snapshot(client)?;
        let target = target(&snapshot, &site.access, session)?;
        let agent = attached_agent(&target)?;
        // ^ docs/web-client-chat.md "Commands": a message that is one of the agent's commands
        // is typed as written, because an agent runs a command only at the start of its input.
        let command = attachments.is_empty()
            && prompt.starts_with('/')
            && crate::commands::list(&agent.provider, target.worktree, &target.project.path)
                .has_command(&prompt);
        if command && !snapshot.capabilities.exchange_command {
            return Err(Fault::new(
                409,
                "daemon_upgrade_required",
                "wsxd must be upgraded before the chat can run a command",
            ));
        }
        let previous = latest_exchange(client, target.pane.id)?;
        let access = if site.allows(Capability::AgentWrite) {
            AgentExchangeAccess::Writer
        } else {
            AgentExchangeAccess::ReadOnly
        };
        // docs/agent-orchestration.md: Claude's documented stash keeps an unsent draft
        // in the owner's editor from being merged into this message.
        let stash = agent.provider == "claude"
            && matches!(agent.state, AgentState::Idle | AgentState::Done);
        // Continue only the same pane and agent identity; wsxd rechecks the generation.
        // An exchange keeps the access it was created with, so one that another site
        // or the owner's CLI opened with different access is not continued from here.
        // ^ A person sent this message, so every request takes the pane from a terminal
        // or a wsx window that holds it (`takeover`). The CLI does not.
        let pane_id = target.pane.id;
        let create = |prompt: String| {
            if stash {
                Request::AgentExchangeCreateStashingDraft {
                    pane_id,
                    prompt,
                    timeout_ms: EXCHANGE_TIMEOUT_MS,
                    access,
                    write_claims: Vec::new(),
                    command,
                    takeover: true,
                }
            } else {
                Request::AgentExchangeCreate {
                    pane_id,
                    prompt,
                    timeout_ms: EXCHANGE_TIMEOUT_MS,
                    access,
                    write_claims: Vec::new(),
                    command,
                    takeover: true,
                }
            }
        };
        let continued = previous.filter(|exchange| {
            // wsxd does not continue a cancelled exchange or one whose pane is gone:
            // the next message starts a new one.
            exchange.state.can_continue()
                && !matches!(
                    exchange.state,
                    AgentExchangeState::Cancelled
                        | AgentExchangeState::TargetExited
                        | AgentExchangeState::TargetReplaced
                )
                && exchange.pane_id == pane_id
                && exchange.agent_id == agent.id
                && exchange.access == access
        });
        let Some(exchange) = continued else {
            return exchange_of(call(client, &create(prompt))?);
        };
        let request = if stash {
            Request::AgentExchangeContinueStashingDraft {
                exchange_id: exchange.id,
                expected_revision: exchange.revision,
                prompt: prompt.clone(),
                timeout_ms: EXCHANGE_TIMEOUT_MS,
                command,
                takeover: true,
            }
        } else {
            Request::AgentExchangeContinue {
                exchange_id: exchange.id,
                expected_revision: exchange.revision,
                prompt: prompt.clone(),
                timeout_ms: EXCHANGE_TIMEOUT_MS,
                command,
                takeover: true,
            }
        };
        match call(client, &request) {
            // ^ The exchange belongs to a runtime the pane no longer runs: a restart, a
            // restored session or a new agent process kept the agent's identity. Its
            // conversation cannot go on, so the message starts a new exchange on the live
            // runtime instead of failing every send after it.
            // ref: docs/web-client-chat.md "Queue and Stop"
            Err(fault) if refused_as(&fault, "stale_runtime") => {
                exchange_of(call(client, &create(prompt))?)
            }
            answer => exchange_of(answer?),
        }
    }

    /// The `/` list of a session's agent: names and one-line descriptions only.
    pub fn commands(&self, client: &Client, site: &Site, session: u64) -> Outcome<Commands> {
        if !site.allows(Capability::ChatSend) {
            return Err(Fault::forbidden("sending messages"));
        }
        let snapshot = snapshot(client)?;
        let target = target(&snapshot, &site.access, session)?;
        let provider = target
            .pane
            .agent
            .as_ref()
            .map_or("", |agent| agent.provider.as_str());
        let listing = crate::commands::list(provider, target.worktree, &target.project.path);
        Ok(Commands {
            provider: provider.to_owned(),
            listed: listing.listed,
            commands: listing.commands,
            truncated: listing.truncated,
            skipped: listing.skipped,
            runs: snapshot.capabilities.exchange_command,
        })
    }

    pub fn cancel(&self, client: &Client, site: &Site, session: u64) -> Outcome<ExchangeView> {
        if !site.allows(Capability::ChatSend) {
            return Err(Fault::forbidden("cancelling messages"));
        }
        let snapshot = snapshot(client)?;
        let target = target(&snapshot, &site.access, session)?;
        let exchange = latest_exchange(client, target.pane.id)?
            .filter(|exchange| !exchange.state.is_terminal())
            .ok_or_else(|| Fault::new(409, "nothing_to_cancel", "no message is in progress"))?;
        let cancelled = exchange_of(call(
            client,
            &Request::AgentExchangeCancel {
                exchange_id: exchange.id,
                expected_revision: exchange.revision,
                takeover: true,
            },
        )?)?;
        Ok(exchange_view(&cancelled))
    }
}

/// What a working agent does now: compacting, else from the end of its saved
/// conversation the title of the running tool, else "Thinking", else "Working".
fn activity_of<'a>(
    agent: &wsx_core::runtime::AgentInfo,
    items: impl Iterator<Item = &'a Item>,
) -> String {
    if agent.compacting {
        return "Compacting the conversation".into();
    }
    match items.last() {
        Some(Item {
            tool: Some(tool), ..
        }) if tool.status == ToolStatus::Running => tool.title.clone(),
        Some(Item {
            kind: ItemKind::Thinking,
            ..
        }) => "Thinking".into(),
        _ => "Working".to_owned(),
    }
}

/// The activity line of a working session, for the session list.
pub fn activity(target: &Target) -> String {
    let Some(agent) = target.pane.agent.as_ref() else {
        return "Working".to_owned();
    };
    let timeline = Reader::default().read_timeline(
        &agent.provider,
        agent.session_ref.as_ref(),
        TIMELINE_ITEMS,
        TIMELINE_BYTES,
    );
    activity_of(agent, timeline.items.iter())
}

/// One line of the agent's current turn for a notification (docs/web-client.md "PWA and
/// push"): the call a blocked agent waits on (a question names itself), the call that
/// failed, else its last reply. Only items after the last user message count, so an
/// earlier turn's reply is never said again. Tool titles are one line built from the
/// call's input, never its output.
pub fn notice_line(target: &Target, state: AgentState) -> Option<String> {
    let agent = target.pane.agent.as_ref()?;
    let timeline = Reader::default().read_timeline(
        &agent.provider,
        agent.session_ref.as_ref(),
        TIMELINE_ITEMS,
        TIMELINE_BYTES,
    );
    let start = timeline
        .items
        .iter()
        .rposition(|item| item.kind == ItemKind::User)
        .map_or(0, |index| index + 1);
    let turn = &timeline.items[start..];
    let tool = |status: ToolStatus| {
        turn.iter()
            .rev()
            .find_map(|item| item.tool.as_ref().filter(|tool| tool.status == status))
            .map(|tool| tool.title.clone())
    };
    let reply = || {
        turn.iter()
            .rev()
            .filter(|item| item.kind == ItemKind::Assistant)
            .find_map(|item| item.text.as_deref())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    match state {
        AgentState::Blocked => tool(ToolStatus::Running).or_else(reply),
        AgentState::Error => tool(ToolStatus::Error).or_else(reply),
        _ => reply(),
    }
    .map(|line| wsx_core::workspace::clip(&line, NOTICE_CHARS))
}
const NOTICE_CHARS: usize = 120;

/// A task worker, its `-hand` session or the lead: its task or the project chat shows it,
/// so the lists leave it out (store.js `listedSessions`). wsx-core owns the rule.
fn is_task_session(target: &Target) -> bool {
    let provider = target
        .pane
        .agent
        .as_ref()
        .map(|agent| agent.provider.as_str());
    wsx_core::session_news::is_task_session(target.label, provider)
}

/// The state of a listed session's attached agent when it needs the owner: blocked or error.
pub fn needs_owner(target: &Target) -> Option<AgentState> {
    let agent = target.pane.agent.as_ref()?;
    (!is_task_session(target)
        && !target.pane.exited
        && agent.attached
        && matches!(agent.state, AgentState::Blocked | AgentState::Error))
    .then_some(agent.state)
}

/// How many sessions wait for the owner's input, as the page counts them: an attached
/// agent that is blocked, in a session the lists show.
pub fn blocked_count(targets: &[Target]) -> usize {
    targets
        .iter()
        .filter(|target| needs_owner(target) == Some(AgentState::Blocked))
        .count()
}

/// How long a queued message waits before the timeline shows the end of the screen.
const HELD_MS: u64 = 10_000;
const HELD_ROWS: usize = 8;

/// How long a queued message waits for an agent that is not at a wait boundary yet.
const NOT_YET_MS: u64 = 30_000;

/// Whether wsxd refused because the agent is not at a wait boundary yet: still in a turn,
/// an editor not drawn idle yet, or wsxd being replaced. The same message may go later.
fn busy(fault: &Fault) -> bool {
    [
        "agent_busy",
        "exchange_busy",
        "editor_unavailable",
        "daemon_unavailable",
        "daemon_replacing",
        // ^ The exchange changed between the read and the continue, as a receipt does.
        "revision_conflict",
    ]
    .iter()
    .any(|code| refused_as(fault, code))
}

/// wsxd refused the request with this error code (`call` keeps it before the message).
fn refused_as(fault: &Fault, code: &str) -> bool {
    fault.1 == "daemon_refused"
        && fault
            .2
            .strip_prefix(code)
            .is_some_and(|rest| rest.starts_with(':'))
}

fn exchange_of(response: Response) -> Outcome<AgentExchange> {
    match response {
        Response::AgentExchange { exchange, .. } => Ok(exchange),
        _ => Err(Fault::protocol("unexpected exchange response")),
    }
}

/// The agent a message may go to. A blocked agent shows a provider dialog: pasted
/// text plus Enter could pick an option nobody chose, so that answer stays in the terminal.
fn attached_agent<'a>(target: &Target<'a>) -> Outcome<&'a wsx_core::runtime::AgentInfo> {
    let agent = target
        .pane
        .agent
        .as_ref()
        .filter(|agent| agent.attached)
        .ok_or_else(|| Fault::new(409, "no_agent", "no agent is attached to this session"))?;
    if agent.state == AgentState::Blocked {
        return Err(Fault::new(
            409,
            "agent_blocked",
            "the agent is waiting for an answer in its terminal",
        ));
    }
    Ok(agent)
}

/// The text the agent receives for a message and its attachments, or why the
/// message cannot be sent at all.
fn prompt_of(site: &Site, media: &Media, text: &str, attachments: &[String]) -> Outcome<String> {
    if !site.allows(Capability::ChatSend) {
        return Err(Fault::forbidden("sending messages"));
    }
    with_attachments(site, media, text, attachments)
}

/// The text with its attachments' paths under the attachment header, as an agent reads
/// them (the session chat and the chat).
pub fn with_attachments(
    site: &Site,
    media: &Media,
    text: &str,
    attachments: &[String],
) -> Outcome<String> {
    if !attachments.is_empty() && !site.allows(Capability::MediaUpload) {
        return Err(Fault::forbidden("attachments"));
    }
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(Fault::new(
            400,
            "too_many_attachments",
            "at most 8 attachments",
        ));
    }
    let mut prompt = agent_text(text);
    if !attachments.is_empty() {
        prompt.push_str(&format!("\n\n{ATTACHMENT_HEADER}"));
        for hash in attachments {
            let entry = media.by_hash(hash).ok_or_else(|| {
                Fault::new(
                    400,
                    "attachment_missing",
                    "an attachment expired; upload it again",
                )
            })?;
            prompt.push_str(&format!("\n{}", media.prompt_line(&entry)));
        }
    }
    if prompt.is_empty() || prompt.len() > MAX_PROMPT_BYTES {
        return Err(Fault::new(
            400,
            "invalid_message",
            "message must be 1 byte to 60 KiB",
        ));
    }
    Ok(prompt)
}

/// How long an agent started again for a message may take to report.
const RESUME_WAIT_MS: u64 = 60_000;

/// An argv as one shell line: each word as written when it is plain, else in single quotes.
pub fn shell_words(argv: &[String]) -> String {
    argv.iter()
        .map(|word| {
            let plain = !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_./=:@".contains(&byte));
            if plain {
                word.clone()
            } else {
                format!("'{}'", word.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The most items of the conversation before the current one a full timeline begins with.
const EARLIER_ITEMS: usize = 60;

const NEW_CONVERSATION: &str = "New conversation";

/// The server's notices among the conversation's items, each before the first item saved
/// after it. A partial answer (`from`) gets only the notices from its first item on.
fn with_notices(
    mut items: Vec<TimelineItem>,
    notices: Vec<crate::queue::Notice>,
    partial: bool,
) -> Vec<TimelineItem> {
    let first = items.first().and_then(|item| item.at_unix_ms);
    // ^ The line is stamped when this server saw the new conversation, which can be after
    // its first message: in a full read after the earlier conversation it opens the current one.
    let earlier = |item: &TimelineItem| item.id.starts_with("earlier-");
    let opens = (!partial && items.first().is_some_and(earlier))
        .then(|| {
            notices
                .iter()
                .rposition(|notice| notice.text == NEW_CONVERSATION)
        })
        .flatten();
    for (number, notice) in notices.into_iter().enumerate() {
        let at = notice.at_unix_ms;
        if partial && first.is_none_or(|first| at < first) {
            continue;
        }
        let mut index = items
            .iter()
            .position(|item| item.at_unix_ms.is_some_and(|item_at| item_at > at))
            .unwrap_or(items.len());
        if Some(number) == opens {
            let current = items
                .iter()
                .position(|item| !earlier(item) && item.kind != TimelineKind::Notice)
                .unwrap_or(items.len());
            index = index.min(current);
        }
        items.insert(
            index,
            TimelineItem {
                id: format!("notice-{at}"),
                kind: TimelineKind::Notice,
                at_unix_ms: Some(at),
                text: Some(notice.text),
                attachments: Vec::new(),
                tool: None,
                quote: None,
            },
        );
    }
    items
}

/// A message as the agent gets it. The daemon rejects terminal control characters; they
/// are dropped so a pasted carriage return does not fail the whole message.
pub fn agent_text(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A provider as a person reads it: `claude` is Claude.
fn provider_name(provider: &str) -> String {
    let mut letters = provider.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// A message's quote line (`first_line`), or none when it has no words.
fn quote_line(text: &str) -> Option<String> {
    // ^ A session chat's quote is words at the head of the message (`withQuote` in web/reply.js).
    let words = text
        .strip_prefix("> ")
        .and_then(|rest| rest.split_once('\n'))
        .map_or(text, |(_, words)| words);
    Some(wsx_core::workspace::first_line(words)).filter(|quote| !quote.is_empty())
}

fn queued_view(queued: &crate::queue::Queued, media: &Media) -> QueuedView {
    let attachments: Vec<Attachment> = queued
        .attachments
        .iter()
        .filter_map(|hash| media.by_hash(hash))
        .map(Attachment::from)
        .collect();
    QueuedView {
        id: queued.id,
        text: queued.text.clone(),
        quote: quote_line(&queued.text),
        attachments,
        at_unix_ms: queued.at_unix_ms,
        failed: queued.failed.clone(),
        delivered_unix_ms: queued.delivered_unix_ms,
        resent: queued.resent,
    }
}

fn queue_of(app: &App, session: u64) -> Vec<QueuedView> {
    app.queue
        .list(session)
        .iter()
        .map(|queued| queued_view(queued, &app.media))
        .collect()
}

/// One message waiting for the agent, or delivered and not yet shown by the conversation.
#[derive(Serialize, TS)]
pub struct QueuedView {
    id: u64,
    text: String,
    quote: Option<String>,
    attachments: Vec<Attachment>,
    at_unix_ms: u64,
    failed: Option<String>,
    delivered_unix_ms: Option<u64>,
    resent: bool,
}

/// `GET api/chat/<session>/timeline`.
#[derive(Serialize, TS)]
pub struct Timeline {
    session: SessionView,
    status: &'static str,
    truncated: bool,
    model: Option<String>,
    /// The context of the newest reply that reports it, in tokens, and the model's window.
    context_tokens: Option<u64>,
    context_window: Option<u64>,
    items: Vec<TimelineItem>,
    from: Option<String>,
    exchange: Option<ExchangeView>,
    queue: Vec<QueuedView>,
    working: Option<Working>,
    question: Option<crate::question::Question>,
    screen: Option<Vec<String>>,
}

#[derive(Serialize, TS)]
struct TimelineItem {
    id: String,
    kind: TimelineKind,
    at_unix_ms: Option<u64>,
    text: Option<String>,
    attachments: Vec<Attachment>,
    tool: Option<ToolCall>,
    quote: Option<String>,
}

/// What a timeline item is: the conversation's own kinds and the server's `notice`.
#[derive(Serialize, TS, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum TimelineKind {
    User,
    Assistant,
    Tool,
    Thinking,
    Summary,
    Notice,
}

impl From<ItemKind> for TimelineKind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::User => Self::User,
            ItemKind::Assistant => Self::Assistant,
            ItemKind::Tool => Self::Tool,
            ItemKind::Thinking => Self::Thinking,
            ItemKind::Summary => Self::Summary,
        }
    }
}

#[derive(Serialize, TS)]
pub struct Working {
    since_unix_ms: Option<u64>,
    activity: String,
}

/// `POST api/chat/<session>/send`: the queued message, or `ok` for a `!` line that runs now.
#[derive(Serialize, TS)]
#[serde(untagged)]
pub enum Submitted {
    Queued {
        queued: Box<QueuedView>,
        exchange: Option<ExchangeView>,
    },
    Shell {
        ok: bool,
    },
}

/// `DELETE`/`POST api/chat/<session>/queue/<id>[/retry|/steer]`: the queue after the change.
#[derive(Serialize, TS)]
pub struct Queue {
    queue: Vec<QueuedView>,
}

/// `GET api/chat/<session>/commands`.
#[derive(Serialize, TS)]
pub struct Commands {
    provider: String,
    listed: bool,
    commands: Vec<crate::commands::Command>,
    truncated: bool,
    skipped: usize,
    runs: bool,
}

/// Files a message may name but the web client must not hand out: the folders and files that
/// hold credentials (`.git`, `.env*`, `.ssh`, ...) and names that usually hold them. Other
/// dot-folders (`.studio-data`) are project files like any other.
fn private_name(relative: &Path) -> bool {
    let hidden = relative.components().any(|part| {
        let part = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        part.starts_with(".env")
            || [
                ".git", ".ssh", ".gnupg", ".aws", ".kube", ".docker", ".netrc", ".npmrc", ".pypirc",
            ]
            .contains(&part.as_str())
    });
    let name = relative
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let extension = name.rsplit('.').next().unwrap_or("");
    hidden
        || [
            "secret",
            "credential",
            "password",
            "passwd",
            "token",
            "id_rsa",
            "id_ed25519",
        ]
        .iter()
        .any(|word| name.contains(word))
        || ["pem", "key", "p12", "pfx", "env", "jks"].contains(&extension)
}

/// Undo what `send` and the broker added to a user message, for display only. The lead
/// chat reads its owner messages through it too.
pub fn sent_message(text: &str, media: &Media) -> (String, Vec<Attachment>) {
    let text = unwrap_paste(text);
    let body = match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("[wsx exchange ") && first.ends_with(']') => rest,
        _ => text,
    };
    let Some((before, list)) = body.rsplit_once(&format!("\n\n{ATTACHMENT_HEADER}\n")) else {
        return (body.to_owned(), Vec::new());
    };
    let attachments = list
        .lines()
        .filter_map(|line| media.by_line(line).map(Attachment::from))
        .collect();
    (before.to_owned(), attachments)
}

/// Claude Code can save a pasted prompt as `<pasted_content id="N">\n…\n</pasted_content id="N">`;
/// the broker's prompt is always a paste, so a wrapper around the whole message is undone.
fn unwrap_paste(text: &str) -> &str {
    let trimmed = text.trim_matches('\n');
    let Some(rest) = trimmed.strip_prefix("<pasted_content id=\"") else {
        return text;
    };
    let Some((id, inner)) = rest.split_once("\">\n") else {
        return text;
    };
    let close = format!("\n</pasted_content id=\"{id}\">");
    match inner.strip_suffix(close.as_str()) {
        Some(inner) if !inner.contains("<pasted_content id=\"") => inner,
        _ => text,
    }
}

/// Transcript identity and size, used only to notice that history changed.
pub fn history_stamp(pane: &Pane) -> Option<(PathBuf, u64, i64)> {
    let reference = pane.agent.as_ref()?.session_ref.as_ref()?;
    let path = reference.transcript_path.clone().or_else(|| {
        (reference.kind == AgentSessionRefKind::Path).then(|| PathBuf::from(&reference.value))
    })?;
    let metadata = std::fs::metadata(&path).ok()?;
    Some((
        path,
        metadata.len(),
        metadata
            .mtime()
            .saturating_mul(1_000_000_000)
            .saturating_add(metadata.mtime_nsec()),
    ))
}

/// The granted projects and their worktrees, for the page's session list and
/// its "new session" and files actions.
pub fn projects_view(snapshot: &Snapshot, access: &Access) -> Vec<ProjectView> {
    projects(snapshot, access)
        .into_iter()
        .map(|project| ProjectView {
            id: project.id,
            name: project.name.clone(),
            worktrees: snapshot
                .worktrees
                .iter()
                .filter(|worktree| worktree.project_id == project.id)
                .map(|worktree| WorktreeView {
                    id: worktree.id,
                    branch: worktree.branch.clone(),
                    main: worktree.path == project.path,
                })
                .collect(),
        })
        .collect()
}

#[derive(Serialize, TS)]
pub struct ProjectView {
    id: wsx_core::runtime::ProjectId,
    name: String,
    worktrees: Vec<WorktreeView>,
}

#[derive(Serialize, TS)]
struct WorktreeView {
    id: WorktreeId,
    branch: String,
    main: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_message_shows_every_picture_it_links_past_eight() {
        let _tmp_dir = tempfile::tempdir().unwrap();
        let dir = _tmp_dir.path().to_path_buf();
        let (project, state) = (dir.join("project"), dir.join("state"));
        fs::create_dir_all(&project).unwrap();
        let mut text = String::new();
        for n in 0..12u8 {
            // ^ A PNG signature, then bytes that make each file its own.
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            png.extend([n; 32]);
            fs::write(project.join(format!("{n}.png")), png).unwrap();
            text.push_str(&format!("![check {n}](files/{n}.png)\n"));
        }
        let media = Media::open(&state, Default::default()).unwrap();
        let root = Root::pin(&project).unwrap();
        let shown = Chat::new().granted_files(&text, &root, &|_| None, &media);
        assert_eq!(shown.len(), 12);
    }

    /// A linked wav, mp3 and m4a are granted as sound; a name that says sound over other bytes,
    /// and a zip, are not.
    #[test]
    fn a_message_grants_the_sound_it_links_by_its_content() {
        let _tmp_dir = tempfile::tempdir().unwrap();
        let dir = _tmp_dir.path().to_path_buf();
        let (project, state) = (dir.join("project"), dir.join("state"));
        fs::create_dir_all(&project).unwrap();
        let files: [(&str, &[u8]); 5] = [
            ("take.wav", b"RIFF\0\0\0\0WAVEfmt ......"),
            ("tune.mp3", b"ID3\x04\0\0\0\0\0\0...."),
            ("memo.m4a", b"\0\0\0\x20ftypM4A \0\0\0\0...."),
            ("fake.wav", b"just words, no signature at all"),
            ("pack.zip", b"PK\x03\x04 a zip"),
        ];
        let mut text = String::new();
        for (name, bytes) in files {
            fs::write(project.join(name), bytes).unwrap();
            text.push_str(&format!("[{name}](files/{name})\n"));
        }
        let media = Media::open(&state, Default::default()).unwrap();
        let root = Root::pin(&project).unwrap();
        let chat = Chat::new();
        let shown = chat.granted_files(&text, &root, &|_| None, &media);
        let granted: Vec<_> = shown
            .iter()
            .map(|file| (file.name.as_str(), file.mime.as_str()))
            .collect();
        assert_eq!(
            granted,
            [
                ("take.wav", "audio/wav"),
                ("tune.mp3", "audio/mpeg"),
                ("memo.m4a", "audio/mp4")
            ]
        );
        assert!(chat.granted_file("pack.zip", &root, &media).is_none());
    }
}
