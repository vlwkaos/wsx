use super::domain::*;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::{
    cmp::Ordering,
    io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

// ^ [[Terminal Stream Protocol v3]] Wire-version history and compatibility boundaries.
// ^ docs/daemon-live-upgrade.md: this number changes only when an older client can no longer
// talk to the new daemon. A new request, field or event is additive: it is announced by
// `Capabilities` or the daemon revision, decodes with a default, and leaves this number alone.
// Every open TUI of the previous number must leave or re-execute before a handoff can finish.
pub const PROTOCOL_VERSION: u32 = 16;
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
pub const MAX_AGENT_EXCHANGE_PROMPT_BYTES: usize = 64 * 1024;
pub const MAX_AGENT_EXCHANGE_TIMEOUT_MS: u64 = 24 * 60 * 60 * 1000;
pub const MAX_AGENT_EXCHANGE_WRITE_CLAIMS: usize = 32;
pub const MAX_AGENT_EXCHANGE_KEY_BYTES: usize = 128;
pub const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
pub const WSX_PANE_ID_ENV: &str = "WSX_PANE_ID";
pub const WSX_RUNTIME_GENERATION_ENV: &str = "WSX_RUNTIME_GENERATION";
pub const WSX_PLUGIN_VIEW_ENV: &str = "WSX_PLUGIN_VIEW_JSON";
// ^ wsxd supervises one routine run in this submode (docs/tasks.md "Routines").
pub const ROUTINE_RUN_ARG: &str = "__wsx_routine_run";
pub const WSX_VERSION: &str = env!("CARGO_PKG_VERSION");
// ^ Receipt expiry and final PTY drain are daemon-owned runtime behavior.
// UI-only releases continue to reuse wsxd. See docs/agent-orchestration.md and docs/terminal-exit-ordering.md.
// Revision 23 (0.31 web line) adds the raw terminal stream (docs/terminal-raw-stream.md).
// Revision 24 cancels an exchange with the provider's interrupt and accepts
// Claude's dimmed start-up suggestion as an empty editor.
// Revision 25 joins both lines: equal-build restart handoff and the "follows" TUI rule
// (docs/daemon-live-upgrade.md). It is above the 23 of the restart line and the 24 of the web line.
// Revision 26 reads an agent's screen up to its last written row, so a dialog of a fresh
// Claude is seen, takes Claude's file permission dialogs ("Do you want to create ...?") as blocked,
// and ends an exchange as interrupted when its agent is idle again after it was seen at work.
// Revision 27 types a one-line slash command of an exchange as written, without the
// exchange line (`command`, capability `exchange_command`).
// Revision 28 publishes when an agent entered its state (`AgentInfo::state_since_unix_ms`).
// Revision 29 writes a prompt to the PTY without holding daemon state or the mutation lock,
// within a 10-second write limit, and adds the keyed exchange requests
// (docs/agent-orchestration.md "Idempotent delivery").
// Revision 30 also took a `!` shell line as a command round (capability `exchange_shell`, removed in 47).
// Revision 31 takes prompt receipts: a round not taken ends `not_taken` (docs/agent-orchestration.md
// "Taken, not typed").
// Revision 32 hands off a pane whose program exited as its last screen, without a PTY, and
// keeps the step and error of a rolled-back handoff as `last_handoff_error`
// (docs/daemon-live-upgrade.md "Exited panes", "A failed handoff").
// Revision 33 types a message into a working Claude for its next step, outside any exchange
// (`AgentSteer`, capability `agent_steer`; docs/agent-orchestration.md "Steer").
// Revision 34: a resumed agent that quits leaves a shell that takes typed keys: its supervisor
// resets the agent's screen and keyboard modes and opens the shell also when the agent's record
// cannot be cleared (docs/agent-orchestration.md "Resumed agents").
// Revision 34 also survives a burst of connections: it raises its open-file limit at start
// and drops only the connection whose accept failed (wsx-daemon `accept_error_is_transient`).
// Revision 35 always ends a failed handoff: its rollback serves again even when it cannot
// rewrite the marker or bind the socket at once, and a successor that dies after the commit
// gives the sessions back to the source (docs/daemon-live-upgrade.md "A stuck handoff",
// "A successor that dies").
// Revision 36 resumes an agent in its own cwd with its own config root (`AgentLaunch` on the
// session reference; docs/agent-orchestration.md "Resumed agents").
// Revision 37 follows every compaction of Claude, also an automatic and an idle one: the agent
// works from its PreCompact report and returns to its earlier state on the `compacted` report
// (docs/agent-reporting.md "Claude compaction").
// Revision 38 bounds a terminal input write to 1 s when the program stops reading its input,
// and writes the end of a terminal stream without holding daemon state
// (docs/terminal-raw-stream.md "Input").
// Revision 39 moves the sessions of a worktree whose folder is gone to their project's main
// checkout at the next synchronization, so their chat and new panes resolve again.
// Revision 40 runs a routine with an `at` trigger once at its minute, also a missed one (revision 50
// removed it), and stores a routine's `post` (docs/tasks.md "Routines").
// Revision 41 runs the routine scheduler inside wsxd (the `routine` request) in place of the
// separate asched process, and imports asched's store once (docs/tasks.md "Routines").
// Revision 42 stores a routine's `findings_exit` codes and gives a run that exits with one the
// status `findings` (docs/tasks.md "Routines").
// Revision 43 runs a project's panels (the `panel` request) and keeps their last output
// (docs/panels.md).
// Revision 44 reads a `format: json` panel's output into a typed document (`PanelRun::doc`).
// Revision 45 adds a panel's `scope` (project or machine) to the panel list.
// Revision 46 answers a `panel` request with no project: wsxd's built-in machine panel
// (docs/panels.md "Machine panels").
// Revision 47 no longer takes a `!` shell line as a command round and drops the capability
// `exchange_shell`; the web server runs the line itself (docs/web-client-chat.md "Shell lines").
// Revision 48 answers `Frames` with the screens and the epoch only, in place of the snapshot of
// `View`, and sends `TerminalServerMessage::Heartbeat` to a frame subscriber that asked, so the
// client can time out a stream that goes silent (capability `stream_heartbeat`).
// Revision 49 lists every live pane in `pane_activity` with `last_io_unix_ms`, the idle clock
// of the stale rule (docs/tasks.md "Stale worktrees").
// Revision 50 has no `at` trigger: the scheduler drops the one-shot routines of every project
// when it takes the store (docs/tasks.md "Routines").
// Revision 51 adds the `cards` item to a panel document (`Item::Cards`): a client from before it
// cannot decode a document with one (docs/panels.md "Cards").
// Revision 52 stores a routine's `to` chat; a daemon before it drops the field, so its runs go
// to the project's main chat (docs/tasks.md "Routines").
// Revision 53 keeps a terminal's title through a live handoff and finds Claude's editor under its
// footer rows when there is no title, so a chat message reaches an idle Claude after an update
// (docs/daemon-live-upgrade.md "Restored screen").
// Revision 54 lists a new session as not exited while its program starts; a sweep of exited
// host sessions could close a starting one (docs/tasks.md "Close").
// Revision 55 drops exchange receipts (`agent_exchange_receipt`, `agent_exchange_bound_receipt`):
// no adapter sends one. A saved `completed` state or `request_bound` evidence loads as
// `done_observed` or `pane_lifecycle`.
// Revision 56 holds the secret store (`secret`, docs/secrets.md): one Keychain item, values in
// the environment of project commands, redacted output, passkey-checked reveals.
// Revision 57 refuses a sandboxed peer's stop, restart and handoff of wsxd, and its close of a
// session or pane it did not create (docs/daemon-live-upgrade.md "Who may stop or replace wsxd").
// Revision 58 reports its `launch_context` and hands off to a successor the caller starts
// (`wsx daemon adopt`, docs/design/boot-without-login.md).
// Revision 59 removes a session created `ends_with_program` (the programs wsx launches itself)
// when its last pane exits, and on a cold start or a handoff import closes the exited ones that
// older wsxd kept (docs/daemon-state-store.md "Sessions that end with their program").
pub const DAEMON_REVISION: u32 = 59;

/// wsxd's first argument for a successor that imports a live handoff.
pub const HANDOFF_IMPORT_ARG: &str = "__wsx_handoff_import";

/// The handoff socket and token of a successor the caller starts (`wsx daemon adopt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffSuccessor {
    pub socket: PathBuf,
    pub token: String,
}

