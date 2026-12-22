//! Unified workstream web API: project summaries, one project state read and the coordinator
//! actions the unified Front/Workstreams/Backlog/Proposal screens use. The store is the only state
//! owner.

use crate::chat::{self, Attachment, Fault, Outcome};
use crate::site::Access;
use crate::App;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use ts_rs::TS;
use wsx_core::config::global::GlobalConfig;
use wsx_core::provider;
use wsx_core::routine::{self, Action, Counts, Response as RoutineResponse};
use wsx_core::workstream::coordinator::{LandTarget, SwitchOutcome};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{
    AgentSpec, Author, Conversation, ItemPlacement, MessageState, Privacy, ProjectState,
    ProposalState, Store, ThreadKey, WorkstreamState,
};

const MAX_TEXT: usize = 60 * 1024;
const MAX_ATTACHMENTS: usize = 16;
const MAX_TITLE: usize = 160;
const MAX_GOAL: usize = 8000;
/// Model presets offered in the chat model picker. OpenCode Go models use the OpenCode CLI adapter.
const MODEL_PRESETS: &[(&str, &str, &str, &str)] = &[
    (
        "DeepSeek V4.1 Flash 1214",
        "opencode",
        "opencode-go/deepseek-v4.1-flash",
        "OpenCode Go",
    ),
    (
        "Muse Ember 1.1",
        "opencode",
        "opencode-go/muse-ember-1.1",
        "OpenCode Go",
    ),
    ("Claude Opus", "claude", "opus", "Claude"),
    ("Claude Sonnet", "claude", "sonnet", "Claude"),
];

/// A granted project and its unified workstream store.
pub struct Scope {
    pub project: u64,
    pub name: String,
    pub store: String,
    pub path: PathBuf,
}

pub fn scopes(snapshot: &wsx_core::runtime::Snapshot, access: &Access) -> Vec<Scope> {
    chat::projects(snapshot, access)
        .into_iter()
        .map(|project| Scope {
            project: project.id.0,
            name: project.name.clone(),
            store: wsx_core::workspace::project_id(&project.name, &project.path),
            path: project.path.clone(),
        })
        .collect()
}

