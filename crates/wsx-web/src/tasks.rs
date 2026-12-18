//! A project's tasks and its lead on the web. ref: docs/web-client-tasks.md
//! ^ Reads go through `wsx_core::task`; actions go to the task host's or the lead's
//! socket. `scope` is the only code that maps a page's project id to a task store, so a
//! project outside the grant answers 404 like every other route.
use crate::locked;
use crate::push::Switch;
use crate::{
    chat::{self, Fault, Outcome},
    site::Access,
    App,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use ts_rs::TS;
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::TaskConfig;
use wsx_core::runtime::Snapshot;
use wsx_core::task::chat_host::{Quote, Thread};
use wsx_core::task::{
    self, call_socket, call_task_host,
    chains::Chains,
    chat_host::{
        decided_request, last_line, pending_approvals, ApprovalLine, Author, ChatEntry, ChatEvent,
        ChatRequest, ChatResponse,
    },
    copy, ledger,
    needs::{self, Ask, AskKind, Attention, Home, Word},
    owner, pictures, stall, status,
    store::{self, ChatDir, TaskDir},
    view, HostRequest, LogEvent, MessageKind, TaskRecord, TaskState, WaitOn, MAX_MESSAGE_BYTES,
};

const SUMMARY_CHARS: usize = 240;
const TASKS_LISTED: usize = 200;
const DECISIONS_SHOWN: usize = 5;
const LAST_REPLY_CHARS: usize = task::chats::LAST_REPLY_CHARS;
/// The home row's last reply and activity come from this much of the lead log's end.
const MANAGER_TAIL_BYTES: u64 = 64 * 1024;
/// A cached overview is rebuilt after this long even when no file changed, for the words that
/// count minutes (a slot wait).
const OVERVIEW_TTL: Duration = Duration::from_secs(60);
const TIMELINE_ENTRIES: usize = 300;
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// The Routines list lists at most this many.
const MAX_ROUTINES: usize = 100;
/// A granted project and its task store.
pub struct Scope {
    pub project: u64,
    pub name: String,
    pub path: PathBuf,
    pub store: String,
}

pub fn scopes(snapshot: &Snapshot, access: &Access) -> Vec<Scope> {
    chat::projects(snapshot, access)
        .into_iter()
        .map(|project| Scope {
            project: project.id.0,
            name: project.name.clone(),
            path: project.path.clone(),
            store: store::project_id(&project.name, &project.path),
        })
        .collect()
}

pub fn scope(app: &App, project: u64) -> Outcome<Scope> {
    scopes(&chat::snapshot(&app.client)?, &app.site.access)
        .into_iter()
        .find(|scope| scope.project == project)
        .ok_or_else(Fault::not_found)
}

fn internal(error: anyhow::Error) -> Fault {
    Fault::new(500, "task_store", format!("{error:#}"))
}

fn open_task(scope: &Scope, task: u32) -> Outcome<TaskDir> {
    TaskDir::open(&scope.store, task).map_err(|_| Fault::not_found())
}

/// The working copy of open task `task` of the project, pinned for reading; none when the task is
/// unknown, landed or closed, or its copy is gone (`![alt](task/<n>/<path>)`, docs/web-client.md
/// "Files a message shows").
pub fn open_working_copy(scope: &Scope, task: u32) -> Option<crate::sandbox::Root> {
    let record = open_task(scope, task).ok()?.read_record().ok()?;
    let path = std::fs::canonicalize(&record.working_copy).ok()?;
    record
        .state
        .is_open()
        .then(|| crate::sandbox::Root::pin(&path).ok())?
}

/// What an overview was built from: the project's files and the settings it reads. The
/// lead's `busy` is not in it: it is read on every call.
#[derive(PartialEq)]
pub struct OverviewKey {
    stamp: store::Stamp,
    /// The open chats and the main chat: a chat that opens or closes moves tasks between views.
    chats: (Vec<String>, Option<String>),
    /// `land.auto`.
    settings: Option<bool>,
}

/// A built overview and when, by project and the chat that looks ("" is the main chat).
pub type Overviews = HashMap<(u64, String), (OverviewKey, Instant, Overview)>;

/// A chat's agent status; `None` when its lead or chat is not running.
fn chat_status(dir: &ChatDir) -> Option<ChatResponse> {
    call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Status, STATUS_TIMEOUT).ok()
}

fn chat_busy(dir: Option<&ChatDir>) -> bool {
    dir.and_then(chat_status).is_some_and(|status| status.busy)
}

/// The chat a request of `scope`'s project names: an open chat that runs in it
/// (`chats::open_chat_in`). Every route that takes a chat's name looks it up here.
fn chat_in(scope: &Scope, name: &str, status: u16, code: &'static str) -> Outcome<ChatDir> {
    task::chats::open_chat_in(&scope.store, name)
        .map_err(|error| Fault::new(status, code, format!("{error:#}")))
}

/// The chat `chat` looks through: its folder, or the main chat's for `None`.
fn viewer_dir(scope: &Scope, chat: Option<&str>) -> Option<ChatDir> {
    match chat {
        None => ChatDir::main(&scope.store).ok().flatten(),
        Some(chat) => chat_in(scope, chat, 404, "not_found").ok(),
    }
}

/// What the strip, the inbox, the chips and the `#` picker need, in one answer. The body is
/// kept while the project's stamp and settings are the same (and for `OVERVIEW_TTL`): the
/// files it reads change only with the stamp.
pub fn overview(app: &App, scope: &Scope) -> Overview {
    overview_of(app, scope, None)
}

/// `overview_of` for a chat the page asked for: an unknown, a closed or another project's is 404.
pub fn chat_overview(app: &App, scope: &Scope, chat: Option<&str>) -> Outcome<Overview> {
    if let Some(chat) = chat {
        chat_in(scope, chat, 404, "not_found")?;
    }
    Ok(overview_of(app, scope, chat))
}

/// The overview as chat `chat` shows it (`None`: the main chat): the tasks, needs
/// and counts of what that chat owns (`chats::Viewer`), the rest of the body the same.
fn overview_of(app: &App, scope: &Scope, chat: Option<&str>) -> Overview {
    let mut body = overview_body(app, scope, chat, &OnceLock::new());
    live(scope, chat, &mut body);
    body
}

/// The body of `overview_of` that is kept: with the project's `needs::Home` (the For you items
/// and the rows of Home) read at most once for a call that builds several overviews (`shared`).
/// It asks no host and no scheduler: `live` adds what changes with no file.
fn overview_body(
    app: &App,
    scope: &Scope,
    chat: Option<&str>,
    shared: &OnceLock<Home>,
) -> Overview {
    let settings = load_task_config(&scope.path).ok();
    // ^ The stamp comes before the build: a file that changes during it makes the next call build again.
    let viewer = task::chats::Viewer::new(&scope.store, chat);
    let key = OverviewKey {
        stamp: store::stamp(&scope.store),
        chats: (viewer.open().to_vec(), store::main_chat(&scope.store)),
        settings: settings.as_ref().map(|settings| settings.land_auto),
    };
    let kept_as = (scope.project, chat.unwrap_or_default().to_string());
    let cached = locked(&app.overviews)
        .get(&kept_as)
        .filter(|(kept, at, _)| *kept == key && at.elapsed() < OVERVIEW_TTL)
        .map(|(_, _, body)| body.clone());
    cached.unwrap_or_else(|| {
        let land_auto = settings.as_ref().is_some_and(|settings| settings.land_auto);
        let home = shared.get_or_init(|| Home::read(&scope.store, land_auto));
        let mut body = build_overview(scope, settings.as_ref(), &viewer, &home.attention);
        // ^ The main chat's overview (`chat` none) carries the rows of Home: one per open chat (`chat_contacts`).
        if chat.is_none() {
            body.chats = Some(chat_contacts(home, &body, |name| {
                overview_body(app, scope, Some(name), shared)
            }));
        }
        locked(&app.overviews).insert(kept_as, (key, Instant::now(), body.clone()));
        body
    })
}

/// What no file shows, read on each call: whether the viewing chat's lead and each row's works
/// (every host asked at once, so a silent one holds back no other), the routine pill's counts
/// (docs/web-client-tasks.md "Home": the scheduler's) and the header's "deploying" line (a process
/// that was killed changes no file).
fn live(scope: &Scope, chat: Option<&str>, body: &mut Overview) {
    let mut asks = vec![viewer_dir(scope, chat)];
    asks.extend(
        body.chats
            .iter()
            .flatten()
            .map(|row| viewer_dir(scope, (!row.row.main).then_some(row.row.name.as_str()))),
    );
    let busy = task::at_once(&asks, |dir| chat_busy(dir.as_ref()));
    let mut busy = busy.into_iter();
    body.busy = busy.next().unwrap_or(false);
    for (row, busy) in body.chats.iter_mut().flatten().zip(busy) {
        row.busy = busy;
    }
    body.routines = ledger::routine_counts(&scope.path);
    body.deploying = ledger::running_deploy(&scope.store);
}

/// What the strip, the inbox, the chips and the `#` picker need (`GET api/tasks/<project>`).
#[derive(Clone, Default, Serialize, TS)]
pub struct Overview {
    project: u64,
    // ^ The For you rows, the most urgent first, then the oldest (`needs::rows`).
    for_you: Vec<ForYou>,
    approvals: Vec<ApprovalItem>,
    working: usize,
    counts: needs::ChatCounts,
    // ^ What was last said in each place of this chat (docs/web-client-tasks.md "Activity").
    feed: Vec<task::feed::Event>,
    tasks: Vec<TaskRow>,
    decisions: Vec<DecisionRow>,
    last_reply: Option<String>,
    news: Option<News>,
    // ^ The project's main chat (null when the owner set none), whose route is the project's
    // lead: the rows of Home mark it (docs/web-client-tasks.md "Home").
    main_chat: Option<String>,
    // ^ The agent the New chat sheet's Default runs on.
    default_agent: Option<view::Agent>,
    last_unix_ms: Option<u64>,
    /// The rows of Home, one per open chat: the main chat's overview only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chats: Option<Vec<ChatContact>>,
    busy: bool,
    routines: wsx_core::routine::Counts,
    deploying: Option<ledger::RunningNow>,
}

/// One For you row: the ask, with the fields of its approval when it is one.
#[derive(Clone, Serialize, TS)]
struct ForYou {
    #[serde(flatten)]
    ask: Ask,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approval: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unix_ms: Option<u64>,
}

/// A pending approval request as the page lists it, with its task's title.
#[derive(Clone, Serialize, TS)]
struct ApprovalItem {
    kind: &'static str,
    approval: String,
    action: &'static str,
    label: String,
    task: Option<u32>,
    revision: Option<u32>,
    commit: Option<String>,
    path: Option<String>,
    url: Option<String>,
    why: Option<String>,
    title: Option<String>,
    unix_ms: u64,
}

/// One task of the list.
#[derive(Clone, Serialize, TS)]
struct TaskRow {
    id: u32,
    title: String,
    state: TaskState,
    stage: Word,
    word: String,
    tone: Option<&'static str>,
    revision: u32,
    updated_unix_ms: u64,
    waiting: Option<wsx_core::task::Waiting>,
    status: status::Status,
    flow: view::Flow,
    agent: Option<view::Agent>,
}