/// Most live panes one live handoff carries (exited panes go as screens and do not count). More defer a handoff for good (`HandoffUnavailable`),
/// so `wsx daemon restart` does not wait for it. ref: docs/daemon-live-upgrade.md "Restart and stop"
pub const MAX_HANDOFF_PANES: usize = 64;
// ^ docs/daemon-live-upgrade.md: lifecycle marker written for the socket gap of a live handoff.
pub const HANDOFF_MARKER_PREFIX: &str = "handoff:";

fn default_attached() -> bool {
    true
}

pub fn compare_wsx_versions(left: &str, right: &str) -> Option<Ordering> {
    let left = parse_wsx_version(left)?;
    let right = parse_wsx_version(right)?;
    let core = left.core.cmp(&right.core);
    if core != Ordering::Equal {
        return Some(core);
    }
    match (left.prerelease, right.prerelease) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(left), Some(right)) => compare_prerelease(left, right),
    }
}

pub fn binary_identity_version(identity: &str) -> Option<&str> {
    binary_identity_parts(identity).map(|(version, _)| version)
}

pub fn compare_binary_identities(left: &str, right: &str) -> Option<Ordering> {
    let (left_version, left_modified) = binary_identity_parts(left)?;
    let (right_version, right_modified) = binary_identity_parts(right)?;
    let version = compare_wsx_versions(left_version, right_version)?;
    if version != Ordering::Equal {
        return Some(version);
    }
    Some(left_modified.cmp(&right_modified))
}

fn binary_identity_parts(identity: &str) -> Option<(&str, u128)> {
    let fields = identity.split(':').collect::<Vec<_>>();
    let expected_fields = if cfg!(unix) { 5 } else { 3 };
    if fields.len() != expected_fields || parse_wsx_version(fields[0]).is_none() {
        return None;
    }
    let mut values = fields[1..]
        .iter()
        .map(|value| u128::from_str_radix(value, 16));
    let modified = values.next_back()?.ok()?;
    values
        .all(|value| value.is_ok())
        .then_some((fields[0], modified))
}