pub fn scope(app: &App, project: u64) -> Outcome<Scope> {
    scopes(&chat::snapshot(&app.client)?, &app.site.access)
        .into_iter()
        .find(|scope| scope.project == project)
        .ok_or_else(Fault::not_found)
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamStateReply {
    pub project: u64,
    pub name: String,
    pub project_id: String,
    /// `null` when `unchanged`.
    #[ts(type = "unknown")]
    pub state: Value,
    /// What this reply was made from: the page sends it back as `rev`, and while nothing changed
    /// the answer is `unchanged` with no state, so a poll costs neither side a parse.
    pub rev: String,
    pub unchanged: bool,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamActionReply {
    pub project: u64,
    pub project_id: String,
    #[ts(type = "unknown")]
    pub state: Value,
    pub message: Option<u64>,
    pub item: Option<u64>,
    pub proposal: Option<u64>,
    pub workstream: Option<u64>,
    pub warning: Option<String>,
}

/// Every granted project's Home row, without sending each project's whole store to the page.
#[derive(Clone, Serialize, TS)]
pub struct WorkstreamProjectsReply {
    pub projects: Vec<WorkstreamProjectSummary>,
}

/// One row of Home: the project's state at a glance.
#[derive(Clone, Serialize, TS)]
pub struct WorkstreamProjectSummary {
    /// Whether this project has an opened Front (a persisted unified state), as opposed to
    /// only being registered. Home lists only these.
    pub front: bool,
    pub project: u64,
    pub name: String,
    pub project_id: String,
    pub workstreams: usize,
    pub active: Option<u64>,
    pub active_title: Option<String>,
    pub queue: usize,
    /// Proposals that wait for an owner action (ready to land or pending review).
    pub proposals: usize,
    /// The owner stopped the project (`wsx project stop`): nothing runs until their next message.
    pub stopped: bool,
    pub last_message: Option<WorkstreamLastMessage>,
    pub last_at_ms: u64,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamLastMessage {
    #[ts(type = "unknown")]
    pub author: Value,
    pub body: String,
    pub created_ms: u64,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamModelsReply {
    pub presets: Vec<WorkstreamModelOption>,
    pub configured: Vec<WorkstreamModelOption>,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamModelOption {
    pub label: String,
    pub adapter: String,
    pub model: String,
    pub hint: String,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamRoutinesReply {
    pub routines: Vec<WorkstreamRoutineRow>,
    pub counts: Counts,
    pub error: Option<String>,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamRoutineRow {
    pub name: String,
    pub enabled: bool,
    pub trigger: String,
    pub running: bool,
    pub next_run_epoch: Option<i64>,
    pub agent: bool,
    pub workstream: Option<u64>,
    pub last_status: Option<String>,
    pub last_exit: Option<i32>,
    pub last_finished_epoch: Option<i64>,
}

fn store() -> Outcome<Store> {
    Store::open_existing(wsx_core::folders::state_dir())
        .map_err(|error| Fault::new(409, "workstream_store", format!("{error:#}")))
}

fn internal(error: anyhow::Error) -> Fault {
    Fault::new(500, "workstream_store", format!("{error:#}"))
}

fn load(scope: &Scope) -> Outcome<Option<ProjectState>> {
    store()?.load(&scope.store).map_err(internal)
}

/// The project's write lock, taken before a load that ends in a save (`Store::lock`).
fn lock(scope: &Scope) -> Outcome<wsx_core::workstream::StateLock> {
    store()?.lock(&scope.store).map_err(internal)
}

/// The newest messages of the open conversation a reply carries; the page asks for more with
/// `limit` (Show earlier), and `messages_more` says how many are left.
pub const MESSAGE_WINDOW: usize = 200;

/// How many parked chats a reply lists without `chats=all`, the newest first.
const PARKED_SHOWN: usize = 30;

type Stamp = (Option<std::time::SystemTime>, u64);
type ReadStates = Mutex<HashMap<String, (Stamp, Arc<ProjectState>)>>;

/// A project's state as last read, while its file keeps its time and size, and that file's
/// stamp as text. Home and every open page poll it, and a long-lived project's file is
/// megabytes; one entry per project, replaced when the file changes.
pub(crate) fn load_shared(scope: &Scope) -> Outcome<(Option<Arc<ProjectState>>, String)> {
    static READ: OnceLock<ReadStates> = OnceLock::new();
    let store = store()?;
    let path = store.project_path(&scope.store).map_err(internal)?;
    let stamp: Stamp = match std::fs::metadata(&path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((None, "none".into()))
        }
        Err(error) => return Err(internal(error.into())),
    };
    let nanos = stamp
        .0
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let rev = format!("{nanos}-{}", stamp.1);
    let read = READ.get_or_init(Default::default);
    if let Some((kept, state)) = read
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&scope.store)
    {
        if *kept == stamp {
            return Ok((Some(Arc::clone(state)), rev));
        }
    }
    let Some(state) = store.load(&scope.store).map_err(internal)? else {
        return Ok((None, "none".into()));
    };
    let state = Arc::new(state);
    read.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(scope.store.clone(), (stamp, Arc::clone(&state)));
    Ok((Some(state), rev))
}

fn save(store: &Store, state: &mut ProjectState, now: u64) -> Outcome<()> {
    store.save(state, now).map_err(internal)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// The project state the page needs for one conversation view. `target` is the open workstream,
/// or `None` for Front. Archived chat bodies stay in the store but are not sent on every poll:
/// only the open conversation, Front, open proposals and compact metadata for the archive.
fn state_json(
    app: &App,
    state: &ProjectState,
    target: Option<u64>,
    companion: Option<u64>,
    limit: usize,
    all_chats: bool,
) -> Outcome<Value> {
    let mut value = serde_json::to_value(state)
        .map_err(|error| Fault::new(500, "workstream_store", error.to_string()))?;
    // ^ The owner's stop (`wsx project stop`): nothing runs until their next message, so the
    // page shows Stopped instead of a working or waiting state the store still records.
    value["stopped"] = Value::Bool(wsx_core::project_ops::project_stopped(&state.project_id));
    // ^ Each conversation's context window, so the header shows how full it is (`context.window`).
    let window = |agent: &AgentSpec| {
        provider::for_model(&agent.adapter, &agent.model).map(|p| p.context_window)
    };
    value["front_context"]["window"] = json!(window(&state.settings.default_agent));
    for (index, ws) in state.workstreams.iter().enumerate() {
        if let Some(context) = value["workstreams"]
            .get_mut(index)
            .and_then(|w| w.get_mut("context"))
        {
            context["window"] = json!(window(&ws.agent));
        }
    }
    for (index, companion) in state.companions.iter().enumerate() {
        if let Some(context) = value["companions"]
            .get_mut(index)
            .and_then(|c| c.get_mut("context"))
        {
            context["window"] = json!(window(&companion.agent));
        }
    }
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        // ^ The open conversation's messages, and the peer messages it sent elsewhere (`from`),
        // so an exchange shows at both ends.
        let open = |conversation: Option<&Value>| {
            let kind = conversation
                .and_then(|c| c.get("kind"))
                .and_then(Value::as_str);
            let id = conversation
                .and_then(|c| c.get("id"))
                .and_then(Value::as_u64);
            match (target, companion) {
                (_, Some(want)) => kind == Some("companion") && id == Some(want),
                (Some(want), None) => kind == Some("workstream") && id == Some(want),
                (None, None) => kind == Some("front"),
            }
        };
        messages.retain(|message| open(message.get("conversation")) || open(message.get("from")));
        let more = messages.len().saturating_sub(limit);
        messages.drain(..more);
        value["messages_more"] = json!(more);
    }
    // Messages store attachment hashes; the web contract wants the media entries to draw them
    // (only the window the reply carries).
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        for message in messages {
            let Some(hashes) = message.get("attachments").and_then(Value::as_array) else {
                continue;
            };
            let mut files: Vec<Value> = Vec::new();
            for hash in hashes.iter().filter_map(Value::as_str) {
                match app.media.by_hash(hash) {
                    Some(entry) => {
                        files.push(serde_json::to_value(Attachment::from(entry)).map_err(
                            |error| Fault::new(500, "workstream_store", error.to_string()),
                        )?);
                    }
                    None => {
                        // ^ Expired/missing media stays visible as expired, never silently gone.
                        files.push(serde_json::json!({
                            "hash": hash,
                            "expired": true,
                            "name": "expired attachment",
                            "mime": "application/octet-stream",
                            "size": 0,
                            "image": false,
                            "url": null,
                        }));
                    }
                }
            }
            message["attachments"] = Value::Array(files);
        }
    }
    if let Some(workstreams) = value.get_mut("workstreams").and_then(Value::as_array_mut) {
        for workstream in workstreams {
            let Some(object) = workstream.as_object_mut() else {
                continue;
            };
            object.remove("handoff");
            object.remove("proposals");
            // ^ A parked chat that is not open is a row of the chat list: its name, state, agent
            // and time, and a short goal for the list's search.
            let id = object.get("id").and_then(Value::as_u64);
            let parked = object.get("state").and_then(Value::as_str) == Some("parked");
            let owned = companion.is_some()
                && object.get("owner_companion").and_then(Value::as_u64) == companion;
            if parked && id != target && !owned {
                const ROW: &[&str] = &[
                    "id",
                    "title",
                    "goal",
                    "state",
                    "privacy",
                    "agent",
                    "owner_companion",
                    "created_ms",
                    "updated_ms",
                ];
                object.retain(|key, _| ROW.contains(&key.as_str()));
                if let Some(goal) = object.get_mut("goal") {
                    *goal = json!(truncate_chars(goal.as_str().unwrap_or(""), 160));
                }
                continue;
            }
            if let Some(batches) = object.get_mut("batches").and_then(Value::as_array_mut) {
                for batch in batches {
                    if let Some(batch) = batch.as_object_mut() {
                        batch.remove("prompt");
                    }
                }
            }
        }
    }
    // ^ The chat list shows the newest parked chats; the rest come with `chats=all` (its archive
    // and search), not on every poll.
    // ^ A chat the reply still names stays: the author of a message it carries (its name in
    // the Front) and the chat of an open proposal.
    let named: std::collections::HashSet<u64> = value["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| message["author"]["workstream"].as_u64())
        .chain(
            state
                .proposals
                .iter()
                .filter(|p| {
                    matches!(
                        p.state,
                        ProposalState::Ready | ProposalState::PendingReview | ProposalState::PrOpen
                    )
                })
                .map(|p| p.workstream),
        )
        .collect();
    let mut gone: std::collections::HashSet<u64> = Default::default();
    if !all_chats {
        if let Some(workstreams) = value.get_mut("workstreams").and_then(Value::as_array_mut) {
            let mut parked: Vec<(u64, u64)> = workstreams
                .iter()
                .filter(|ws| ws.get("state").and_then(Value::as_str) == Some("parked"))
                .filter(|ws| ws.get("id").and_then(Value::as_u64) != target)
                .filter(|ws| {
                    !ws.get("id")
                        .and_then(Value::as_u64)
                        .is_some_and(|id| named.contains(&id))
                })
                .filter(|ws| {
                    companion.is_none()
                        || ws.get("owner_companion").and_then(Value::as_u64) != companion
                })
                .filter_map(|ws| {
                    let id = ws.get("id").and_then(Value::as_u64)?;
                    Some((
                        ws.get("updated_ms").and_then(Value::as_u64).unwrap_or(0),
                        id,
                    ))
                })
                .collect();
            parked.sort_unstable_by(|a, b| b.cmp(a));
            gone = parked
                .iter()
                .skip(PARKED_SHOWN)
                .map(|(_, id)| *id)
                .collect();
            workstreams
                .retain(|ws| !gone.contains(&ws.get("id").and_then(Value::as_u64).unwrap_or(0)));
            value["parked_more"] = json!(gone.len());
        }
    }
    // ^ Of a chat's closed proposals that are not open here only the newest goes: it names the
    // chat in the list (`chatTitle`).
    let mut newest: HashMap<u64, u64> = HashMap::new();
    for proposal in &state.proposals {
        let id = newest.entry(proposal.workstream).or_insert(proposal.id);
        *id = (*id).max(proposal.id);
    }
    let mut dropped: std::collections::HashSet<u64> = Default::default();
    if let Some(proposals) = value.get_mut("proposals").and_then(Value::as_array_mut) {
        for proposal in proposals.iter_mut() {
            if let Some(evidence) = proposal.get_mut("evidence").and_then(Value::as_array_mut) {
                for item in evidence {
                    let Some(path) = item.get("path").and_then(Value::as_str) else {
                        continue;
                    };
                    if path.len() == 64 && path.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        if let Some(entry) = app.media.by_hash(path) {
                            item["url"] = Value::String(format!("media/{}", entry.file_name()));
                        }
                    }
                }
            }
            let state_word = proposal.get("state").and_then(Value::as_str);
            let open = matches!(state_word, Some("ready" | "pending_review" | "pr_open"));
            let belongs = match (target, companion) {
                (_, Some(id)) => {
                    let ws = proposal.get("workstream").and_then(Value::as_u64);
                    ws.is_some_and(|wid| {
                        state
                            .workstreams
                            .iter()
                            .find(|w| w.id == wid)
                            .is_some_and(|w| w.owner_companion == Some(id))
                    })
                }
                (Some(_), None) => {
                    target.is_some() && proposal.get("workstream").and_then(Value::as_u64) == target
                }
                (None, None) => false,
            };
            if !(open || belongs) {
                if let Some(object) = proposal.as_object_mut() {
                    const KEEP: &[&str] = &[
                        "id",
                        "workstream",
                        "state",
                        "title",
                        "created_ms",
                        "updated_ms",
                        "commits",
                        "pr_url",
                        "required_level",
                        "reviewed_level",
                    ];
                    object.retain(|key, _| KEEP.contains(&key.as_str()));
                }
                let id = proposal.get("id").and_then(Value::as_u64).unwrap_or(0);
                let chat = proposal
                    .get("workstream")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if newest.get(&chat) != Some(&id) || gone.contains(&chat) {
                    dropped.insert(id);
                }
                continue;
            }
            if let Some(checks) = proposal.get_mut("checks").and_then(Value::as_array_mut) {
                for check in checks {
                    let Some(object) = check.as_object_mut() else {
                        continue;
                    };
                    let failed = object
                        .get("exit")
                        .and_then(Value::as_i64)
                        .is_some_and(|exit| exit != 0);
                    let output = object
                        .get("output")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if failed && !output.is_empty() {
                        object.insert("output".into(), json!(truncate_chars(&output, 2000)));
                    } else {
                        object.remove("output");
                    }
                }
            }
        }
        proposals.retain(|proposal| {
            !dropped.contains(&proposal.get("id").and_then(Value::as_u64).unwrap_or(0))
        });
    }
    Ok(value)
}

fn preview_line(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if line.chars().count() <= 160 {
        line.to_string()
    } else {
        format!("{}…", line.chars().take(159).collect::<String>())
    }
}

fn is_noise_author(author: &Author) -> bool {
    matches!(author, Author::System)
        || matches!(author, Author::Peer { label } if label == "events")
}

fn project_summary(project: &Scope, state: &ProjectState, front: bool) -> WorkstreamProjectSummary {
    let newest = state
        .messages
        .iter()
        .max_by_key(|message| message.created_ms);
    let human = state
        .messages
        .iter()
        .filter(|message| !is_noise_author(&message.author))
        .max_by_key(|message| message.created_ms);
    let last = human.or(newest);
    let active = state.active.and_then(|id| state.workstream(id));
    let last_at_ms = newest
        .map(|message| message.created_ms)
        .or_else(|| active.map(|ws| ws.updated_ms))
        .unwrap_or(0);
    WorkstreamProjectSummary {
        front,
        project: project.project,
        name: project.name.clone(),
        project_id: project.store.clone(),
        workstreams: state.workstreams.len(),
        active: active.map(|ws| ws.id),
        active_title: active.map(|ws| ws.title.clone()),
        queue: state
            .items
            .iter()
            .filter(|item| !matches!(item.placement, ItemPlacement::Done))
            .count(),
        proposals: state
            .proposals
            .iter()
            .filter(|proposal| {
                matches!(
                    proposal.state,
                    ProposalState::Ready | ProposalState::PendingReview
                )
            })
            .count(),
        stopped: wsx_core::project_ops::project_stopped(&state.project_id),
        last_message: last.map(|message| WorkstreamLastMessage {
            author: serde_json::to_value(&message.author).unwrap_or(Value::Null),
            body: preview_line(&message.body),
            created_ms: message.created_ms,
        }),
        last_at_ms,
    }
}

pub fn summaries(app: &App) -> Outcome<Vec<WorkstreamProjectSummary>> {
    let snapshot = chat::snapshot(&app.client)?;
    let mut summaries = Vec::new();
    for project in scopes(&snapshot, &app.site.access) {
        let (loaded, _) = load_shared(&project)?;
        let front = loaded.is_some();
        let state = loaded.unwrap_or_else(|| {
            Arc::new(ProjectState::new(
                project.store.clone(),
                project.name.clone(),
            ))
        });
        summaries.push(project_summary(&project, &state, front));
    }
    // Chat-like Home order: newest activity first, then by name.
    summaries.sort_by(|a, b| {
        b.last_at_ms
            .cmp(&a.last_at_ms)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(summaries)
}

/// Settings > Usage: every granted project's usage ledger summed over `filter`, with Claude's
/// limit windows (`wsx_core::usage::report`). ref: docs/web-client-tasks.md "Usage"
pub fn usage(app: &App, filter: &wsx_core::usage::Filter) -> Outcome<wsx_core::usage::Report> {
    let snapshot = chat::snapshot(&app.client)?;
    let mut projects = Vec::new();
    for scope in scopes(&snapshot, &app.site.access) {
        // ^ A ledger that does not read (a link, a permission) leaves its project out, not the page.
        match wsx_core::usage::Ledger::project(&scope.store).and_then(|ledger| ledger.turns()) {
            Ok(turns) => projects.push((scope.name, turns)),
            Err(error) => eprintln!("wsx web: usage of {}: {error:#}", scope.name),
        }
    }
    let now = wsx_core::workspace::now_unix_ms();
    let limits = wsx_core::usage::claude_limits(now).into_iter().collect();
    Ok(wsx_core::usage::report(&projects, now, filter, limits))
}

fn check_text(text: &str) -> Outcome<&str> {
    if text.trim().is_empty() {
        return Err(Fault::new(400, "empty_message", "message text is empty"));
    }
    if text.len() > MAX_TEXT {
        return Err(Fault::new(400, "message_too_long", "message is too long"));
    }
    Ok(text)
}

fn check_attachments(app: &App, attachments: Vec<String>) -> Outcome<Vec<String>> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(Fault::new(
            400,
            "too_many_attachments",
            format!("a message can carry at most {MAX_ATTACHMENTS} attachments"),
        ));
    }
    let mut hashes: Vec<String> = Vec::new();
    for hash in attachments {
        if hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            || app.media.by_hash(&hash).is_none()
        {
            return Err(Fault::new(
                400,
                "attachment_not_found",
                "an attachment is no longer in the media store; attach it again",
            ));
        }
        if !hashes.contains(&hash) {
            hashes.push(hash);
        }
    }
    Ok(hashes)
}

pub fn overview(
    app: &App,
    scope: &Scope,
    workstream: Option<u64>,
    companion: Option<u64>,
    rev: Option<&str>,
    limit: Option<usize>,
    all_chats: bool,
) -> Outcome<WorkstreamStateReply> {
    let (state, file) = load_shared(scope)?;
    let limit = limit.unwrap_or(MESSAGE_WINDOW).clamp(1, 100_000);
    let stopped = wsx_core::project_ops::project_stopped(&scope.store);
    // ^ Everything the reply depends on: the file, the stop, the window and the view.
    let current = format!(
        "{file}:{}:{limit}:{}:{}:{}",
        u8::from(stopped),
        u8::from(all_chats),
        workstream.map_or(String::new(), |id| id.to_string()),
        companion.map_or(String::new(), |id| id.to_string()),
    );
    let unchanged = rev == Some(current.as_str());
    let state = if unchanged {
        Value::Null
    } else {
        let state = state.unwrap_or_else(|| {
            Arc::new(ProjectState::new(scope.store.clone(), scope.name.clone()))
        });
        state_json(app, &state, workstream, companion, limit, all_chats)?
    };
    Ok(WorkstreamStateReply {
        project: scope.project,
        name: scope.name.clone(),
        project_id: scope.store.clone(),
        state,
        rev: current,
        unchanged,
    })
}

#[allow(clippy::too_many_arguments)]
fn action(
    app: &App,
    scope: &Scope,
    state: ProjectState,
    view: Option<u64>,
    companion_view: Option<u64>,
    message: Option<u64>,
    item: Option<u64>,
    proposal: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    Ok(WorkstreamActionReply {
        project: scope.project,
        project_id: scope.store.clone(),
        state: state_json(app, &state, view, companion_view, MESSAGE_WINDOW, false)?,
        message,
        item,
        proposal,
        workstream: None,
        warning: None,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn say(
    app: &App,
    scope: &Scope,
    text: &str,
    workstream: Option<u64>,
    companion: Option<u64>,
    reply_to: Option<u64>,
    thread: Option<ThreadKey>,
    tags: Vec<String>,
    files: Vec<String>,
    attachments: Vec<String>,
) -> Outcome<WorkstreamActionReply> {
    let text = check_text(text)?;
    let attachments = check_attachments(app, attachments)?;
    let store = store()?;
    let now = now_ms();
    let _ = wsx_core::project_ops::set_project_stopped(&scope.store, false);
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let (message_id, item) = if let Some(companion) = companion {
        let message = state
            .owner_message_companion(companion, text, reply_to, now)
            .map_err(|error| Fault::new(409, "companion_refused", format!("{error:#}")))?;
        (message, None)
    } else if let Some(workstream) = workstream {
        let (message, item) = state
            .owner_message_workstream(workstream, text, reply_to, thread, tags, files, now)
            .map_err(|error| Fault::new(409, "workstream_refused", format!("{error:#}")))?;
        (message, Some(item))
    } else {
        (state.owner_message_front(text, reply_to, thread, now), None)
    };
    if !attachments.is_empty() {
        if let Some(target) = state
            .messages
            .iter_mut()
            .find(|entry| entry.id == message_id)
        {
            target.attachments = attachments;
        }
    }
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        workstream,
        companion,
        Some(message_id),
        item,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn peer_message(
    app: &App,
    scope: &Scope,
    from: Option<u64>,
    from_companion: Option<u64>,
    to: Option<u64>,
    to_companion: Option<u64>,
    text: &str,
    attachments: Vec<String>,
) -> Outcome<WorkstreamActionReply> {
    let text = check_text(text)?;
    let attachments = check_attachments(app, attachments)?;
    if (from.is_some() && from == to)
        || (from_companion.is_some() && from_companion == to_companion && to_companion.is_some())
    {
        return Err(Fault::new(400, "same_chat", "a chat cannot mention itself"));
    }
    let store = store()?;
    let now = now_ms();
    let _ = wsx_core::project_ops::set_project_stopped(&scope.store, false);
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let from_conversation = match (from, from_companion) {
        (_, Some(id)) => {
            if state.companion(id).is_none() {
                return Err(Fault::new(
                    404,
                    "companion_not_found",
                    "companion not found",
                ));
            }
            Conversation::Companion(id)
        }
        (Some(id), None) => {
            if state.workstream(id).is_none() {
                return Err(Fault::new(404, "workstream_not_found", "chat not found"));
            }
            Conversation::Workstream(id)
        }
        (None, None) => Conversation::Front,
    };
    let to_conversation = match (to, to_companion) {
        (_, Some(id)) => {
            if state.companion(id).is_none() {
                return Err(Fault::new(
                    404,
                    "companion_not_found",
                    "companion not found",
                ));
            }
            Conversation::Companion(id)
        }
        (Some(id), None) => {
            if state.workstream(id).is_none() {
                return Err(Fault::new(404, "workstream_not_found", "chat not found"));
            }
            Conversation::Workstream(id)
        }
        (None, None) => Conversation::Front,
    };
    let label = match (from, from_companion) {
        (_, Some(id)) => state
            .companion(id)
            .map(|c| format!("Chat · {}", truncate_chars(&c.title, 60)))
            .unwrap_or_else(|| "Chat".into()),
        (None, None) => "Front".to_string(),
        (Some(id), None) => {
            let title = state
                .workstream(id)
                .map(|ws| ws.title.as_str())
                .unwrap_or("Chat");
            format!("Chat · {}", truncate_chars(title, 60))
        }
    };
    let message_id = state
        .send_peer_message(
            from_conversation,
            to_conversation,
            &label,
            text,
            true,
            vec![],
            vec![],
            now,
        )
        .map_err(|error| Fault::new(409, "peer_refused", format!("{error:#}")))?;
    if !attachments.is_empty() {
        if let Some(target) = state
            .messages
            .iter_mut()
            .find(|entry| entry.id == message_id)
        {
            target.attachments = attachments;
        }
    }
    save(&store, &mut state, now)?;
    let mut reply = action(
        app,
        scope,
        state,
        from,
        from_companion,
        Some(message_id),
        None,
        None,
    )?;
    reply.workstream = if to_companion.is_some() { None } else { to };
    Ok(reply)
}

#[allow(clippy::too_many_arguments)]
pub fn create_workstream(
    app: &App,
    scope: &Scope,
    title: &str,
    goal: &str,
    adapter: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    private: bool,
) -> Outcome<WorkstreamActionReply> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Fault::new(400, "empty_title", "chat title is empty"));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(Fault::new(400, "title_too_long", "chat title is too long"));
    }
    let goal = if goal.trim().is_empty() {
        title
    } else {
        goal.trim()
    };
    if goal.len() > MAX_GOAL {
        return Err(Fault::new(400, "goal_too_long", "chat goal is too long"));
    }
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let mut agent = state.settings.default_agent.clone();
    match (
        adapter.map(str::trim).filter(|value| !value.is_empty()),
        model.map(str::trim).filter(|value| !value.is_empty()),
    ) {
        (Some(adapter), Some(model)) => {
            agent.adapter = adapter.to_string();
            agent.model = model.to_string();
            if let Some(effort) = effort.map(str::trim).filter(|value| !value.is_empty()) {
                agent.effort = effort.to_string();
            }
        }
        (None, None) => {}
        _ => {
            return Err(Fault::new(
                400,
                "model_incomplete",
                "adapter and model are both required",
            ))
        }
    }
    let privacy = if private {
        if provider::is_remote(&agent.adapter, &agent.model) {
            return Err(Fault::new(
                400,
                "private_remote",
                "a private chat only reaches local models",
            ));
        }
        Privacy::Private
    } else {
        Privacy::Public
    };
    let id = state.create_workstream(title, goal, agent, privacy, now);
    save(&store, &mut state, now)?;
    let mut reply = action(app, scope, state, None, None, None, None, None)?;
    reply.workstream = Some(id);
    Ok(reply)
}

#[allow(clippy::too_many_arguments)]
pub fn create_companion(
    app: &App,
    scope: &Scope,
    title: &str,
    goal: &str,
    adapter: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Outcome<WorkstreamActionReply> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Fault::new(400, "empty_title", "companion title is empty"));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(Fault::new(
            400,
            "title_too_long",
            "companion title is too long",
        ));
    }
    let goal = if goal.trim().is_empty() {
        title
    } else {
        goal.trim()
    };
    if goal.len() > MAX_GOAL {
        return Err(Fault::new(
            400,
            "goal_too_long",
            "companion goal is too long",
        ));
    }
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let mut agent = state.settings.default_agent.clone();
    match (
        adapter.map(str::trim).filter(|value| !value.is_empty()),
        model.map(str::trim).filter(|value| !value.is_empty()),
    ) {
        (Some(adapter), Some(model)) => {
            agent.adapter = adapter.to_string();
            agent.model = model.to_string();
            if let Some(effort) = effort.map(str::trim).filter(|value| !value.is_empty()) {
                agent.effort = effort.to_string();
            }
        }
        (None, None) => {}
        _ => {
            return Err(Fault::new(
                400,
                "model_incomplete",
                "adapter and model are both required",
            ))
        }
    }
    let id = state.create_companion(title, goal, agent, now);
    save(&store, &mut state, now)?;
    let mut reply = action(app, scope, state, None, Some(id), None, None, None)?;
    reply.workstream = Some(id);
    Ok(reply)
}

fn empty_agent(
    adapter: &str,
    model: &str,
    effort: Option<&str>,
    level: Option<u8>,
) -> Outcome<AgentSpec> {
    let adapter = adapter.trim();
    let model = model.trim();
    if adapter.is_empty() || model.is_empty() {
        return Err(Fault::new(
            400,
            "model_incomplete",
            "adapter and model are both required",
        ));
    }
    Ok(AgentSpec {
        adapter: adapter.to_string(),
        model: model.to_string(),
        effort: effort.map(str::trim).unwrap_or("").to_string(),
        level: level.unwrap_or(0),
    })
}

#[allow(clippy::too_many_arguments)]
pub fn switch_model(
    app: &App,
    scope: &Scope,
    workstream: Option<u64>,
    companion: Option<u64>,
    adapter: &str,
    model: &str,
    effort: Option<&str>,
    level: Option<u8>,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let requested = empty_agent(adapter, model, effort, level)?;
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let outcome: SwitchOutcome = if let Some(id) = companion {
        let mut next = state
            .companion(id)
            .ok_or_else(Fault::not_found)?
            .agent
            .clone();
        next.adapter = requested.adapter;
        next.model = requested.model;
        if !requested.effort.is_empty() {
            next.effort = requested.effort;
        }
        if requested.level != 0 {
            next.level = requested.level;
        }
        state
            .switch_companion_agent(id, next, now)
            .map_err(|error| Fault::new(409, "model_refused", format!("{error:#}")))?
    } else if let Some(id) = workstream {
        let mut next = state
            .workstream(id)
            .ok_or_else(Fault::not_found)?
            .agent
            .clone();
        next.adapter = requested.adapter;
        next.model = requested.model;
        if !requested.effort.is_empty() {
            next.effort = requested.effort;
        }
        if requested.level != 0 {
            next.level = requested.level;
        }
        state
            .switch_workstream_agent(id, next, now)
            .map_err(|error| Fault::new(409, "model_refused", format!("{error:#}")))?
    } else {
        let mut next = state.settings.default_agent.clone();
        next.adapter = requested.adapter;
        next.model = requested.model;
        if !requested.effort.is_empty() {
            next.effort = requested.effort;
        }
        if requested.level != 0 {
            next.level = requested.level;
        }
        state
            .switch_lead_agent(next, now)
            .map_err(|error| Fault::new(409, "model_refused", format!("{error:#}")))?
    };
    save(&store, &mut state, now)?;
    let mut reply = action(app, scope, state, view, view_companion, None, None, None)?;
    reply.workstream = outcome.workstream;
    reply.warning = outcome.warning;
    Ok(reply)
}

/// The owner's lanes: how many work chats run at once (1 to `MAX_LANES`) and the model the next
/// new work chat starts with (`worker` with an empty adapter: the Front's). Running batches go on
/// when the count drops; the queued ones wait for a free lane.
pub fn set_lanes(
    app: &App,
    scope: &Scope,
    lanes: Option<usize>,
    worker: Option<(&str, &str, Option<&str>)>,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    if let Some(lanes) = lanes {
        if !(1..=wsx_core::workstream::MAX_LANES).contains(&lanes) {
            return Err(Fault::new(
                400,
                "lanes",
                format!("lanes runs from 1 to {}", wsx_core::workstream::MAX_LANES),
            ));
        }
        state.settings.lanes = lanes;
    }
    if let Some((adapter, model, effort)) = worker {
        state.settings.worker_agent = if adapter.trim().is_empty() {
            None
        } else {
            Some(empty_agent(adapter, model, effort, None)?)
        };
    }
    save(&store, &mut state, now)?;
    action(app, scope, state, view, view_companion, None, None, None)
}

/// Whether this adapter/model's harness is signed in on this machine, cheaply: its key in
/// the environment, or its credential file/database present. The model picker shows it so a
/// missing login is fixed before a turn fails, not discovered from an error bubble.
/// ref: docs/design/unified-workstreams.md "Providers"
fn signed_in(adapter: &str, model: &str) -> Option<bool> {
    let provider = provider::for_model(adapter, model)?;
    if !provider.key_env.is_empty()
        && std::env::var_os(provider.key_env).is_some_and(|v| !v.is_empty())
    {
        return Some(true);
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let present = match adapter {
        "opencode" => std::env::var_os("OPENCODE_DB")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                home.as_ref()
                    .map(|h| h.join(".local/share/opencode/opencode.db"))
            })
            .is_some_and(|p| p.exists()),
        "claude" => std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".claude")))
            .is_some_and(|d| d.join(".credentials.json").exists()),
        "pi" => home
            .as_ref()
            .map(|h| h.join(".pi/agent/auth.json"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|v| v.get(provider.id).is_some()),
        _ => false,
    };
    Some(present)
}