fn build_overview(
    scope: &Scope,
    settings: Option<&wsx_core::model::workspace::TaskConfig>,
    viewer: &task::chats::Viewer,
    you: &Attention,
) -> Overview {
    // ^ What waits for the owner in this chat, and its For you rows (`needs::rows`).
    let mine = you.of(viewer.name());
    let turns = needs::rows(&mine);
    let tasks = view::project_tasks(&scope.store).unwrap_or_default();
    let records: Vec<&TaskRecord> = tasks.iter().filter_map(|(_, r)| r.as_ref().ok()).collect();
    let now = task::now_unix_ms();
    let mut listed: Vec<(usize, u64, TaskRow)> = Vec::new();
    let mut working = 0;
    let mut titles: HashMap<u32, String> = HashMap::new();
    let land_auto = settings.is_some_and(|settings| settings.land_auto);
    let shown_settings = settings.cloned().unwrap_or_default();
    let chains = Chains::of(&tasks, land_auto);
    // ^ Task status words weigh every pending approval; the lists below are the viewing chat's own
    // (`chats::Viewer`): a task, or an approval shows in the chat that owns it only.
    let all_approvals = store::read_approvals(&scope.store).unwrap_or_default();
    let all_pending = pending_approvals(&all_approvals);
    let approvals = task::chats::approvals_of(all_approvals.clone(), viewer);
    let pending = pending_approvals(&approvals);
    for (dir, record) in &tasks {
        let Ok(record) = record else { continue };
        if !viewer.owns(record.owner_chat()) {
            continue;
        }
        let title = view::readable_title(dir, record).unwrap_or_default();
        // ^ The words every view shows (docs/tasks.md "Status"); a row shows the label.
        let waiters = status::waiters(records.iter().copied(), record.id);
        let facts = status::Facts {
            approvals: &all_pending,
            waiters: &waiters,
            ..Default::default()
        };
        let status = status::status(dir, record, &facts, now);
        let flow = view::flow(record, &records, &status, &chains);
        let word = you.words.get(&record.id).copied().unwrap_or_default();
        titles.insert(record.id, title.clone());
        // ^ Chain order, then the closed tasks newest first (`chains::Chains`).
        let order = chains
            .order()
            .iter()
            .position(|id| *id == record.id)
            .unwrap_or(usize::MAX);
        listed.push((
            order,
            u64::MAX - record.updated_unix_ms,
            TaskRow {
                id: record.id,
                title,
                state: record.state,
                stage: word,
                word: word.words().to_string(),
                tone: status::tone(record.state.as_str()),
                revision: record.revision,
                updated_unix_ms: record.updated_unix_ms,
                waiting: record.waiting.clone(),
                status,
                flow,
                agent: record
                    .state
                    .is_open()
                    .then(|| view::task_agent(record, &shown_settings)),
            },
        ));
        working += usize::from(record.state.is_open() && word == Word::InProgress);
    }
    // ^ This chat's own pending approvals, each with the web's fields: an approval's For you row
    // is one of them.
    let approvals_open: Vec<ApprovalItem> = pending
        .into_iter()
        .filter_map(|line| approval_item(line, |task| titles.get(&task).cloned()))
        .collect();
    let for_you: Vec<ForYou> = turns
        .iter()
        .map(|turn| turn_row(turn, &approvals_open))
        .collect();
    listed.sort_by_key(|(order, recent, _)| (*order, *recent));
    listed.truncate(TASKS_LISTED);
    // ^ The latest lead entry and reply, for the home row (docs/web-client-tasks.md "Home").
    let chat_dir = viewer_dir(
        scope,
        Some(viewer.name()).filter(|name| Some(*name) != viewer.main()),
    );
    let tail = chat_dir
        .as_ref()
        .and_then(|dir| dir.read_tail(MANAGER_TAIL_BYTES).ok())
        .unwrap_or_default();
    let last_reply = newest_news(&tail);
    // ^ The newest message the chat counts as new: a reply that is not quiet. The home row marks
    // it until this device read the chat that far (docs/web-client-tasks.md "Home"). A reply in a
    // thread is no row of the chat, so reading its thread is what ends it.
    let seen = |news: &News| {
        let key = news.thread.as_deref();
        key.is_some_and(|key| task::thread::read_since(&tail, key, news.unix_ms))
    };
    let news = last_reply.clone().filter(|news| !seen(news));
    // ^ The owner-facing activity the home row orders by: the newest message, the owner's own
    // message, a task entering its state and, in the page, an agent session's state change.
    // Record saves and the lead's `agent`, event and quiet entries do not count.
    let last_unix_ms = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .map(|record| record.state_unix_ms.max(record.created_unix_ms))
        .chain(tail.iter().filter_map(|entry| match &entry.event {
            ChatEvent::Message {
                from: Author::Owner,
                ..
            } => Some(entry.unix_ms),
            _ => None,
        }))
        .chain(news.iter().chain(&last_reply).map(|news| news.unix_ms))
        .max();
    // ^ The Tasks and For you marks, as a chat row counts its own (`ChatCounts`),
    // and the Threads pill's count.
    let mut counts = you.counts.get(viewer.name()).copied().unwrap_or_default();
    let mut feed = Vec::new();
    if let Some(dir) = &chat_dir {
        let named = settings
            .as_ref()
            .and_then(|settings| settings.lead_name.as_deref());
        let lead = task::chats::lead_name(dir, named);
        let past_days = settings
            .as_ref()
            .map(|settings| settings.chats_thread_past_days);
        let (open, said) = threads_and_feed(
            dir,
            &lead,
            (&mine, &approvals),
            you,
            past_days.unwrap_or(TaskConfig::default().chats_thread_past_days),
        );
        counts.threads = Some(open);
        feed = said;
    }
    Overview {
        project: scope.project,
        for_you,
        approvals: approvals_open,
        working,
        counts,
        feed,
        tasks: listed.into_iter().map(|(_, _, row)| row).collect(),
        decisions: decisions(&approvals),
        last_reply: last_reply.map(|news| news.text),
        news,
        main_chat: store::main_chat(&scope.store),
        default_agent: settings.map(view::default_agent),
        last_unix_ms,
        chats: None,
        busy: false,
        routines: Default::default(),
        deploying: None,
    }
}

/// The latest decisions, newest first, with what was asked.
fn decisions(lines: &[ApprovalLine]) -> Vec<DecisionRow> {
    lines
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(at, line)| {
            let ApprovalLine::Decision {
                id,
                approved,
                note,
                result,
                owner_said,
                unix_ms,
            } = line
            else {
                return None;
            };
            let asked = match decided_request(lines, at) {
                Some(ApprovalLine::Request { action, task, .. }) => {
                    Some((owner::action_name(*action), *task))
                }
                _ => None,
            };
            Some(DecisionRow {
                approval: id.clone(),
                approved: *approved,
                note: note.clone(),
                state: result.state,
                outcome: result.outcome.clone(),
                unix_ms: *unix_ms,
                owner_said: *owner_said,
                action: asked.map(|(action, _)| action),
                task: asked.and_then(|(_, task)| task),
                session: asked
                    .filter(|(action, _)| *action == "run")
                    .map(|_| owner::run_session(id)),
                // ^ An approved run ended: the page reads the chat's line of it again.
                ran: lines
                    .iter()
                    .any(|line| matches!(line, ApprovalLine::Ran { id: of, .. } if of == id)),
            })
        })
        .take(DECISIONS_SHOWN)
        .collect()
}

/// A decided approval and what it asked.
#[derive(Clone, Serialize, TS)]
struct DecisionRow {
    approval: String,
    approved: bool,
    note: Option<String>,
    state: wsx_core::task::chat_host::DecisionState,
    outcome: String,
    unix_ms: u64,
    owner_said: Option<u64>,
    action: Option<&'static str>,
    task: Option<u32>,
    session: Option<String>,
    ran: bool,
}

/// Whether the project deploys, and for a landed task whether the last deploy has its
/// commit, so the task story can end at Deployed. `null` when the config does not parse.
fn deployed(scope: &Scope, landed: Option<&str>) -> Option<Deploy> {
    let settings = load_task_config(&scope.path).ok()?;
    if settings.deploy_command.is_none() {
        return Some(Deploy {
            configured: false,
            deployed: None,
            behind: None,
        });
    }
    let Ok(status) = ledger::deploy_status(&scope.name, &scope.path, &settings) else {
        return Some(Deploy {
            configured: true,
            deployed: None,
            behind: None,
        });
    };
    let deploy = &status["deploy"];
    let has_landed = match (landed, deploy["commit"].as_str()) {
        (Some(landed), Some(commit)) => copy::unlanded_commits(&scope.path, landed, commit)
            .ok()
            .map(|count| count == 0),
        _ => Some(false),
    };
    Some(Deploy {
        configured: true,
        deployed: has_landed,
        behind: deploy["behind"].as_u64(),
    })
}

/// Whether the project deploys, and how far its last deploy is behind.
#[derive(Serialize, TS)]
struct Deploy {
    configured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deployed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    behind: Option<u64>,
}

/// One task: its report, talk, timeline (the History fold), overlaps and the actions
/// its state allows (`GET api/tasks/<project>/t/<task>`).
#[derive(Serialize, TS)]
pub struct TaskDetail {
    #[serde(flatten)]
    summary: view::TaskSummary,
    project: u64,
    created_unix_ms: u64,
    default_branch: String,
    result: Option<wsx_core::task::WorkerResult>,
    denials: Vec<String>,
    waiting: Option<wsx_core::task::Waiting>,
    checks: Vec<wsx_core::task::CheckResult>,
    report: Option<String>,
    talk: Vec<Talk>,
    timeline: task::history::Timeline,
    usage: task::usage::Usage,
    overlaps: Vec<view::Overlap>,
    progress: Option<Progress>,
    agent: view::Agent,
    stage: Word,
    /// Where the task's card opens by the task's own state, for a card that is not
    /// among the rows read (`thread::Opens`).
    opens: wsx_core::task::thread::Opens,
    word: String,
    conflict: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    land_blocked_by: Option<Vec<String>>,
    deploy: Option<Deploy>,
    flow: view::Flow,
    status: StatusView,
    hold: Option<String>,
    landed_commit: Option<String>,
    approvals: Vec<ApprovalRow>,
    actions: Vec<&'static str>,
}

/// A task's status as its page reads it: the label and the age, and the rest of the sentence.
#[derive(Serialize, TS)]
struct StatusView {
    #[serde(flatten)]
    status: status::Status,
    rest: String,
    ask: Option<String>,
}

