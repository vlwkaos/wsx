//! Persistent wsx authority for project/session structure, PTYs, frames, leases, and plugins.
// ^ [[wsx Architecture]] Snapshots are authoritative; events only invalidate revisions.

#[cfg(unix)]
mod handoff;
mod plugins;
mod reporter;
pub mod saved;
mod state_store;
#[cfg(any(target_os = "macos", test))]
mod wake;

use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    ops::{Deref, DerefMut},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Condvar, Mutex, MutexGuard, Weak,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wsx_core::{
    config::global::GlobalConfig,
    integration::{self, claude_status, resume},
    process,
    runtime::*,
};
use wsx_terminal::{validate_launch, AgentTerminalObservation, TerminalRuntime};

mod agent_report;
mod changes;
mod dispatch;
mod exchange;
mod lease;
mod lifetime;
mod live_handoff;
mod machine;
mod panel;
mod peer;
mod recovery;
mod routine;
mod scanners;
mod secret;
#[cfg_attr(test, allow(dead_code))]
mod secret_keychain;
mod secret_passkey;
mod server;
mod sessions;
mod stream;
mod validate;

use agent_report::*;
use changes::*;
use dispatch::*;
use exchange::*;
use lease::*;
use lifetime::*;
use live_handoff::*;
pub use recovery::run_resume_supervisor;
use recovery::*;
pub use routine::run_routine_run;
use scanners::*;
use server::*;
pub use server::{run, run_handoff_import};
use sessions::*;
use stream::*;
use validate::*;