fn hint_with_signin(adapter: &str, model: &str, hint: &str) -> String {
    match signed_in(adapter, model) {
        Some(true) => format!("{hint} · signed in"),
        Some(false) => format!("{hint} · no sign-in found"),
        None => hint.to_string(),
    }
}

#[derive(Clone, Serialize, TS)]
pub struct HarnessLoginReply {
    pub state: String,
    #[ts(optional)]
    pub code: Option<String>,
    #[ts(optional)]
    pub url: Option<String>,
    #[ts(optional)]
    pub error: Option<String>,
}

struct LoginState {
    child: Option<std::process::Child>,
    code: Option<String>,
    url: Option<String>,
    failed: Option<String>,
    done: bool,
}

fn login_slot() -> &'static std::sync::Mutex<LoginState> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<LoginState>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| {
        std::sync::Mutex::new(LoginState {
            child: None,
            code: None,
            url: None,
            failed: None,
            done: false,
        })
    })
}

fn login_reply() -> HarnessLoginReply {
    let slot = login_slot();
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = guard.child.as_mut() {
        match child.try_wait() {
            Ok(Some(status)) => {
                let done = status.success();
                let error = (!done).then(|| format!("sign-in process exited with {status}"));
                guard.child = None;
                guard.failed = error;
                guard.done = done;
                if done {
                    guard.code = None;
                    guard.url = None;
                }
            }
            Ok(None) => {
                return HarnessLoginReply {
                    state: "waiting".into(),
                    code: guard.code.clone(),
                    url: guard.url.clone(),
                    error: None,
                };
            }
            Err(error) => {
                guard.failed = Some(format!("{error}"));
                guard.child = None;
            }
        }
    }
    let failed = guard.failed.clone();
    HarnessLoginReply {
        state: if failed.is_some() {
            "failed".into()
        } else if guard.done {
            "done".into()
        } else if guard.code.is_some() {
            "waiting".into()
        } else {
            "idle".into()
        },
        code: guard.code.clone(),
        url: guard.url.clone(),
        error: failed,
    }
}