struct ParsedVersion<'a> {
    core: (u64, u64, u64),
    prerelease: Option<&'a str>,
}

fn parse_wsx_version(version: &str) -> Option<ParsedVersion<'_>> {
    let (precedence, build) = version
        .split_once('+')
        .map_or((version, None), |(precedence, build)| {
            (precedence, Some(build))
        });
    if build.is_some_and(|build| !valid_identifiers(build, false)) {
        return None;
    }
    let (core, prerelease) = precedence
        .split_once('-')
        .map_or((precedence, None), |(core, prerelease)| {
            (core, Some(prerelease))
        });
    if prerelease.is_some_and(|value| !valid_identifiers(value, true)) {
        return None;
    }
    let mut parts = core.split('.');
    let core = (
        parse_core_number(parts.next()?)?,
        parse_core_number(parts.next()?)?,
        parse_core_number(parts.next()?)?,
    );
    if parts.next().is_some() {
        return None;
    }
    Some(ParsedVersion { core, prerelease })
}

fn parse_core_number(value: &str) -> Option<u64> {
    if value.is_empty() || (value.len() > 1 && value.starts_with('0')) {
        return None;
    }
    value.parse().ok()
}

fn valid_identifiers(value: &str, reject_numeric_leading_zero: bool) -> bool {
    !value.is_empty()
        && value.split('.').all(|identifier| {
            !identifier.is_empty()
                && identifier
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                && !(reject_numeric_leading_zero
                    && identifier.len() > 1
                    && identifier.starts_with('0')
                    && identifier.bytes().all(|byte| byte.is_ascii_digit()))
        })
}

fn compare_prerelease(left: &str, right: &str) -> Option<Ordering> {
    let mut left = left.split('.');
    let mut right = right.split('.');
    loop {
        match (left.next(), right.next()) {
            (Some(left), Some(right)) => {
                let ordering = match (
                    left.bytes().all(|byte| byte.is_ascii_digit()),
                    right.bytes().all(|byte| byte.is_ascii_digit()),
                ) {
                    (true, true) => parse_core_number(left)?.cmp(&parse_core_number(right)?),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => left.cmp(right),
                };
                if ordering != Ordering::Equal {
                    return Some(ordering);
                }
            }
            (Some(_), None) => return Some(Ordering::Greater),
            (None, Some(_)) => return Some(Ordering::Less),
            (None, None) => return Some(Ordering::Equal),
        }
    }
}

pub fn binary_identity(path: &Path) -> io::Result<String> {
    binary_identity_with_version(path, env!("CARGO_PKG_VERSION"))
}

pub fn binary_identity_with_version(path: &Path, version: &str) -> io::Result<String> {
    if parse_wsx_version(version).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid wsx binary identity version",
        ));
    }
    let path = path.canonicalize()?;
    let metadata = path.metadata()?;
    let modified = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    #[cfg(unix)]
    return Ok(format!(
        "{version}:{:x}:{:x}:{:x}:{modified:x}",
        metadata.dev(),
        metadata.ino(),
        metadata.len()
    ));
    #[cfg(not(unix))]
    Ok(format!("{version}:{:x}:{modified:x}", metadata.len()))
}

