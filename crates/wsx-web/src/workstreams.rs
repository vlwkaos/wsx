//! Unified workstream web API: project summaries, one project state read and the coordinator
//! actions the unified Front/Workstreams/Backlog/Proposal screens use. The store is the only state
//! owner.

use crate::chat::{self, Attachment, Fault, Outcome};
use crate::site::Access;
use crate::App;
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;
use wsx_core::workstream::coordinator::LandTarget;
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{ItemPlacement, ProjectState, ProposalState, Store, ThreadKey};

const MAX_TEXT: usize = 60 * 1024;
const MAX_ATTACHMENTS: usize = 16;

/// A granted project and its unified workstream store.
pub struct Scope {
    pub project: u64,
    pub name: String,
    pub store: String,
}

pub fn scopes(snapshot: &wsx_core::runtime::Snapshot, access: &Access) -> Vec<Scope> {
    chat::projects(snapshot, access)
        .into_iter()
        .map(|project| Scope {
            project: project.id.0,
            name: project.name.clone(),
            store: wsx_core::workspace::project_id(&project.name, &project.path),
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
    #[ts(type = "unknown")]
    pub state: Value,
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
}

/// Every granted project's Home row, without sending each project's whole store to the page.
#[derive(Clone, Serialize, TS)]
pub struct WorkstreamProjectsReply {
    pub projects: Vec<WorkstreamProjectSummary>,
}

/// One row of Home: the project's state at a glance.
#[derive(Clone, Serialize, TS)]
pub struct WorkstreamProjectSummary {
    pub project: u64,
    pub name: String,
    pub project_id: String,
    pub workstreams: usize,
    pub active: Option<u64>,
    pub active_title: Option<String>,
    pub queue: usize,
    /// Proposals that wait for an owner action (ready to land or pending review).
    pub proposals: usize,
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

fn save(store: &Store, state: &mut ProjectState, now: u64) -> Outcome<()> {
    store.save(state, now).map_err(internal)
}

fn state_json(app: &App, state: &ProjectState) -> Outcome<Value> {
    let mut value = serde_json::to_value(state)
        .map_err(|error| Fault::new(500, "workstream_store", error.to_string()))?;
    // Messages store attachment hashes; the web contract wants the media entries to draw them.
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        for message in messages {
            let Some(hashes) = message.get("attachments").and_then(Value::as_array) else {
                continue;
            };
            let files: Vec<Attachment> = hashes
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|hash| app.media.by_hash(hash))
                .map(Attachment::from)
                .collect();
            message["attachments"] = serde_json::to_value(files)
                .map_err(|error| Fault::new(500, "workstream_store", error.to_string()))?;
        }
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

fn project_summary(project: &Scope, state: &ProjectState) -> WorkstreamProjectSummary {
    let last = state
        .messages
        .iter()
        .max_by_key(|message| message.created_ms);
    let active = state.active.and_then(|id| state.workstream(id));
    let last_at_ms = last
        .map(|message| message.created_ms)
        .or_else(|| active.map(|ws| ws.updated_ms))
        .unwrap_or(0);
    WorkstreamProjectSummary {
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
        let state = load(&project)?
            .unwrap_or_else(|| ProjectState::new(project.store.clone(), project.name.clone()));
        summaries.push(project_summary(&project, &state));
    }
    // Chat-like Home order: newest activity first, then by name.
    summaries.sort_by(|a, b| {
        b.last_at_ms
            .cmp(&a.last_at_ms)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(summaries)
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

pub fn overview(app: &App, scope: &Scope) -> Outcome<WorkstreamStateReply> {
    let state = load(scope)?;
    let state = match state {
        Some(state) => state,
        None => ProjectState::new(scope.store.clone(), scope.name.clone()),
    };
    Ok(WorkstreamStateReply {
        project: scope.project,
        name: scope.name.clone(),
        project_id: scope.store.clone(),
        state: state_json(app, &state)?,
    })
}

fn action(
    app: &App,
    scope: &Scope,
    state: ProjectState,
    message: Option<u64>,
    item: Option<u64>,
    proposal: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    Ok(WorkstreamActionReply {
        project: scope.project,
        project_id: scope.store.clone(),
        state: state_json(app, &state)?,
        message,
        item,
        proposal,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn say(
    app: &App,
    scope: &Scope,
    text: &str,
    workstream: Option<u64>,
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
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let (message_id, item) = if let Some(workstream) = workstream {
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
    action(app, scope, state, Some(message_id), item, None)
}

pub fn route_item(
    app: &App,
    scope: &Scope,
    item: u64,
    workstream: u64,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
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
    action(app, scope, state, None, Some(item), None)
}

pub fn backlog_item(
    app: &App,
    scope: &Scope,
    item: u64,
    group: Option<String>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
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
    action(app, scope, state, None, Some(item), None)
}

pub fn pin_item(
    app: &App,
    scope: &Scope,
    item: u64,
    pinned: bool,
    priority: Option<i32>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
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
    action(app, scope, state, None, Some(item), None)
}

pub fn land(
    app: &App,
    scope: &Scope,
    proposal: u64,
    target: &str,
    pr_url: Option<String>,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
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
    state
        .land_proposal(proposal, target, pr_url, now)
        .map_err(|error| Fault::new(409, "proposal_refused", format!("{error:#}")))?;
    save(&store, &mut state, now)?;
    action(app, scope, state, None, None, Some(proposal))
}

pub fn review(
    app: &App,
    scope: &Scope,
    proposal: u64,
    level: u8,
    accepted: bool,
) -> Outcome<WorkstreamActionReply> {
    let store = store()?;
    let now = now_ms();
    let mut state = load(scope)?.ok_or_else(|| {
        Fault::new(
            409,
            "workstream_store",
            "no workstream state for the project",
        )
    })?;
    state
        .review_proposal(proposal, level, accepted, now)
        .map_err(|error| Fault::new(409, "proposal_refused", format!("{error:#}")))?;
    save(&store, &mut state, now)?;
    action(app, scope, state, None, None, Some(proposal))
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
        };
        let summary = project_summary(&scope, &state);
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
}