/// Strip ANSI escapes from one login output line (the CLI draws a spinner).
fn strip_ansi(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Start OpenCode's device sign-in (`opencode auth login opencode --method device`): it
/// prints a code and URL, then waits. The reply carries them once its output lands.
pub fn opencode_login_start() -> Outcome<HarnessLoginReply> {
    {
        let mut guard = login_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = guard.child.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                return Ok(HarnessLoginReply {
                    state: "waiting".into(),
                    code: guard.code.clone(),
                    url: guard.url.clone(),
                    error: None,
                });
            }
        }
        guard.failed = None;
        guard.done = false;
        guard.code = None;
        guard.url = None;
        let bin = provider::opencode_bin()
            .ok_or_else(|| Fault::new(409, "no_opencode", "the opencode CLI is not installed"))?;
        let mut child = std::process::Command::new(&bin)
            .args(["auth", "login", "opencode", "--method", "device"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| {
                Fault::new(409, "login_spawn", format!("cannot start sign-in: {error}"))
            })?;
        let stdout = child.stdout.take();
        guard.child = Some(child);
        drop(guard);
        if let Some(stdout) = stdout {
            std::thread::spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines().take(200) {
                    let Ok(line) = line else { break };
                    let clean = strip_ansi(&line);
                    let mut found_code = None;
                    let mut found_url = None;
                    if let Some(at) = clean.find("user_code=") {
                        let rest = &clean[at + "user_code=".len()..];
                        found_code = Some(
                            rest.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
                                .next()
                                .unwrap_or("")
                                .to_string(),
                        );
                        if let Some(start) = clean.find("https://") {
                            found_url = Some(
                                clean[start..]
                                    .split_whitespace()
                                    .next()
                                    .unwrap_or("")
                                    .trim_end_matches(['.', ',', ')'])
                                    .to_string(),
                            );
                        }
                    }
                    if clean.contains("Enter code:") {
                        found_code = clean
                            .split("Enter code:")
                            .nth(1)
                            .map(|t| t.trim().to_string());
                    }
                    if found_code.is_some() || found_url.is_some() {
                        let mut guard = login_slot().lock().unwrap_or_else(|e| e.into_inner());
                        if found_code.is_some() {
                            guard.code = found_code;
                        }
                        if found_url.is_some() {
                            guard.url = found_url;
                        }
                    }
                }
            });
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    Ok(login_reply())
}

