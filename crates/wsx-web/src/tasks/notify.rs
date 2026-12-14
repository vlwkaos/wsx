//! What a project's chats and tasks tell the owner while the server runs: the watcher that reads the
//! tasks again when their files change, and the alerts it turns into pushes and the badge. Split from
//! `tasks.rs`; `events.rs` drives it.

use super::*;

/// What the event observer remembers about each project's tasks between polls.
#[derive(Default)]
pub struct Watch {
    stamps: HashMap<String, store::Stamp>,
    overviews: HashMap<u64, String>,
    /// The projects whose last overview showed a running deploy.
    deploying: HashSet<u64>,
    /// Each task's (state, revision) when last seen, by project; a project seen for the
    /// first time, as at a server start, notifies nothing.
    seen: HashMap<u64, HashMap<u32, (TaskState, u32)>>,
    /// The failed sign-in each task was pushed for, by its start (`needs::sign_in_asks_owner`):
    /// each retry moves the task through working and back, and pushes nothing new.
    signed_out: HashMap<(u64, u32), u64>,
    /// Approval requests already seen, by project.
    requests: HashMap<u64, HashSet<String>>,
    /// The last reply id seen, by project and chat (`manager` for the lead).
    replies: HashMap<(u64, String), u64>,
    /// New tasks and approval requests that wait for the merge window.
    pending: crate::events::Pending<(u64, Key)>,
    /// New replies that push, each of its own.
    pub(super) alerts: crate::events::Pending<Alert>,
    /// What waits on the owner now, by project.
    pub(super) open: HashMap<u64, Vec<Open>>,
    /// The looks seen, by project: a new one is news.
    looked: HashMap<u64, HashSet<String>>,
    /// How many items need the owner, by project: the overview's `needs`.
    needs: HashMap<u64, usize>,
}

impl Watch {
    /// What needs the owner in every granted project, for the app badge.
    pub fn needs(&self) -> usize {
        self.needs.values().sum()
    }
}

/// A task, an approval request or a look that waits on the owner.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Key {
    Task(u32),
    Approval(String),
    /// A task's look.
    Look(u32),
}

/// One push, about one thread or the main chat (docs/web-client.md "Notifications"): the title
/// `<chat> · <thread>`, the line, the place a tap opens and the other place it is on screen in.
/// Its `tag` names the thread or reply, so a later push of the same one takes its place when
/// `replace` (sw.js reads it).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Alert {
    pub(super) tag: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) url: String,
    /// The other places this is on screen in: a page that shows one of them has it. The thread a
    /// reply is in (its page names the root, `url` the reply), and the chat for a main-chat reply.
    pub(super) also: Vec<String>,
    pub(super) replace: bool,
}

/// An item that waits on the owner.
pub(super) struct Open {
    pub(super) key: Key,
    pub(super) title: String,
    pub(super) line: String,
    pub(super) url: String,
}

/// The items that wait on the owner in a chat's overview, in its order: `#4: pick a layout`,
/// `Approve land #5`, a look's words. A task's words are its row's (`needs::Ask::line`); each opens its task's
/// thread in the chat that owns it (`own` when the row names none), titled `<name> · #<task>`.
pub(super) fn attention(name: &str, own: Option<&str>, overview: &Overview) -> Vec<Open> {
    let place = |chat: Option<&str>, thread: Option<String>| match (chat.or(own), thread) {
        (Some(chat), Some(thread)) => format!("#/c/{chat}/thread/{thread}"),
        (Some(chat), None) => format!("#/c/{chat}"),
        (None, _) => "#/".to_string(),
    };
    let title = |task: Option<u32>| match task {
        Some(task) => view::clip(&format!("{name} · #{task}"), 60),
        None => view::clip(name, 60),
    };
    let mut open = Vec::new();
    for turn in &overview.for_you {
        let ask = &turn.ask;
        if let (AskKind::Question | AskKind::Fix | AskKind::Look, Some(task)) = (ask.kind, ask.task)
        {
            open.push(Open {
                key: match ask.kind {
                    AskKind::Look => Key::Look(task),
                    _ => Key::Task(task),
                },
                title: title(Some(task)),
                line: ask.line.clone(),
                url: place(Some(ask.chat.as_str()), Some(format!("task-{task}"))),
            });
        }
    }
    // ^ Each request, also one behind a more urgent ask of its thread.
    for request in &overview.approvals {
        open.push(Open {
            key: Key::Approval(request.approval.clone()),
            title: title(request.task),
            line: request.label.clone(),
            url: place(None, request.task.map(|task| format!("task-{task}"))),
        });
    }
    open
}