pub fn detail(scope: &Scope, task: u32, can_act: bool) -> Outcome<TaskDetail> {
    let dir = open_task(scope, task)?;
    let record = dir.read_record().map_err(internal)?;
    let log = dir.read_log().map_err(internal)?;
    let result = view::read_result_file(&dir);
    let report = task::report::compose(&dir, &record);
    let tasks = view::project_tasks(&scope.store).unwrap_or_default();
    let records: Vec<&TaskRecord> = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .collect();
    let lines = store::read_approvals(&scope.store).unwrap_or_default();
    let approvals: Vec<&ApprovalLine> = pending_approvals(&lines)
        .into_iter()
        .filter(|line| matches!(line, ApprovalLine::Request { task: Some(id), .. } if *id == task))
        .collect();
    let mut summary = view::task_summary(&dir, &record);
    summary.title = view::readable_title(&dir, &record);
    // ^ It asks the task host, so it is read once for the progress and the status.
    let now = task::now_unix_ms();
    let stuck = stall::stuck(&dir, &record, now);
    let settings = load_task_config(&scope.path);
    let land_auto = settings.as_ref().is_ok_and(|settings| settings.land_auto);
    let word = Attention::read(&scope.store, land_auto)
        .words
        .get(&record.id)
        .copied()
        .unwrap_or_default();
    let landed = log.iter().rev().find_map(|entry| match &entry.event {
        LogEvent::Landed { commit } => Some(commit.clone()),
        _ => None,
    });
    let deploy = deployed(scope, landed.as_deref());
    // ^ One task, so it knows whether it is stuck and deployed (docs/tasks.md "Status").
    let waiters = status::waiters(records.iter().copied(), task);
    let facts = status::Facts {
        approvals: &approvals,
        stuck: stuck.as_deref(),
        deployed: deploy.as_ref().and_then(|deploy| deploy.deployed),
        waiters: &waiters,
    };
    let status = status::status(&dir, &record, &facts, now);
    let flow = view::flow(&record, &records, &status, &Chains::of(&tasks, land_auto));
    let actions = if can_act {
        let on = record.waiting.as_ref().map(|waiting| waiting.on);
        view::owner_actions(record.state, on, Some(status.kind))
    } else {
        Vec::new()
    };
    let (result, checks, denials) = match result {
        Some(file) => (Some(file.result), file.checks, file.denials),
        None => (None, Vec::new(), Vec::new()),
    };
    Ok(TaskDetail {
        summary,
        project: scope.project,
        created_unix_ms: record.created_unix_ms,
        default_branch: record.default_branch.clone(),
        result,
        denials,
        waiting: record.waiting.clone(),
        checks,
        report,
        talk: talk(&log),
        timeline: task::history::timeline(&log, TIMELINE_ENTRIES),
        usage: task::usage::task(&dir),
        overlaps: if record.state.is_open() {
            view::overlaps(&record, &records, true)
        } else {
            Vec::new()
        },
        progress: progress(&dir, &record, &log, stuck.as_deref()),
        agent: view::task_agent(&record, &settings.clone().unwrap_or_default()),
        stage: word,
        opens: wsx_core::task::thread::Opens::pick(
            false,
            matches!(record.state, TaskState::Landed | TaskState::Closed),
        ),
        word: word.words().to_string(),
        conflict: record.state == TaskState::Working && view::resolving_conflict(&dir),
        land_blocked_by: (record.state == TaskState::Ready).then(|| ledger::land_blockers(&record)),
        deploy,
        flow,
        status: StatusView {
            rest: status.rest(),
            ask: status.ask(),
            status,
        },
        hold: record.hold.clone(),
        landed_commit: landed,
        approvals: approval_rows(&approvals),
        actions,
    })
}

/// One For you row: the ask, with the fields of its approval when it is one.
fn turn_row(turn: &Ask, approvals: &[ApprovalItem]) -> ForYou {
    let own = approvals.iter().find(|item| {
        turn.kind == AskKind::Approval && Some(item.approval.as_str()) == turn.id.as_deref()
    });
    ForYou {
        ask: turn.clone(),
        label: turn.line.clone(),
        approval: own.map(|own| own.approval.clone()),
        action: own.map(|own| own.action),
        revision: own.and_then(|own| own.revision),
        commit: own.and_then(|own| own.commit.clone()),
        path: own.and_then(|own| own.path.clone()),
        url: own.and_then(|own| own.url.clone()),
        why: own.and_then(|own| own.why.clone()),
        unix_ms: own.map(|own| own.unix_ms),
    }
}

fn approval_item(
    line: &ApprovalLine,
    task_of: impl Fn(u32) -> Option<String>,
) -> Option<ApprovalItem> {
    let ApprovalLine::Request {
        id,
        action,
        task,
        revision,
        commit,
        path,
        url,
        run,
        unix_ms,
        ..
    } = line
    else {
        return None;
    };
    let found = task.and_then(task_of);
    // ^ A run's second line: why the agent asks, and where it runs.
    let why = run.as_ref().map(|run| match run.why.is_empty() {
        true => format!("in {}", run.cwd),
        false => format!("{} · in {}", run.why, run.cwd),
    });
    Some(ApprovalItem {
        kind: "approval",
        approval: id.clone(),
        action: owner::action_name(*action),
        label: owner::approval_label(line),
        task: *task,
        revision: *revision,
        commit: commit.clone(),
        path: path.clone(),
        url: url.clone(),
        why,
        title: found,
        unix_ms: *unix_ms,
    })
}