pub fn opencode_login_status() -> HarnessLoginReply {
    login_reply()
}

pub fn opencode_login_cancel() -> HarnessLoginReply {
    let slot = login_slot();
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut child) = guard.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    guard.code = None;
    guard.url = None;
    guard.failed = None;
    guard.done = false;
    HarnessLoginReply {
        state: "idle".into(),
        code: None,
        url: None,
        error: None,
    }
}

#[derive(Clone, Serialize, TS)]
pub struct SkillOption {
    pub name: String,
    pub description: String,
    pub project: bool,
}

#[derive(Clone, Serialize, TS)]
pub struct WorkstreamSkillsReply {
    pub skills: Vec<SkillOption>,
}

/// One skill description for the picker: frontmatter `description:` else the first
/// paragraph line, clipped.
fn skill_description(text: &str) -> String {
    for line in text.lines().take(12) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("description:") {
            let value = rest.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() {
                return value.chars().take(140).collect();
            }
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    let start = if lines.first().is_some_and(|l| l.trim() == "---") {
        lines
            .iter()
            .skip(1)
            .position(|l| l.trim() == "---")
            .map(|p| p + 2)
            .unwrap_or(lines.len())
    } else {
        0
    };
    for line in lines.iter().skip(start) {
        let line = line.trim().trim_start_matches('#').trim();
        if !line.is_empty() {
            return line.chars().take(140).collect();
        }
    }
    String::new()
}

fn list_skills(
    dir: &std::path::Path,
    project: bool,
    into: &mut std::collections::BTreeMap<String, SkillOption>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let file = entry.path().join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        into.insert(
            name.clone(),
            SkillOption {
                description: skill_description(&text),
                name,
                project,
            },
        );
    }
}

