use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::runtime::{AgentState, PaneId, PaneLayout, SessionId, TerminalId};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceState {
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub name: String,
    pub path: PathBuf,
    pub default_branch: String,
    pub last_agent_active_unix_ms: Option<u64>,
    pub last_terminal_active_unix_ms: Option<u64>,
    pub worktrees: Vec<WorktreeInfo>,
    #[serde(skip)]
    pub routines: Vec<crate::routine::RoutineView>,
    #[serde(skip)]
    pub routine_revision: u64,
    #[serde(skip)]
    pub routines_expanded: bool,
    #[serde(skip)]
    pub config: Option<ProjectConfig>,
    #[serde(skip)]
    pub expanded: bool,
    #[serde(skip)]
    pub missing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefaultSessionConfig {
    pub enabled: bool,
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeInitialSession {
    Disabled,
    Shell,
    Command(String),
}

#[derive(Debug, Clone, Default)]
pub struct ProjectConfig {
    pub post_create: Option<String>,
    pub copy_includes: Vec<String>,
    pub copy_excludes: Vec<String>,
    /// Explicit Git subtree roots relative to the project worktree.
    pub git_subtrees: Vec<PathBuf>,
    pub branch_prefix: String,
    pub default_session: Option<DefaultSessionConfig>,
    pub tasks: TaskConfig,
    /// `panels:` of `wsx.config.yml` (docs/panels.md).
    pub panels: Vec<crate::panel::PanelConfig>,
    /// `memory.areas` of `wsx.config.yml`: `(glob of files, brief file)` (docs/memory.md "Start set").
    pub memory_areas: Vec<(String, String)>,
    /// Migration or parse feedback for the TUI; never affects worktree behavior.
    pub notice: Option<String>,
}

pub(crate) const DEFAULT_CHECK_TIMEOUT_SECS: u64 = 20 * 60;
/// 1 GiB: about 17 times the largest project's captures when measured (2026-11-11, 58 MB).
const DEFAULT_CAPTURE_BUDGET_MB: u64 = 1024;
/// ^ Ten minutes: the lands of one burst deploy once.
const DEFAULT_DEPLOY_QUIET_SECS: u64 = 600;

/// One `tasks.scenarios` entry: its command and the path globs whose change runs it (none: it
/// runs only when a worker names it). ref: docs/tasks.md "Scenarios"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub command: String,
    pub paths: Vec<String>,
}

/// The `tasks:` section of `wsx.config.yml` (docs/tasks.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskConfig {
    pub adapter: String,
    pub model: String,
    /// `tasks.agent.smallModel`: the model of a `task new --size small` task; empty is
    /// `sonnet` for the `claude` adapter, else `model`. ref: docs/tasks.md "Workflow"
    pub small_model: String,
    /// `tasks.agent.planOnlyModels`: a task started on one of these runs only its plan step
    /// on it; every later step runs on `model`. Default `[fable]`; `[]` turns it off.
    /// ref: docs/tasks.md "Workflow"
    pub plan_only_models: Vec<String>,
    /// `tasks.agent.effort` and `tasks.chats.effort`: passed to every launch as Claude's
    /// `--effort` or Pi's `--thinking`. Default `high` on every model; `medium` only by an
    /// explicit setting, for opus workers.
    /// ref: docs/tasks.md "Agents"
    pub effort: String,
    pub chats_effort: String,
    /// `tasks.chats.standIns`: global agent names, in order, that may stand in for a held
    /// chat (`agent::stand_in`). ref: docs/tasks.md "Agents"
    pub chats_stand_ins: Vec<String>,
    /// Context size after which a worker's next turn starts a fresh conversation from its
    /// handoff notes (`tasks.agent.rotateTokens`). ref: docs/tasks.md "Context rotation"
    pub rotate_tokens: u64,
    /// Idle seconds after which a worker's next turn also starts a fresh conversation, when
    /// its context is at least half of `rotate_tokens`: the prompt cache is gone, so a resume
    /// writes the whole context again (`tasks.agent.rotateIdleSeconds`, 0 = never).
    pub rotate_idle_seconds: u64,
    /// Seconds after the last answer at which a worker or the lead that waits on
    /// something the host knows gets a ping turn that keeps its prompt cache warm
    /// (`tasks.agent.keepWarmSeconds`, 0 = never). ref: docs/tasks.md "Context rotation"
    pub keep_warm_seconds: u64,
    pub workflow: TaskWorkflow,
    pub checks: Vec<String>,
    /// `tasks.scenarios`: named end-to-end commands. The host runs the ones a change's paths
    /// touch after a result; a worker runs any through `check-run <name>` (docs/tasks.md "Scenarios").
    pub scenarios: std::collections::BTreeMap<String, Scenario>,
    /// `tasks.scenarioFree`: globs of paths that need no scenario, such as docs.
    pub scenario_free: Vec<String>,
    /// `tasks.contracts`: globs of the files that hold decided behavior (scenario asserts). A
    /// land that changes a line of one needs the owner (docs/tasks.md "Contracts").
    pub contracts: Vec<String>,
    /// `tasks.env`: set for the worker's commands and for the checks, the same in both.
    pub env: std::collections::BTreeMap<String, String>,
    /// `tasks.profiles` over the shipped ones, by name (docs/tasks.md "Profiles").
    pub profiles: std::collections::BTreeMap<String, crate::task::profile::Profile>,
    /// Seconds one check may run before its process group is killed.
    pub check_timeout_secs: u64,
    /// Free disk a task needs before an agent turn or its checks; below it the task waits
    /// (docs/tasks.md "Checks, revisions and report").
    pub min_free_gb: u64,
    /// `tasks.reclaimBelowGb`: free disk under which the idle copies' build folders go (above
    /// `min_free_gb`, docs/tasks.md "Build output").
    pub reclaim_below_gb: u64,
    /// `tasks.warmCopies`: how many of the project's task copies keep their build folder; the
    /// longest idle of the others lose it (docs/tasks.md "Build output").
    pub warm_copies: usize,
    /// `tasks.dropIdleHours`: a copy idle this long loses its build folder at any free disk;
    /// 0 is off.
    pub drop_idle_hours: u64,
    /// `tasks.ownerReminder`: when the owner is reminded of a task that waits on them.
    pub owner_reminder: OwnerReminderConfig,
    /// `tasks.turns`: the gate a worker turn starts through.
    pub turns: TurnGate,
    /// The project's file names it; else the owner config's applies (`config::reminder`).
    pub owner_reminder_own: bool,
    /// `tasks.boundary.writable`, read from the owner config only: folders under `/Volumes`
    /// an agent may write (docs/tasks.md "Permissions").
    pub writable: Vec<std::path::PathBuf>,
    /// `tasks.captureBudgetMb`: the most a project's kept look pictures may take; over it the
    /// chat host removes those of the oldest ended tasks (docs/tasks.md "Looks").
    pub capture_budget_mb: u64,
    /// Whether the lead's land, deploy and release need the owner's approval (only a
    /// release does by default: docs/tasks.md "Approvals").
    pub land_approve: bool,
    /// Whether the host lands a task as soon as its checks pass (docs/tasks.md "Landing").
    pub land_auto: bool,
    /// `tasks.land.mode: pr`: a land pushes the task's branch and opens a pull request instead
    /// of moving the default branch (docs/tasks.md "Landing").
    pub land_pr: bool,
    pub deploy_approve: bool,
    /// Whether a land of the default branch deploys it (docs/tasks.md "Deploy and release").
    pub deploy_auto: bool,
    /// `tasks.deploy.quietMinutes` in seconds: the default branch must stay unchanged this long
    /// before the deploy after a land runs, so a burst of lands deploys once; 0 deploys at each
    /// land (docs/tasks.md "Deploy and release").
    pub deploy_quiet_secs: u64,
    pub release_approve: bool,
    /// Shell commands that deploy or release one default-branch commit.
    pub deploy_command: Option<String>,
    pub release_command: Option<String>,
    /// The project lead (`tasks.chats`).
    /// `tasks.lead.name`: the name the owner reads instead of the project's, when set.
    pub lead_name: Option<String>,
    /// `tasks.chats.adapter`: the lead's headless adapter (docs/tasks.md "Agents").
    pub chats_adapter: String,
    pub chats_model: String,
    /// The model of a turn with only wsx's events and no review due; `None` (`off`) keeps
    /// `chats_model`. ref: docs/tasks.md "Chat host"
    pub chats_event_model: Option<String>,
    /// `tasks.chats.threadPastDays`: a thread nothing waits on, read, with no message for this
    /// many days is past and leaves the Threads list (`thread::set_life`).
    pub chats_thread_past_days: u32,
    /// `tasks.chats.rotateTokens` when the owner set it; else `None`, and
    /// `chats_rotate_limit` decides by adapter.
    pub chats_rotate_tokens: Option<u64>,
    /// `tasks.lead.model`: the lead's model (the main chat), `same` for
    /// `chats_model`; `None` takes `lead_model`'s default. ref: docs/tasks.md "Lead"
    pub lead_model: Option<String>,
    /// `tasks.lead.rotateTokens`; `None` takes `chats_rotate_limit`'s default.
    pub lead_rotate_tokens: Option<u64>,
    /// `tasks.prune.idleDays` in seconds: a session idle this long is closed; 0 is off.
    /// ref: docs/tasks.md "Stale worktrees"
    pub prune_idle_secs: u64,
    /// `tasks.prune.removeDays` in seconds: an idle, clean, merged or pushed worktree is
    /// removed; 0 is off.
    pub prune_remove_secs: u64,
    /// `tasks.prune.scratchDays` in seconds: an entry of a checkout's `.work` that nothing
    /// changed this long is removed; 0 is off.
    pub prune_scratch_secs: u64,
    /// `tasks.prune.droppedDays` in seconds: how long the ref of what a discard dropped is
    /// kept; 0 keeps it.
    pub prune_dropped_secs: u64,
    /// `tasks.prune.sweepMinutes` in seconds: how often the repo service's cleanup pass runs
    /// besides its start and a task's end. ref: docs/tasks.md "Close"
    pub prune_sweep_secs: u64,
}