/// A task's pending approval line; a request carries its label.
#[derive(Serialize, TS)]
struct ApprovalRow {
    #[serde(flatten)]
    line: ApprovalLine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

fn approval_rows(lines: &[&ApprovalLine]) -> Vec<ApprovalRow> {
    lines
        .iter()
        .map(|line| ApprovalRow {
            line: (*line).clone(),
            label: matches!(line, ApprovalLine::Request { .. })
                .then(|| owner::approval_label(line)),
        })
        .collect()
}

/// What the top of an open task's sheet shows: its workflow steps, whether it is stuck, the
/// last write, what the worker does now and the checks that run; `null` once it is finished.
/// `now` is the log's newest entry when it is an agent line: a tool line (`said` false) or the
/// worker's own words. The sheet words the tool.
/// ref: docs/web-client-tasks.md "Task in its topic"
fn progress(
    dir: &TaskDir,
    record: &TaskRecord,
    log: &[task::LogEntry],
    stuck: Option<&str>,
) -> Option<Progress> {
    if !record.state.is_open() {
        return None;
    }
    let now = log.last().and_then(|entry| match &entry.event {
        LogEvent::Agent { text, said } => Some(ProgressNow {
            line: text.clone(),
            said: *said,
        }),
        _ => None,
    });
    Some(Progress {
        steps: record.steps.iter().map(|step| step.name.clone()).collect(),
        step: record.step,
        stuck: stuck.map(str::to_owned),
        last_unix_ms: stall::progress_ms(dir, record),
        now,
        running: (record.state == TaskState::Checking).then(|| record.checks.clone()),
    })
}

/// The progress of an open task.
#[derive(Serialize, TS)]
struct Progress {
    steps: Vec<String>,
    step: u32,
    stuck: Option<String>,
    last_unix_ms: u64,
    now: Option<ProgressNow>,
    running: Option<Vec<String>>,
}

#[derive(Serialize, TS)]
struct ProgressNow {
    line: String,
    said: bool,
}

/// A message the owner or the lead added or steered after the prompt.
#[derive(Serialize, TS)]
struct Talk {
    from: &'static str,
    text: String,
    unix_ms: u64,
}

/// The messages the owner or the lead added or steered after the prompt, in order.
fn talk(log: &[task::LogEntry]) -> Vec<Talk> {
    log.iter()
        .filter_map(|entry| match &entry.event {
            LogEvent::Message {
                mode: MessageKind::Add | MessageKind::Steer,
                text,
            } => Some(Talk {
                from: "owner",
                text: text.clone(),
                unix_ms: entry.unix_ms,
            }),
            _ => None,
        })
        .collect()
}

/// The lead conversation, or the chat `chat`'s, after message `after`, and whether it
/// runs or thinks.
/// `find`: from the oldest entry that shows these words, for a find over the whole history
/// (docs/web-client-chat.md "Find"). `around`: the part around message `around`, at any age
/// the log keeps (a tap on a quote). `asks` lists the open questions' ids.
pub fn chat(
    scope: &Scope,
    chat: Option<&str>,
    (after, find, around): (Option<u64>, Option<&str>, Option<u64>),
    media: &wsx_core::media_store::Media,
    granted: &dyn Fn(&str) -> Vec<chat::Attachment>,
) -> Outcome<ChatPage> {
    // ^ The first chat stays `manager` inside.
    let settings = load_task_config(&scope.path).unwrap_or_default();
    let shown = settings.lead_shown_name(&scope.name);
    let mut manager = Manager {
        shown: chat.unwrap_or(&scope.name).to_string(),
        name: shown.to_string(),
        projects: None,
        id: None,
        private: false,
        agent: None,
    };
    let Some(dir) = chat_dir(scope, chat)? else {
        return Ok(ChatPage::empty(manager));
    };
    // ^ `shown` is the chat's name (`chats::shown_name`), `name` its agent's, the lead
    // (`chats::lead_name`); `projects` where the chat runs, its own first.
    manager.shown = task::chats::shown_name(&dir, &scope.name);
    manager.name = task::chats::lead_name(&dir, settings.lead_name.as_deref());
    if dir.named().is_some() {
        manager.projects = Some(task::chats::project_names(&dir));
    }
    manager.id = Some(dir.name().to_string());
    manager.private = task::chats::is_private(&dir);
    // ^ The agent in use now, a fallback's while one runs; a chat's own, else the lead's.
    manager.agent = Some(view::chat_agent(&dir, &settings));
    let window = task::chat::Window::new(find, after, around);
    // ^ An owner message's files show as attachments, not as their paths.
    let mut attachments: HashMap<u64, Vec<chat::Attachment>> = HashMap::new();
    let mut read = |window: &task::chat::Window| {
        let project = (scope.name.as_str(), scope.store.as_str());
        task::chat::read_for(Some(&dir), project, &settings, window, |entry| {
            if let ChatEvent::Message {
                id,
                from: Author::Owner,
                text,
                ..
            } = &mut entry.event
            {
                let (shown, files) = chat::sent_message(text, media);
                if !files.is_empty() {
                    *text = shown;
                    attachments.insert(*id, files);
                }
            }
        })
        .map_err(internal)
    };
    let task::chat::Reading {
        page,
        approvals,
        asks,
        tasks,
        ..
    } = read(&window)?;
    // ^ What is open is placed over the chat's newest part, whatever this read asked for, with the
    // threads older than it: the Threads list is made from the chat's whole log.
    let newest = read(&task::chat::Window::Threads(&[]))?.page.rows;
    // ^ Where each unanswered message stands and which places the running turn answers, whole
    // in every read: the page keeps rows of earlier ones.
    let states: BTreeMap<String, task::thread::MessageState> = newest
        .iter()
        .filter_map(|row| {
            let state = row
                .message_state
                .filter(|state| *state != task::thread::MessageState::Answered)?;
            Some((row.id?.to_string(), state))
        })
        .collect();
    let reading: Vec<Option<String>> = task::thread::reading(&newest)
        .into_iter()
        .map(|place| place.map(str::to_owned))
        .collect();
    let replying = task::thread::replying(&newest);
    let mut newest = newest;
    let past_days = settings.chats_thread_past_days;
    let asked = task::owner::asked(&approvals);
    let now = task::now_unix_ms();
    task::thread::arrange(&mut newest, &asks, &asked, &tasks, now, past_days);
    let (marks, threads) = task::thread::open_now(newest);
    let shown = |row: task::chat::ChatRow| {
        // ^ The files an owner message carries; for any other message, the pictures and
        // videos it links or shows (docs/web-client.md "Media").
        let mut files = row
            .id
            .and_then(|id| attachments.get(&id))
            .cloned()
            .or_else(|| {
                matches!(
                    row.kind,
                    task::chat::RowKind::Message | task::chat::RowKind::Ask
                )
                .then(|| granted(&row.text))
                .filter(|files| !files.is_empty())
            });
        // ^ An ask shows its own pictures, also one the lead's reply makes.
        if let Some(turn) = row.turn.as_ref() {
            let own = granted(&turn.text);
            if !own.is_empty() {
                files = Some(own);
            }
        }
        RowView {
            row,
            attachments: files,
        }
    };
    let rows: Vec<RowView> = page.rows.into_iter().map(shown).collect();
    let marks: Vec<RowView> = marks.into_iter().map(shown).collect();
    let threads: Vec<RowView> = threads.into_iter().map(shown).collect();
    let limit_line = task::chat::limit_line(&page.log, &manager.name);
    Ok(ChatPage {
        manager,
        rows,
        marks,
        threads,
        asked,
        states,
        reading,
        replying,
        skipped: page.skipped,
        paused_until: task::chat::paused_until(&page.log),
        limit_line,
        asks: page.asks.iter().map(|ask| ask.id).collect(),
    })
}

/// The chat `chat` names (the main chat when none) of the project of `scope`; none when the
/// project has no main chat.
fn chat_dir(scope: &Scope, chat: Option<&str>) -> Outcome<Option<ChatDir>> {
    match chat {
        None => ChatDir::main(&scope.store).map_err(internal),
        Some(chat) => Ok(Some(chat_in(scope, chat, 404, "not_found")?)),
    }
}

/// Whether a chat's host answers and what its agent does now (`GET api/tasks/<project>/chat/host`).
/// Its own read: a host that does not answer holds this read for `STATUS_TIMEOUT`, never the
/// chat's log (`chat`), which waits on no host.
pub fn chat_host(scope: &Scope, chat: Option<&str>) -> Outcome<ChatHost> {
    let status = chat_dir(scope, chat)?.and_then(|dir| Some((chat_status(&dir)?, dir)));
    let busy = status.as_ref().is_some_and(|(status, _)| status.busy);
    let activity = status
        .as_ref()
        .filter(|_| busy)
        .and_then(|(_, dir)| task::chat::read_chat(dir, &task::chat::Window::Tail).ok())
        .and_then(|log| last_line(&log).map(str::to_string));
    Ok(ChatHost {
        running: status.is_some(),
        busy,
        activity,
    })
}

/// What a private chat's copy changed and the owner has not applied
/// (`GET api/tasks/<project>/chat/changes`). Its own read: the copy is hashed whole each time
/// (`private_copy::changes`), which takes seconds for a big copy, so the chat's log never waits
/// on it.
pub fn chat_changes(scope: &Scope, chat: Option<&str>) -> Outcome<ChatCopy> {
    let changes = match chat_dir(scope, chat)? {
        None => None,
        Some(dir) => match task::private_copy::changes(&dir) {
            Ok(changes) => changes.map(ChatChanges::Found),
            Err(error) => Some(ChatChanges::Failed {
                error: format!("{error:#}"),
            }),
        },
    };
    Ok(ChatCopy { changes })
}

/// A chat's host: running, busy and the line its agent is at.
#[derive(Serialize, TS)]
pub struct ChatHost {
    running: bool,
    busy: bool,
    activity: Option<String>,
}

/// A chat's copy: what it changed, none with no copy or no change.
#[derive(Serialize, TS)]
pub struct ChatCopy {
    changes: Option<ChatChanges>,
}

/// The lead conversation or a chat's page (`GET api/tasks/<project>/chat`).
#[derive(Serialize, TS)]
pub struct ChatPage {
    manager: Manager,
    rows: Vec<RowView>,
    marks: Vec<RowView>,
    threads: Vec<RowView>,
    asked: Vec<task::owner::Asked>,
    states: BTreeMap<String, task::thread::MessageState>,
    reading: Vec<Option<String>>,
    replying: Option<task::thread::Replying>,
    skipped: usize,
    paused_until: Option<String>,
    /// The one line over the composer while the lead is limited (`chat::limit_line`).
    limit_line: Option<String>,
    asks: Vec<u64>,
}

impl ChatPage {
    /// A project without a main chat.
    fn empty(manager: Manager) -> Self {
        Self {
            manager,
            rows: Vec::new(),
            marks: Vec::new(),
            threads: Vec::new(),
            asked: Vec::new(),
            states: BTreeMap::new(),
            reading: Vec::new(),
            replying: None,
            skipped: 0,
            paused_until: None,
            limit_line: None,
            asks: Vec::new(),
        }
    }
}

/// The chat a page shows: the name it is shown by and its agent's.
#[derive(Serialize, TS)]
struct Manager {
    shown: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projects: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    private: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<view::Agent>,
}

/// What a private chat's copy changed, or why that is unknown.
#[derive(Serialize, TS)]
#[serde(untagged)]
enum ChatChanges {
    Found(task::private_copy::Changes),
    Failed { error: String },
}

/// A chat row with the files its message carries.
#[derive(Serialize, TS)]
struct RowView {
    #[serde(flatten)]
    row: task::chat::ChatRow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<chat::Attachment>>,
}

/// Of the chat at `dir`: how many threads are open (`thread::open_count`), the number its Threads
/// list gives, and its activity feed, both over the chat's newest part as `chat` places it.
/// `asks` and `approvals`: the chat's own; `past_days`:
/// `tasks.chats.threadPastDays`.
fn threads_and_feed(
    dir: &ChatDir,
    own: &str,
    (asks, approvals): (&[Ask], &[ApprovalLine]),
    you: &Attention,
    past_days: u32,
) -> (usize, Vec<task::feed::Event>) {
    let names = task::chat::Names { own };
    let tail = task::chat::Window::Tail;
    let now = task::now_unix_ms();
    let lines: Vec<&ApprovalLine> = approvals.iter().collect();
    let Ok(mut page) = task::chat::page(dir, &tail, &names, &lines, now, |_| {}) else {
        return (0, Vec::new());
    };
    let tasks = you
        .tasks
        .get(&dir.chat)
        .map(Vec::as_slice)
        .unwrap_or_default();
    task::thread::follow_tasks(&mut page.rows, &you.words, tasks);
    let asked = task::owner::asked(approvals);
    task::thread::arrange(&mut page.rows, asks, &asked, tasks, now, past_days);
    let feed = task::feed::of_chat(&page.rows);
    (task::thread::open_count(&page.rows), feed)
}

/// The newest reply of a chat that counts as news (when, text): one that is not quiet. A ping and
/// the owner's own message are none. The project's home row and a chat's contact both use it
/// (docs/web-client-tasks.md "Home", "Chats").
fn newest_news(tail: &[ChatEntry]) -> Option<News> {
    let said = |entry: &ChatEntry| matches!(entry.event, ChatEvent::Reply { quiet: false, .. });
    let entry = task::thread::news(tail, said)?;
    let (text, thread) = task::thread::preview(tail, entry, LAST_REPLY_CHARS);
    Some(News {
        unix_ms: entry.unix_ms,
        text,
        thread,
    })
}

/// A news item as the page reads it: `{unix_ms, text, thread}`; a tap on it opens `thread`.
#[derive(Clone, Serialize, TS)]
struct News {
    unix_ms: u64,
    text: String,
    thread: Option<String>,
}

/// The open chats as Home rows: the row `needs::Home` reads (name, the first line of the
/// goal, `last_unix_ms`, `listed`, `main`, the pill `counts`) with the same web fields for every
/// chat, read from that chat's own overview (`main_body` is the main chat's):
/// `news` (`{unix_ms, text, thread}` of the newest reply or look that is news, or `null`),
/// `asks` (its open questions), `first` (its most urgent need), `busy` (a turn runs now; read on
/// each call); `last_reply` is the row's own (`chats::open_rows`) (docs/web-client-tasks.md "Home").
fn chat_contacts(
    home: &Home,
    main_body: &Overview,
    own_overview: impl Fn(&str) -> Overview + Sync,
) -> Vec<ChatContact> {
    // ^ The chats' overviews at once: each reads the project's tasks, and a project with many
    // chats waited for them one after another.
    let owns = task::at_once(&home.chats, |(dir, row)| {
        (!row.main).then(|| own_overview(dir.name()))
    });
    home.chats
        .iter()
        .zip(owns)
        .map(|((_, row), own)| {
            let mut row = row.clone();
            let own = own.unwrap_or_else(|| main_body.clone());
            row.counts.get_or_insert_with(Default::default).threads = own.counts.threads;
            ChatContact {
                row,
                news: own.news,
                asks: own.counts.asks,
                feed: own.feed,
                first: own.for_you.into_iter().next(),
                busy: false,
            }
        })
        .collect()
}

/// One Home row: an open chat's row with its overview's news, open questions, feed and most
/// urgent need.
#[derive(Clone, Serialize, TS)]
struct ChatContact {
    #[serde(flatten)]
    row: task::chats::ChatRow,
    news: Option<News>,
    asks: usize,
    feed: Vec<task::feed::Event>,
    first: Option<ForYou>,
    busy: bool,
}

/// A new chat of the project, opened for the owner: its name and an
/// optional `[[agents]]` entry, private or not (docs/tasks.md "Chats", "Private chats").
pub fn new_chat(
    scope: &Scope,
    name: &str,
    agent: Option<&str>,
    private: bool,
) -> Outcome<ChatMade> {
    let agent = agent.filter(|agent| !agent.is_empty());
    task::chats::create(&scope.store, name, None, agent, private)
        .map_err(|error| Fault::new(400, "invalid_chat", format!("{error:#}")))?;
    Ok(ChatMade {
        ok: true,
        chat: name.to_string(),
    })
}

/// `POST api/tasks/<project>/chats`.
#[derive(Serialize, TS)]
pub struct ChatMade {
    ok: bool,
    chat: String,
}

/// The owner applies (`seen`: the `seal` of the changes shown) or drops what a private chat's
/// copy changed (docs/tasks.md "Private chats"). A conflict or changes that moved are 409.
pub fn copy_act(
    app: &App,
    scope: &Scope,
    name: &str,
    action: &str,
    seen: Option<&str>,
) -> Outcome<CopyActed> {
    chat_in(scope, name, 409, "invalid_chat")?;
    let refused = |error: anyhow::Error| Fault::new(409, "invalid_chat", format!("{error:#}"));
    let files = match (action, seen) {
        ("apply", Some(seen)) => {
            let wsx = std::env::current_exe().map_err(|error| internal(error.into()))?;
            let project = (scope.name.as_str(), scope.path.as_path());
            owner::apply_copy(project, &wsx, name, Some(seen), launcher(app, scope))
                .map_err(refused)?
        }
        ("drop", _) => owner::drop_copy(name).map_err(refused)?,
        _ => return Err(Fault::new(404, "not_found", "no such action")),
    };
    Ok(CopyActed {
        ok: true,
        chat: name.to_string(),
        files,
    })
}

/// `POST api/tasks/<project>/chats/<name>/copy/<action>`.
#[derive(Serialize, TS)]
pub struct CopyActed {
    ok: bool,
    chat: String,
    files: usize,
}

/// The owner closes an open chat from its header menu; its log and notes stay (docs/tasks.md
/// "Chats"). An unknown or a closed name is refused. Closing the main chat leaves the project with none.
pub fn close_chat(app: &App, scope: &Scope, name: &str) -> Outcome<ChatClosed> {
    chat_in(scope, name, 409, "invalid_chat")?;
    let wsx = std::env::current_exe().map_err(|error| internal(error.into()))?;
    owner::close_chat((&scope.name, &scope.path), &wsx, name, launcher(app, scope))
        .map_err(|error| Fault::new(409, "invalid_chat", format!("{error:#}")))?;
    Ok(ChatClosed {
        ok: true,
        chat: name.to_string(),
        state: "closed",
    })
}

/// `POST api/tasks/<project>/chats/<name>/close`.
#[derive(Serialize, TS)]
pub struct ChatClosed {
    ok: bool,
    chat: String,
    state: &'static str,
}

/// The owner sets (or, empty, clears) the name a chat is shown by (`title`) and its agent's
/// (`lead`); None leaves one as it is, and the id stays (docs/tasks.md "Chats"). A name that
/// breaks the rule is 400 `invalid_title` with the reason; an unknown or a closed chat, or a
/// title for the first chat, is 409.
pub fn rename_chat(
    scope: &Scope,
    name: &str,
    title: Option<&str>,
    lead: Option<&str>,
) -> Outcome<ChatRenamed> {
    title
        .map_or(Ok(""), task::chats::checked_title)
        .and(lead.map_or(Ok(""), task::chats::checked_lead))
        .map_err(|error| Fault::new(400, "invalid_title", format!("{error:#}")))?;
    chat_in(scope, name, 409, "invalid_chat")?;
    let (title, lead) = task::chats::rename(name, title, lead)
        .map_err(|error| Fault::new(409, "invalid_chat", format!("{error:#}")))?;
    Ok(ChatRenamed {
        ok: true,
        chat: name.to_string(),
        title,
        lead,
    })
}

/// `POST api/tasks/<project>/chats/<name>/rename`.
#[derive(Serialize, TS)]
pub struct ChatRenamed {
    ok: bool,
    chat: String,
    title: String,
    lead: String,
}

/// The owner dismisses an open chat's row from Home; the chat, its repo and its tasks go on
/// (`chats_home`, docs/tasks.md "Chats"). An unknown or a closed name is refused.
pub fn dismiss_chat(scope: &Scope, name: &str) -> Outcome<ChatDismissed> {
    chat_in(scope, name, 409, "invalid_chat")?;
    task::chats_home::dismiss(name, task::now_unix_ms())
        .map_err(|error| Fault::new(409, "invalid_chat", format!("{error:#}")))?;
    Ok(ChatDismissed {
        ok: true,
        chat: name.to_string(),
        listed: false,
    })
}

/// `POST api/tasks/<project>/chats/<name>/dismiss`.
#[derive(Serialize, TS)]
pub struct ChatDismissed {
    ok: bool,
    chat: String,
    listed: bool,
}

/// The owner puts an open chat in a Home folder, or in none (`folder` null). An unknown or a
/// closed name, or a bad folder name, is refused (`chats_home::set_folder`).
pub fn set_chat_folder(scope: &Scope, name: &str, folder: Option<&str>) -> Outcome<ChatFiled> {
    chat_in(scope, name, 409, "invalid_chat")?;
    task::chats_home::set_folder(name, folder)
        .map_err(|error| Fault::new(409, "invalid_chat", format!("{error:#}")))?;
    Ok(ChatFiled {
        ok: true,
        chat: name.to_string(),
        folder: folder.map(|folder| folder.trim().to_string()),
    })
}

/// `POST api/tasks/<project>/chats/<name>/folder`.
#[derive(Serialize, TS)]
pub struct ChatFiled {
    ok: bool,
    chat: String,
    folder: Option<String>,
}

/// The `[[agents]]` entries a chat may run on, for the New chat sheet.
pub fn chat_agents() -> ChatAgents {
    ChatAgents {
        agents: task::chats::agent_entries()
            .into_iter()
            .map(|(name, agent)| ChatAgentEntry {
                local: task::local::is_local(&agent.adapter, &agent.model),
                name,
                adapter: agent.adapter,
                model: agent.model,
            })
            .collect(),
    }
}

/// `GET api/tasks/agents`.
#[derive(Serialize, TS)]
pub struct ChatAgents {
    agents: Vec<ChatAgentEntry>,
}

#[derive(Serialize, TS)]
struct ChatAgentEntry {
    name: String,
    adapter: String,
    model: String,
    // ^ A private chat runs on one of these only (docs/tasks.md "Private chats").
    local: bool,
}

/// A project's lead name as the owner reads it (`TaskConfig::lead_shown_name`).
fn lead_name(scope: &Scope) -> String {
    load_task_config(&scope.path)
        .unwrap_or_default()
        .lead_shown_name(&scope.name)
        .to_string()
}

/// The project's routines as wsxd's scheduler lists them: `{routines}`, at most 100, each last
/// run with the id of its events message, or with `error` when the scheduler does not answer.
/// ref: docs/web-client-tasks.md "Routines"
pub fn routines(scope: &Scope) -> Routines {
    let dir = ChatDir::main(&scope.store).ok().flatten();
    match ledger::routine_rows(&scope.path, MAX_ROUTINES, true, dir.as_ref()) {
        (ledger::RoutineList::Rows(routines), counts) => Routines {
            routines,
            counts: Some(counts),
            error: None,
        },
        (ledger::RoutineList::Failed { error }, _) => Routines {
            routines: Vec::new(),
            counts: None,
            error: Some(error),
        },
    }
}

/// `GET api/tasks/<project>/routines`.
#[derive(Serialize, TS)]
pub struct Routines {
    routines: Vec<ledger::RoutineRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counts: Option<wsx_core::routine::Counts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// `run`, `enable` or `disable` for the routine `name` through wsxd's scheduler, then the list
/// as `routines` gives it. The scheduler refuses a routine that does not exist or is already
/// running (409). ref: docs/web-client-tasks.md "Routines"
pub fn routine_act(scope: &Scope, name: &str, action: &str) -> Outcome<Routines> {
    use wsx_core::routine::{self, Action};
    let client = wsx_core::runtime::Client::local();
    let sent = match action {
        "run" => routine::request(
            &client,
            &scope.path,
            Action::Run {
                name: name.to_string(),
            },
        ),
        "enable" | "disable" => {
            routine::set_enabled(&client, &scope.path, name, None, action == "enable")
        }
        _ => return Err(Fault::new(400, "unsupported", "not a routine action")),
    };
    sent.map_err(|error| Fault::new(409, "refused", error.to_string()))?;
    Ok(routines(scope))
}

/// The owner's skills the composer's `/` lists and the words of a message are coloured by: its
/// own read, so `/` waits on no chat. ref: docs/web-client-tasks.md "Project screen"
pub fn skills(scope: &Scope) -> Skills {
    let listing = crate::commands::owner_skills(&scope.path);
    Skills {
        skills: listing.commands,
        truncated: listing.truncated,
    }
}

/// `GET api/tasks/<project>/skills`.
#[derive(Serialize, TS)]
pub struct Skills {
    skills: Vec<crate::commands::Command>,
    truncated: bool,
}

/// What the composer's `@` lists: the open chats of every granted project but the one the owner
/// writes in (`chat`, else this project's main chat), each as `{id, name, project}`: `id` is what
/// `wsx chat say --to` takes, `name` the shown name. The rows are the Home list's
/// (`chat_contacts`). ref: docs/web-client-tasks.md "Project screen"
pub fn mentions(app: &App, scope: &Scope, chat: Option<&str>) -> Outcome<Mentions> {
    let current = chat
        .map(str::to_string)
        .or_else(|| store::main_chat(&scope.store))
        .unwrap_or_default();
    let chats: Vec<MentionChat> = scopes(&chat::snapshot(&app.client)?, &app.site.access)
        .iter()
        .flat_map(|other| {
            // ^ Only the names: not `chat_contacts`, which reads every chat's overview.
            task::chats::open_rows(&other.store, &Attention::default())
                .into_iter()
                // ^ A chat is listed once, under its own project: one that joined other projects
                // (`chats::join`) is in their rows too (as the TUI's `home::build`).
                .filter(|(dir, row)| {
                    row.listed
                        && (row.main
                            || task::chats::repos(dir).first().map(String::as_str)
                                == Some(other.store.as_str()))
                })
                .map(|(_, row)| MentionChat {
                    id: row.name,
                    name: row.naming.shown,
                    goal: row.goal,
                    project: other.name.clone(),
                })
                .collect::<Vec<_>>()
        })
        .filter(|row| row.id != current)
        .collect();
    Ok(Mentions { chats })
}

/// `GET api/tasks/<project>/mentions`.
#[derive(Serialize, TS)]
pub struct Mentions {
    chats: Vec<MentionChat>,
}

#[derive(Serialize, TS)]
struct MentionChat {
    id: String,
    name: String,
    goal: String,
    project: String,
}

fn message(text: &str, what: &str) -> Outcome<String> {
    if text.trim().is_empty() {
        return Err(Fault::new(400, "empty", format!("{what} is empty")));
    }
    if text.len() > MAX_MESSAGE_BYTES {
        return Err(Fault::new(
            413,
            "too_large",
            format!("{what} is larger than {MAX_MESSAGE_BYTES} bytes"),
        ));
    }
    Ok(text.to_string())
}

/// One request to a task's host. The host's refusal is a 409 with its reason.
pub fn act(scope: &Scope, task: u32, request: HostRequest) -> Outcome<ActAnswer> {
    match &request {
        HostRequest::Land => {}
        HostRequest::Hold { reason, .. } => {
            if let Some(reason) = reason {
                view::checked_hold(reason)
                    .map_err(|error| Fault::new(400, "invalid_hold", error.to_string()))?;
            }
        }
        // ^ `run_task` runs the hand session; a child's host alone sends
        // `ChildLanded`; add and steer are the lead's, through `wsx task`.
        _ => return Err(Fault::new(400, "unsupported", "not a web action")),
    }
    let dir = open_task(scope, task)?;
    let timeout = if matches!(request, HostRequest::Land) {
        owner::LAND_TIMEOUT
    } else {
        owner::HOST_TIMEOUT
    };
    let response = call_task_host(&dir, &request, timeout).map_err(|error| {
        let state = dir
            .read_record()
            .map_or("unknown".into(), |record| record.state.as_str().to_string());
        Fault::new(
            409,
            "host_not_running",
            format!(
                "#{task} is {state} and its host does not answer: {error:#}; nothing was changed"
            ),
        )
    })?;
    if !response.ok {
        return Err(Fault::new(409, "refused", response.message));
    }
    Ok(ActAnswer {
        ok: true,
        state: Some(response.state),
        message: Some(response.message),
    })
}

/// The answer of a task's action: its host's state and words (`POST api/tasks/<project>/t/<task>/<action>`).
#[derive(Serialize, TS)]
pub struct ActAnswer {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<TaskState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

/// A picture kept with a task's look, an image or a video. `file` is its name in the task's
/// `captures/`. ref: docs/tasks.md "Looks"
pub fn picture(scope: &Scope, task: u32, file: &str) -> Outcome<(Vec<u8>, &'static str, String)> {
    let dir = open_task(scope, task).map_err(|_| Fault::not_found())?;
    let (bytes, media) =
        pictures::read(&dir, &format!("captures/{file}")).map_err(|_| Fault::not_found())?;
    // ^ The name a saved copy gets: the task and the picture, such as `task-7-l1700-0.png`.
    Ok((bytes, media, format!("task-{task}-{file}")))
}

/// The owner dismisses an open question: `wsx chat dismiss <id>` without `WSX_TASK_ACTOR`
/// (docs/tasks.md "Chat host"); a reply that is not an open question is a 409.
pub fn dismiss(scope: &Scope, id: u64) -> Outcome<crate::http::Done> {
    run_wsx(scope, vec!["chat".into(), "dismiss".into(), id.to_string()])?;
    Ok(crate::http::Done::ok())
}

/// The owner read a thread of the chat `chat`, else of the main one: `wsx chat read-thread <key>`
/// (docs/design/task-threads.md "Threads view").
pub fn read_thread(scope: &Scope, key: &str, chat: Option<&str>) -> Outcome<crate::http::Done> {
    let mut argv = vec!["chat".into(), "read-thread".into(), key.into()];
    argv.extend(chat.map(|chat| format!("--chat={chat}")));
    run_wsx(scope, argv)?;
    Ok(crate::http::Done::ok())
}

/// `wsx task <command> <task>`: `close`, and `hand` and `handback` (`hand --back`), which open and
/// close the hand session the way the CLI does (docs/tasks.md "By hand").
pub fn run_task(scope: &Scope, command: &str, task: u32) -> Outcome<ActAnswer> {
    // ^ The pages offer Close only for a ready task that changed nothing, and so does this route.
    if command == "close" {
        let record = open_task(scope, task)?.read_record().map_err(internal)?;
        if !record.nothing_to_land() {
            let why = "only a ready task that changed nothing closes here";
            return Err(Fault::new(409, "refused", why.to_string()));
        }
    }
    run_wsx(scope, view::action_argv(command, task.into()))?;
    Ok(ActAnswer {
        ok: true,
        state: None,
        message: None,
    })
}

/// Run `wsx <argv> -p <project> --json` as the owner and return its JSON answer.
fn run_wsx(scope: &Scope, argv: Vec<String>) -> Outcome<Value> {
    let wsx = std::env::current_exe().map_err(|error| internal(error.into()))?;
    owner::run_as_owner(&wsx, &scope.name, argv)
        .map_err(|said| Fault::new(409, "refused", view::clip(&said, SUMMARY_CHARS)))
}

/// Start a session in the main checkout for a chat or chat host.
/// ^ The session is created with this server's client, which never starts wsxd.
fn launcher<'a>(
    app: &'a App,
    scope: &'a Scope,
) -> impl Fn(String, Vec<String>) -> anyhow::Result<()> + 'a {
    move |label: String, argv: Vec<String>| -> anyhow::Result<()> {
        let snapshot = chat::snapshot(&app.client).map_err(|fault| anyhow::anyhow!(fault.2))?;
        let worktree = snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.path == scope.path)
            .ok_or_else(|| anyhow::anyhow!("wsxd does not list the main checkout"))?;
        match chat::call(
            &app.client,
            &wsx_core::runtime::Request::SessionCreate {
                worktree_id: worktree.id,
                label,
                command: argv,
                initial_input: None,
                rows: 24,
                cols: 80,
                ends_with_program: true,
            },
        )
        .map_err(|fault| anyhow::anyhow!(fault.2))?
        {
            wsx_core::runtime::Response::Created { .. } => Ok(()),
            _ => anyhow::bail!("unexpected create response"),
        }
    }
}