const EVENT_LIMIT: usize = 1024;
const PLUGIN_EVENT_LIMIT: usize = 256;
const MAX_CLIENTS: usize = 64;
const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_VIEW_PANES: usize = 32;
const MAX_VIEW_CELLS: usize = 1_000_000;
const MAX_AGENT_EXCHANGES: usize = 256;
const LEASE_TTL: Duration = Duration::from_secs(3);
const TUI_PRESENCE_TTL: Duration = Duration::from_secs(3);
// ^ The wake lease exists where wsxd keeps the Mac awake (`spawn_wake_controller`).
#[cfg(any(target_os = "macos", test))]
const AGENT_WAKE_LEASE_TTL: Duration = Duration::from_secs(30 * 60);
const AGENT_PRESENCE_TTL: Duration = Duration::from_secs(30);
const AGENT_PRESENCE_POLL: Duration = Duration::from_secs(1);
const CLAUDE_RECONCILE_INTERVAL: Duration = Duration::from_millis(100);
#[cfg(target_os = "macos")]
const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const PRESENTATION_CADENCE: Duration = Duration::from_millis(4);
static NEXT_LEASE_GENERATION: AtomicU64 = AtomicU64::new(1);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
const PORT_SCAN_INTERVAL: Duration = Duration::from_secs(2);
const FOREGROUND_SCAN_INTERVAL: Duration = Duration::from_millis(150);
const PORT_SCAN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PORT_SCAN_BYTES: u64 = 256 * 1024;
const RESUME_CLEAR_RETRY_TIMEOUT: Duration = Duration::from_secs(5);
const RESUME_CLEAR_RETRY_INTERVAL: Duration = Duration::from_millis(10);
const RECOVERY_AGENT_READY_TIMEOUT: Duration = Duration::from_secs(30);
const RECOVERY_AGENT_POLL_INTERVAL: Duration = Duration::from_millis(100);
const HANDOFF_RESTORE_WORKERS: usize = 4;
/// wsxd holds the secret store in memory: no core file, and no debugger of the same user,
/// copies it (docs/secrets.md "Storage"). Its routine supervisors hold values too.
pub fn guard_memory() {
    // SAFETY: plain system calls on this process.
    unsafe {
        // ^ The soft limit only: the shells and commands it starts inherit it, and the owner may
        // raise theirs again (`ulimit -c`).
        let mut core = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        libc::getrlimit(libc::RLIMIT_CORE, &mut core);
        core.rlim_cur = 0;
        libc::setrlimit(libc::RLIMIT_CORE, &core);
        #[cfg(target_os = "macos")]
        libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0);
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

pub const RESUME_SUPERVISOR_ARG: &str = "__wsx_resume_supervisor";
pub use wsx_core::runtime::HANDOFF_IMPORT_ARG;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LaunchRecipe {
    command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    initial_input: Option<String>,
    rows: u16,
    cols: u16,
}

struct RecoveryLaunch {
    recipe: LaunchRecipe,
    resume_key: Option<String>,
    provider: Option<String>,
    await_readiness: bool,
    /// The resumed agent's own cwd and config root, from its reports.
    agent_launch: Option<AgentLaunch>,
}

impl RecoveryLaunch {
    fn plain(recipe: LaunchRecipe) -> Self {
        Self {
            recipe,
            resume_key: None,
            provider: None,
            await_readiness: false,
            agent_launch: None,
        }
    }
}

struct RecoveryAttempt {
    pane_id: PaneId,
    terminal_id: TerminalId,
    cwd: PathBuf,
    launch: RecoveryLaunch,
}

#[derive(Debug, Clone, Serialize)]
struct PersistedPane {
    #[serde(flatten)]
    pane: Pane,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery: Option<LaunchRecipe>,
    #[serde(default, skip_serializing_if = "is_false")]
    recovery_quarantined: bool,
}
impl<'de> Deserialize<'de> for PersistedPane {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(flatten)]
            pane: Pane,
            #[serde(default)]
            recovery: Option<serde_json::Value>,
            #[serde(default)]
            recovery_quarantined: bool,
        }
        let wire = Wire::deserialize(deserializer)?;
        let had_recovery = wire.recovery.is_some();
        let recovery = wire
            .recovery
            .map(serde_json::from_value)
            .transpose()
            .unwrap_or(None);
        Ok(Self {
            pane: wire.pane,
            recovery_quarantined: wire.recovery_quarantined || (had_recovery && recovery.is_none()),
            recovery,
        })
    }
}
fn is_false(value: &bool) -> bool {
    !value
}
impl Deref for PersistedPane {
    type Target = Pane;
    fn deref(&self) -> &Self::Target {
        &self.pane
    }
}
impl DerefMut for PersistedPane {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.pane
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Persisted {
    next_id: u64,
    projects: Vec<Project>,
    worktrees: Vec<Worktree>,
    sessions: Vec<Session>,
    panes: Vec<PersistedPane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    agent_exchanges: Vec<AgentExchange>,
}
impl Default for Persisted {
    fn default() -> Self {
        Self {
            next_id: 1,
            projects: Vec::new(),
            worktrees: Vec::new(),
            sessions: Vec::new(),
            panes: Vec::new(),
            agent_exchanges: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Lease {
    client_id: u64,
    generation: u64,
    expires_at: Instant,
}

#[derive(Clone)]
struct TuiPresenceLease {
    max_protocol: u32,
    follows: bool,
    expires_at: Instant,
}

#[derive(Clone, Copy)]
enum LeaseAccess {
    Client(u64),
    Stream { client_id: u64, generation: u64 },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct StreamLease {
    pane_id: PaneId,
    client_id: u64,
    generation: u64,
}

struct RuntimeAgentAuthority {
    pane_id: PaneId,
    generation: Option<String>,
}

impl RuntimeAgentAuthority {
    fn new(pane_id: PaneId, generation: Option<String>) -> Self {
        Self {
            pane_id,
            generation,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StopReason {
    Unexpected,
    Handoff,
    Intentional,
}

impl StopReason {
    fn marker(self) -> &'static str {
        match self {
            Self::Unexpected => "unexpected",
            Self::Handoff => "replacement",
            Self::Intentional => "intentional",
        }
    }
}

#[derive(Clone, Copy)]
struct ClaudeReconciliation {
    event_state: AgentState,
    event_at: Instant,
    terminal_revision: Option<u64>,
    terminal: Option<claude_status::TerminalEvidence>,
    interrupt_requested: bool,
    interrupt_revision: Option<u64>,
}

impl ClaudeReconciliation {
    fn effective(self, now: Instant) -> AgentState {
        claude_status::reconcile(
            self.event_state,
            now.saturating_duration_since(self.event_at),
            self.terminal,
            self.interrupt_requested,
        )
    }
}

struct State {
    persisted: Persisted,
    revision: u64,
    runtimes: HashMap<PaneId, Arc<TerminalRuntime>>,
    runtime_generations: HashMap<PaneId, String>,
    agent_wake_leases: HashMap<PaneId, Instant>,
    agent_presence_leases: HashMap<PaneId, Instant>,
    agent_wake_tokens: HashMap<PaneId, String>,
    claude_reconciliations: HashMap<PaneId, ClaudeReconciliation>,
    /// Compactions that began outside a turn: the state each returns to, and since when.
    compactions: HashMap<PaneId, (AgentState, Instant)>,
    terminal_operation_locks: HashMap<PaneId, Arc<Mutex<()>>>,
    listening_ports: HashMap<PaneId, Vec<u16>>,
    foreground_jobs: HashSet<PaneId>,
    /// Panes whose process started with a project's secret values in its environment
    /// (docs/secrets.md "The model"). A live handoff carries it; a new process sets it again.
    secret_panes: HashSet<PaneId>,
    /// The sandbox that created a pane, for panes a sandboxed peer started (`peer::guard`). Only
    /// in memory: after a restart or handoff a sandboxed peer closes none of them.
    sandbox_panes: HashMap<PaneId, peer::Sandbox>,
    leases: HashMap<PaneId, Lease>,
    transferred_streams: VecDeque<StreamLease>,
    events: VecDeque<Event>,
    plugins: Vec<PluginManifest>,
    plugin_events: VecDeque<(String, String)>,
    tui_clients: HashMap<u64, TuiPresenceLease>,
    replacement_target: Option<String>,
    replacement_daemon_revision: Option<u32>,
    replacement_protocol: Option<u32>,
    replacement_executable: Option<PathBuf>,
    /// A successor the caller starts (`wsx daemon adopt`): no spawn, a peer on this socket.
    replacement_successor: Option<HandoffSuccessor>,
    handoff_in_progress: bool,
    handoff_started: Option<Instant>,
    /// The last rolled-back handoff, for the lifecycle status.
    last_handoff_error: Option<HandoffError>,
    stop_reason: Option<StopReason>,
    recovery_in_progress: bool,
    stopping: bool,
    /// Exchange rounds that the PTY is taking now. A live handoff waits for none.
    deliveries_in_flight: usize,
}

impl State {
    /// Submits `persisted` for saving, then makes it the in-memory copy. An invalid state
    /// changes nothing; the write itself happens after the caller drops the lock.
    fn persist(&mut self, saver: &state_store::Saver, persisted: Persisted) -> io::Result<()> {
        submit_state(saver, &persisted)?;
        self.persisted = persisted;
        Ok(())
    }

    /// Drops what a pane's process observed or was granted while it ran: its runtime
    /// generation, wake and presence leases, Claude reconciliation, foreground job and
    /// listeners. A pane whose process exited keeps its runtime entry, leases and operation
    /// lock, so `record_terminal_exit` calls only this. A dead pane must stop reporting a live
    /// foreground job or listener; the periodic scan skips exited runtimes and never clears them.
    fn forget_pane_observations(&mut self, pane_id: PaneId) {
        self.runtime_generations.remove(&pane_id);
        clear_agent_wake(self, pane_id);
        self.agent_presence_leases.remove(&pane_id);
        self.claude_reconciliations.remove(&pane_id);
        self.foreground_jobs.remove(&pane_id);
        self.listening_ports.remove(&pane_id);
    }

    /// Ends the terminal lease and the transferred-stream records of a pane, so a stream that
    /// belonged to the old runtime has no authority over its successor.
    fn forget_pane_leases(&mut self, pane_id: PaneId) {
        self.leases.remove(&pane_id);
        self.transferred_streams
            .retain(|stream| stream.pane_id != pane_id);
    }

    /// Removes every trace of a closed pane and returns its runtime for the caller to
    /// terminate after it drops the state lock.
    fn forget_pane(&mut self, pane_id: PaneId) -> Option<Arc<TerminalRuntime>> {
        self.forget_pane_observations(pane_id);
        self.forget_pane_leases(pane_id);
        self.terminal_operation_locks.remove(&pane_id);
        self.sandbox_panes.remove(&pane_id);
        self.runtimes.remove(&pane_id)
    }

    /// Adds to the bounded event ring that `poll` serves.
    fn push_event(&mut self, event: Event) {
        self.events.push_back(event);
        while self.events.len() > EVENT_LIMIT {
            self.events.pop_front();
        }
    }

    /// Adds to the bounded queue of events that plugins subscribe to.
    fn push_plugin_event(&mut self, name: &str, revision: u64, id: u64) {
        if self.plugin_events.len() == PLUGIN_EVENT_LIMIT {
            self.plugin_events.pop_front();
        }
        self.plugin_events.push_back((
            name.into(),
            serde_json::json!({"event":name,"revision":revision,"id":id}).to_string(),
        ));
    }

    /// Records `terminal.changed` for a PTY read. Pollers read only its pane, or skip it when
    /// they keep no output (the TUI monitor), so a burst of reads for one pane moves the newest
    /// event to the new revision instead of filling the ring and evicting other events.
    /// The first event stays as it is: `poll` takes the first revision as the ring floor.
    fn push_terminal_changed(&mut self, revision: u64, pane_id: PaneId) {
        if self.events.len() >= 2 {
            if let Some(Event::Changed {
                revision: newest,
                entity,
                id,
            }) = self.events.back_mut()
            {
                if entity == "terminal.changed" && *id == pane_id.0 {
                    *newest = revision;
                    return;
                }
            }
        }
        self.push_event(Event::Changed {
            revision,
            entity: "terminal.changed".into(),
            id: pane_id.0,
        });
    }
}

struct Daemon {
    state: Mutex<State>,
    mutation_lock: Mutex<()>,
    changed: Condvar,
    plugin_changed: Condvar,
    active_clients: Arc<AtomicUsize>,
    review_jobs: plugins::review::Registry,
    /// Deadline of one plugin command; tests pass a longer one for a busy host.
    plugin_timeout: Duration,
    epoch: u64,
    binary_id: String,
    started_unix_ms: u64,
    recovered_from_backup: bool,
    next_runtime_generation: AtomicU64,
    saver: state_store::Saver,
    lifecycle_path: PathBuf,
}

// ^ The name stays, so the many callers and the open tasks that edit them do not move.
use wsx_core::workspace::now_unix_ms as unix_time_millis;

// ^ docs/daemon-discovery.md: the state and its singleton lock live beside the socket, where
// a client waits for the lock, so two sockets are two daemons that never share a state file.
fn state_path(socket: &Path) -> PathBuf {
    socket.with_file_name("state.json")
}

use wsx_core::runtime::{lifecycle_marker_path, write_lifecycle_marker};

fn prepare_socket(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata)
            if metadata.file_type().is_symlink()
                || !metadata.file_type().is_socket()
                || metadata.uid() != unsafe { libc::geteuid() } =>
        {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe existing socket path",
            ))
        }
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
fn load_state_with_status(path: &Path) -> io::Result<(Persisted, bool)> {
    let loaded = state_store::load(path, validate_persisted)?;
    let mut state = loaded.state;
    for pane in &mut state.panes {
        pane.exited = true;
    }
    // ^ A program wsx launched itself is started again by wsx, never by a restore: a cold load
    // drops those sessions (every pane is exited here), the ones an older wsxd saved too.
    flag_legacy_launch_sessions(&mut state);
    let ended = state
        .sessions
        .iter()
        .filter(|session| session.ends_with_program)
        .map(|session| session.id)
        .collect::<HashSet<_>>();
    state
        .sessions
        .retain(|session| !ended.contains(&session.id));
    state.panes.retain(|pane| !ended.contains(&pane.session_id));
    let now = unix_time_millis();
    for exchange in &mut state.agent_exchanges {
        if !exchange.state.is_terminal() {
            exchange.state = AgentExchangeState::Interrupted;
            exchange.updated_unix_ms = now;
            exchange.revision = exchange.revision.saturating_add(1);
        }
    }
    Ok((state, loaded.recovered_from_backup))
}

#[cfg(test)]
fn load_state(path: &Path) -> io::Result<Persisted> {
    load_state_with_status(path).map(|(state, _)| state)
}

fn write_state(path: &Path, bytes: &[u8]) -> io::Result<()> {
    state_store::write(path, bytes, validate_persisted)
}

thread_local! {
    /// The save of this thread's last state change. `handle` waits for it before the reply.
    static SAVE_TICKET: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Validates and serializes `persisted` under the caller's state lock, and hands the bytes
/// to the saver thread (docs/daemon-state-store.md).
fn submit_state(saver: &state_store::Saver, persisted: &Persisted) -> io::Result<()> {
    let bytes = state_store::encode(persisted, validate_persisted)?;
    SAVE_TICKET.set(saver.submit(bytes));
    Ok(())
}

fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        ^ u64::from(std::process::id())
}
fn api(code: &str, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message)
}
fn io_api(error: io::Error) -> ApiError {
    api("io", error.to_string())
}
fn terminal_api(error: impl std::fmt::Display) -> ApiError {
    api("terminal", error.to_string())
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests;