/// `tasks.workflow`: the project's own words for each fixed stage; wsx's defaults name no
/// skill. ref: docs/tasks.md "Workflow"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskWorkflow {
    /// Added to every worker's instructions.
    pub build: String,
    /// Added to the review job's instructions (docs/tasks.md "Review").
    pub review: String,
    /// The worker's turns in order, each one step; empty is one build turn. The project's
    /// steps, or else the owner's in `~/.config/wsx/wsx.config.yml`.
    pub steps: Vec<WorkflowStep>,
}

/// One step of `tasks.workflow.steps`: the host sends `prompt` as its own worker turn.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize)]
pub struct WorkflowStep {
    pub name: String,
    pub prompt: String,
}

impl WorkflowStep {
    /// The owner skills the prompt names, each written `owner:<name>`: the one reading of a
    /// workflow's skills. ref: docs/tasks.md "Workflow"
    pub fn skills(&self) -> Vec<&str> {
        self.prompt
            .split("owner:")
            .skip(1)
            .map(|rest| {
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(rest.len());
                &rest[..end]
            })
            .filter(|name| !name.is_empty())
            .collect()
    }
}

impl Default for TaskWorkflow {
    fn default() -> Self {
        Self {
            build: "Keep the change lean: reuse what exists, remove what your change makes \
                    dead, and simplify the diff before you finish."
                .into(),
            review: String::new(),
            steps: Vec::new(),
        }
    }
}

