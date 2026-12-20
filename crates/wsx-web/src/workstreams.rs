//! Unified workstream web API: one project state read and the coordinator actions the unified
//! Front/Workstreams/Backlog/Proposal screens use. The store is the only state owner.

use crate::chat::{self, Fault, Outcome};
use crate::site::Access;
use crate::App;
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;
use wsx_core::workstream::coordinator::LandTarget;
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{ProjectState, Store, ThreadKey};

const MAX_TEXT: usize = 60 * 1024;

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
            store: wsx_core::task::store::project_id(&project.name, &project.path),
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

fn state_json(state: &ProjectState) -> Outcome<Value> {
    serde_json::to_value(state)
        .map_err(|error| Fault::new(500, "workstream_store", error.to_string()))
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

pub fn overview(scope: &Scope) -> Outcome<WorkstreamStateReply> {
    let state = load(scope)?;
    let state = match state {
        Some(state) => state,
        None => ProjectState::new(scope.store.clone(), scope.name.clone()),
    };
    Ok(WorkstreamStateReply {
        project: scope.project,
        name: scope.name.clone(),
        project_id: scope.store.clone(),
        state: state_json(&state)?,
    })
}

fn action(
    scope: &Scope,
    state: ProjectState,
    message: Option<u64>,
    item: Option<u64>,
    proposal: Option<u64>,
) -> Outcome<WorkstreamActionReply> {
    Ok(WorkstreamActionReply {
        project: scope.project,
        project_id: scope.store.clone(),
        state: state_json(&state)?,
        message,
        item,
        proposal,
    })
}

pub fn say(
    scope: &Scope,
    text: &str,
    workstream: Option<u64>,
    reply_to: Option<u64>,
    thread: Option<ThreadKey>,
    tags: Vec<String>,
    files: Vec<String>,
) -> Outcome<WorkstreamActionReply> {
    let text = check_text(text)?;
    let store = store()?;
    let now = now_ms();
    let mut state =
        load(scope)?.unwrap_or_else(|| ProjectState::new(scope.store.clone(), scope.name.clone()));
    let (message, item) = if let Some(workstream) = workstream {
        let (message, item) = state
            .owner_message_workstream(workstream, text, reply_to, thread, tags, files, now)
            .map_err(|error| Fault::new(409, "workstream_refused", format!("{error:#}")))?;
        (message, Some(item))
    } else {
        (state.owner_message_front(text, reply_to, thread, now), None)
    };
    save(&store, &mut state, now)?;
    action(scope, state, Some(message), item, None)
}

pub fn route_item(scope: &Scope, item: u64, workstream: u64) -> Outcome<WorkstreamActionReply> {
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
    action(scope, state, None, Some(item), None)
}

pub fn backlog_item(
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
    action(scope, state, None, Some(item), None)
}

pub fn pin_item(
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
    action(scope, state, None, Some(item), None)
}

pub fn land(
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
    action(scope, state, None, None, Some(proposal))
}

pub fn review(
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
    action(scope, state, None, None, Some(proposal))
}