/// Every look that waits in an overview: its task and when it was posted.
fn look_ids(overview: &Overview) -> impl Iterator<Item = (u32, String)> + '_ {
    overview
        .for_you
        .iter()
        .filter(|turn| turn.ask.kind == AskKind::Look)
        .filter_map(|turn| {
            let task = turn.ask.task?;
            Some((task, format!("{task}-{}", turn.ask.since_unix_ms)))
        })
}

/// Note new tasks that wait on the owner and new approval requests for "A chat needs me".
fn notice(scope: &Scope, watch: &mut Watch) {
    let land_auto = load_task_config(&scope.path).is_ok_and(|settings| settings.land_auto);
    let first = !watch.seen.contains_key(&scope.project);
    let seen = watch.seen.entry(scope.project).or_default();
    for (dir, record) in view::project_tasks(&scope.store).unwrap_or_default() {
        let Ok(record) = record else { continue };
        let now = (record.state, record.revision);
        let before = seen.insert(record.id, now);
        // ^ Only a task that waits for an answer pushes (`needs::pushes`), a failed sign-in once:
        // it can come to ask the owner while the task's state stays the same.
        let signed_out = record
            .waits_on(WaitOn::Limit)
            .then(|| needs::sign_in_asks_owner(&record))
            .flatten();
        if (before != Some(now) || signed_out.is_some())
            && needs::pushes(needs::own_ask(&dir, &record, land_auto))
        {
            let repeat = signed_out.is_some_and(|since| {
                watch.signed_out.insert((scope.project, record.id), since) == Some(since)
            });
            if !first && !repeat {
                watch.pending.add((scope.project, Key::Task(record.id)));
            }
        }
    }
    let lines = store::read_approvals(&scope.store).unwrap_or_default();
    let known = watch.requests.entry(scope.project).or_default();
    for line in pending_approvals(&lines) {
        let ApprovalLine::Request { id, .. } = line else {
            continue;
        };
        if known.insert(id.clone()) && !first {
            watch
                .pending
                .add((scope.project, Key::Approval(id.clone())));
        }
    }
}

/// What the push says of a private chat's reply or item.
const PRIVATE_PUSH: &str = "A private chat needs you";