/// The effort levels both Claude Code (`--effort`) and Pi (`--thinking`) take.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The effort of a `task new --size small` task: high on every model, never lower.
pub const SMALL_EFFORT: &str = "high";

/// Context size after which a chat's next turn starts a fresh conversation, the one rule:
/// the owner's `rotateTokens` wins; else 400000 for Claude (its 1M window, so a conversation
/// is kept longer) and 150000 for any other adapter. ref: docs/tasks.md "Chat host"
pub fn chats_rotate_limit(explicit: Option<u64>, adapter: &str) -> u64 {
    explicit.unwrap_or(if adapter == "claude" {
        400_000
    } else {
        150_000
    })
}

impl TaskConfig {
    /// The lead's model: `leadModel`; unset or `same`, `tasks.chats.model`, as every chat's.
    /// ref: docs/tasks.md "Lead"
    pub fn lead_model(&self) -> &str {
        match self.lead_model.as_deref() {
            Some("same") | None => &self.chats_model,
            Some(model) => model,
        }
    }

    /// The model of a `task new --size small` task (`tasks.agent.smallModel`).
    pub fn small_model(&self) -> &str {
        match (self.small_model.is_empty(), self.adapter.as_str()) {
            (false, _) => &self.small_model,
            (true, "claude") => "sonnet",
            (true, _) => &self.model,
        }
    }

