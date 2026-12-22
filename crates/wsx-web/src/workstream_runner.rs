//! Background host for unified workstreams: when the web server is running, pending Front
//! messages get a lead turn and queued workstream items get a worker batch without waiting for
//! a CLI command. One process per project runs at a time, serialized by the state file stamp.

use crate::App;
use std::{
    collections::HashMap,
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime},
};
use wsx_core::workstream::{
    Author, Conversation, ItemPlacement, ItemSource, MessageState, ProjectState, Store,
    WorkstreamState,
};

const SCAN: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostJob {
    Lead,
    LeadCompanion(u64),
    Maintain,
    Run(Option<u64>),
}

impl HostJob {
    fn args(self, project: &str) -> Vec<String> {
        let mut args = vec![
            "workstream".to_string(),
            match self {
                Self::Lead | Self::LeadCompanion(_) => "lead".to_string(),
                Self::Maintain => "maintain".to_string(),
                Self::Run(_) => "run".to_string(),
            },
            "--project".to_string(),
            project.to_string(),
            "--json".to_string(),
        ];
        if let Self::LeadCompanion(id) = self {
            args.push("--companion".to_string());
            args.push(id.to_string());
        }
        if let Self::Run(_) = self {
            args.push("--skip-migrated".to_string());
        }
        if let Self::Run(Some(batch)) = self {
            args.push("--batch".to_string());
            args.push(batch.to_string());
        }
        args
    }
}

fn companion_pending(state: &ProjectState) -> Option<u64> {
    let mut pending: Vec<&wsx_core::workstream::Companion> = state
        .companions
        .iter()
        .filter(|c| {
            c.context
                .wait
                .as_ref()
                .is_none_or(|w| w.until_ms <= wsx_core::workstream::migrate::now_ms())
                && state.messages.iter().any(|m| {
                    m.conversation == Conversation::Companion(c.id)
                        && matches!(m.author, Author::Owner | Author::Peer { .. })
                        && matches!(m.state, MessageState::Queued | MessageState::Delivered)
                })
        })
        .collect();
    pending.sort_by_key(|c| c.updated_ms);
    pending.first().map(|c| c.id)
}

fn front_pending(state: &ProjectState) -> bool {
    state.messages.iter().any(|message| {
        message.conversation == Conversation::Front
            && matches!(message.author, Author::Owner | Author::Peer { .. })
            && matches!(
                message.state,
                MessageState::Queued | MessageState::Delivered
            )
    })
}

/// What the project's next automatic host action should be. A pending Front message runs the
/// lead; otherwise a running batch is resumed or the next non-migrated queued item is dispatched.
/// Legacy migrated open tasks stay visible in the queue but do not start by themselves. A
/// persisted account wait (`ContextWait`) pauses the affected work until its reset time.
/// Whether queued work must wait for load: the machine's lanes are full by the load
/// budget and the next item is neither pinned (explicit elevation) nor starvation-aged.
/// The pinned/aged check uses the same item the scheduler would choose.
fn lane_blocked(
    state: &ProjectState,
    gate: &wsx_core::model::workspace::TurnGate,
    now_ms: u64,
) -> bool {
    let (load, cores) = wsx_core::workstream::lanes::sample_load();
    let budget = wsx_core::workstream::lanes::lane_budget(state, gate, load, cores, now_ms);
    let alive = state
        .active_ids()
        .iter()
        .filter(|id| {
            state
                .workstream(**id)
                .is_some_and(|ws| ws.state == WorkstreamState::Active)
        })
        .count();
    if alive < budget {
        return false;
    }
    let focus = state
        .focus
        .and_then(|id| state.workstreams.iter().find(|w| w.id == id));
    match wsx_core::workstream::scheduler::next_item_without_migrated(state, focus, now_ms) {
        Some(item) => {
            !(item.pinned
                || now_ms.saturating_sub(item.created_ms) >= gate.wait_secs.saturating_mul(1000))
        }
        None => false,
    }
}

fn next_job(
    state: &ProjectState,
    now_ms: u64,
    gate: &wsx_core::model::workspace::TurnGate,
) -> Option<HostJob> {
    if wsx_core::project_ops::project_stopped(&state.project_id) {
        return None;
    }
    let front_pending = front_pending(state);
    let front_waiting = front_pending
        && state
            .front_context
            .wait
            .as_ref()
            .is_some_and(|wait| wait.until_ms > now_ms);
    if front_pending && !front_waiting {
        return Some(HostJob::Lead);
    }
    if let Some(id) = companion_pending(state) {
        return Some(HostJob::LeadCompanion(id));
    }
    for id in state.active_ids() {
        let Some(active) = state.workstream(id) else {
            continue;
        };
        if active.state != WorkstreamState::Active {
            continue;
        }
        if let Some(batch) = active.batches.iter().rev().find(|batch| !batch.done) {
            if active
                .context
                .wait
                .as_ref()
                .is_some_and(|wait| wait.until_ms > now_ms)
            {
                continue;
            }
            return Some(HostJob::Run(Some(batch.id)));
        }
    }
    let live_item = state.items.iter().any(|item| {
        !matches!(item.source, ItemSource::Migrated)
            && matches!(
                item.placement,
                ItemPlacement::Backlog { .. } | ItemPlacement::Queued { .. }
            )
    });
    if live_item && !lane_blocked(state, gate, now_ms) {
        return Some(HostJob::Run(None));
    }
    // ^ Nothing to run: sweep finished worktrees so idle projects still clean up.
    state
        .workstreams
        .iter()
        .any(|ws| {
            ws.worktree.is_some()
                && wsx_core::workstream::land::worktree_cleanup_candidate(state, ws)
        })
        .then_some(HostJob::Maintain)
}