/// Every skill the composer can offer with `/`: the owner's (from its skills folder) plus
/// this project's served skills, owner's winning a name collision.
pub fn skills(scope: &Scope) -> Outcome<WorkstreamSkillsReply> {
    let mut by_name: std::collections::BTreeMap<String, SkillOption> = Default::default();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let owner_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".claude")))
        .map(|d| d.join("skills"));
    if let Some(dir) = &owner_dir {
        list_skills(dir, false, &mut by_name);
    }
    let owner_names: Vec<String> = by_name.keys().cloned().collect();
    let settings = GlobalConfig::load()
        .map(|(config, _)| config.skills)
        .unwrap_or_default();
    if let Ok(store) = wsx_core::skill::SkillStore::open(
        &scope.store,
        &scope.name,
        &scope.path,
        settings,
        owner_names,
    ) {
        if store.serve().is_ok() {
            let mut project_skills: std::collections::BTreeMap<String, SkillOption> =
                Default::default();
            list_skills(&store.current_dir(), true, &mut project_skills);
            for (name, option) in project_skills {
                by_name.entry(name).or_insert(option);
            }
        }
    }
    Ok(WorkstreamSkillsReply {
        skills: by_name.into_values().collect(),
    })
}

pub fn models() -> WorkstreamModelsReply {
    let mut presets: Vec<WorkstreamModelOption> = MODEL_PRESETS
        .iter()
        .map(|(label, adapter, model, hint)| WorkstreamModelOption {
            label: (*label).to_string(),
            adapter: (*adapter).to_string(),
            model: (*model).to_string(),
            hint: hint_with_signin(adapter, model, hint),
        })
        .collect();
    let mut configured = Vec::new();
    if let Ok((config, _)) = GlobalConfig::load() {
        for agent in config.agents {
            let (Some(adapter), Some(model)) = (agent.adapter, agent.model) else {
                continue;
            };
            if adapter != "claude" && adapter != "pi" && adapter != "opencode" {
                continue;
            }
            let exists = presets
                .iter()
                .chain(configured.iter())
                .any(|option| option.adapter == adapter && option.model == model);
            if !exists {
                let hint = hint_with_signin(&adapter, &model, "Config");
                configured.push(WorkstreamModelOption {
                    label: agent.name,
                    adapter,
                    model,
                    hint,
                });
            }
        }
    }
    presets.truncate(32);
    configured.truncate(32);
    WorkstreamModelsReply {
        presets,
        configured,
    }
}