    /// The lead's name as the owner reads it: `tasks.lead.name`, else its project's
    /// name (docs/tasks.md "Config").
    pub fn lead_shown_name<'a>(&'a self, project: &'a str) -> &'a str {
        self.lead_name.as_deref().unwrap_or(project)
    }
}

/// The owner's reminder of a wait on them: the first after `first_hours`, then one each
/// `every_hours`. These defaults are their only copy. ref: docs/tasks.md "Chat host" (Stalls)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerReminderConfig {
    pub enabled: bool,
    pub first_hours: u64,
    pub every_hours: u64,
}

/// `tasks.turns`: when a worker turn may start on this Mac (docs/design/scheduler.md "Turns"). One
/// queue serves the whole Mac, so it is read from the owner config only. These defaults are their
/// only copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnGate {
    /// The share of the Mac's cores a start may fill: cores in use now, plus what the turns just
    /// started still owe, plus what this turn is expected to add, stay under it.
    pub headroom: f64,
    /// What a turn is expected to add, in cores, until a measurement of turns replaces it.
    pub cost_cores: f64,
    /// How many recent measurements the learned cost averages over.
    pub cost_turns: u32,
    /// Free memory a turn needs, in MiB.
    pub ram_mb: u64,
    /// A started turn counts with its expected cost this long, or until its CPU is seen.
    pub watch_secs: u64,
    /// A turn at the head of the queue that waited this long starts anyway.
    pub wait_secs: u64,
    /// How often a waiting turn looks again.
    pub poll_secs: u64,
    /// The most turns that run at once.
    pub max: usize,
}

// ^ The config rejects a NaN, so the floats compare as a total order.
impl Eq for TurnGate {}

impl Default for TurnGate {
    fn default() -> Self {
        Self {
            headroom: 0.8,
            cost_cores: 1.0,
            cost_turns: 8,
            ram_mb: 1024,
            watch_secs: 30,
            wait_secs: 15 * 60,
            poll_secs: 2,
            max: 16,
        }
    }
}

impl OwnerReminderConfig {
    /// The longest delay a config may name; a sent reminder's key is kept at least this long.
    pub const MAX_HOURS: u64 = 30 * 24;
}

