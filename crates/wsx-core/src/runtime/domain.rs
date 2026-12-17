use serde::{ser::SerializeTuple, Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, path::PathBuf};

macro_rules! id_type {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        #[serde(transparent)]
        pub struct $name(pub u64);
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
        impl std::str::FromStr for $name {
            type Err = std::num::ParseIntError;
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                value.parse().map(Self)
            }
        }
    };
}

id_type!(ProjectId);
id_type!(WorktreeId);
id_type!(SessionId);
id_type!(PaneId);
id_type!(TerminalId);
id_type!(AgentInstanceId);
id_type!(AgentExchangeId);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSpec {
    pub path: PathBuf,
    pub name: String,
    pub worktrees: Vec<WorktreeSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeSpec {
    pub path: PathBuf,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub path: PathBuf,
    pub name: String,
    pub revision: u64,
    #[serde(default)]
    pub last_agent_active_unix_ms: Option<u64>,
    #[serde(default)]
    pub last_terminal_active_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub id: WorktreeId,
    pub project_id: ProjectId,
    pub path: PathBuf,
    pub branch: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaneLayout {
    Leaf {
        pane_id: PaneId,
    },
    Split {
        axis: SplitAxis,
        ratio_millis: u16,
        first: Box<PaneLayout>,
        second: Box<PaneLayout>,
    },
}

impl PaneLayout {
    pub fn panes(&self, output: &mut Vec<PaneId>) {
        match self {
            Self::Leaf { pane_id } => output.push(*pane_id),
            Self::Split { first, second, .. } => {
                first.panes(output);
                second.panes(output);
            }
        }
    }

    pub fn split(&mut self, target: PaneId, pane_id: PaneId, axis: SplitAxis) -> bool {
        match self {
            Self::Leaf { pane_id: current } if *current == target => {
                *self = Self::Split {
                    axis,
                    ratio_millis: 500,
                    first: Box::new(Self::Leaf { pane_id: target }),
                    second: Box::new(Self::Leaf { pane_id }),
                };
                true
            }
            Self::Split { first, second, .. } => {
                first.split(target, pane_id, axis) || second.split(target, pane_id, axis)
            }
            Self::Leaf { .. } => false,
        }
    }

    pub fn remove(&mut self, target: PaneId) -> bool {
        match self {
            Self::Leaf { .. } => false,
            Self::Split { first, second, .. } => {
                if matches!(first.as_ref(), Self::Leaf { pane_id } if *pane_id == target) {
                    *self = (**second).clone();
                    true
                } else if matches!(second.as_ref(), Self::Leaf { pane_id } if *pane_id == target) {
                    *self = (**first).clone();
                    true
                } else {
                    first.remove(target) || second.remove(target)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlacement {
    Before,
    After,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub worktree_id: WorktreeId,
    pub label: String,
    pub primary_pane: PaneId,
    pub focused_pane: PaneId,
    pub panes: Vec<PaneId>,
    pub layout: PaneLayout,
    pub revision: u64,
    /// A program wsx launches itself: wsxd removes the session when its last pane exits.
    #[serde(default)]
    pub ends_with_program: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Unknown,
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

const MAX_AGENT_SESSION_ID_BYTES: usize = 512;
const MAX_AGENT_SESSION_PATH_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentSessionRefKind {
    Id,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentSessionRef {
    pub kind: AgentSessionRefKind,
    pub value: String,
    /// Adapter-reported history, not a resume argument. See docs/agent-orchestration.md.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<PathBuf>,
    /// Where and with which config root the agent ran; a resume reuses both.
    /// See docs/agent-orchestration.md "Resumed agents".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<AgentLaunch>,
}

/// The agent's cwd and the config-root variables it had set (`CLAUDE_CONFIG_DIR`, ...).
/// A variable of the provider that is absent here was unset.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentLaunch {
    pub cwd: PathBuf,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
}

impl AgentSessionRef {
    pub fn with_launch(mut self, launch: AgentLaunch) -> Option<Self> {
        let valid_cwd = launch.cwd.is_absolute()
            && launch
                .cwd
                .to_str()
                .is_some_and(|cwd| valid_agent_session_value(cwd, MAX_AGENT_SESSION_PATH_BYTES));
        let valid_environment = launch.environment.iter().all(|(name, value)| {
            !name.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                && valid_agent_session_value(value, MAX_AGENT_SESSION_PATH_BYTES)
        });
        if !valid_cwd || !valid_environment {
            return None;
        }
        self.launch = Some(launch);
        Some(self)
    }

    pub fn with_transcript_path(mut self, path: String) -> Option<Self> {
        if !valid_agent_session_value(&path, MAX_AGENT_SESSION_PATH_BYTES)
            || !PathBuf::from(&path).is_absolute()
        {
            return None;
        }
        self.transcript_path = Some(PathBuf::from(path));
        Some(self)
    }

    pub fn id(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        (valid_agent_session_value(&value, MAX_AGENT_SESSION_ID_BYTES) && !value.starts_with('-'))
            .then_some(Self {
                kind: AgentSessionRefKind::Id,
                value,
                transcript_path: None,
                launch: None,
            })
    }

    pub fn path(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        (valid_agent_session_value(&value, MAX_AGENT_SESSION_PATH_BYTES)
            && PathBuf::from(&value).is_absolute())
        .then_some(Self {
            kind: AgentSessionRefKind::Path,
            value,
            transcript_path: None,
            launch: None,
        })
    }
}

fn valid_agent_session_value(value: &str, max_bytes: usize) -> bool {
    !value.is_empty() && value.len() <= max_bytes && !value.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AgentCapabilities {
    pub prompt: bool,
    pub resume: bool,
    pub lifecycle: bool,
    pub escape_interrupts: bool,
    /// The agent's hook reports which prompt each turn took (`PromptReceived`), so a round
    /// it never took ends as not taken (docs/agent-orchestration.md "Taken, not typed").
    pub prompt_receipts: bool,
}

fn default_attached() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: AgentInstanceId,
    pub provider: String,
    pub state: AgentState,
    /// When `state` began, as wsxd saw it (Unix ms). Daemons before revision 28 omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_since_unix_ms: Option<u64>,
    #[serde(default = "default_attached")]
    pub attached: bool,
    /// Opt-in resident adapter identity; absent for event-only integrations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_id: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub session_ref: Option<AgentSessionRef>,
    pub capabilities: AgentCapabilities,
    pub source: String,
    /// The agent compacts its conversation now: Claude's /compact, an automatic compaction
    /// inside a turn, or an idle one between turns, from its PreCompact report to its
    /// PostCompact report or the next report (docs/agent-reporting.md "Claude compaction").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compacting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AgentExchangeAccess {
    #[default]
    ReadOnly,
    Writer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AgentExchangeState {
    #[default]
    Submitted,
    Delivered,
    Accepted,
    DeliveryFailed,
    WorkingObserved,
    BlockedObserved,
    // ^ `completed`: an exchange saved before daemon revision 55.
    #[serde(alias = "completed")]
    DoneObserved,
    ErrorObserved,
    CancelRequested,
    Cancelled,
    Expired,
    Interrupted,
    TargetExited,
    TargetReplaced,
}

impl AgentExchangeState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::DoneObserved
                | Self::ErrorObserved
                | Self::DeliveryFailed
                | Self::Cancelled
                | Self::Expired
                | Self::Interrupted
                | Self::TargetExited
                | Self::TargetReplaced
        )
    }

    pub fn is_wait_boundary(self) -> bool {
        self.is_terminal() || self == Self::BlockedObserved
    }

    pub fn can_continue(self) -> bool {
        self.is_terminal() || self == Self::BlockedObserved
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AgentExchangeEvidence {
    #[default]
    IntentPersisted,
    PtyDelivery,
    // ^ `request_bound`: an exchange saved before daemon revision 55.
    #[serde(alias = "request_bound")]
    PaneLifecycle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentExchange {
    pub id: AgentExchangeId,
    pub pane_id: PaneId,
    pub session_id: SessionId,
    pub worktree_id: WorktreeId,
    pub project_id: ProjectId,
    pub agent_id: AgentInstanceId,
    pub provider: String,
    pub runtime_generation: String,
    pub round: u32,
    pub access: AgentExchangeAccess,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write_claims: Vec<PathBuf>,
    pub state: AgentExchangeState,
    #[serde(default)]
    pub evidence: AgentExchangeEvidence,
    pub created_unix_ms: u64,
    pub updated_unix_ms: u64,
    pub deadline_unix_ms: u64,
    pub delivery_revision: u64,
    /// Why this round was not delivered, as `code: message`. Set with `DeliveryFailed`
    /// and cleared by the next round (docs/agent-orchestration.md "Delivery failure").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// Caller-chosen key of the request that created this exchange.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Caller-chosen key of the continuation that started the current round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_key: Option<String>,
    /// The current round is a command typed as written, without the exchange line, so a
    /// prompt receipt cannot name it (docs/agent-orchestration.md "Taken, not typed").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub command: bool,
    pub revision: u64,
}

/// The prompt an agent's own hook saw a turn take: one wsx round, named by its exchange
/// line, or another prompt, such as one a person typed in the terminal.
/// ref: docs/agent-orchestration.md "Taken, not typed"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptReceived {
    Round {
        exchange: AgentExchangeId,
        round: u32,
    },
    Other,
}

/// The start of the line that wsxd puts before the prompt of one round.
/// ^ docs/agent-orchestration.md "Result of a round": wsxd writes it and the result reader
/// finds the round by it in the provider's saved history, so both use this one function.
pub fn agent_exchange_envelope_start(id: AgentExchangeId, round: u32) -> String {
    format!("[wsx exchange {id}, round {round}, ")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub id: PaneId,
    pub terminal_id: TerminalId,
    pub session_id: SessionId,
    pub label: String,
    pub agent: Option<AgentInfo>,
    pub exited: bool,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanePorts {
    pub pane_id: PaneId,
    pub tcp: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneActivity {
    pub pane_id: PaneId,
    pub foreground_job: bool,
    /// When the pane's program last printed or got input, unix ms: the idle clock of `stale`
    /// (docs/tasks.md "Stale worktrees"). 0: a daemon that does not say.
    #[serde(default)]
    pub last_io_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub protocol: u32,
    pub epoch: u64,
    pub revision: u64,
    pub projects: Vec<Project>,
    pub worktrees: Vec<Worktree>,
    pub sessions: Vec<Session>,
    pub panes: Vec<Pane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listening_ports: Vec<PanePorts>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pane_activity: Vec<PaneActivity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_sidecars: Vec<PluginSidecarDescriptor>,
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Capabilities {
    pub worktree_review_available: bool,
    pub resume_shell_fallback: bool,
    pub listening_ports: bool,
    pub foreground_jobs: bool,
    pub lifecycle_coordination: bool,
    pub version_coordination: bool,
    pub daemon_revision_coordination: bool,
    pub live_handoff: bool,
    pub agent_exchanges: bool,
    pub raw_terminal_stream: bool,
    // ^ docs/daemon-live-upgrade.md: accepts a restart handoff into its own build.
    pub daemon_restart: bool,
    // ^ docs/agent-orchestration.md "Commands": types a one-line slash command as written.
    pub exchange_command: bool,
    // ^ docs/agent-orchestration.md "Steer": types a message into a working Claude.
    pub agent_steer: bool,
    // ^ A frame stream subscriber that asks gets a heartbeat while its pane is quiet.
    pub stream_heartbeat: bool,
    // ^ docs/daemon-live-upgrade.md "Adopt": hands off to a successor the caller starts.
    pub caller_started_handoff: bool,
    // ^ docs/daemon-state-store.md "Sessions that end with their program".
    pub launch_session_ends: bool,
}

/// Which launchd context a process runs in: `wsx daemon adopt` moves wsxd into a better one
/// (docs/design/boot-without-login.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LaunchContext {
    /// Its launchd bootstrap port is dead: no system service answers (the 2026-12-16 failure).
    Broken,
    /// A launchd domain without the desktop: a boot LaunchDaemon or an SSH login.
    Headless,
    /// The desktop login: its panes reach the pasteboard, `open` and Keychain prompts.
    Aqua,
    /// An older daemon, or a context this client does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

impl LaunchContext {
    /// Worst first: `Unknown` < `Broken` < `Headless` < `Aqua`.
    pub fn rank(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Broken => 1,
            Self::Headless => 2,
            Self::Aqua => 3,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Broken => "broken",
            Self::Headless => "headless",
            Self::Aqua => "aqua",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DaemonPhase {
    #[default]
    Ready,
    ReplacementPending,
    Stopping,
    // ^ A newer daemon may report a phase this client does not know.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonLifecycle {
    pub protocol: u32,
    pub epoch: u64,
    pub binary_id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub daemon_revision: u32,
    pub started_unix_ms: u64,
    pub phase: DaemonPhase,
    pub live_runtimes: usize,
    pub active_clients: usize,
    #[serde(default)]
    pub active_tuis: usize,
    pub recovered_from_backup: bool,
    #[serde(default)]
    pub replacement_target: Option<String>,
    #[serde(default)]
    pub replacement_target_version: String,
    #[serde(default)]
    pub replacement_blockers: Vec<ReplacementBlocker>,
    /// The last live handoff that rolled back in this daemon, if any. ref:
    /// docs/daemon-live-upgrade.md "A failed handoff"
    #[serde(default)]
    pub last_handoff_error: Option<HandoffError>,
    /// Where this daemon runs (docs/design/boot-without-login.md).
    #[serde(default)]
    pub launch_context: LaunchContext,
}

/// Why a live handoff rolled back: the step that failed and its error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffError {
    pub unix_ms: u64,
    /// `validate`, `pause`, `export`, `spawn`, `send`, `publish`, `ready`, `ownership`, `commit`
    /// or `owned`.
    pub step: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiClientPresence {
    pub instance_id: u64,
    pub version: String,
    pub target_binary_id: String,
    #[serde(default)]
    pub target_daemon_revision: u32,
    // ^ docs/daemon-live-upgrade.md: the newest protocol this TUI reconnects to
    // after a live handoff. Zero is a legacy TUI that must leave first.
    #[serde(default)]
    pub max_protocol: u32,
    // ^ docs/daemon-live-upgrade.md: this TUI replaces its own process with the installed
    // wsx after a handoff, so a lower `max_protocol` does not defer the handoff.
    #[serde(default)]
    pub follows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplacementDisposition {
    Deferred,
    Stopping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplacementBlocker {
    OtherTui,
    WorkingAgent,
    ListenerScanPending,
    ForegroundJob,
    ListeningPort,
    LegacyDaemon,
    PendingTarget,
    HandoffUnavailable,
    // ^ A newer daemon may report a blocker this client does not know.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CellModifiers {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    pub dim: bool,
    pub strike: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CellWidth {
    #[default]
    Narrow,
    Wide,
    SpacerHead,
    SpacerTail,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cell {
    pub symbol: String,
    pub fg: Option<[u8; 3]>,
    pub bg: Option<[u8; 3]>,
    pub modifiers: CellModifiers,
    pub width: CellWidth,
}

impl CellModifiers {
    fn bits(self) -> u8 {
        u8::from(self.bold)
            | (u8::from(self.italic) << 1)
            | (u8::from(self.underline) << 2)
            | (u8::from(self.inverse) << 3)
            | (u8::from(self.dim) << 4)
            | (u8::from(self.strike) << 5)
    }

    fn from_bits(bits: u8) -> Result<Self, &'static str> {
        if bits & !0x3f != 0 {
            return Err("terminal cell modifier bits are invalid");
        }
        Ok(Self {
            bold: bits & 1 != 0,
            italic: bits & 2 != 0,
            underline: bits & 4 != 0,
            inverse: bits & 8 != 0,
            dim: bits & 16 != 0,
            strike: bits & 32 != 0,
        })
    }
}

impl CellWidth {
    fn code(self) -> u8 {
        match self {
            Self::Narrow => 0,
            Self::Wide => 1,
            Self::SpacerHead => 2,
            Self::SpacerTail => 3,
        }
    }

    fn from_code(code: u8) -> Result<Self, &'static str> {
        match code {
            0 => Ok(Self::Narrow),
            1 => Ok(Self::Wide),
            2 => Ok(Self::SpacerHead),
            3 => Ok(Self::SpacerTail),
            _ => Err("terminal cell width code is invalid"),
        }
    }
}

impl Serialize for Cell {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut tuple = serializer.serialize_tuple(5)?;
        tuple.serialize_element(&self.symbol)?;
        tuple.serialize_element(&self.fg)?;
        tuple.serialize_element(&self.bg)?;
        tuple.serialize_element(&self.modifiers.bits())?;
        tuple.serialize_element(&self.width.code())?;
        tuple.end()
    }
}

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let (symbol, fg, bg, modifier_bits, width_code) =
            <(String, Option<[u8; 3]>, Option<[u8; 3]>, u8, u8)>::deserialize(deserializer)?;
        Ok(Self {
            symbol,
            fg,
            bg,
            modifiers: CellModifiers::from_bits(modifier_bits).map_err(serde::de::Error::custom)?,
            width: CellWidth::from_code(width_code).map_err(serde::de::Error::custom)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub visible: bool,
    pub blinking: bool,
    pub shape: u8,
}

// ^ [[Terminal Presentation and Latency]] Range changes must stay aligned with
// Ghostty projection, legacy protocol defaults, daemon lease cleanup, and TUI rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSelectionRange {
    pub row: u16,
    pub start_col: u16,
    pub end_col: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalFrame {
    pub pane_id: PaneId,
    pub terminal_id: TerminalId,
    pub revision: u64,
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
    pub cursor: Cursor,
    #[serde(default)]
    pub selection: Vec<TerminalSelectionRange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRowPatch {
    pub row: u16,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum TerminalUpdate {
    Full(TerminalFrame),
    Patch {
        pane_id: PaneId,
        terminal_id: TerminalId,
        base_revision: u64,
        revision: u64,
        cols: u16,
        rows: u16,
        changed_rows: Vec<TerminalRowPatch>,
        cursor: Cursor,
        #[serde(default)]
        selection: Vec<TerminalSelectionRange>,
    },
}

impl TerminalUpdate {
    pub fn identity(&self) -> (PaneId, TerminalId) {
        match self {
            Self::Full(frame) => (frame.pane_id, frame.terminal_id),
            Self::Patch {
                pane_id,
                terminal_id,
                ..
            } => (*pane_id, *terminal_id),
        }
    }

    pub fn revision(&self) -> u64 {
        match self {
            Self::Full(frame) => frame.revision,
            Self::Patch { revision, .. } => *revision,
        }
    }

    pub fn apply_to(self, frame: &mut Option<TerminalFrame>) -> Result<(), &'static str> {
        let (
            pane_id,
            terminal_id,
            base_revision,
            revision,
            cols,
            rows,
            changed_rows,
            cursor,
            selection,
        ) = match self {
            Self::Full(full) => {
                if full.rows == 0
                    || full.cols == 0
                    || full.cells.len() != usize::from(full.cols) * usize::from(full.rows)
                    || !valid_terminal_selection(&full.selection, full.rows, full.cols)
                {
                    return Err("terminal full frame dimensions are invalid");
                }
                *frame = Some(full);
                return Ok(());
            }
            Self::Patch {
                pane_id,
                terminal_id,
                base_revision,
                revision,
                cols,
                rows,
                changed_rows,
                cursor,
                selection,
            } => (
                pane_id,
                terminal_id,
                base_revision,
                revision,
                cols,
                rows,
                changed_rows,
                cursor,
                selection,
            ),
        };
        if rows == 0
            || cols == 0
            || changed_rows.len() > usize::from(rows)
            || !valid_terminal_selection(&selection, rows, cols)
        {
            return Err("terminal patch dimensions are invalid");
        }
        let current = frame.as_mut().ok_or("terminal patch has no baseline")?;
        if current.pane_id != pane_id
            || current.terminal_id != terminal_id
            || current.revision != base_revision
            || current.cols != cols
            || current.rows != rows
            || current.cells.len() != usize::from(cols) * usize::from(rows)
        {
            return Err("terminal patch baseline does not match");
        }
        // ^ Check every row before the first write: a bad patch leaves the frame as it was.
        if changed_rows
            .iter()
            .any(|patch| patch.row >= rows || patch.cells.len() != usize::from(cols))
        {
            return Err("terminal patch row is invalid");
        }
        for patch in changed_rows {
            let start = usize::from(patch.row) * usize::from(cols);
            current.cells[start..start + usize::from(cols)].clone_from_slice(&patch.cells);
        }
        current.revision = revision;
        current.cursor = cursor;
        current.selection = selection;
        Ok(())
    }
}

fn valid_terminal_selection(selection: &[TerminalSelectionRange], rows: u16, cols: u16) -> bool {
    selection.len() <= usize::from(rows)
        && selection.iter().all(|range| {
            range.row < rows && range.start_col <= range.end_col && range.end_col < cols
        })
        && selection.windows(2).all(|pair| pair[0].row < pair[1].row)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCode {
    Text,
    Enter,
    Backspace,
    Tab,
    Escape,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Function(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub text: String,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    pub repeat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseEvent {
    pub action: MouseAction,
    pub button: MouseButton,
    pub x: u16,
    pub y: u16,
    #[serde(default = "default_true")]
    pub in_bounds: bool,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSurface {
    TerminalRight,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSidecarSpec {
    pub surface: PluginSurface,
    pub priority: i32,
    pub minimum_columns: u16,
    pub preferred_width: u16,
    pub refresh_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSidecarDescriptor {
    pub plugin_id: String,
    pub title: String,
    pub spec: PluginSidecarSpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PluginTone {
    #[default]
    Normal,
    Muted,
    Accent,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginViewRow {
    pub badge: String,
    pub primary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<String>,
    pub value: String,
    #[serde(default)]
    pub tone: PluginTone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginViewPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
    #[serde(default)]
    pub rows: Vec<PluginViewRow>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub remaining: usize,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSidecarView {
    pub plugin_id: String,
    pub title: String,
    pub epoch: u64,
    pub pane_id: PaneId,
    pub worktree_id: WorktreeId,
    pub generation: u64,
    pub payload: PluginViewPayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub api_version: u32,
    pub id: String,
    pub name: String,
    pub command: Vec<String>,
    pub events: Vec<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<PluginSidecarSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_review: Option<super::ReviewSpec>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_plugin_manifest_without_sidecar_deserializes() {
        let manifest: PluginManifest = serde_json::from_str(
            r#"{"api_version":1,"id":"legacy","name":"Legacy","command":["/plugin"],"events":["session.created"],"enabled":true}"#,
        )
        .unwrap();
        assert!(manifest.sidecar.is_none());
        assert!(manifest.worktree_review.is_none());
    }

    #[test]
    fn legacy_snapshot_without_plugin_sidecars_deserializes() {
        let snapshot: Snapshot = serde_json::from_str(
            r#"{"protocol":11,"epoch":1,"revision":2,"projects":[],"worktrees":[],"sessions":[],"panes":[],"capabilities":{}}"#,
        )
        .unwrap();
        assert!(snapshot.plugin_sidecars.is_empty());
    }

    #[test]
    fn old_project_json_without_activity_deserializes() {
        let project: Project =
            serde_json::from_str(r#"{"id":1,"path":"/repo","name":"repo","revision":2}"#).unwrap();
        assert_eq!(project.last_agent_active_unix_ms, None);
        assert_eq!(project.last_terminal_active_unix_ms, None);
    }

    #[test]
    fn legacy_agent_info_defaults_to_attached() {
        let agent: AgentInfo = serde_json::from_str(
            r#"{"id":1,"provider":"pi","state":"idle","capabilities":{},"source":"adapter"}"#,
        )
        .unwrap();
        assert!(agent.attached);
    }

    #[test]
    fn split_and_remove_preserve_pane_identity() {
        let mut layout = PaneLayout::Leaf { pane_id: PaneId(1) };
        assert!(layout.split(PaneId(1), PaneId(2), SplitAxis::Vertical));
        let mut panes = Vec::new();
        layout.panes(&mut panes);
        assert_eq!(panes, vec![PaneId(1), PaneId(2)]);
        assert!(layout.remove(PaneId(1)));
        assert_eq!(layout, PaneLayout::Leaf { pane_id: PaneId(2) });
    }

    #[test]
    fn terminal_cell_compact_wire_round_trips_width_and_style() {
        let cell = Cell {
            symbol: "界".into(),
            fg: Some([1, 2, 3]),
            bg: Some([4, 5, 6]),
            modifiers: CellModifiers {
                bold: true,
                underline: true,
                ..CellModifiers::default()
            },
            width: CellWidth::Wide,
        };
        let encoded = serde_json::to_string(&cell).unwrap();
        assert_eq!(encoded, r#"["界",[1,2,3],[4,5,6],5,1]"#);
        assert_eq!(serde_json::from_str::<Cell>(&encoded).unwrap(), cell);
        assert!(serde_json::from_str::<Cell>(r#"["x",null,null,64,0]"#).is_err());
        assert!(serde_json::from_str::<Cell>(r#"["x",null,null,0,4]"#).is_err());
    }

    #[test]
    fn terminal_full_frame_rejects_invalid_cell_count() {
        let mut baseline = None;
        assert!(TerminalUpdate::Full(TerminalFrame {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            revision: 1,
            cols: 2,
            rows: 2,
            cells: vec![Cell::default(); 3],
            cursor: Cursor {
                x: 0,
                y: 0,
                visible: false,
                blinking: false,
                shape: 0,
            },
            selection: Vec::new(),
        })
        .apply_to(&mut baseline)
        .is_err());
        assert!(baseline.is_none());

        assert!(TerminalUpdate::Full(TerminalFrame {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            revision: 1,
            cols: 2,
            rows: 2,
            cells: vec![Cell::default(); 4],
            cursor: Cursor {
                x: 0,
                y: 0,
                visible: false,
                blinking: false,
                shape: 0,
            },
            selection: vec![TerminalSelectionRange {
                row: 0,
                start_col: 0,
                end_col: 2,
            }],
        })
        .apply_to(&mut baseline)
        .is_err());
        assert!(baseline.is_none());
    }

    #[test]
    fn terminal_patch_requires_and_updates_the_exact_baseline() {
        let cursor = Cursor {
            x: 0,
            y: 0,
            visible: true,
            blinking: false,
            shape: 0,
        };
        let mut frame = Some(TerminalFrame {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            revision: 3,
            cols: 2,
            rows: 2,
            cells: vec![Cell::default(); 4],
            cursor,
            selection: Vec::new(),
        });
        TerminalUpdate::Patch {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            base_revision: 3,
            revision: 4,
            cols: 2,
            rows: 2,
            changed_rows: vec![TerminalRowPatch {
                row: 1,
                cells: vec![
                    Cell {
                        symbol: "x".into(),
                        ..Cell::default()
                    },
                    Cell::default(),
                ],
            }],
            cursor: Cursor {
                x: 1,
                y: 1,
                ..cursor
            },
            selection: vec![TerminalSelectionRange {
                row: 1,
                start_col: 0,
                end_col: 1,
            }],
        }
        .apply_to(&mut frame)
        .unwrap();
        let frame = frame.unwrap();
        assert_eq!(frame.revision, 4);
        assert_eq!(frame.cells[2].symbol, "x");
        assert_eq!((frame.cursor.x, frame.cursor.y), (1, 1));
        assert_eq!(frame.selection.len(), 1);

        let mut frame = Some(frame);
        assert!(TerminalUpdate::Patch {
            pane_id: PaneId(1),
            terminal_id: TerminalId(2),
            base_revision: 3,
            revision: 5,
            cols: 2,
            rows: 2,
            changed_rows: vec![],
            cursor,
            selection: Vec::new(),
        }
        .apply_to(&mut frame)
        .is_err());
    }
}