/// Note the replies that push (docs/web-client.md "Notifications"). Of what answered a turn of
/// only wsx's events or a recap request: a reply that holds an open question (`chat::asking`,
/// For you's rule: a turn that asked for an approval has none, its item is `notice`'s), for
/// "A chat needs me", and a post with a level, on its own. Of what answered the owner: every
/// reply, on its own. A reply to another lead is no news. Another chat's names it and opens it.
/// A `post` came from wsx, not the agent, so the push shows its text.
pub(super) fn wrote(scope: &Scope, watch: &mut Watch) {
    for dir in task::chats::open_chats(&scope.store) {
        let log = dir.read_tail(MANAGER_TAIL_BYTES).unwrap_or_default();
        let from = |id: &u64| {
            log.iter().find_map(|entry| match &entry.event {
                ChatEvent::Message { id: of, from, .. } if of == id => Some(from),
                _ => None,
            })
        };
        let own = |id: &u64| matches!(from(id), Some(Author::Events | Author::Recap));
        let owners = |id: &u64| matches!(from(id), Some(Author::Owner));
        let event_of = |id: &u64| {
            log.iter().find_map(|entry| match &entry.event {
                ChatEvent::Message { id: of, text, .. } if of == id => Some(text.as_str()),
                _ => None,
            })
        };
        let key = (scope.project, dir.name().to_string());
        // ^ A chat seen for the first time, as at a server start, notifies nothing.
        let last = watch.replies.get(&key).copied();
        // ^ A private chat's push names no chat and carries no word of it (docs/tasks.md
        // "Private chats"); a tap still opens the chat.
        let private = task::chats::is_private(&dir);
        let url = format!("#/c/{}", dir.chat);
        // ^ Every push opens its thread at the reply it is about: the route takes a row's key and
        // the thread shows that row (a main-chat reply is the root of its own thread).
        let thread = |id: &u64| format!("#/c/{}/thread/reply-{id}", dir.chat);
        let also = |entry: &ChatEntry, id: &u64| {
            let root = format!(
                "#/c/{}/thread/{}",
                dir.chat,
                task::thread::of_reply(&log, *id)
            );
            let chat = entry.thread().is_none().then(|| url.clone());
            [Some(root), chat]
                .into_iter()
                .flatten()
                .filter(|place| *place != thread(id))
                .collect::<Vec<_>>()
        };
        let name = dir.named().map_or_else(|| lead_name(scope), str::to_string);
        // ^ `<chat> · <thread>`: the chat alone in the main chat. The body is the line.
        let heading = |within: &Option<(String, String)>| match (private, within) {
            (true, _) => PRIVATE_PUSH.to_string(),
            (false, Some((_, root))) => view::clip(&format!("{name} · {root}"), 60),
            (false, None) => view::clip(&name, 60),
        };
        let line = |text: &str| match private {
            true => String::new(),
            false => view::clip(text.trim(), 160),
        };
        let reply_tag = |id: &u64| format!("reply-{}-{id}", scope.project);
        let mut asked = None;
        // ^ Read only for a new reply that asks.
        let open = OnceCell::new();
        let open = || {
            open.get_or_init(|| task::chat::asking(&dir, task::now_unix_ms()).unwrap_or_default())
        };
        for entry in &log {
            let ChatEvent::Reply {
                id,
                answers,
                quiet,
                text,
                post,
                level,
                asks,
                see: None,
                ..
            } = &entry.event
            else {
                continue;
            };
            let news = last.is_some_and(|last| *id > last) && !quiet && !answers.is_empty();
            if news && !post && answers.iter().any(owners) {
                // ^ It opens where it is: the owner may have left the thread they wrote in.
                let within = task::thread::within(&log, entry);
                watch.alerts.add(Alert {
                    tag: reply_tag(id),
                    title: heading(&within),
                    body: line(text),
                    url: thread(id),
                    also: also(entry, id),
                    replace: false,
                });
            } else if news && answers.iter().all(own) {
                match (post, level) {
                    (false, _) if *asks && open().iter().any(|ask| ask.id == *id) => {
                        asked = Some((*id, text.as_str()));
                    }
                    (false, _) => {}
                    // ^ Push text is written by wsx, not the agent.
                    (true, level) => {
                        let within = task::thread::within(&log, entry);
                        let reminder = answers
                            .first()
                            .and_then(event_of)
                            .filter(|title| *title == stall::REMINDER_EVENT)
                            .and_then(|_| task::chat::waiting_task(text))
                            .filter(|_| level.is_some());
                        watch.alerts.add(Alert {
                            tag: match reminder {
                                Some(task) => format!("remind-{}-{task}", scope.project),
                                None => reply_tag(id),
                            },
                            title: heading(&within),
                            body: line(text),
                            url: thread(id),
                            also: also(entry, id),
                            replace: reminder.is_some(),
                        });
                    }
                }
            }
            watch.replies.insert(key.clone(), *id);
        }
        watch.replies.entry(key).or_default();
        if let Some((question, text)) = asked {
            // ^ A reply in a thread is not in the chat the push opens: its title says which.
            let entry = log.iter().find(|entry| entry.id() == Some(question));
            let within = entry.and_then(|entry| task::thread::within(&log, entry));
            watch.alerts.add(Alert {
                tag: reply_tag(&question),
                title: heading(&within),
                body: line(text),
                url: thread(&question),
                also: entry
                    .map(|entry| also(entry, &question))
                    .unwrap_or_default(),
                replace: false,
            });
        }
    }
}

