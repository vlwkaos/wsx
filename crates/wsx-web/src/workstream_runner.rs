//! Background host for unified workstreams: when the web server is running, pending Front and
//! epic messages get a lead turn and queued workstream items get a worker batch without waiting
//! for a CLI command. Each turn is its own process: the Front answers while chats work, and up
//! to `settings.lanes` chats work at once. Every process edits the state under the store lock
//! (`Store::update`) and holds its turn's lease (`Store::try_lease`). A stop or a model switch
//! ends the turn it concerns (`end_job`).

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
    AgentSpec, Author, Conversation, ItemPlacement, ItemSource, MessageState, ProjectState, Store,
    WorkstreamState,
};

const SCAN: Duration = Duration::from_millis(300);

/// One host process the runner started: what it does, and the agent its conversation ran on
/// when it started (a switch since then stops it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum HostJob {
    Lead,
    LeadCompanion(u64),
    Maintain,
    Run(u64),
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
        if let Self::Run(batch) = self {
            args.push("--skip-migrated".to_string());
            args.push("--batch".to_string());
            args.push(batch.to_string());
        }
        args
    }

    /// The conversation whose agent this job runs, and so whose switch stops it.
    fn conversation(self, state: &ProjectState) -> Option<Conversation> {
        match self {
            Self::Lead => Some(Conversation::Front),
            Self::LeadCompanion(id) => Some(Conversation::Companion(id)),
            Self::Maintain => None,
            Self::Run(batch) => state
                .workstreams
                .iter()
                .find(|ws| ws.batches.iter().any(|b| b.id == batch))
                .map(|ws| Conversation::Workstream(ws.id)),
        }
    }

    /// The turn's lease (`Store::try_lease`) its host holds.
    fn lease(self) -> Option<String> {
        match self {
            Self::Lead => Some("front".into()),
            Self::LeadCompanion(id) => Some(format!("epic-{id}")),
            Self::Maintain => None,
            Self::Run(batch) => Some(format!("batch-{batch}")),
        }
    }

    /// What the owner reads when wsx stops this job: "the answer" or "this run".
    fn what(self) -> &'static str {
        match self {
            Self::Lead | Self::LeadCompanion(_) => "the answer in progress",
            Self::Maintain => "the cleanup",
            Self::Run(_) => "this run",
        }
    }
}

struct Running {
    job: HostJob,
    child: Child,
    conversation: Option<Conversation>,
    agent: Option<AgentSpec>,
}

fn pending_in(state: &ProjectState, conversation: Conversation) -> bool {
    state.messages.iter().any(|m| {
        m.conversation == conversation
            && matches!(m.author, Author::Owner | Author::Peer { .. })
            && matches!(m.state, MessageState::Queued | MessageState::Delivered)
    })
}

fn waiting(wait: Option<&wsx_core::workstream::ContextWait>, now_ms: u64) -> bool {
    wait.is_some_and(|wait| wait.until_ms > now_ms)
}

fn front_pending(state: &ProjectState) -> bool {
    pending_in(state, Conversation::Front)
}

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

/// Every host job the project needs now that does not already run (`busy`): the Front and
/// each epic with a waiting message answer at once, beside every open batch, each in its own
/// process, so the Front answers while chats work and up to `settings.lanes` chats work at
/// once. A persisted account wait (`ContextWait`) pauses only its own conversation. `dispatch`:
/// queued work may start a new batch (the runner dispatches it under the store lock).
/// Legacy migrated items stay in the queue and start nothing by themselves.
struct Plan {
    jobs: Vec<HostJob>,
    dispatch: bool,
}

