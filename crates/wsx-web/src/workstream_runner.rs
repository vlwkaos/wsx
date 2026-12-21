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
    Run(Option<u64>),
}

impl HostJob {
    fn args(self, project: &str) -> Vec<String> {
        let mut args = vec![
            "workstream".to_string(),
            match self {
                Self::Lead => "lead".to_string(),
                Self::Run(_) => "run".to_string(),
            },
            "--project".to_string(),
            project.to_string(),
            "--json".to_string(),
        ];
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

/// What the project's next automatic host action should be. A pending Front message runs the
/// lead; otherwise a running batch is resumed or the next non-migrated queued item is dispatched.
/// Legacy migrated open tasks stay visible in the queue but do not start by themselves.
fn next_job(state: &ProjectState) -> Option<HostJob> {
    let front_pending = state.messages.iter().any(|message| {
        message.conversation == Conversation::Front
            && message.author == Author::Owner
            && matches!(
                message.state,
                MessageState::Queued | MessageState::Delivered
            )
    });
    if front_pending {
        return Some(HostJob::Lead);
    }
    if let Some(active) = state.active.and_then(|id| state.workstream(id)) {
        if active.state == WorkstreamState::Active {
            return active
                .batches
                .iter()
                .rev()
                .find(|batch| !batch.done)
                .map(|batch| HostJob::Run(Some(batch.id)));
        }
    }
    let live_item = state.items.iter().any(|item| {
        !matches!(item.source, ItemSource::Migrated)
            && matches!(
                item.placement,
                ItemPlacement::Backlog { .. } | ItemPlacement::Queued { .. }
            )
    });
    live_item.then_some(HostJob::Run(None))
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
                    let Some(job) = next_job(&state) else {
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
        assert_eq!(next_job(&state), Some(HostJob::Lead));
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
        assert_eq!(next_job(&state), Some(HostJob::Run(None)));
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
        assert_eq!(next_job(&state), Some(HostJob::Run(Some(batch))));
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
        assert_eq!(next_job(&state), None);
    }
}