/// Once the merge window passed: one push for each new alert and each new item that still waits
/// on the owner, to the devices whose page does not show its place. `badge` is what needs the
/// owner now, for the app badge.
pub fn flush(app: &Arc<App>, watch: &mut Watch, badge: usize) {
    let merge = Duration::from_secs(app.site.notify.manager.merge_seconds);
    let mut alerts = watch.alerts.due(merge).unwrap_or_default();
    if let Some(new) = watch.pending.due(merge) {
        alerts.extend(waiting(watch, new));
    }
    flush_alerts(app, alerts, badge);
}

/// The alerts of `new` items still waiting on the owner: one answered within the window is no news.
pub(super) fn waiting(watch: &Watch, new: Vec<(u64, Key)>) -> Vec<Alert> {
    new.into_iter()
        .filter_map(|(project, key)| {
            let item = watch
                .open
                .get(&project)?
                .iter()
                .find(|item| item.key == key)?;
            let tag = match &key {
                Key::Task(task) => format!("task-{project}-{task}"),
                Key::Approval(id) => format!("approval-{project}-{id}"),
                Key::Look(task) => format!("look-{project}-{task}"),
            };
            Some(Alert {
                tag,
                title: item.title.clone(),
                body: view::clip(&item.line, 160),
                url: item.url.clone(),
                also: Vec::new(),
                replace: !matches!(key, Key::Approval(_)),
            })
        })
        .collect()
}

/// The payload of an alert's push (sw.js reads `url`, `tag` and `replace`).
pub(super) fn alert_push(site: &str, alert: &Alert, badge: usize) -> Value {
    json!({
        "kind": Switch::Needs,
        "title": alert.title,
        "body": alert.body,
        "url": alert.url,
        "tag": format!("wsx-{site}-{}", alert.tag),
        "replace": alert.replace,
        "badge": badge,
    })
}

/// One push for each of `alerts`, to the devices whose page does not show its place.
fn flush_alerts(app: &Arc<App>, alerts: Vec<Alert>, badge: usize) {
    for alert in alerts {
        let showing = app.showing(&alert.url, &alert.also);
        let payload = alert_push(&app.site.id, &alert, badge);
        crate::events::deliver(app, Switch::Needs, |device| {
            (!showing.contains(&device.device_id)).then(|| payload.clone())
        });
    }
}

/// Build the project's overview: note what needs the owner, and publish `tasks` when it
/// differs from the last one published.
fn watch_overview(app: &Arc<App>, scope: &Scope, watch: &mut Watch) {
    let overview = overview(app, scope);
    match overview.deploying.is_none() {
        true => watch.deploying.remove(&scope.project),
        false => watch.deploying.insert(scope.project),
    };
    let mut text = serde_json::to_string(&overview).unwrap_or_default();
    let waits = |body: &Overview| body.counts.needs;
    let mut needs = waits(&overview);
    let mut open = attention(&lead_name(scope), overview.main_chat.as_deref(), &overview);
    let mut looks: Vec<(u32, String)> = look_ids(&overview).collect();
    // ^ What the open chats own needs the owner too: the push and the badge count it.
    // ^ The main chat is the project's own overview above: its row is not counted again.
    for chat in overview.chats.iter().flatten() {
        let name = chat.row.name.as_str();
        if chat.row.main {
            continue;
        }
        let own = overview_of(app, scope, Some(name));
        // ^ A change of what a chat owns is published as a `tasks` event too: its page reads its own overview again.
        text.push_str(&serde_json::to_string(&own).unwrap_or_default());
        needs += waits(&own);
        looks.extend(look_ids(&own));
        let private = chat.row.private;
        for mut item in attention(name, Some(name), &own) {
            if private {
                // ^ The title goes through the push service: no chat's name, no word of it.
                item.title = PRIVATE_PUSH.to_string();
                item.line.clear();
            }
            open.push(item);
        }
    }
    watch.needs.insert(scope.project, needs);
    // ^ New looks are news; a project first seen is not.
    let seen = watch.looked.insert(
        scope.project,
        looks.iter().map(|(_, id)| id.clone()).collect(),
    );
    for (task, id) in &looks {
        if seen.as_ref().is_some_and(|seen| !seen.contains(id)) {
            watch.pending.add((scope.project, Key::Look(*task)));
        }
    }
    watch.open.insert(scope.project, open);
    if watch.overviews.get(&scope.project) != Some(&text) {
        watch.overviews.insert(scope.project, text);
        crate::events::publish(app, crate::events::ServerEvent::Tasks(Box::new(overview)));
    }
}