fn plan(
    state: &ProjectState,
    now_ms: u64,
    gate: &wsx_core::model::workspace::TurnGate,
    busy: &[HostJob],
) -> Plan {
    let mut jobs = Vec::new();
    if wsx_core::project_ops::project_stopped(&state.project_id) {
        return Plan {
            jobs,
            dispatch: false,
        };
    }
    // ^ A conversation that waits on its account still gets its host when a stand-in can
    // answer meanwhile (`roles::stand_in`); the host answers with it.
    // ^ The owner's config is read once, and only when a conversation waits.
    let config = std::cell::OnceCell::new();
    let answers = |wait: Option<&wsx_core::workstream::ContextWait>, agent: &AgentSpec| {
        !waiting(wait, now_ms)
            || config
                .get_or_init(|| {
                    wsx_core::config::global::GlobalConfig::load()
                        .map(|(config, _)| config)
                        .ok()
                })
                .as_ref()
                .is_some_and(|config| {
                    wsx_core::workstream::roles::stand_in_in(config, agent, now_ms).is_some()
                })
    };
    if front_pending(state) && answers(state.front_context.wait.as_ref(), &state.settings.default_agent) {
        jobs.push(HostJob::Lead);
    }
    for companion in &state.companions {
        if pending_in(state, Conversation::Companion(companion.id))
            && answers(companion.context.wait.as_ref(), &companion.agent)
        {
            jobs.push(HostJob::LeadCompanion(companion.id));
        }
    }
    for id in state.active_ids() {
        let Some(active) = state.workstream(id) else {
            continue;
        };
        if active.state != WorkstreamState::Active || waiting(active.context.wait.as_ref(), now_ms)
        {
            continue;
        }
        if let Some(batch) = active.batches.iter().rev().find(|batch| !batch.done) {
            jobs.push(HostJob::Run(batch.id));
        }
    }
    jobs.retain(|job| !busy.contains(job));
    let live_item = state.items.iter().any(|item| {
        !matches!(item.source, ItemSource::Migrated)
            && matches!(
                item.placement,
                ItemPlacement::Backlog { .. } | ItemPlacement::Queued { .. }
            )
    });
    let dispatch = live_item && !lane_blocked(state, gate, now_ms);
    // ^ Nothing else runs or starts: sweep finished worktrees so idle projects still clean up.
    if jobs.is_empty()
        && busy.is_empty()
        && !dispatch
        && state.workstreams.iter().any(|ws| {
            ws.worktree.is_some()
                && wsx_core::workstream::land::worktree_cleanup_candidate(state, ws)
        })
    {
        jobs.push(HostJob::Maintain);
    }
    Plan { jobs, dispatch }
}

/// Start queued work: as many new batches as the lanes allow, chosen and recorded under the
/// store lock so no other writer starts the same item. Returns the new batches.
fn dispatch(store: &Store, scope: &crate::workstreams::Scope, now_ms: u64) -> Vec<u64> {
    let gate_of = |state: &ProjectState| {
        wsx_core::workstream::lanes::owner_gate(
            state,
            wsx_core::config::project::load_project_config(&scope.path)
                .tasks
                .turns,
        )
    };
    let started = store.update(&scope.store, now_ms, |state| {
        let mut started = Vec::new();
        for _ in 0..wsx_core::workstream::MAX_LANES {
            let gate = gate_of(state);
            let (load, cores) = wsx_core::workstream::lanes::sample_load();
            let budget =
                wsx_core::workstream::lanes::lane_budget(state, &gate, load, cores, now_ms);
            match state.dispatch_batch_excluding_migrated_with_limit(
                now_ms,
                budget,
                gate.max,
                gate.wait_secs.saturating_mul(1000),
            ) {
                (wsx_core::workstream::DispatchOutcome::Started { batch, .. }, _) => {
                    started.push(batch)
                }
                _ => break,
            }
        }
        Ok(started)
    });
    match started {
        Ok(started) => started,
        Err(error) => {
            eprintln!("wsx web: cannot start queued work for {}: {error:#}", scope.name);
            Vec::new()
        }
    }
}