/// Give the lead, or the open chat `chat`, an owner message, starting it when it does not
/// run.
pub fn say(
    app: &App,
    scope: &Scope,
    chat: Option<&str>,
    text: &str,
    quote: Option<Quote>,
    thread: Option<Thread>,
) -> Outcome<SayAnswer> {
    let text = message(text, "the message")?;
    if let Some(chat) = chat {
        chat_in(scope, chat, 404, "not_found")?;
    }
    let wsx = std::env::current_exe().map_err(|error| internal(error.into()))?;
    let launch = launcher(app, scope);
    let response = owner::say(
        &scope.name,
        &scope.path,
        &wsx,
        chat,
        launch,
        text,
        None,
        Vec::new(),
        quote,
        thread,
    )
    .map_err(|error| Fault::new(502, "manager_unavailable", format!("{error:#}")))?;
    if !response.ok {
        return Err(Fault::new(409, "refused", response.message));
    }
    Ok(SayAnswer {
        ok: true,
        id: response.id,
        message: response.message,
    })
}

/// `POST api/tasks/<project>/say`: the message the lead took.
#[derive(Serialize, TS)]
pub struct SayAnswer {
    ok: bool,
    id: Option<u64>,
    message: String,
}

/// Start an approved action. Its outcome is the decision line, which reaches the page as
/// a `tasks` event; a deploy can run for minutes, so the answer does not wait for it.
/// A second tap while it runs, or after it was decided, is not an error.
pub fn approve(app: &Arc<App>, scope: Scope, id: &str) -> Outcome<Decided> {
    let lines = store::read_approvals(&scope.store).map_err(internal)?;
    if let Err(error) = owner::find_request(&lines, id) {
        return match owner::decided_outcome(&lines, id) {
            Some(outcome) => Ok(Decided {
                decided: Some(true),
                message: Some(outcome.to_string()),
                ..Decided::ok()
            }),
            None => Err(Fault::new(409, "not_pending", format!("{error:#}"))),
        };
    }
    let key = format!("{}/{id}", scope.store);
    if !crate::locked(&app.approving).insert(key.clone()) {
        return Ok(Decided {
            running: Some(true),
            message: Some("already running".to_string()),
            ..Decided::ok()
        });
    }
    let wsx = std::env::current_exe().map_err(|error| internal(error.into()))?;
    let app = app.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        if let Err(error) = owner::approve(&scope.name, &scope.path, &id, &wsx) {
            eprintln!("wsx web: approval {id} did not run: {error:#}");
        }
        crate::locked(&app.approving).remove(&key);
    });
    Ok(Decided {
        started: Some(true),
        ..Decided::ok()
    })
}