/// The earliest persisted account wait that will need a rescan when it expires.
fn earliest_wake(
    state: &ProjectState,
    now_ms: u64,
    gate: &wsx_core::model::workspace::TurnGate,
) -> Option<u64> {
    let mut waits = Vec::new();
    if front_pending(state) {
        if let Some(wait) = &state.front_context.wait {
            if wait.until_ms > now_ms {
                waits.push(wait.until_ms);
            }
        }
    }
    for id in state.active_ids() {
        let Some(active) = state.workstream(id) else {
            continue;
        };
        if active.state == WorkstreamState::Active && active.batches.iter().any(|batch| !batch.done)
        {
            if let Some(wait) = &active.context.wait {
                if wait.until_ms > now_ms {
                    waits.push(wait.until_ms);
                }
            }
        }
    }
    if lane_blocked(state, gate, now_ms) {
        waits.push(now_ms.saturating_add(gate.poll_secs.saturating_mul(1000).max(1000)));
    }
    waits.into_iter().min()
}

fn state_stamp(path: &Path) -> std::io::Result<(SystemTime, u64)> {
    let metadata = std::fs::metadata(path)?;
    Ok((metadata.modified()?, metadata.len()))
}

pub fn spawn(app: Arc<App>) {
    thread::Builder::new()
        .name("wsx-web-workstreams".into())
        .spawn(move || observe(app))
        .expect("spawn workstream host");
}