/// The earliest persisted account wait that will need a rescan when it expires.
fn earliest_wake(
    state: &ProjectState,
    now_ms: u64,
    gate: &wsx_core::model::workspace::TurnGate,
) -> Option<u64> {
    let mut waits = Vec::new();
    let mut add = |wait: Option<&wsx_core::workstream::ContextWait>| {
        if let Some(wait) = wait.filter(|wait| wait.until_ms > now_ms) {
            waits.push(wait.until_ms);
        }
    };
    if front_pending(state) {
        add(state.front_context.wait.as_ref());
    }
    for companion in &state.companions {
        if pending_in(state, Conversation::Companion(companion.id)) {
            add(companion.context.wait.as_ref());
        }
    }
    for id in state.active_ids() {
        let Some(active) = state.workstream(id) else {
            continue;
        };
        if active.state == WorkstreamState::Active && active.batches.iter().any(|batch| !batch.done)
        {
            add(active.context.wait.as_ref());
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

/// End a job the owner no longer wants (a stop, a model switch) and say so in its
/// conversation. SIGKILL ends the host at once; then its agent's tree (the processes that carry
/// its `WSX_AGENT_TREE` mark) is stopped here, before the job can start again, so an old agent
/// never writes beside its successor. What the turn claimed stays open: a message waits for the
/// next answer, a batch runs again (`Batch::started`). A host that had already ended gets
/// no alert: its result stands.
fn end_job(store: &Store, project: &str, running: &mut Running, why: &str) {
    let ended = matches!(running.child.try_wait(), Ok(Some(_)));
    let _ = running.child.kill();
    let _ = running.child.wait();
    stop_agent_tree(running.child.id());
    let Some(conversation) = running.conversation.filter(|_| !ended) else {
        return;
    };
    let what = running.job.what();
    let now = wsx_core::workstream::migrate::now_ms();
    let _ = store.update(project, now, |state| {
        state.alert(conversation, format!("{why}: stopped {what}."), now);
        Ok(())
    });
}

/// Stop the agents a killed host started: their tree mark is `<host pid>-<n>`.
fn stop_agent_tree(host: u32) {
    let mark = format!("{}={host}-", wsx_core::agent::TREE_ENV).into_bytes();
    wsx_core::process::stop_found(
        |_, env| env.iter().any(|var| var.starts_with(&mark)),
        wsx_core::process::STOP_GRACE,
    );
}

/// A stop reaches every host of the project, also one this runner did not start (a CLI run,
/// a host left by a runner before a restart): each holds a lease with its pid.
fn stop_lease_holders(store: &Store, project: &str) {
    for pid in store.lease_holders(project) {
        if pid as u32 == std::process::id() {
            continue;
        }
        // SAFETY: a signal to a pid read from the project's lease file.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        stop_agent_tree(pid as u32);
    }
}

/// Why a running job must end now, if it must: the project stopped, or its conversation's
/// model is not the one it started on.
fn end_reason(running: &Running, state: Option<&ProjectState>, stopped: bool) -> Option<String> {
    if stopped {
        return Some("Stopped".into());
    }
    let state = state?;
    let started_on = running.agent.as_ref()?;
    let now_on = state.agent_of(running.conversation?)?;
    (now_on != started_on).then(|| {
        let again = match running.job {
            HostJob::Run(_) => "the batch runs again on it",
            _ => "it answers instead",
        };
        format!(
            "Model switched from {} to {} ({again})",
            started_on.model, now_on.model
        )
    })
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
    let mut running: HashMap<String, Vec<Running>> = HashMap::new();
    let mut wakes: HashMap<String, u64> = HashMap::new();
    let mut reported_store_error = false;
    let mut next_scan = Instant::now();
    loop {
        let mut rescan = false;
        for (id, jobs) in running.iter_mut() {
            jobs.retain_mut(|job| match job.child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    // ^ A turn that ended well may have queued the next step; rescan this
                    // project. A host that failed waits for the next change (a failure that
                    // repeats must not restart every scan), and a cleanup that ends changes
                    // nothing to start.
                    if status.success() && job.job != HostJob::Maintain {
                        stamps.remove(id);
                        rescan = true;
                    }
                    false
                }
                Err(error) => {
                    eprintln!("wsx web: workstream host for {id} wait failed: {error}");
                    false
                }
            });
        }
        running.retain(|_, jobs| !jobs.is_empty());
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
                    // ^ A stop ends what runs at once: the marker is its own file, so it is
                    // read on every scan, not only when the state changes.
                    let stopped = wsx_core::project_ops::project_stopped(&scope.store);
                    if stopped {
                        if let Some(jobs) = running.remove(&scope.store) {
                            for mut job in jobs {
                                end_job(&store, &scope.store, &mut job, "Stopped");
                            }
                        }
                        stop_lease_holders(&store, &scope.store);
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
                    if let Some(jobs) = running.get_mut(&scope.store) {
                        jobs.retain_mut(|job| match end_reason(job, Some(&state), false) {
                            Some(why) => {
                                end_job(&store, &scope.store, job, &why);
                                false
                            }
                            None => true,
                        });
                    }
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
                    let busy: Vec<HostJob> = running
                        .get(&scope.store)
                        .map(|jobs| jobs.iter().map(|job| job.job).collect())
                        .unwrap_or_default();
                    let mut plan = plan(&state, now_ms, &gate, &busy);
                    if plan.dispatch {
                        plan.jobs
                            .extend(dispatch(&store, &scope, now_ms).into_iter().map(HostJob::Run));
                    }
                    if plan.jobs.is_empty() {
                        continue;
                    }
                    // ^ The agent each job starts on, from the state as it is now (a dispatch
                    // just changed it).
                    let latest = store.load(&scope.store).ok().flatten();
                    let latest = latest.as_ref().unwrap_or(&state);
                    for job in plan.jobs {
                        // ^ Another process runs this turn (a CLI host, one left by a runner
                        // before a restart): leave it; its save rescans the project.
                        if job.lease().is_some_and(|name| store.lease_held(&scope.store, &name)) {
                            continue;
                        }
                        let conversation = job.conversation(latest);
                        let agent = conversation.and_then(|c| latest.agent_of(c)).cloned();
                        let mut command = Command::new(&exe);
                        command
                            .args(job.args(&scope.name))
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::inherit());
                        match command.spawn() {
                            Ok(child) => running.entry(scope.store.clone()).or_default().push(
                                Running {
                                    job,
                                    child,
                                    conversation,
                                    agent,
                                },
                            ),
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
        }
        thread::sleep(SCAN);
    }
}