/// The answer of an approval's decision (`POST api/tasks/<project>/approvals/<id>/<decision>`).
#[derive(Serialize, TS)]
pub struct Decided {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decided: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    running: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    started: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

impl Decided {
    fn ok() -> Self {
        Self {
            ok: true,
            decided: None,
            running: None,
            started: None,
            message: None,
        }
    }
}

pub fn deny(scope: &Scope, id: &str, note: Option<String>) -> Outcome<Decided> {
    owner::deny(&scope.name, &scope.path, id, note)
        .map_err(|error| Fault::new(409, "not_pending", format!("{error:#}")))?;
    Ok(Decided::ok())
}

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
    alerts: crate::events::Pending<Alert>,
    /// What waits on the owner now, by project.
    open: HashMap<u64, Vec<Open>>,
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
enum Key {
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
struct Alert {
    tag: String,
    title: String,
    body: String,
    url: String,
    /// The other places this is on screen in: a page that shows one of them has it. The thread a
    /// reply is in (its page names the root, `url` the reply), and the chat for a main-chat reply.
    also: Vec<String>,
    replace: bool,
}

/// An item that waits on the owner.
struct Open {
    key: Key,
    title: String,
    line: String,
    url: String,
}

/// The items that wait on the owner in a chat's overview, in its order: `#4: pick a layout`,
/// `Approve land #5`, a look's words. A task's words are its row's (`needs::Ask::line`); each opens its task's
/// thread in the chat that owns it (`own` when the row names none), titled `<name> · #<task>`.
fn attention(name: &str, own: Option<&str>, overview: &Overview) -> Vec<Open> {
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
                url: place(Some(ask.chat.as_str()), Some(ask.thread.clone())),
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
fn wrote(scope: &Scope, watch: &mut Watch) {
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
                // ^ A stand-in's reply says so in its title: it is not the lead's answer.
                let title = match (private, task::chat::stand_in_name(&log, *id)) {
                    (false, Some(stand_in)) => {
                        view::clip(&format!("{stand_in} · {}", heading(&within)), 60)
                    }
                    _ => heading(&within),
                };
                watch.alerts.add(Alert {
                    tag: reply_tag(id),
                    title,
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
fn waiting(watch: &Watch, new: Vec<(u64, Key)>) -> Vec<Alert> {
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
fn alert_push(site: &str, alert: &Alert, badge: usize) -> Value {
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
        let own = overview_body(app, scope, Some(name), &OnceLock::new());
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

/// The granted projects' spend of `filter` summed (docs/web-client-tasks.md "Usage").
pub fn usage_all(app: &App, filter: &task::usage::Filter) -> Outcome<task::usage::AllReport> {
    let snapshot = chat::snapshot(&app.client)?;
    let projects: Vec<(String, String)> = scopes(&snapshot, &app.site.access)
        .into_iter()
        .map(|scope| (scope.name, scope.store))
        .collect();
    Ok(task::usage::all(&projects, task::now_unix_ms(), filter))
}

/// One page of the project's media archive, newest first (docs/tasks.md "Media"). A capture
/// is served by its item's route; a file a message links goes through the chat's grant (it needs
/// `media_download`, else the item has no `url`); an upload is in the media store or `gone`
/// (expired).
pub fn media(app: &App, scope: &Scope, filter: &task::media::Filter) -> Outcome<MediaPage> {
    let page = task::media::list(&scope.store, filter, &scope.path).map_err(internal)?;
    let root = app
        .site
        .allows(crate::site::Capability::MediaDownload)
        .then(|| app.root(&scope.path).ok())
        .flatten();
    let rows: Vec<MediaRow> = page
        .items
        .into_iter()
        .map(|mut item| {
            let shown = match item.source {
                task::media::Source::Capture => item
                    .task
                    .zip(
                        item.path
                            .as_deref()
                            .and_then(|name| name.strip_prefix("captures/")),
                    )
                    .filter(|_| !item.gone)
                    .map(|(task, name)| {
                        let url = format!("api/tasks/{}/t/{task}/pictures/{name}", scope.project);
                        (url, None, None)
                    }),
                task::media::Source::File => root
                    .as_ref()
                    .filter(|_| !item.gone)
                    .and_then(|root| {
                        app.chat
                            .granted_file(item.path.as_deref()?, root, &app.media)
                    })
                    .map(|file| (file.url, file.poster, Some((file.mime, file.size)))),
                task::media::Source::Upload => item
                    .path
                    .as_deref()
                    .and_then(|file| app.media.get(file))
                    .map(|(entry, _)| {
                        (
                            format!("media/{}", entry.file_name()),
                            None,
                            Some((entry.mime, entry.size)),
                        )
                    }),
            };
            // ^ An upload the store no longer holds is gone.
            if shown.is_none() && item.source == task::media::Source::Upload {
                item.gone = true;
            }
            let (url, poster_url, file) = match shown {
                Some((url, poster, file)) => (Some(url), poster, file),
                None => (None, None, None),
            };
            MediaRow {
                item,
                url,
                poster_url,
                mime: file.as_ref().map(|(mime, _)| mime.clone()),
                size: file.map(|(_, size)| size),
            }
        })
        .collect();
    Ok(MediaPage {
        items: rows,
        next: page.next,
    })
}

/// One page of the media archive (`GET api/tasks/<project>/media`).
#[derive(Serialize, TS)]
pub struct MediaPage {
    items: Vec<MediaRow>,
    next: Option<String>,
}

/// An item of the archive with where the page reads it: `url`, and for a file its `mime` and `size`.
#[derive(Serialize, TS)]
struct MediaRow {
    #[serde(flatten)]
    item: task::media::Item,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    poster_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
}

/// Every granted project's overview, for a page that just opened.
pub fn overviews(app: &App) -> Outcome<Vec<Overview>> {
    let snapshot = chat::snapshot(&app.client)?;
    let scopes = scopes(&snapshot, &app.site.access);
    // ^ Each project at once: one with many chats or a silent host holds back no other.
    Ok(task::at_once(&scopes, |scope| overview(app, scope)))
}

/// A commit id as `git log` takes it from the page: hex only, so it is never an option.
fn hex_id(text: &str) -> Outcome<&str> {
    match (7..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        true => Ok(text),
        false => Err(Fault::new(400, "bad_commit", "a commit is its hex id")),
    }
}

/// `at`: the deploy record's `unix_ms` (`ChatEvent::DeployEnded::at`), 0 when the note has none.
pub fn deploy_view(
    scope: &Scope,
    commit: &str,
    since: Option<&str>,
    at: u64,
) -> Outcome<task::copy::DeployView> {
    let commit = hex_id(commit)?;
    let since = since.map(hex_id).transpose()?;
    task::copy::deploy_view(&scope.path, &scope.store, commit, since, at).map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that set `XDG_STATE_HOME` run one at a time.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.lock().unwrap_or_else(|held| held.into_inner())
    }

    /// The pushes `wrote` notes for what `write` adds to a chat after its first sight.
    fn pushed(project: &str, write: impl FnOnce(&ChatDir)) -> Vec<Alert> {
        let _own = serial();
        let _tmp_state = tempfile::tempdir().unwrap();
        let state = _tmp_state.path().to_path_buf();
        // SAFETY: `serial` holds the other tests off while the value is set and read.
        unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
        let dir = task::chats::create(project, project, None, None, false).unwrap();
        let scope = Scope {
            project: 1,
            name: "demo".into(),
            path: state,
            store: project.into(),
        };
        let mut watch = Watch::default();
        wrote(&scope, &mut watch);
        write(&dir);
        wrote(&scope, &mut watch);
        watch.alerts.due(Duration::ZERO).unwrap_or_default()
    }

    /// Whether a push's `url` is a place the page opens: a chat, one of its threads, a session's
    /// chat (web/store.js `parseRoute`, `tests/push-route.test.mjs`).
    fn opens_a_place(url: &str) -> bool {
        let part = |text: &str| !text.is_empty() && !text.contains('/');
        let at: Vec<&str> = url.strip_prefix("#/").unwrap_or("").split('/').collect();
        match at[..] {
            ["c", chat] => part(chat),
            ["c", chat, "thread", key] => part(chat) && part(key),
            ["s", id, "chat"] => id.parse::<u64>().is_ok(),
            _ => false,
        }
    }

    /// Append `entries`, written as their log lines are.
    fn add(dir: &ChatDir, entries: &[Value]) {
        let entries = entries.iter().cloned().map(serde_json::from_value);
        dir.append_all(entries.collect::<Result<_, _>>().unwrap())
            .unwrap();
    }

    #[test]
    fn an_ask_in_a_thread_keeps_the_pictures_its_text_shows() {
        let _own = serial();
        let _tmp_state = tempfile::tempdir().unwrap();
        let state = _tmp_state.path().to_path_buf();
        // SAFETY: `serial` holds the other tests off while the value is set and read.
        unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
        let dir = task::chats::create("ask-media", "demo", None, None, false).unwrap();
        let now = task::now_unix_ms();
        add(
            &dir,
            &[
                json!({ "unix_ms": now - 400, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
                json!({ "unix_ms": now - 300, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
                json!({ "unix_ms": now - 200, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
                json!({ "unix_ms": now - 100, "kind": "reply", "id": 4, "answers": [3], "asks": true, "text": "Wide or narrow? shot.png", "thread": "reply-2" }),
            ],
        );
        let scope = Scope {
            project: 1,
            name: "demo".into(),
            path: state.clone(),
            store: "ask-media".into(),
        };
        let media = wsx_core::media_store::Media::open(&state, Default::default()).unwrap();
        let granted = |text: &str| {
            let one = |name: &str| chat::Attachment {
                name: name.into(),
                mime: "image/png".into(),
                size: 1,
                image: true,
                url: format!("media/{name}"),
                hash: name.into(),
                preparing: false,
                src: None,
                poster: None,
            };
            text.contains("shot.png")
                .then(|| one("shot.png"))
                .into_iter()
                .collect()
        };
        let view = chat(&scope, Some("demo"), (None, None, None), &media, &granted).unwrap();
        let ask = view
            .marks
            .iter()
            .find(|mark| mark.row.key == "reply-4")
            .expect("the open ask is a mark");
        assert_eq!(ask.row.kind, task::chat::RowKind::Ask);
        assert_eq!(ask.attachments.as_ref().unwrap()[0].name, "shot.png");
    }

    /// The web's Home rows are the rows `needs::Home` reads (the TUI's Home reads the same): the
    /// same chats with the same counts, and only a chat that is not the main chat asks its own
    /// overview.
    /// ref: docs/web-client-tasks.md "Home"
    #[test]
    fn the_web_home_rows_are_the_rows_of_needs_home() {
        let _own = serial();
        let _tmp_state = tempfile::tempdir().unwrap();
        // SAFETY: `serial` holds the other tests off while the value is set and read.
        unsafe { std::env::set_var("XDG_STATE_HOME", _tmp_state.path().canonicalize().unwrap()) };
        for name in ["lead", "side", "third"] {
            task::chats::create("store", name, None, None, false).unwrap();
        }
        let home = Home::read("store", false);
        let asked = std::sync::Mutex::new(Vec::new());
        let contacts = chat_contacts(&home, &Overview::default(), |name| {
            asked.lock().unwrap().push(name.to_string());
            Overview::default()
        });
        let named = |rows: Vec<&task::chats::ChatRow>| {
            rows.iter()
                .map(|row| (row.name.clone(), row.main))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            named(contacts.iter().map(|contact| &contact.row).collect()),
            named(home.chats.iter().map(|(_, row)| row).collect())
        );
        assert_eq!(contacts.len(), 3);
        assert_eq!(
            asked.lock().unwrap().len(),
            2,
            "the main chat's overview is the caller's"
        );
    }

    /// A chat whose turns fail (the agent cannot start: a `stopped` entry, then the host's `bad`
    /// post answering its events message) gives the page every row: the error replies in the
    /// log and the owner's messages, which no turn took, queued; a private chat's the same.
    /// ref: web/threads.js `pageRows`, tests/failed-turns.test.mjs
    #[test]
    fn a_chat_whose_turns_fail_gives_every_row() {
        let _own = serial();
        let _tmp_state = tempfile::tempdir().unwrap();
        let state = _tmp_state.path().to_path_buf();
        // SAFETY: `serial` holds the other tests off while the value is set and read.
        unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
        let media = wsx_core::media_store::Media::open(&state, Default::default()).unwrap();
        for private in [false, true] {
            let store = if private { "store-private" } else { "store" };
            let agent = private.then_some("local-model");
            // ^ A private chat is never the main chat: the store's first chat is its main chat.
            if private {
                task::chats::create(store, "main-chat", None, None, false).unwrap();
            }
            let name = if private { "brain-private" } else { "brain" };
            let dir = task::chats::create(store, name, None, agent, private).unwrap();
            let now = task::now_unix_ms();
            let reason = "cannot start the chat agent: the local model does not answer at http://kaos:8080: no answer";
            add(
                &dir,
                &[
                    json!({ "unix_ms": now - 900, "kind": "message", "id": 1, "from": "owner", "text": "안녕" }),
                    json!({ "unix_ms": now - 800, "kind": "stopped", "reason": reason }),
                    json!({ "unix_ms": now - 700, "kind": "message", "id": 2, "from": "events", "text": "turn failed" }),
                    json!({ "unix_ms": now - 690, "kind": "delivered", "ids": [2] }),
                    json!({ "unix_ms": now - 680, "kind": "reply", "id": 3, "answers": [2], "post": true, "level": "bad", "text": format!("{reason}. No task is open.") }),
                    json!({ "unix_ms": now - 500, "kind": "message", "id": 4, "from": "owner", "text": "again" }),
                ],
            );
            let scope = Scope {
                project: 1,
                name: "demo".into(),
                path: state.clone(),
                store: store.into(),
            };
            let view = chat(&scope, Some(name), (None, None, None), &media, &|_| {
                Vec::new()
            })
            .unwrap();
            assert_eq!(view.manager.private, private);
            let rows: Vec<(String, bool, Value)> = view
                .rows
                .iter()
                .map(|view| {
                    let row = serde_json::to_value(view).unwrap();
                    (view.row.key.clone(), view.row.queued, row["level"].clone())
                })
                .collect();
            let row = |key: &str, queued: bool, level: Value| (key.to_string(), queued, level);
            assert!(
                rows.contains(&row("reply-3", false, json!("bad"))),
                "{rows:?}"
            );
            assert!(
                rows.contains(&row("message-1", true, Value::Null)),
                "{rows:?}"
            );
            assert!(
                rows.contains(&row("message-4", true, Value::Null)),
                "{rows:?}"
            );
            assert!(
                rows.iter().any(|row| row.0.starts_with("stopped-")),
                "{rows:?}"
            );
            assert_eq!(rows.len(), 4, "{rows:?}");
            // ^ Waiting, as the page marks them; no thread holds any.
            assert_eq!(
                view.states.get("1"),
                Some(&task::thread::MessageState::Waiting)
            );
            assert!(view.threads.is_empty() && view.marks.is_empty());
        }
    }

    /// A private chat on the local model whose turns fail, whose host takes the request and never
    /// answers and whose copy takes seconds to read (a `git` that sleeps): the log read gives its
    /// rows at once. The host's state and the copy's changes are reads of their own.
    #[test]
    fn a_chat_read_waits_on_no_host_and_no_copy() {
        use std::os::unix::fs::PermissionsExt;
        let _own = serial();
        let _tmp_state = tempfile::tempdir().unwrap();
        let state = _tmp_state.path().to_path_buf();
        // SAFETY: `serial` holds the other tests off while the value is set and read.
        unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
        let media = wsx_core::media_store::Media::open(&state, Default::default()).unwrap();
        let main = state.join("project");
        std::fs::create_dir_all(&main).unwrap();
        let git = |args: &[&str]| {
            let made = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(&main)
                .output()
                .unwrap();
            assert!(made.status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(main.join("a.txt"), "a").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        task::chats::create("store-slow", "main-chat", None, None, false).unwrap();
        let dir =
            task::chats::create("store-slow", "brain", None, Some("local-model"), true).unwrap();
        task::private_copy::ensure(&dir, &main).unwrap().unwrap();
        let now = task::now_unix_ms();
        add(
            &dir,
            &[
                json!({ "unix_ms": now - 900, "kind": "message", "id": 1, "from": "owner", "text": "안녕" }),
                json!({ "unix_ms": now - 800, "kind": "stopped", "reason": "the local model does not answer" }),
                json!({ "unix_ms": now - 500, "kind": "message", "id": 2, "from": "owner", "text": "again" }),
            ],
        );
        // ^ The host's socket: connected, read, never answered.
        let socket = dir.socket_path();
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept() {
                held.push(stream);
            }
        });
        // ^ Every `git` after the copy was made takes `SLOW`.
        const SLOW: Duration = Duration::from_secs(2);
        let shim = state.join("shim");
        std::fs::create_dir_all(&shim).unwrap();
        std::fs::write(shim.join("git"), "#!/bin/sh\nsleep 2\nexit 1\n").unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(shim.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let shimmed =
            std::env::join_paths(std::iter::once(shim.clone()).chain(std::env::split_paths(&path)))
                .unwrap();
        // SAFETY: as above.
        unsafe { std::env::set_var("PATH", &shimmed) };
        let scope = Scope {
            project: 1,
            name: "demo".into(),
            path: main,
            store: "store-slow".into(),
        };
        let started = Instant::now();
        let view = chat(&scope, Some("brain"), (None, None, None), &media, &|_| {
            Vec::new()
        });
        let read = started.elapsed();
        let host = chat_host(&scope, Some("brain"));
        let copy = chat_changes(&scope, Some("brain"));
        // SAFETY: as above.
        unsafe { std::env::set_var("PATH", &path) };
        let view = view.unwrap();
        assert!(
            read < SLOW / 2,
            "the chat's log took {read:?}: it waits on its host or its copy"
        );
        assert!(view
            .rows
            .iter()
            .any(|row| row.row.key == "message-1" && row.row.queued));
        assert!(view
            .rows
            .iter()
            .any(|row| row.row.key.starts_with("stopped-")));
        // ^ The reads that carry the waits: the silent host is not running, and the copy's read
        // says why it has no changes.
        let host = host.unwrap();
        assert!(!host.running && !host.busy);
        assert!(matches!(
            copy.unwrap().changes,
            Some(ChatChanges::Failed { .. })
        ));
    }

    #[test]
    fn a_reply_that_asks_nothing_to_events_alone_pushes_nothing() {
        // ^ A turn of only events, however long the answer; a turn with the owner in it, whose
        // message is answered in its own entry and the event beside it in another; and a turn
        // that asked for an approval, whose card is the question.
        let long = "The routine ran. ".repeat(40);
        let quiet = pushed("wrote-quiet-0a1b2c3d", |dir| {
            add(
                dir,
                &[
                    json!({ "kind": "message", "id": 1, "from": "events", "text": "#7 landed" }),
                    json!({ "kind": "reply", "id": 2, "answers": [1], "text": long }),
                    json!({ "kind": "message", "id": 3, "from": "owner", "text": "and #8?" }),
                    json!({ "kind": "message", "id": 4, "from": "events", "text": "#8 landed" }),
                    json!({ "kind": "reply", "id": 5, "answers": [3], "asks": true,
                        "text": "Landed. Deploy it?" }),
                    json!({ "kind": "reply", "id": 6, "answers": [4], "text": "Done." }),
                    json!({ "kind": "message", "id": 7, "from": "events", "text": "#9 is ready" }),
                    json!({ "kind": "delivered", "ids": [7] }),
                ],
            );
            let request = json!({ "kind": "request", "id": "", "action": "land", "task": 9,
                "chat": dir.chat, "unix_ms": task::now_unix_ms() });
            store::append_approval(&dir.project_id, serde_json::from_value(request).unwrap())
                .unwrap();
            add(
                dir,
                &[
                    json!({ "kind": "reply", "id": 8, "answers": [7], "asks": true,
                    "text": "Asked to land it. Anything else?" }),
                ],
            );
        });
        // ^ The one push is the answer to the owner's message 3: an answer to the owner pushes
        // whatever it says (docs/web-client.md "Notifications").
        let bodies: Vec<_> = quiet.iter().map(|alert| alert.body.as_str()).collect();
        assert_eq!(bodies, ["Landed. Deploy it?"]);
    }

    #[test]
    fn a_question_after_events_alone_pushes_and_opens_it() {
        let asked = pushed("wrote-asks-0a1b2c3d", |dir| {
            add(
                dir,
                &[
                    json!({ "kind": "message", "id": 1, "from": "events", "text": "#7 stopped" }),
                    json!({ "kind": "delivered", "ids": [1] }),
                    json!({ "kind": "reply", "id": 2, "answers": [1], "asks": true,
                        "text": "Retry it?" }),
                ],
            );
        });
        let [alert] = &asked[..] else {
            panic!("one push, not {}", asked.len())
        };
        assert_eq!(
            (alert.title.as_str(), alert.body.as_str()),
            ("demo", "Retry it?")
        );
        assert_eq!(alert.url, "#/c/wrote-asks-0a1b2c3d/thread/reply-2");
        assert_eq!(
            alert.also,
            ["#/c/wrote-asks-0a1b2c3d"],
            "a main-chat reply is on screen there too"
        );
        assert!(opens_a_place(&alert.url));
    }

    #[test]
    fn a_stand_ins_answer_says_so_in_its_push_title() {
        let answers = pushed("wrote-stand-in-0a1b2c3d", |dir| {
            add(
                dir,
                &[
                    json!({ "kind": "message", "id": 1, "from": "owner", "text": "which model?" }),
                    json!({ "kind": "reply", "id": 2, "answers": [1], "text": "A small one.",
                        "provisional": "Lfm", "usage": { "model": "lfm3-1.7b" } }),
                ],
            );
        });
        let titles: Vec<_> = answers.iter().map(|alert| alert.title.as_str()).collect();
        assert_eq!(titles, ["Stand-in \u{b7} lfm3-1.7b \u{b7} demo"]);
    }

    #[test]
    fn an_answer_to_the_owner_pushes_on_its_own_and_opens_its_thread() {
        let answers = pushed("wrote-answers-0a1b2c3d", |dir| {
            add(
                dir,
                &[
                    json!({ "kind": "message", "id": 1, "from": "owner", "text": "plan?" }),
                    json!({ "kind": "reply", "id": 2, "answers": [1], "text": "Here is the plan." }),
                    json!({ "kind": "message", "id": 3, "from": "owner", "text": "and cost?",
                        "quote": 2, "thread": "reply-2" }),
                    json!({ "kind": "reply", "id": 4, "answers": [3], "thread": "reply-2",
                        "text": "Cheap." }),
                ],
            );
        });
        let lines: Vec<_> = answers
            .iter()
            .map(|alert| {
                (
                    alert.title.as_str(),
                    alert.body.as_str(),
                    alert.url.as_str(),
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                (
                    "demo",
                    "Here is the plan.",
                    "#/c/wrote-answers-0a1b2c3d/thread/reply-2",
                ),
                (
                    "demo · Here is the plan.",
                    "Cheap.",
                    "#/c/wrote-answers-0a1b2c3d/thread/reply-4",
                ),
            ]
        );
        assert!(answers.iter().all(|alert| opens_a_place(&alert.url)));
    }

    #[test]
    fn a_post_with_a_level_and_a_reminder_are_one_thread_each() {
        let posts = pushed("wrote-posts-0a1b2c3d", |dir| {
            add(
                dir,
                &[
                    json!({ "kind": "message", "id": 1, "from": "events", "text": "deploy failed" }),
                    json!({ "kind": "reply", "id": 2, "answers": [1], "post": true, "level": "bad",
                        "text": "Deploy failed on #7." }),
                    json!({ "kind": "message", "id": 3, "from": "events", "text": stall::REMINDER_EVENT }),
                    json!({ "kind": "reply", "id": 4, "answers": [3], "post": true, "level": "warn",
                        "text": "demo #7 waits on you for 4 h 0 min: a question" }),
                ],
            );
        });
        let [bad, _] = &posts[..] else {
            panic!("two pushes, not {}", posts.len())
        };
        assert_eq!(
            (bad.title.as_str(), bad.body.as_str()),
            ("demo", "Deploy failed on #7.")
        );
        // ^ Each names its own reply, not the thread's root.
        assert_eq!(
            posts
                .iter()
                .map(|alert| alert.url.as_str())
                .collect::<Vec<_>>(),
            [
                "#/c/wrote-posts-0a1b2c3d/thread/reply-2",
                "#/c/wrote-posts-0a1b2c3d/thread/reply-4"
            ]
        );
        assert!(
            posts.iter().all(|alert| opens_a_place(&alert.url)),
            "{}",
            posts
                .iter()
                .map(|alert| alert.url.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        );
    }

    #[test]
    fn what_waits_on_the_owner_is_one_push_for_each_thread() {
        let ask = |kind, task: u32, line: &str| {
            turn_row(
                &Ask {
                    kind,
                    task: Some(task),
                    chat: "demo".into(),
                    thread: format!("message-{task}"),
                    line: line.into(),
                    ..Ask::default()
                },
                &[],
            )
        };
        let approval = |id: &str, task: Option<u32>, label: &str| ApprovalItem {
            kind: "approval",
            approval: id.into(),
            action: "land",
            label: label.into(),
            task,
            revision: None,
            commit: None,
            path: None,
            url: None,
            why: None,
            title: None,
            unix_ms: 0,
        };
        let overview = Overview {
            for_you: vec![
                ask(AskKind::Question, 4, "#4: pick a layout"),
                ask(AskKind::Land, 5, "#5 is ready"),
                ask(AskKind::Look, 6, "#6: the header at 390 px"),
            ],
            approvals: vec![
                approval("a1", Some(5), "Approve land #5"),
                approval("a2", None, "Allow curl"),
            ],
            ..Overview::default()
        };
        let open = attention("Lead", Some("demo"), &overview);
        let lines: Vec<_> = open
            .iter()
            .map(|item| (item.title.as_str(), item.line.as_str(), item.url.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (
                    "Lead · #4",
                    "#4: pick a layout",
                    "#/c/demo/thread/message-4"
                ),
                (
                    "Lead · #6",
                    "#6: the header at 390 px",
                    "#/c/demo/thread/message-6"
                ),
                ("Lead · #5", "Approve land #5", "#/c/demo/thread/task-5"),
                ("Lead", "Allow curl", "#/c/demo"),
            ]
        );
        assert!(open.iter().all(|item| opens_a_place(&item.url)));
        // ^ Each becomes its own push, tagged by its thread: a task's replaces the last one of it.
        let mut watch = Watch::default();
        let keys: Vec<_> = open.iter().map(|item| item.key.clone()).collect();
        watch.open.insert(1, open);
        let mut new: Vec<_> = keys.into_iter().map(|key| (1, key)).collect();
        new.push((1, Key::Task(99)));
        let alerts = waiting(&watch, new);
        let tags: Vec<_> = alerts
            .iter()
            .map(|alert| (alert.tag.as_str(), alert.replace))
            .collect();
        assert_eq!(
            tags,
            [
                ("task-1-4", true),
                ("look-1-6", true),
                ("approval-1-a1", false),
                ("approval-1-a2", false),
            ],
            "a task that no longer waits (99) is no news"
        );
    }

    #[test]
    fn a_tasks_next_reminder_takes_the_tag_of_the_last_and_other_posts_keep_their_own() {
        let push = |tag: &str, replace| {
            let alert = Alert {
                tag: tag.into(),
                title: "demo · #7".into(),
                body: "demo #7 waits on you for 4 h 0 min: a question".into(),
                url: "#/c/demo/thread/task-7".into(),
                also: Vec::new(),
                replace,
            };
            let payload = alert_push("site", &alert, 0);
            (
                payload["kind"].clone(),
                payload["tag"].as_str().unwrap().to_string(),
                payload["replace"] == true,
                payload["url"].as_str().unwrap().to_string(),
            )
        };
        let first = push("remind-1-7", true);
        assert_eq!(
            first,
            (
                json!("manager"),
                "wsx-site-remind-1-7".into(),
                true,
                "#/c/demo/thread/task-7".into()
            )
        );
        assert_eq!(push("remind-1-7", true), first);
        assert_ne!(push("remind-1-8", true).1, first.1);
        assert_eq!(push("reply-1-13", false).1, "wsx-site-reply-1-13");
        assert!(!push("reply-1-13", false).2);
    }

    #[test]
    fn an_agent_session_push_opens_its_chat() {
        let payload =
            crate::events::agent_payload("site", 12, "demo › main: fix", "Needs your input", 2);
        assert_eq!(payload["url"], "#/s/12/chat");
        assert_eq!(payload["tag"], "wsx-site-agent-12");
        assert!(opens_a_place(payload["url"].as_str().unwrap()));
    }
}