/// Publish `page`, `manager` or `task` for each file of the project's store that changed.
fn publish_changes(app: &Arc<App>, scope: &Scope, changed: Vec<&PathBuf>) {
    let mut tasks: HashSet<u32> = HashSet::new();
    for path in changed {
        let Some(parent) = path.parent() else {
            continue;
        };
        if let Some(chat) = store::chat_of(path) {
            // ^ Another chat's page reads its folder, the lead's its contacts.
            let chat =
                (store::main_chat(&scope.store).as_deref() != Some(chat)).then(|| chat.to_string());
            crate::events::publish(
                app,
                crate::events::ServerEvent::Manager(crate::events::ManagerChanged {
                    project: scope.project,
                    chat,
                }),
            );
        } else if let Some(id) = parent
            .file_name()
            .and_then(|name| name.to_str()?.parse::<u32>().ok())
        {
            tasks.insert(id);
        }
    }
    for task in tasks {
        crate::events::publish(
            app,
            crate::events::ServerEvent::Task(crate::events::TaskChanged {
                project: scope.project,
                task,
            }),
        );
    }
}

/// One observer step: publish `tasks` when a project's overview changed, `task` for each
/// task whose record or log changed, and `manager` when the conversation changed.
pub fn watch(app: &Arc<App>, snapshot: &Snapshot, watch: &mut Watch) {
    if !app.site.allows(crate::site::Capability::TaskView) {
        return;
    }
    let scopes = scopes(snapshot, &app.site.access);
    for scope in &scopes {
        let now = store::stamp(&scope.store);
        let before = watch.stamps.insert(scope.store.clone(), now.clone());
        // ^ A killed deploy changes no file: while one shows, each step asks whether it still runs.
        let ended = watch.deploying.contains(&scope.project)
            && store::running_deploy(&scope.store).is_none();
        if before.as_ref() == Some(&now) && !ended {
            continue;
        }
        let changed: Vec<&PathBuf> = now
            .iter()
            .filter(|(path, stamp)| {
                before.as_ref().and_then(|before| before.get(*path)) != Some(stamp)
            })
            .map(|(path, _)| path)
            .collect();
        notice(scope, watch);
        if before.is_none() || changed.iter().any(|path| store::chat_of(path).is_some()) {
            wrote(scope, watch);
        }
        // ^ A working agent appends a progress line about every second. Only a ready task's
        // log can change the overview (a landing that stopped), and the overview reads those
        // logs whole. The lead's log is `log.jsonl` too, outside a task's folder: its turn
        // changes `busy` and `last_reply`, so it is never progress only.
        let ready = |id: u32| {
            watch
                .seen
                .get(&scope.project)
                .and_then(|seen| seen.get(&id))
                .is_some_and(|(state, _)| *state == TaskState::Ready)
        };
        let progress_only = before
            .as_ref()
            .is_some_and(|before| before.len() == now.len())
            && changed.iter().all(|path| {
                path.file_name().is_some_and(|name| name == store::LOG_FILE)
                    && path
                        .parent()
                        .and_then(|parent| parent.file_name()?.to_str()?.parse().ok())
                        .is_some_and(|id| !ready(id))
            });
        if !progress_only || ended {
            watch_overview(app, scope, watch);
        }
        if before.is_none() {
            continue;
        }
        publish_changes(app, scope, changed);
    }
    let alive: HashSet<u64> = scopes.iter().map(|scope| scope.project).collect();
    watch.overviews.retain(|project, _| alive.contains(project));
    watch.deploying.retain(|project| alive.contains(project));
    locked(&app.overviews).retain(|(project, _), _| alive.contains(project));
    watch.seen.retain(|project, _| alive.contains(project));
    watch.needs.retain(|project, _| alive.contains(project));
    watch.open.retain(|project, _| alive.contains(project));
    watch.requests.retain(|project, _| alive.contains(project));
    let stores: HashSet<&String> = scopes.iter().map(|scope| &scope.store).collect();
    watch.stamps.retain(|store, _| stores.contains(store));
}