impl Default for OwnerReminderConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            first_hours: 4,
            every_hours: 24,
        }
    }
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            adapter: "claude".into(),
            model: "opus".into(),
            small_model: String::new(),
            plan_only_models: vec!["fable".into()],
            effort: "high".into(),
            chats_effort: "high".into(),
            chats_stand_ins: Vec::new(),
            // ^ Claude's session limit is 5 hours: it is waited out, a weekly one is not.
            rotate_tokens: 200_000,
            rotate_idle_seconds: 3_600,
            keep_warm_seconds: 3_300,
            workflow: TaskWorkflow::default(),
            checks: Vec::new(),
            scenarios: Default::default(),
            scenario_free: Vec::new(),
            contracts: Vec::new(),
            env: Default::default(),
            profiles: crate::task::profile::builtin(),
            check_timeout_secs: DEFAULT_CHECK_TIMEOUT_SECS,
            min_free_gb: 5,
            reclaim_below_gb: 15,
            warm_copies: 8,
            drop_idle_hours: 24,
            owner_reminder: OwnerReminderConfig::default(),
            turns: TurnGate::default(),
            owner_reminder_own: false,
            writable: Vec::new(),
            capture_budget_mb: DEFAULT_CAPTURE_BUDGET_MB,
            land_approve: false,
            land_auto: true,
            land_pr: false,
            deploy_approve: false,
            deploy_auto: false,
            deploy_quiet_secs: DEFAULT_DEPLOY_QUIET_SECS,
            release_approve: true,
            deploy_command: None,
            release_command: None,
            lead_name: None,
            chats_adapter: "claude".into(),
            chats_model: "opus".into(),
            // ^ Off: a switch writes the conversation into the other model's cache, which cost
            // more than the turn saved (docs/tasks.md "Chat host").
            chats_event_model: None,
            chats_thread_past_days: 3,
            chats_rotate_tokens: None,
            lead_model: None,
            lead_rotate_tokens: None,
            prune_idle_secs: 14 * 24 * 60 * 60,
            prune_remove_secs: 30 * 24 * 60 * 60,
            prune_scratch_secs: 3 * 24 * 60 * 60,
            prune_dropped_secs: 14 * 24 * 60 * 60,
            prune_sweep_secs: 60 * 60,
        }
    }
}