fn routine_reply(views: &[routine::RoutineView]) -> WorkstreamRoutinesReply {
    let routines = views
        .iter()
        .take(100)
        .map(|view| {
            let latest = view.latest_run.as_ref();
            WorkstreamRoutineRow {
                name: view.routine.name.clone(),
                enabled: view.routine.enabled,
                trigger: routine::local::trigger_text(&view.routine.trigger),
                running: view.running,
                next_run_epoch: view.next_run_epoch,
                agent: view.routine.agent.is_some(),
                workstream: view
                    .routine
                    .agent
                    .as_ref()
                    .and_then(|agent| agent.workstream),
                last_status: latest.and_then(|run| {
                    serde_json::to_value(run.status)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_string))
                }),
                last_exit: latest.and_then(|run| run.exit_code),
                last_finished_epoch: latest.and_then(|run| run.finished_epoch),
            }
        })
        .collect();
    WorkstreamRoutinesReply {
        routines,
        counts: Counts::of(views),
        error: None,
    }
}

pub fn routines(app: &App, scope: &Scope) -> Outcome<WorkstreamRoutinesReply> {
    match routine::request(&app.client, &scope.path, Action::List) {
        Ok(RoutineResponse::Routines { routines, .. }) => Ok(routine_reply(&routines)),
        Ok(_) => Ok(WorkstreamRoutinesReply {
            routines: Vec::new(),
            counts: Counts::default(),
            error: Some("the routine scheduler returned an unexpected answer".into()),
        }),
        Err(error) => Ok(WorkstreamRoutinesReply {
            routines: Vec::new(),
            counts: Counts::default(),
            error: Some(error.to_string()),
        }),
    }
}

pub fn routine_act(
    app: &App,
    scope: &Scope,
    name: &str,
    action: &str,
) -> Outcome<WorkstreamRoutinesReply> {
    let sent = match action {
        "run" => routine::request(
            &app.client,
            &scope.path,
            Action::Run {
                name: name.to_string(),
            },
        ),
        "enable" | "disable" => {
            routine::set_enabled(&app.client, &scope.path, name, None, action == "enable")
        }
        _ => return Err(Fault::new(400, "unsupported", "not a routine action")),
    };
    sent.map_err(|error| Fault::new(409, "routine_refused", error.to_string()))?;
    routines(app, scope)
}

/// Re-queue a failed proposal's batch items so the lane runs them again on the
/// workstream's current agent. The failed proposal stays as the record of the attempt.
pub fn retry_proposal(
    app: &App,
    scope: &Scope,
    proposal: u64,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    let failed = state.proposal(proposal).ok_or_else(Fault::not_found)?;
    if failed.state != ProposalState::Failed {
        return Err(Fault::new(
            409,
            "not_failed",
            "only a failed proposal can be retried",
        ));
    }
    let (workstream_id, item_ids) = {
        let p = state.proposal(proposal).expect("checked");
        let batch = state
            .workstream(p.workstream)
            .and_then(|ws| ws.batches.iter().find(|b| b.id == p.batch));
        (
            p.workstream,
            batch.map(|b| b.item_ids.clone()).unwrap_or_default(),
        )
    };
    if item_ids.is_empty() {
        return Err(Fault::new(
            409,
            "nothing_to_retry",
            "the failed batch held no items",
        ));
    }
    for id in &item_ids {
        if let Some(item) = state.item_mut(*id) {
            item.placement = ItemPlacement::Queued {
                workstream: workstream_id,
            };
            item.updated_ms = now;
        }
    }
    if let Some(ws) = state.workstream_mut(workstream_id) {
        if ws.state != WorkstreamState::Active {
            ws.state = WorkstreamState::Queued;
        }
        ws.context.wait = None;
        ws.updated_ms = now;
    }
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        None,
        Some(proposal),
    )
}

/// Re-queue the owner message a failed lead turn consumed, so the next lead turn answers it
/// again on the current model. The error reply stays in the transcript as history.
pub fn retry_lead_message(
    app: &App,
    scope: &Scope,
    message: u64,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    let failed = state.message(message).ok_or_else(Fault::not_found)?;
    if failed.author != Author::Lead || !failed.body.starts_with("I couldn't answer:") {
        return Err(Fault::new(
            409,
            "not_failed",
            "only a failed lead reply can be retried",
        ));
    }
    let owner_id = failed.reply_to.ok_or_else(|| {
        Fault::new(
            409,
            "nothing_to_retry",
            "the failed reply answers no single message",
        )
    })?;
    match state.messages.iter_mut().find(|m| m.id == owner_id) {
        Some(m) if m.author == Author::Owner => {
            m.state = MessageState::Queued;
        }
        _ => {
            return Err(Fault::new(
                409,
                "nothing_to_retry",
                "the answered message is gone",
            ))
        }
    }
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        Some(message),
        None,
        None,
    )
}

pub fn route_item(
    app: &App,
    scope: &Scope,
    item: u64,
    workstream: u64,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    state
        .route_item_to_workstream(item, workstream, now)
        .map_err(|error| Fault::new(409, "workstream_refused", format!("{error:#}")))?;
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        Some(item),
        None,
    )
}

pub fn backlog_item(
    app: &App,
    scope: &Scope,
    item: u64,
    group: Option<String>,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    state
        .move_item_to_backlog(item, group, now)
        .map_err(|error| Fault::new(409, "workstream_refused", format!("{error:#}")))?;
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        Some(item),
        None,
    )
}

pub fn pin_item(
    app: &App,
    scope: &Scope,
    item: u64,
    pinned: bool,
    priority: Option<i32>,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    let target = state.item_mut(item).ok_or_else(Fault::not_found)?;
    target.pinned = pinned;
    if let Some(priority) = priority {
        target.priority = priority;
    }
    target.updated_ms = now;
    save(&store, &mut state, now)?;
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        Some(item),
        None,
    )
}