pub fn binary_identity_matches_file(path: &Path, identity: &str) -> io::Result<bool> {
    let version = binary_identity_version(identity).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "invalid wsx binary identity")
    })?;
    Ok(binary_identity_with_version(path, version)? == identity)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum Request {
    Hello {
        protocol: u32,
        /// The agent a broker host speaks for (`WSX_TASK_ACTOR`): wsxd starts nothing with a
        /// secret for it and takes no secret write from it (docs/secrets.md "The model").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actor: Option<String>,
    },
    Secret {
        action: crate::secret::Action,
    },
    Routine {
        project: PathBuf,
        action: crate::routine::Action,
    },
    Panel {
        /// None: wsxd's own machine panels (docs/panels.md "Machine panels").
        #[serde(default)]
        project: Option<PathBuf>,
        action: crate::panel::Action,
    },
    Snapshot,
    Poll {
        after_revision: u64,
        timeout_ms: u64,
        #[serde(default)]
        tui: Option<TuiClientPresence>,
    },
    SynchronizeProjects {
        projects: Vec<ProjectSpec>,
    },
    SessionCreate {
        worktree_id: WorktreeId,
        label: String,
        command: Vec<String>,
        #[serde(default)]
        initial_input: Option<String>,
        rows: u16,
        cols: u16,
        /// wsxd removes the session when its program exits (a program wsx launches itself).
        #[serde(default)]
        ends_with_program: bool,
    },
    SessionRename {
        session_id: SessionId,
        label: String,
        expected_revision: u64,
    },
    SessionReorder {
        session_id: SessionId,
        target_session_id: SessionId,
        placement: SessionPlacement,
        expected_revision: u64,
    },
    SessionClose {
        session_id: SessionId,
        expected_revision: u64,
    },
    SessionRestart {
        pane_id: PaneId,
        expected_revision: u64,
    },
    PaneSplit {
        session_id: SessionId,
        target: PaneId,
        axis: SplitAxis,
        label: String,
        command: Vec<String>,
        #[serde(default)]
        initial_input: Option<String>,
        rows: u16,
        cols: u16,
        expected_revision: u64,
    },
    PaneFocus {
        session_id: SessionId,
        pane_id: PaneId,
    },
    PaneClose {
        pane_id: PaneId,
        expected_revision: u64,
    },
    TerminalAcquire {
        pane_id: PaneId,
        client_id: u64,
        takeover: bool,
    },
    TerminalRelease {
        pane_id: PaneId,
        client_id: u64,
    },
    TerminalSubscribe {
        pane_id: PaneId,
        client_id: u64,
        takeover: bool,
        rows: u16,
        cols: u16,
        // ^ Ask wsxd to send `TerminalServerMessage::Heartbeat` while the pane is quiet. Only
        // a daemon with the capability `stream_heartbeat` does; an older one ignores the field.
        #[serde(default)]
        heartbeat: bool,
    },
    // ^ docs/terminal-raw-stream.md: same handshake and lease as `TerminalSubscribe`.
    // `rows` and `cols` both 0 keep the pane's current size.
    TerminalRawSubscribe {
        pane_id: PaneId,
        client_id: u64,
        takeover: bool,
        rows: u16,
        cols: u16,
    },
    TerminalInput {
        pane_id: PaneId,
        client_id: u64,
        bytes: Vec<u8>,
    },
    TerminalKey {
        pane_id: PaneId,
        client_id: u64,
        key: KeyEvent,
    },
    View {
        pane_ids: Vec<PaneId>,
    },
    // ^ The frames of `View` without the snapshot: a poll that needs only the screens.
    Frames {
        pane_ids: Vec<PaneId>,
    },
    AgentReport {
        pane_id: PaneId,
        #[serde(default)]
        runtime_generation: Option<String>,
        provider: String,
        state: AgentState,
        #[serde(default = "default_attached")]
        attached: bool,
        #[serde(default)]
        presence_id: Option<String>,
        #[serde(default)]
        conversation_id: Option<String>,
        #[serde(default)]
        session_ref: Option<AgentSessionRef>,
        #[serde(default)]
        wake_token: Option<String>,
        capabilities: AgentCapabilities,
        /// On a Working report that starts a turn: which prompt the turn took.
        #[serde(default)]
        received: Option<PromptReceived>,
        /// On a Working report: the agent compacts its conversation.
        #[serde(default)]
        compacting: bool,
        /// The report that ends a compaction: the agent returns to the state it had before
        /// it, and `state` is not used (daemon revision 37).
        #[serde(default)]
        compacted: bool,
    },
    AgentPresenceRenew {
        pane_id: PaneId,
        runtime_generation: String,
        presence_id: String,
    },
    AgentWakeRenew {
        pane_id: PaneId,
        runtime_generation: String,
        wake_token: String,
    },
    AgentClear {
        pane_id: PaneId,
        runtime_generation: String,
        next_runtime_generation: String,
    },
    AgentExchangeCreate {
        pane_id: PaneId,
        prompt: String,
        timeout_ms: u64,
        #[serde(default)]
        access: AgentExchangeAccess,
        #[serde(default)]
        write_claims: Vec<PathBuf>,
        /// Type `prompt`, one slash-command line, as written without the exchange
        /// line. Only for a daemon with `Capabilities::exchange_command`; an older
        /// daemon ignores it. See docs/agent-orchestration.md "Commands".
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    /// Separate variants fail closed on older daemons instead of silently
    /// ignoring a destructive editor policy. See docs/agent-orchestration.md.
    AgentExchangeCreateStashingDraft {
        pane_id: PaneId,
        prompt: String,
        timeout_ms: u64,
        #[serde(default)]
        access: AgentExchangeAccess,
        #[serde(default)]
        write_claims: Vec<PathBuf>,
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    AgentExchangeContinueStashingDraft {
        exchange_id: AgentExchangeId,
        expected_revision: u64,
        prompt: String,
        timeout_ms: u64,
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    AgentExchangeContinue {
        exchange_id: AgentExchangeId,
        expected_revision: u64,
        prompt: String,
        timeout_ms: u64,
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    // ^ docs/agent-orchestration.md "Idempotent delivery": the same key for the same pane
    // returns the existing exchange. Separate variants make an older daemon refuse the
    // request instead of delivering a second time without the key.
    AgentExchangeCreateKeyed {
        pane_id: PaneId,
        prompt: String,
        timeout_ms: u64,
        #[serde(default)]
        access: AgentExchangeAccess,
        #[serde(default)]
        write_claims: Vec<PathBuf>,
        key: String,
        #[serde(default)]
        stash_draft: bool,
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    AgentExchangeContinueKeyed {
        exchange_id: AgentExchangeId,
        expected_revision: u64,
        prompt: String,
        timeout_ms: u64,
        key: String,
        #[serde(default)]
        stash_draft: bool,
        #[serde(default)]
        command: bool,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    AgentExchangeGet {
        exchange_id: AgentExchangeId,
        #[serde(default)]
        include_frame: bool,
    },
    AgentExchangeList {
        #[serde(default)]
        pane_id: Option<PaneId>,
    },
    AgentExchangeWait {
        exchange_id: AgentExchangeId,
        after_revision: u64,
        timeout_ms: u64,
        #[serde(default)]
        include_frame: bool,
    },
    AgentExchangeCancel {
        exchange_id: AgentExchangeId,
        expected_revision: u64,
        /// Take the pane from a live terminal controller instead of failing with
        /// `terminal_busy`. For a person's own action, never for automation.
        /// See docs/agent-orchestration.md "Terminal control".
        #[serde(default)]
        takeover: bool,
    },
    /// Type a message into a working Claude, which takes it at its next step. Not an
    /// exchange: the turn that runs keeps its round. docs/agent-orchestration.md "Steer".
    AgentSteer {
        pane_id: PaneId,
        text: String,
        /// As for an exchange: take the pane from a live terminal controller.
        #[serde(default)]
        takeover: bool,
    },
    PluginList,
    PluginReload,
    PluginReviewCancel {
        request_id: String,
    },
    PluginReview {
        plugin_id: String,
        worktree_id: WorktreeId,
        request_id: String,
        comparison: super::ReviewComparison,
        limits: super::ReviewLimits,
        operation: super::ReviewOperation,
    },
    PluginRender {
        plugin_id: String,
        pane_id: PaneId,
        columns: u16,
        rows: u16,
        generation: u64,
    },
    LifecycleStatus,
    PrepareHandoff {
        target_binary_id: String,
        target_version: String,
        target_protocol: u32,
        target_daemon_revision: u32,
        executable: PathBuf,
        // ^ docs/daemon-live-upgrade.md: `wsx daemon restart` may target the running build.
        // A daemon without `Capabilities::daemon_restart` ignores the field and refuses an equal build.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        restart: bool,
        // ^ docs/daemon-live-upgrade.md "Adopt": the caller starts the successor on this socket
        // with this token. Ask only a daemon with `Capabilities::caller_started_handoff`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        successor: Option<HandoffSuccessor>,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    Changed {
        revision: u64,
        entity: String,
        id: u64,
    },
    Exited {
        revision: u64,
        pane_id: PaneId,
    },
    ResyncRequired {
        revision: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Response {
    Hello {
        protocol: u32,
        epoch: u64,
        #[serde(default)]
        capabilities: Capabilities,
    },
    Snapshot(Snapshot),
    View {
        snapshot: Snapshot,
        frames: Vec<TerminalFrame>,
    },
    Frames {
        epoch: u64,
        frames: Vec<TerminalFrame>,
    },
    Events {
        revision: u64,
        events: Vec<Event>,
    },
    Plugins(Vec<PluginManifest>),
    AgentExchange {
        exchange: AgentExchange,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<TerminalFrame>,
    },
    AgentExchanges(Vec<AgentExchange>),
    PluginView(PluginSidecarView),
    PluginReview {
        epoch: u64,
        response: super::ReviewResponse,
    },
    Lifecycle(DaemonLifecycle),
    Replacement {
        disposition: ReplacementDisposition,
        live_runtimes: usize,
        #[serde(default)]
        daemon_version: String,
        #[serde(default)]
        target_version: String,
        #[serde(default)]
        blockers: Vec<ReplacementBlocker>,
        #[serde(default)]
        use_current_daemon: bool,
    },
    Created {
        revision: u64,
        id: u64,
    },
    Ack {
        revision: u64,
    },
    Routine(crate::routine::Response),
    Panel(crate::panel::Response),
    Secret(crate::secret::Response),
    Error(ApiError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum TerminalClientMessage {
    Key(KeyEvent),
    Paste(String),
    Mouse(MouseEvent),
    Input(Vec<u8>),
    Resize { rows: u16, cols: u16 },
    Heartbeat,
    Resync,
    Detach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum TerminalServerMessage {
    Update(TerminalUpdate),
    ClipboardWrite(Vec<u8>),
    Error(ApiError),
    Exited,
    /// Sent only to a subscriber that asked for it, after a quiet while: the stream is alive.
    Heartbeat,
}

/// The terminal state a client emulator starts from. Output that follows
/// continues at the byte after this replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRawReplay {
    pub ansi: Vec<u8>,
    pub rows: u16,
    pub cols: u16,
    /// Older scrollback was left out to keep the replay bounded.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum TerminalRawServerMessage {
    Replay(TerminalRawReplay),
    Output(Vec<u8>),
    Resized { rows: u16, cols: u16 },
    ClipboardWrite(Vec<u8>),
    Error(ApiError),
    Exited,
}

pub fn encode_line<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// wsx's state folder (`crate::folders::state_dir`).
pub use crate::folders::state_dir;

/// The daemon's identity: wsxd keeps its state and singleton lock beside this socket, and
/// gives it to its panes as `WSX_SOCKET` so a shell whose profile changes `XDG_STATE_HOME` or
/// `HOME` per directory still reaches the daemon that owns it (docs/daemon-discovery.md).
pub fn default_socket_path() -> PathBuf {
    socket_env().unwrap_or_else(|| state_dir().join("wsx.sock"))
}

/// `WSX_SOCKET` when set: the daemon this environment names over the state folder's.
pub fn socket_env() -> Option<PathBuf> {
    std::env::var_os("WSX_SOCKET")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// The name every agent boundary (`wsx` `task/boundary.rs`) denies to look up, and nothing
/// serves: wsxd asks the kernel about it to know an agent's process from any path it connects
/// by. ref: docs/daemon-live-upgrade.md "Who may stop or replace wsxd"
pub const AGENT_MARK: &std::ffi::CStr = c"wsx.agent-boundary";

/// Refuse a socket path that `sun_path` cannot hold (103 bytes on macOS, 107 on Linux), with
/// the length and the way out. A bind or connect says only "path must be shorter than SUN_LEN".
/// ^ docs/daemon-discovery.md "Long paths"
pub fn check_socket_path(path: &Path) -> io::Result<()> {
    let limit = if cfg!(target_os = "macos") { 103 } else { 107 };
    let len = path.as_os_str().len();
    if len <= limit {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "socket path {} is {len} bytes and a Unix socket takes {limit}: set WSX_SOCKET to a shorter path",
            path.display()
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_methods_including_recent_clear_are_rejected() {
        for method in ["unknown_method", "project_recent_clear"] {
            let json = format!(r#"{{"method":"{method}","params":{{}}}}"#);
            assert!(serde_json::from_str::<Request>(&json).is_err(), "{method}");
        }
    }

    #[test]
    fn legacy_hello_defaults_capabilities_added_by_newer_protocols() {
        let response = serde_json::from_str::<Response>(
            r#"{"type":"hello","data":{"protocol":3,"epoch":1,"capabilities":{"pane_splits":true,"plugins":true,"agent_reports":true,"process_restore":false}}}"#,
        )
        .unwrap();

        let Response::Hello { capabilities, .. } = response else {
            panic!("expected hello response");
        };
        assert!(!capabilities.resume_shell_fallback);
        assert!(!capabilities.listening_ports);
        assert!(!capabilities.foreground_jobs);
        assert!(!capabilities.lifecycle_coordination);
        assert!(!capabilities.daemon_revision_coordination);
        assert!(!capabilities.agent_exchanges);
        assert!(!capabilities.raw_terminal_stream);
        assert!(!capabilities.daemon_restart);
        assert!(!capabilities.exchange_command);
        assert!(!capabilities.agent_steer);
        assert!(!capabilities.launch_session_ends);
    }

    #[test]
    fn session_that_ends_with_its_program_defaults_off_in_legacy_json() {
        let request = serde_json::from_str::<Request>(
            r#"{"method":"session_create","params":{"worktree_id":2,"label":"run-a1","command":["/bin/sh"],"rows":24,"cols":80}}"#,
        )
        .unwrap();
        assert!(matches!(
            request,
            Request::SessionCreate {
                ends_with_program: false,
                ..
            }
        ));
        let session = serde_json::from_str::<Session>(
            r#"{"id":1,"worktree_id":2,"label":"x","primary_pane":3,"focused_pane":3,"panes":[3],"layout":{"kind":"leaf","pane_id":3},"revision":4}"#,
        )
        .unwrap();
        assert!(!session.ends_with_program);
    }

    #[test]
    fn agent_exchange_wire_is_provider_neutral_and_defaults_optional_fields() {
        let request = serde_json::from_str::<Request>(
            r#"{"method":"agent_exchange_create","params":{"pane_id":4,"prompt":"review","timeout_ms":60000}}"#,
        )
        .unwrap();
        assert!(matches!(
            request,
            Request::AgentExchangeCreate {
                pane_id: PaneId(4),
                access: AgentExchangeAccess::ReadOnly,
                write_claims,
                takeover: false,
                ..
            } if write_claims.is_empty()
        ));

        let exchange = AgentExchange {
            id: AgentExchangeId(7),
            pane_id: PaneId(4),
            session_id: SessionId(3),
            worktree_id: WorktreeId(2),
            project_id: ProjectId(1),
            agent_id: AgentInstanceId(6),
            provider: "claude".into(),
            runtime_generation: "0000000000000001:0000000000000001".into(),
            round: 1,
            access: AgentExchangeAccess::ReadOnly,
            write_claims: Vec::new(),
            state: AgentExchangeState::Delivered,
            evidence: AgentExchangeEvidence::PtyDelivery,
            created_unix_ms: 10,
            updated_unix_ms: 11,
            deadline_unix_ms: 60_010,
            delivery_revision: 8,
            failure: None,
            key: None,
            continue_key: None,
            command: false,
            revision: 9,
        };
        let response = Response::AgentExchange {
            exchange,
            frame: None,
        };
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<Response>(&encoded).unwrap(),
            response
        );
        assert!(
            !encoded.contains("prompt"),
            "receipts must not persist request text"
        );
    }

    #[test]
    fn session_restart_wire_requires_exact_pane_and_revision() {
        let request = serde_json::from_str::<Request>(
            r#"{"method":"session_restart","params":{"pane_id":4,"expected_revision":7}}"#,
        )
        .unwrap();
        assert!(matches!(
            request,
            Request::SessionRestart {
                pane_id: PaneId(4),
                expected_revision: 7
            }
        ));
    }

    #[test]
    fn retired_receipt_values_still_decode() {
        let capabilities = serde_json::from_str::<AgentCapabilities>(
            r#"{"prompt":true,"exchange_receipts":true}"#,
        )
        .unwrap();
        assert!(capabilities.prompt);
        assert_eq!(
            serde_json::from_str::<AgentExchangeState>(r#""completed""#).unwrap(),
            AgentExchangeState::DoneObserved
        );
        assert_eq!(
            serde_json::from_str::<AgentExchangeEvidence>(r#""request_bound""#).unwrap(),
            AgentExchangeEvidence::PaneLifecycle
        );
    }

    #[test]
    fn agent_exchange_legacy_receipt_defaults_to_persisted_intent() {
        let response = serde_json::from_str::<Response>(
            r#"{"type":"agent_exchange","data":{"exchange":{"id":7,"pane_id":4,"session_id":3,"worktree_id":2,"project_id":1,"agent_id":6,"provider":"claude","runtime_generation":"0000000000000001:0000000000000001","round":1,"access":"read_only","write_claims":[],"state":"submitted","created_unix_ms":10,"updated_unix_ms":11,"deadline_unix_ms":60010,"delivery_revision":8,"delivery_sha256":"retired","native_input_id":"retired","revision":9},"frame":null}}"#,
        )
        .unwrap();

        let Response::AgentExchange { exchange, .. } = response else {
            panic!("expected agent exchange response");
        };
        assert_eq!(exchange.evidence, AgentExchangeEvidence::IntentPersisted);
        assert_eq!(exchange.state, AgentExchangeState::Submitted);
    }

    #[test]
    fn wsx_versions_and_builds_have_numeric_precedence() {
        assert_eq!(
            compare_wsx_versions("0.21.0", "0.20.9"),
            Some(std::cmp::Ordering::Greater)
        );
        assert_eq!(
            compare_binary_identities("0.21.0:1:2:3:20", "0.21.0:4:5:6:10"),
            Some(std::cmp::Ordering::Greater)
        );
        assert_eq!(
            compare_wsx_versions("0.21.0-beta.2", "0.21.0-beta.11"),
            Some(std::cmp::Ordering::Less)
        );
        assert_eq!(
            compare_wsx_versions("0.21.0-rc.1", "0.21.0"),
            Some(std::cmp::Ordering::Less)
        );
        assert_eq!(
            compare_wsx_versions("0.21.0+build.2", "0.21.0+build.1"),
            Some(std::cmp::Ordering::Equal)
        );
        assert_eq!(
            compare_wsx_versions("0.21.0-alpha.beta", "0.21.0-alpha.rc"),
            Some(std::cmp::Ordering::Less)
        );
        assert_eq!(
            compare_wsx_versions("0.21.0-alpha10", "0.21.0-alpha2"),
            Some(std::cmp::Ordering::Less)
        );
        assert_eq!(compare_wsx_versions("0.21.0-01", "0.21.0"), None);
        assert_eq!(compare_wsx_versions("", "0.21.0"), None);
        assert_eq!(compare_wsx_versions("0.21.0", ""), None);
        for malformed in [
            "",
            "malformed",
            "0.21.0:1:2:3",
            "0.21.0:1:2:3:10:5",
            "0.21.0:1:2:3:not-hex",
        ] {
            assert_eq!(
                compare_binary_identities(malformed, "0.21.0:1:2:3:10"),
                None,
                "{malformed:?} must not be a binary identity"
            );
        }
    }

    #[test]
    fn binary_file_identity_can_be_verified_across_compiled_versions() {
        let executable = std::env::current_exe().unwrap();
        let legacy = binary_identity_with_version(&executable, "0.25.0").unwrap();

        assert_eq!(binary_identity_version(&legacy), Some("0.25.0"));
        assert!(binary_identity_matches_file(&executable, &legacy).unwrap());
        assert!(!binary_identity_matches_file(&executable, "0.25.0:1:2:3:4").unwrap());
        assert!(binary_identity_with_version(&executable, "invalid").is_err());
    }

    #[test]
    fn legacy_lifecycle_requests_and_responses_default_version_fields() {
        let poll = serde_json::from_str::<Request>(
            r#"{"method":"poll","params":{"after_revision":7,"timeout_ms":1000}}"#,
        )
        .unwrap();
        assert!(matches!(poll, Request::Poll { tui: None, .. }));

        let lifecycle = serde_json::from_str::<Response>(
            r#"{"type":"lifecycle","data":{"protocol":8,"epoch":7,"binary_id":"0.20.0:1:2:3:4","started_unix_ms":11,"phase":"replacement_pending","live_runtimes":2,"active_clients":1,"recovered_from_backup":false,"replacement_target":"0.21.0:1:2:3:4"}}"#,
        )
        .unwrap();
        assert!(matches!(
            lifecycle,
            Response::Lifecycle(DaemonLifecycle {
                binary_id,
                version,
                daemon_revision: 0,
                started_unix_ms: 11,
                active_tuis: 0,
                replacement_target,
                replacement_target_version,
                replacement_blockers,
                last_handoff_error: None,
                launch_context: LaunchContext::Unknown,
                ..
            }) if binary_id == "0.20.0:1:2:3:4"
                && version.is_empty()
                && replacement_target.as_deref() == Some("0.21.0:1:2:3:4")
                && replacement_target_version.is_empty()
                && replacement_blockers.is_empty()
        ));

        let response = serde_json::from_str::<Response>(
            r#"{"type":"replacement","data":{"disposition":"deferred","live_runtimes":2}}"#,
        )
        .unwrap();
        assert!(matches!(
            response,
            Response::Replacement {
                daemon_version,
                target_version,
                blockers,
                use_current_daemon: false,
                ..
            } if daemon_version.is_empty() && target_version.is_empty() && blockers.is_empty()
        ));
    }

    #[test]
    fn lifecycle_control_is_additive_and_tagged() {
        let handoff = Request::PrepareHandoff {
            target_binary_id: "0.25.0:1:2:3:4".into(),
            target_version: "0.25.0".into(),
            target_protocol: PROTOCOL_VERSION,
            target_daemon_revision: DAEMON_REVISION,
            executable: "/usr/local/bin/wsxd".into(),
            restart: false,
            successor: None,
        };
        let encoded = serde_json::to_string(&handoff).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), handoff);

        let response = Response::Lifecycle(DaemonLifecycle {
            protocol: PROTOCOL_VERSION,
            epoch: 7,
            binary_id: "0.21.0:1:2:3:4".into(),
            version: "0.21.0".into(),
            daemon_revision: DAEMON_REVISION,
            started_unix_ms: 11,
            phase: DaemonPhase::ReplacementPending,
            live_runtimes: 2,
            active_clients: 1,
            active_tuis: 1,
            recovered_from_backup: false,
            replacement_target: Some("0.22.0:1:2:3:4".into()),
            replacement_target_version: "0.22.0".into(),
            replacement_blockers: vec![ReplacementBlocker::WorkingAgent],
            last_handoff_error: None,
            launch_context: LaunchContext::Aqua,
        });
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<Response>(&encoded).unwrap(),
            response
        );
    }

    #[test]
    fn legacy_snapshot_defaults_missing_foreground_job_metadata() {
        let response = serde_json::from_str::<Response>(
            r#"{"type":"snapshot","data":{"protocol":8,"epoch":1,"revision":1,"projects":[],"worktrees":[],"sessions":[],"panes":[],"capabilities":{}}}"#,
        )
        .unwrap();

        let Response::Snapshot(snapshot) = response else {
            panic!("expected snapshot response");
        };
        assert!(snapshot.pane_activity.is_empty());
        assert!(!snapshot.capabilities.foreground_jobs);
        assert!(!snapshot.capabilities.live_handoff);
    }

    #[test]
    fn legacy_agent_report_defaults_missing_session_reference() {
        let request = serde_json::from_str::<Request>(
            r#"{"method":"agent_report","params":{"pane_id":1,"provider":"pi","state":"idle","conversation_id":"legacy","capabilities":{}}}"#,
        )
        .unwrap();

        let Request::AgentReport {
            attached,
            presence_id,
            session_ref,
            runtime_generation,
            wake_token,
            capabilities,
            ..
        } = request
        else {
            panic!("expected agent report request");
        };
        assert!(attached);
        assert_eq!(presence_id, None);
        assert_eq!(session_ref, None);
        assert_eq!(runtime_generation, None);
        assert_eq!(wake_token, None);
        assert!(!capabilities.escape_interrupts);
    }

    #[test]
    fn legacy_session_create_defaults_missing_initial_input() {
        let request = serde_json::from_str::<Request>(
            r#"{"method":"session_create","params":{"worktree_id":1,"label":"legacy","command":[],"rows":24,"cols":80}}"#,
        )
        .unwrap();

        let Request::SessionCreate { initial_input, .. } = request else {
            panic!("expected session create request");
        };
        assert_eq!(initial_input, None);
    }

    #[test]
    fn legacy_terminal_wire_defaults_selection_and_pointer_bounds() {
        let full = serde_json::from_str::<TerminalUpdate>(
            r#"{"kind":"full","data":{"pane_id":1,"terminal_id":2,"revision":3,"cols":1,"rows":1,"cells":[["x",null,null,0,0]],"cursor":{"x":0,"y":0,"visible":false,"blinking":false,"shape":0}}}"#,
        )
        .unwrap();
        let TerminalUpdate::Full(full) = full else {
            panic!("expected full terminal update");
        };
        assert!(full.selection.is_empty());

        let patch = serde_json::from_str::<TerminalUpdate>(
            r#"{"kind":"patch","data":{"pane_id":1,"terminal_id":2,"base_revision":3,"revision":4,"cols":1,"rows":1,"changed_rows":[],"cursor":{"x":0,"y":0,"visible":false,"blinking":false,"shape":0}}}"#,
        )
        .unwrap();
        let TerminalUpdate::Patch { selection, .. } = patch else {
            panic!("expected terminal patch");
        };
        assert!(selection.is_empty());

        let mouse = serde_json::from_str::<MouseEvent>(
            r#"{"action":"release","button":"left","x":0,"y":0,"shift":false,"control":false,"alt":false,"super_key":false}"#,
        )
        .unwrap();
        assert!(mouse.in_bounds);
    }

    #[test]
    fn full_terminal_baseline_stays_within_compact_size_budget() {
        let cell = Cell {
            symbol: " ".into(),
            fg: Some([220, 220, 220]),
            bg: Some([8, 9, 11]),
            ..Cell::default()
        };
        let message = TerminalServerMessage::Update(TerminalUpdate::Full(TerminalFrame {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            revision: 1,
            cols: 120,
            rows: 40,
            cells: vec![cell; 120 * 40],
            cursor: Cursor {
                x: 0,
                y: 0,
                visible: true,
                blinking: false,
                shape: 0,
            },
            selection: Vec::new(),
        }));
        let bytes = encode_line(&message).unwrap();
        assert!(
            bytes.len() < 256 * 1024,
            "baseline was {} bytes",
            bytes.len()
        );
    }
}