impl ProjectConfig {
    pub fn initial_session(&self, fallback: WorktreeInitialSession) -> WorktreeInitialSession {
        match &self.default_session {
            None => fallback,
            Some(session) if !session.enabled => WorktreeInitialSession::Disabled,
            Some(session) => session
                .command
                .as_ref()
                .map_or(WorktreeInitialSession::Shell, |command| {
                    WorktreeInitialSession::Command(command.clone())
                }),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PaneInfo {
    pub pane_id: PaneId,
    pub terminal_id: TerminalId,
    pub label: String,
    pub agent: Option<String>,
    pub agent_status: AgentState,
    pub revision: u64,
    pub exited: bool,
    pub listening_ports: Vec<u16>,
    pub foreground_job: bool,
    /// This exact provider outcome revision was acknowledged by explicit UI interaction.
    #[serde(skip)]
    pub outcome_acknowledged: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub pane_id: PaneId,
    pub terminal_id: TerminalId,
    /// Provider label reported by the pane's normalized agent adapter.
    pub agent: Option<String>,
    pub display_name: String,
    pub agent_status: AgentState,
    pub revision: u64,
    pub layout: PaneLayout,
    pub panes: Vec<PaneInfo>,
    #[serde(skip)]
    pub muted: bool,
    /// This exact provider outcome revision was acknowledged by explicit UI interaction.
    #[serde(skip)]
    pub outcome_acknowledged: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FetchFailReason {
    Auth,    // "Authentication failed", "Permission denied", "could not read Username"
    Timeout, // killed after 10s
    Network, // generic / other failure
}

impl SessionInfo {
    pub fn has_foreground_job(&self) -> bool {
        self.panes.iter().any(|pane| pane.foreground_job)
    }

    pub fn is_agentic(&self) -> bool {
        self.agent.is_some() || self.panes.iter().any(|pane| pane.agent.is_some())
    }

    pub fn listening_ports(&self) -> Vec<u16> {
        let mut ports = self
            .panes
            .iter()
            .flat_map(|pane| pane.listening_ports.iter().copied())
            .collect::<Vec<_>>();
        ports.sort_unstable();
        ports.dedup();
        ports
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WorktreeInfo {
    pub name: String,
    pub branch: String,
    pub path: PathBuf,
    pub is_main: bool,
    pub alias: Option<String>,
    pub sessions: Vec<SessionInfo>,
    #[serde(skip)]
    pub expanded: bool,
    pub git_info: Option<GitInfo>,
    pub fetch_failed: bool,
    pub fetch_fail_count: u32,
    pub fetch_fail_reason: Option<FetchFailReason>,
    #[serde(skip)]
    pub last_fetched: Option<std::time::Instant>,
    #[serde(skip)]
    pub git_info_fetched_at: Option<std::time::Instant>,
}

impl WorktreeInfo {
    pub fn listening_ports(&self) -> Vec<u16> {
        let mut ports = self
            .sessions
            .iter()
            .flat_map(SessionInfo::listening_ports)
            .collect::<Vec<_>>();
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    pub fn display_name(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }

    pub fn session_slug(&self, project_name: &str) -> String {
        canonical_session_slug(project_name, &self.path)
    }
}

fn sanitize_slug(raw: &str) -> String {
    raw.replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "-")
}

pub(crate) fn canonical_session_slug(project_name: &str, worktree_path: &Path) -> String {
    let dir_name = worktree_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| project_name.to_string());
    let proj_prefix = format!("{}-", project_name);
    let short_name = dir_name.strip_prefix(&proj_prefix).unwrap_or(&dir_name);
    sanitize_slug(short_name)
}

#[cfg(test)]
mod tests {
    use super::{
        canonical_session_slug, DefaultSessionConfig, ProjectConfig, WorkflowStep,
        WorktreeInitialSession,
    };
    use std::path::Path;

    #[test]
    fn a_step_names_the_owner_skills_its_prompt_writes() {
        let step = |prompt: &str| WorkflowStep {
            name: "review".into(),
            prompt: prompt.into(),
        };
        assert_eq!(
            step("Run owner:simplify on your diff, then owner:vet post. owner: none").skills(),
            ["simplify", "vet"]
        );
        assert!(step("Review it.").skills().is_empty());
    }

    #[test]
    fn initial_session_preserves_surface_defaults_until_explicitly_configured() {
        let mut config = ProjectConfig::default();
        assert_eq!(
            config.initial_session(WorktreeInitialSession::Disabled),
            WorktreeInitialSession::Disabled
        );
        assert_eq!(
            config.initial_session(WorktreeInitialSession::Shell),
            WorktreeInitialSession::Shell
        );

        config.default_session = Some(DefaultSessionConfig {
            enabled: false,
            command: Some("cargo watch".into()),
        });
        assert_eq!(
            config.initial_session(WorktreeInitialSession::Shell),
            WorktreeInitialSession::Disabled
        );

        config.default_session = Some(DefaultSessionConfig {
            enabled: true,
            command: None,
        });
        assert_eq!(
            config.initial_session(WorktreeInitialSession::Disabled),
            WorktreeInitialSession::Shell
        );

        config.default_session = Some(DefaultSessionConfig {
            enabled: true,
            command: Some("cargo watch".into()),
        });
        assert_eq!(
            config.initial_session(WorktreeInitialSession::Disabled),
            WorktreeInitialSession::Command("cargo watch".into())
        );
    }

    #[test]
    fn canonical_slug_uses_human_worktree_identity() {
        assert_eq!(canonical_session_slug("wsx", Path::new("/tmp/wsx")), "wsx");
        assert_eq!(
            canonical_session_slug("wsx", Path::new("/tmp/wsx-feature-auth")),
            "feature-auth"
        );
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GitInfo {
    pub recent_commits: Vec<CommitSummary>,
    pub modified_files: Vec<String>,
    /// `None` means Git could not inspect configured submodules.
    pub submodules: Option<Vec<SubmoduleInfo>>,
    pub subtrees: Vec<SubtreeInfo>,
    pub ahead: usize,
    pub behind: usize,
    pub remote_branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubmoduleCommitState {
    InSync,
    CommitChanged,
    Uninitialized,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubmoduleInfo {
    pub path: String,
    pub commit_state: SubmoduleCommitState,
    pub modified_content: bool,
    pub untracked_content: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubtreeInfo {
    pub path: String,
    pub modified_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommitSummary {
    pub hash: String,
    pub message: String,
}

/// Flat tree entry for rendering and 3-level navigation.
#[derive(Debug, Clone, PartialEq)]
pub enum FlatEntry {
    Project {
        idx: usize,
    },
    Worktree {
        project_idx: usize,
        worktree_idx: usize,
    },
    Session {
        project_idx: usize,
        worktree_idx: usize,
        session_idx: usize,
    },
    Pane {
        project_idx: usize,
        worktree_idx: usize,
        session_idx: usize,
        pane_idx: usize,
    },
    RoutinesHeader {
        project_idx: usize,
    },
    Routine {
        project_idx: usize,
        routine_idx: usize,
    },
}

/// Flatten workspace into visible tree entries based on expand state, skipping projects
/// whose index is not in `visible`.
pub fn flatten_tree_filtered(
    workspace: &WorkspaceState,
    visible: &HashSet<usize>,
) -> Vec<FlatEntry> {
    let mut result = Vec::new();
    for (pi, project) in workspace.projects.iter().enumerate() {
        if !visible.contains(&pi) {
            continue;
        }
        result.push(FlatEntry::Project { idx: pi });
        if project.expanded {
            for (wi, wt) in project.worktrees.iter().enumerate() {
                result.push(FlatEntry::Worktree {
                    project_idx: pi,
                    worktree_idx: wi,
                });
                if wt.expanded {
                    for (si, session) in wt.sessions.iter().enumerate() {
                        result.push(FlatEntry::Session {
                            project_idx: pi,
                            worktree_idx: wi,
                            session_idx: si,
                        });
                        if session.panes.len() > 1 {
                            for (pane_idx, _) in session.panes.iter().enumerate() {
                                result.push(FlatEntry::Pane {
                                    project_idx: pi,
                                    worktree_idx: wi,
                                    session_idx: si,
                                    pane_idx,
                                });
                            }
                        }
                    }
                }
            }
            if !project.routines.is_empty() {
                result.push(FlatEntry::RoutinesHeader { project_idx: pi });
                if project.routines_expanded {
                    for (ri, _) in project.routines.iter().enumerate() {
                        result.push(FlatEntry::Routine {
                            project_idx: pi,
                            routine_idx: ri,
                        });
                    }
                }
            }
        }
    }
    result
}

/// What is currently focused.
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    Project(usize),
    Worktree(usize, usize),
    Session(usize, usize, usize),
    Pane(usize, usize, usize, usize),
    RoutinesHeader(usize),
    Routine(usize, usize),
    None,
}

impl WorkspaceState {
    pub fn empty() -> Self {
        Self {
            projects: Vec::new(),
        }
    }

    pub fn worktree(&self, pi: usize, wi: usize) -> Option<&WorktreeInfo> {
        self.projects.get(pi)?.worktrees.get(wi)
    }

    pub fn worktree_mut(&mut self, pi: usize, wi: usize) -> Option<&mut WorktreeInfo> {
        self.projects.get_mut(pi)?.worktrees.get_mut(wi)
    }

    pub fn session(&self, pi: usize, wi: usize, si: usize) -> Option<&SessionInfo> {
        self.projects.get(pi)?.worktrees.get(wi)?.sessions.get(si)
    }

    pub fn session_mut(&mut self, pi: usize, wi: usize, si: usize) -> Option<&mut SessionInfo> {
        self.projects
            .get_mut(pi)?
            .worktrees
            .get_mut(wi)?
            .sessions
            .get_mut(si)
    }

    /// Resolve flat index to Selection using a pre-computed flat slice.
    pub fn get_selection(&self, flat_idx: usize, flat: &[FlatEntry]) -> Selection {
        match flat.get(flat_idx) {
            Some(FlatEntry::Project { idx }) => Selection::Project(*idx),
            Some(FlatEntry::Worktree {
                project_idx,
                worktree_idx,
            }) => Selection::Worktree(*project_idx, *worktree_idx),
            Some(FlatEntry::Session {
                project_idx,
                worktree_idx,
                session_idx,
            }) => Selection::Session(*project_idx, *worktree_idx, *session_idx),
            Some(FlatEntry::Pane {
                project_idx,
                worktree_idx,
                session_idx,
                pane_idx,
            }) => Selection::Pane(*project_idx, *worktree_idx, *session_idx, *pane_idx),
            Some(FlatEntry::RoutinesHeader { project_idx }) => {
                Selection::RoutinesHeader(*project_idx)
            }
            Some(FlatEntry::Routine {
                project_idx,
                routine_idx,
            }) => Selection::Routine(*project_idx, *routine_idx),
            None => Selection::None,
        }
    }
}