fn observe(app: Arc<App>) {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("wsx web: workstream host has no executable: {error}");
            return;
        }
    };
    let mut stamps: HashMap<String, (SystemTime, u64)> = HashMap::new();
    let mut running: HashMap<String, Child> = HashMap::new();
    let mut wakes: HashMap<String, u64> = HashMap::new();
    let mut reported_store_error = false;
    let mut next_scan = Instant::now();
    loop {
        let finished: Vec<(String, bool)> = running
            .iter_mut()
            .filter_map(|(id, child)| match child.try_wait() {
                Ok(Some(status)) => Some((id.clone(), status.success())),
                Ok(None) => None,
                Err(error) => {
                    eprintln!("wsx web: workstream host for {id} wait failed: {error}");
                    Some((id.clone(), false))
                }
            })
            .collect();
        let mut rescan = false;
        for (id, success) in finished {
            running.remove(&id);
            if success {
                // A successful turn may have queued the next step; rescan this project now.
                stamps.remove(&id);
                rescan = true;
            }
        }
        let now_ms = wsx_core::workstream::migrate::now_ms();
        let due: Vec<String> = wakes
            .iter()
            .filter(|(_, until)| **until <= now_ms)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            wakes.remove(&id);
            stamps.remove(&id);
            rescan = true;
        }
        if rescan {
            next_scan = Instant::now();
        }

        if Instant::now() >= next_scan {
            next_scan = Instant::now() + SCAN;
            let store = match Store::open_existing(wsx_core::folders::state_dir()) {
                Ok(store) => {
                    reported_store_error = false;
                    store
                }
                Err(error) => {
                    if !reported_store_error {
                        eprintln!("wsx web: workstream store is not ready: {error:#}");
                        reported_store_error = true;
                    }
                    thread::sleep(SCAN);
                    continue;
                }
            };
            if let Ok(snapshot) = crate::chat::snapshot(&app.client) {
                let scopes = crate::workstreams::scopes(&snapshot, &app.site.access);
                for scope in scopes {
                    if running.contains_key(&scope.store) {
                        continue;
                    }
                    let Ok(path) = store.project_path(&scope.store) else {
                        continue;
                    };
                    let stamp = match state_stamp(&path) {
                        Ok(stamp) => stamp,
                        Err(_) => {
                            stamps.remove(&scope.store);
                            continue;
                        }
                    };
                    if stamps.get(&scope.store) == Some(&stamp) {
                        continue;
                    }
                    stamps.insert(scope.store.clone(), stamp);
                    let Ok(Some(state)) = store.load(&scope.store) else {
                        continue;
                    };
                    let now_ms = wsx_core::workstream::migrate::now_ms();
                    let gate = wsx_core::workstream::lanes::owner_gate(
                        &state,
                        wsx_core::config::project::load_project_config(&scope.path)
                            .tasks
                            .turns,
                    );
                    match earliest_wake(&state, now_ms, &gate) {
                        Some(until) => {
                            wakes.insert(scope.store.clone(), until);
                        }
                        None => {
                            wakes.remove(&scope.store);
                        }
                    }
                    let Some(job) = next_job(&state, now_ms, &gate) else {
                        continue;
                    };
                    let args = job.args(&scope.name);
                    let mut command = Command::new(&exe);
                    command
                        .args(&args)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::inherit());
                    match command.spawn() {
                        Ok(child) => {
                            running.insert(scope.store.clone(), child);
                        }
                        Err(error) => {
                            eprintln!(
                                "wsx web: cannot start workstream host for {}: {error}",
                                scope.name
                            );
                        }
                    }
                }
            }
        }
        thread::sleep(SCAN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wsx_core::workstream::{default_agent, Privacy};

    fn state_with_workstream() -> (ProjectState, u64) {
        let mut state = ProjectState::new("p", "Project");
        let id = state.create_workstream("Chat", "Goal", default_agent(), Privacy::Public, 1);
        (state, id)
    }

    #[test]
    fn queued_front_message_runs_lead_before_work() {
        let (mut state, id) = state_with_workstream();
        state.owner_message_front("hello", None, None, 2);
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            Some(HostJob::Lead)
        );
        assert_eq!(
            HostJob::Lead.args("demo"),
            vec!["workstream", "lead", "--project", "demo", "--json"]
        );
        let _ = id;
    }

    #[test]
    fn running_batch_is_resumed_and_queued_items_dispatch_a_worker() {
        let (mut state, id) = state_with_workstream();
        state
            .owner_message_workstream(id, "work", None, None, vec![], vec![], 2)
            .unwrap();
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            Some(HostJob::Run(None))
        );
        assert_eq!(
            HostJob::Run(None).args("demo"),
            vec![
                "workstream",
                "run",
                "--project",
                "demo",
                "--json",
                "--skip-migrated"
            ]
        );
        let (outcome, _) = state.dispatch_batch(3);
        let batch = match outcome {
            wsx_core::workstream::DispatchOutcome::Started { batch, .. } => batch,
            other => panic!("expected started, got {other:?}"),
        };
        assert_eq!(
            next_job(&state, 3, &wsx_core::model::workspace::TurnGate::default()),
            Some(HostJob::Run(Some(batch)))
        );
        let args = HostJob::Run(Some(batch)).args("demo");
        assert_eq!(
            args,
            vec![
                "workstream",
                "run",
                "--project",
                "demo",
                "--json",
                "--skip-migrated",
                "--batch",
                &batch.to_string()
            ]
        );
    }

    #[test]
    fn migrated_legacy_tasks_stay_in_the_queue_without_auto_running() {
        let (mut state, id) = state_with_workstream();
        state
            .owner_message_workstream(id, "old", None, None, vec![], vec![], 2)
            .unwrap();
        let item = state.items.last_mut().unwrap();
        item.source = ItemSource::Migrated;
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            None
        );
    }
    #[test]
    fn companion_message_runs_its_lead_before_worker_queue() {
        let (mut state, _id) = state_with_workstream();
        let companion = state.create_companion(
            "Epic",
            "Big topic",
            wsx_core::workstream::default_agent(),
            1,
        );
        state
            .owner_message_companion(companion, "talk", None, 2)
            .unwrap();
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            Some(HostJob::LeadCompanion(companion))
        );
        assert_eq!(
            HostJob::LeadCompanion(companion).args("demo"),
            vec![
                "workstream",
                "lead",
                "--project",
                "demo",
                "--json",
                "--companion",
                &companion.to_string()
            ]
        );
    }

    #[test]
    fn maintain_runs_when_only_finished_worktrees_remain() {
        let (mut state, id) = state_with_workstream();
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            None
        );
        let ws = state.workstream_mut(id).unwrap();
        ws.worktree = Some(std::path::PathBuf::from("/tmp/scratch-ws"));
        assert_eq!(
            next_job(&state, 0, &wsx_core::model::workspace::TurnGate::default()),
            Some(HostJob::Maintain)
        );
    }

    #[test]
    fn account_wait_pauses_work_until_its_reset_time() {
        let (mut state, _id) = state_with_workstream();
        state.owner_message_front("hello", None, None, 2);
        state.front_context.wait = Some(wsx_core::workstream::ContextWait {
            until_ms: 10_000,
            reason: "limit".into(),
        });
        assert_eq!(
            next_job(
                &state,
                5_000,
                &wsx_core::model::workspace::TurnGate::default()
            ),
            None
        );
        assert_eq!(
            earliest_wake(
                &state,
                5_000,
                &wsx_core::model::workspace::TurnGate::default()
            ),
            Some(10_000)
        );
        assert_eq!(
            next_job(
                &state,
                10_000,
                &wsx_core::model::workspace::TurnGate::default()
            ),
            Some(HostJob::Lead)
        );
        assert_eq!(
            earliest_wake(
                &state,
                10_000,
                &wsx_core::model::workspace::TurnGate::default()
            ),
            None
        );
    }
}