pub fn land(
    app: &App,
    scope: &Scope,
    proposal: u64,
    target: &str,
    pr_url: Option<String>,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let target = match target {
        "main" => LandTarget::Main,
        "pr" => LandTarget::Pr,
        _ => {
            return Err(Fault::new(
                400,
                "bad_landing_target",
                "target must be main or pr",
            ))
        }
    };
    let outcome = wsx_core::workstream::land::land(
        &store,
        &scope.store,
        &scope.path,
        proposal,
        target,
        pr_url,
        now,
    )
    .map_err(|error| Fault::new(409, "proposal_refused", format!("{error:#}")))?;
    let after = wsx_core::workstream::land::after_landed(
        &store,
        &scope.store,
        &scope.name,
        &scope.path,
        &outcome.proposal,
        now,
    );
    for note in &after.notes {
        eprintln!("wsx web: {note}");
    }
    let state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        None,
        Some(proposal),
    )
}

pub fn review(
    app: &App,
    scope: &Scope,
    proposal: u64,
    level: u8,
    accepted: bool,
    view: Option<u64>,
    view_companion: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let _lock = lock(scope)?;
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    let reviewed = state
        .review_proposal(proposal, level, accepted, now)
        .map_err(|error| Fault::new(409, "proposal_refused", format!("{error:#}")))?;
    let closed_ws = (reviewed.state == ProposalState::Closed).then_some(reviewed.workstream);
    save(&store, &mut state, now)?;
    drop(_lock);
    if let Some(ws) = closed_ws {
        if let Err(error) =
            wsx_core::workstream::land::cleanup_worktree(&store, &scope.store, &scope.path, ws, now)
        {
            eprintln!("wsx web: worktree cleanup: {error:#}");
        }
    }
    action(
        app,
        scope,
        state,
        view,
        view_companion,
        None,
        None,
        Some(proposal),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn project_summary_projects_active_title_open_proposals_queue_and_last_preview() {
        let value = json!({
            "project_id": "scratch-4ca27e4f",
            "name": "scratch",
            "messages": [
                {"id": 1, "conversation": {"kind": "front"}, "author": {"kind": "owner"},
                 "body": "old", "created_ms": 10, "kind": "chat", "state": "answered"},
                {"id": 2, "conversation": {"kind": "workstream", "id": 1},
                 "author": {"kind": "worker", "workstream": 1},
                 "body": "  first line\nsecond line", "created_ms": 20,
                 "kind": "worker_reply", "state": "answered"}
            ],
            "workstreams": [{
                "id": 1, "title": "Polish chat", "state": "active",
                "privacy": "public", "agent": {"adapter": "claude", "model": "sonnet"},
                "created_ms": 1, "updated_ms": 30
            }],
            "items": [
                {"id": 3, "title": "backlog", "source": "owner",
                 "placement": {"kind": "backlog"}, "created_ms": 1, "updated_ms": 1},
                {"id": 4, "title": "done", "source": "owner",
                 "placement": {"kind": "done"}, "created_ms": 1, "updated_ms": 1}
            ],
            "proposals": [
                {"id": 1, "workstream": 1, "batch": 1, "title": "ready",
                 "state": "ready", "created_ms": 1, "updated_ms": 1},
                {"id": 2, "workstream": 1, "batch": 2, "title": "review",
                 "state": "pending_review", "created_ms": 1, "updated_ms": 1},
                {"id": 3, "workstream": 1, "batch": 3, "title": "landed",
                 "state": "landed", "created_ms": 1, "updated_ms": 1}
            ],
            "active": 1,
            "next_id": 10,
            "next_proposal_id": 10,
            "settings": {
                "context_limits": {"soft_cap": 500000, "hard_cap": 800000,
                    "soft_window_frac": [3, 5], "hard_window_frac": [4, 5], "output_reserve": 32000},
                "default_agent": {"adapter": "claude", "model": "opus", "effort": "high", "level": 1}
            }
        });
        let state: ProjectState = serde_json::from_value(value).unwrap();
        let scope = Scope {
            project: 7,
            name: "scratch".into(),
            store: "scratch-4ca27e4f".into(),
            path: PathBuf::from("/tmp/scratch"),
        };
        let summary = project_summary(&scope, &state, true);
        assert_eq!(summary.project, 7);
        assert_eq!(summary.workstreams, 1);
        assert_eq!(summary.active, Some(1));
        assert_eq!(summary.active_title.as_deref(), Some("Polish chat"));
        assert_eq!(summary.queue, 1);
        assert_eq!(summary.proposals, 2);
        assert_eq!(summary.last_at_ms, 20);
        let last = summary.last_message.unwrap();
        assert_eq!(last.body, "first line");
        assert_eq!(last.created_ms, 20);
        assert_eq!(last.author["kind"], "worker");
        assert_eq!(
            preview_line(&format!("{}\nsecond", "x".repeat(200)))
                .chars()
                .count(),
            160
        );
    }

    #[test]
    fn project_summary_preview_and_last_activity_skip_background_events() {
        let value = json!({
            "project_id": "scratch-4ca27e4f",
            "name": "scratch",
            "messages": [
                {"id": 1, "conversation": {"kind": "front"}, "author": {"kind": "owner"},
                 "body": "please fix docs", "created_ms": 10, "kind": "chat", "state": "answered"},
                {"id": 2, "conversation": {"kind": "front"},
                 "author": {"kind": "peer", "label": "events"},
                 "body": "background event", "created_ms": 50, "kind": "chat", "state": "answered"}
            ],
            "next_id": 10,
            "next_proposal_id": 10,
            "settings": {
                "context_limits": {"soft_cap": 500000, "hard_cap": 800000,
                    "soft_window_frac": [3, 5], "hard_window_frac": [4, 5], "output_reserve": 32000},
                "default_agent": {"adapter": "claude", "model": "opus", "effort": "high", "level": 1}
            }
        });
        let state: ProjectState = serde_json::from_value(value).unwrap();
        let scope = Scope {
            project: 7,
            name: "scratch".into(),
            store: "scratch-4ca27e4f".into(),
            path: PathBuf::from("/tmp/scratch"),
        };
        let summary = project_summary(&scope, &state, true);
        assert_eq!(summary.last_at_ms, 50);
        let last = summary.last_message.unwrap();
        assert_eq!(last.body, "please fix docs");
        assert_eq!(last.created_ms, 10);
        assert_eq!(last.author["kind"], "owner");
    }

    #[test]
    fn skill_description_prefers_frontmatter_then_first_line() {
        assert_eq!(
            skill_description("---\nname: vet\ndescription: Review a diff.\n---\nBody"),
            "Review a diff."
        );
        assert_eq!(
            skill_description("# Vet\n\nCheck the diff carefully."),
            "Vet"
        );
        assert_eq!(
            skill_description("---\nname: x\n---\nReal first line"),
            "Real first line"
        );
    }

    #[test]
    fn model_presets_include_opencode_go_deepseek_v4_1_flash() {
        let models = models();
        let preset = models
            .presets
            .iter()
            .find(|option| option.model == "opencode-go/deepseek-v4.1-flash")
            .expect("OpenCode Go DeepSeek preset");
        assert_eq!(preset.adapter, "opencode");
        assert_eq!(preset.label, "DeepSeek V4.1 Flash 1214");
    }

    #[test]
    fn truncate_chars_keeps_short_text_and_bounds_long_text() {
        assert_eq!(truncate_chars("hello", 10), "hello");
        let long = truncate_chars("abcdef", 3);
        assert_eq!(long, "abc…");
    }
}
