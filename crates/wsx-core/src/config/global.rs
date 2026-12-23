// ~/.config/wsx/config-v2.toml
// ref: toml crate — https://docs.rs/toml/
// ^ [[wsx Architecture]] Groups are the sole project organization and workspace selection contract.

use crate::policy::Role;
use anyhow::{Context, Result};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

pub const MILLIS_PER_HOUR: u64 = 60 * 60 * 1_000;
pub const ADAPTIVE_COLLAPSE_MIN_HOURS: u64 = 24;
pub(crate) const ADAPTIVE_COLLAPSE_STEP_HOURS: u64 = 12;
pub const ADAPTIVE_COLLAPSE_MAX_HOURS: u64 = 24 * 28;
pub mod saved;

/// Keys never dropped: the project registry, and the tables it is checked against (a project names
/// a profile). One alone fails what the others make valid, and a lost registry saves as empty.
const STRICT: &[&str] = &["projects", "profiles", "agents"];

/// Keys a release removed on purpose: a file that still has one loses it without a warning.
const RETIRED: &[&str] = &[];
const CONFIG_V2_FILE: &str = "config-v2.toml";
const LEGACY_CONFIG_FILE: &str = "config.toml";

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GroupKey {
    Ungrouped,
    Named(String),
}

impl GroupKey {
    pub fn named(name: impl Into<String>) -> std::result::Result<Self, String> {
        let name = name.into();
        if is_reserved_group_name(&name) {
            Err(format!("reserved group name: {name}"))
        } else {
            Ok(Self::Named(name))
        }
    }
}

impl Serialize for GroupKey {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Ungrouped => serializer.serialize_str("ungrouped"),
            Self::Named(name) if is_reserved_group_name(name) => {
                Err(S::Error::custom(format!("reserved group name: {name}")))
            }
            Self::Named(name) => serializer.serialize_str(name),
        }
    }
}

impl<'de> Deserialize<'de> for GroupKey {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        if value.eq_ignore_ascii_case("ungrouped") {
            Ok(Self::Ungrouped)
        } else if value.eq_ignore_ascii_case("default") {
            Err(D::Error::custom("default is a reserved group name"))
        } else {
            Ok(Self::Named(value))
        }
    }
}

pub(crate) fn is_reserved_group_name(name: &str) -> bool {
    ["ungrouped", "default"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

pub fn project_has_activity_within(
    last_agent_active_unix_ms: Option<u64>,
    last_terminal_active_unix_ms: Option<u64>,
    now_unix_ms: u64,
    window_ms: u64,
) -> bool {
    [last_agent_active_unix_ms, last_terminal_active_unix_ms]
        .into_iter()
        .flatten()
        .any(|active| now_unix_ms.saturating_sub(active) <= window_ms)
}

/// Matches a project against the one active workspace group. No selection means all projects.
pub fn project_matches_group(project_groups: &[String], active_group: Option<&GroupKey>) -> bool {
    active_group.is_none_or(|group| match group {
        GroupKey::Ungrouped => project_groups.is_empty(),
        GroupKey::Named(name) => project_groups.iter().any(|candidate| candidate == name),
    })
}

fn default_exclude_worktree_paths() -> Vec<String> {
    vec![".claude/worktrees".to_string()]
}

fn default_terminal_escape_chord() -> String {
    "ctrl+a w".to_string()
}

fn default_terminal_prefix_shows_sidebar() -> bool {
    true
}

fn default_resume_agents_on_restore() -> bool {
    true
}

fn default_wake_mode() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AutoCollapsePolicy {
    Disabled,
    Flat { hours: u64 },
    Adaptive { base_hours: u64 },
}

impl Default for AutoCollapsePolicy {
    fn default() -> Self {
        Self::Adaptive {
            base_hours: ADAPTIVE_COLLAPSE_MIN_HOURS,
        }
    }
}

impl AutoCollapsePolicy {
    pub fn validate(self) -> std::result::Result<Self, String> {
        match self {
            Self::Disabled => Ok(self),
            Self::Flat { hours } if hours > 0 => Ok(self),
            Self::Flat { .. } => Err("flat automatic collapse must be at least 1 hour".into()),
            Self::Adaptive { base_hours }
                if (ADAPTIVE_COLLAPSE_MIN_HOURS..=ADAPTIVE_COLLAPSE_MAX_HOURS)
                    .contains(&base_hours) =>
            {
                Ok(self)
            }
            Self::Adaptive { .. } => Err(format!(
                "adaptive automatic collapse must be between {ADAPTIVE_COLLAPSE_MIN_HOURS} and {ADAPTIVE_COLLAPSE_MAX_HOURS} hours"
            )),
        }
    }

    pub fn base_hours(self) -> Option<u64> {
        match self {
            Self::Disabled => None,
            Self::Flat { hours } => Some(hours),
            Self::Adaptive { base_hours } => Some(base_hours),
        }
    }
}

fn default_notification_timeout_seconds() -> u64 {
    4
}

fn default_show_release_status() -> bool {
    true
}

// ^ [[Configuration Model]] Terminal presentation choices remain typed and default safely for older files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalSidebar {
    #[default]
    Compact,
    Expanded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalTitlePosition {
    Top,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortVisibility {
    Hidden,
    #[default]
    NonAgentic,
    All,
}

impl PortVisibility {
    pub fn shows_session(self, is_agentic: bool) -> bool {
        match self {
            Self::Hidden => false,
            Self::NonAgentic => !is_agentic,
            Self::All => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionPriority {
    #[default]
    BlockedFirst,
    WorkspaceOrder,
}

/// Canonical form used for project-path identity. A trailing `/` is the only
/// divergence we've seen between a user-typed path and its stored form, and an
/// un-normalized duplicate silently breaks dedup / delete / cache lookups.
/// Single source of truth — `load`, `add_project`, and `ops::register_project`
/// must all route through this so the stored path and the in-memory path match.
pub(crate) fn normalize_project_path(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().trim_end_matches('/').to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GlobalConfig {
    pub groups: Vec<String>,
    /// Empty: one implicit `default` profile holds every project. ref: docs/configuration.md "Profiles"
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<ProfileEntry>,
    /// The agents a new session or a task may run, in order of preference. ref: docs/tasks.md "Agents"
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentEntry>,
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
    #[serde(default = "default_exclude_worktree_paths")]
    pub exclude_worktree_paths: Vec<String>,
    #[serde(default = "default_terminal_escape_chord")]
    pub terminal_escape_chord: String,
    #[serde(default = "default_terminal_prefix_shows_sidebar")]
    pub terminal_prefix_shows_sidebar: bool,
    #[serde(default = "default_resume_agents_on_restore")]
    pub resume_agents_on_restore: bool,
    #[serde(default = "default_wake_mode")]
    pub wake_mode: bool,
    #[serde(default)]
    pub auto_collapse: AutoCollapsePolicy,
    #[serde(default = "default_notification_timeout_seconds")]
    pub notification_timeout_seconds: u64,
    #[serde(default = "default_show_release_status")]
    pub show_release_status: bool,
    #[serde(default)]
    pub terminal_sidebar: TerminalSidebar,
    #[serde(default)]
    pub terminal_title_position: TerminalTitlePosition,
    #[serde(default)]
    pub port_visibility: PortVisibility,
    #[serde(default)]
    pub attention_priority: AttentionPriority,
    /// ref: docs/memory.md "Search backend"
    #[serde(default, skip_serializing_if = "MemoryConfig::is_empty")]
    pub memory: MemoryConfig,
    /// ref: docs/configuration.md "Refresh"
    #[serde(default, skip_serializing_if = "RefreshConfig::is_default")]
    pub refresh: RefreshConfig,
    /// `[chat]`: how `wsx chat` lays out.
    #[serde(default)]
    pub chat: ChatConfig,
    /// ref: docs/skills.md "Settings"
    #[serde(default, skip_serializing_if = "SkillsConfig::is_default")]
    pub skills: SkillsConfig,
    /// `[roles]`: which favorite (`[[agents]]` name) does each job of a workstream project.
    /// ref: docs/design/unified-workstreams.md "Roles"
    #[serde(default, skip_serializing_if = "Roles::is_empty")]
    pub roles: Roles,
}

/// The owner's model for each job, by favorite name (an `[[agents]]` entry). Unset: the job's
/// default (see each field). ref: docs/design/unified-workstreams.md "Roles"
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Roles {
    /// A new project's Front; a project keeps its own once it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
    /// Plans each batch before the worker starts: reads the code and the project's memory,
    /// writes the plan. Unset: no planning turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planner: Option<String>,
    /// A new work chat's model, unless its project names one (Work lanes). Unset: the Front's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// Answers a worker's question when it is stuck, at most three times a batch. Unset: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advisor: Option<String>,
    /// Answers the owner while a Front's or an epic's model waits on its account. Unset: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<String>,
}

impl Roles {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The `[refresh]` table: how often the TUI reads each source again and how long its loop
/// waits for input, in milliseconds. ref: docs/design/tui-refresh/README.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RefreshConfig {
    /// The longest wait for input between two passes of the loop.
    pub tick_ms: u64,
    /// The wait while a terminal streams or the answer of a key's read is due.
    pub answer_ms: u64,
    /// How long after a key the loop waits `answer_ms`.
    pub answer_window_ms: u64,
    /// The most queued inputs handled before one frame.
    pub input_batch: u64,
    /// The selected session's preview and the selected worktree's git state.
    pub selection_ms: u64,
    /// A working agent's spinner.
    pub animation_ms: u64,
    /// The save of a moved cursor to the cache file.
    pub cursor_ms: u64,
    /// Chat mode's stores: Home, a chat, its ledger.
    pub chats_ms: u64,
    /// A panel whose run is in flight, and its age.
    pub panels_ms: u64,
    /// A panel read that failed.
    pub retry_ms: u64,
    /// The check that the outer terminal still holds wsx's modes, after this long without input.
    pub probe_ms: u64,
    /// The Workspace rows' attention counts.
    pub asks_ms: u64,
    /// The worktree review's changed files.
    pub review_ms: u64,
    /// Every worktree's git state.
    pub git_ms: u64,
    /// The full workspace read, the stale collapse and the routines.
    pub workspace_ms: u64,
    /// The spend screen.
    pub usage_ms: u64,
}

impl Default for RefreshConfig {
    fn default() -> Self {
        Self {
            tick_ms: 100,
            answer_ms: 4,
            answer_window_ms: 250,
            input_batch: 64,
            selection_ms: 500,
            animation_ms: 500,
            cursor_ms: 500,
            chats_ms: 1000,
            panels_ms: 1000,
            retry_ms: 10_000,
            probe_ms: 1000,
            asks_ms: 2000,
            review_ms: 3000,
            git_ms: 15_000,
            workspace_ms: 30_000,
            usage_ms: 30_000,
        }
    }
}

impl RefreshConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The `[memory]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MemoryConfig {
    /// The program and arguments of the search backend, which follows the `memory` contract's
    /// `search`, `reindex` and `status`; empty is the built-in alone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub backend: Vec<String>,
    /// What ranks a search: the built-in BM25, or the `ir` command over a corpus wsx writes.
    /// ref: docs/memory.md "Search backend"
    #[serde(skip_serializing_if = "MemoryEngine::is_builtin")]
    pub engine: MemoryEngine,
}

/// `memory.engine`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryEngine {
    #[default]
    Builtin,
    Ir,
}

impl MemoryEngine {
    fn is_builtin(&self) -> bool {
        *self == Self::Builtin
    }
}

impl MemoryConfig {
    fn is_empty(&self) -> bool {
        self.backend.is_empty() && self.engine.is_builtin()
    }
}

#[derive(Deserialize, Default)]
struct MemoryWire {
    #[serde(default)]
    backend: Option<StringList>,
    #[serde(default)]
    engine: Option<MemoryEngine>,
}

/// `[chat]` of the global file: chat mode's layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatConfig {
    /// From this many columns the chat list is a sidebar and the selected chat shows beside it.
    pub wide_columns: u16,
    /// The lines a typed message, a find and the New chat form's name grow to before the first
    /// scroll; the cursor's line stays in view.
    pub composer_lines: u16,
    /// The rows beyond the view that stay laid out: a long chat lays out the newest rows, the view
    /// and this many more, and the rest as it is scrolled to.
    pub window_margin: u16,
    /// The older entries one page reads from the log when a chat is scrolled to the top of what
    /// is loaded.
    pub page_entries: u16,
    /// The most rows a look's picture takes in the chat; it keeps its proportions in the rows and
    /// the width it has.
    pub picture_rows: u16,
    /// The web site whose media store keeps what chat mode attaches; needed only where more
    /// than one site file exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            wide_columns: 110,
            composer_lines: 5,
            window_margin: 40,
            page_entries: 40,
            picture_rows: 16,
            site: None,
        }
    }
}

/// `[skills]`: the project skills' numbers. ref: docs/skills.md "Settings"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkillsConfig {
    /// Days without a pick or a read after which an active skill is stale, and a stale one is
    /// retired; 0 never.
    pub stale_days: u32,
    /// The most bytes a skill's body may hold.
    pub body_bytes: usize,
    /// The distinct sources (tasks or lead turns) that show a workflow repeats before a draft.
    pub evidence_sources: usize,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            stale_days: 60,
            body_bytes: 8192,
            evidence_sources: 3,
        }
    }
}

impl SkillsConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            groups: vec![],
            profiles: vec![],
            agents: vec![],
            projects: vec![],
            exclude_worktree_paths: default_exclude_worktree_paths(),
            terminal_escape_chord: default_terminal_escape_chord(),
            terminal_prefix_shows_sidebar: default_terminal_prefix_shows_sidebar(),
            resume_agents_on_restore: default_resume_agents_on_restore(),
            wake_mode: default_wake_mode(),
            auto_collapse: AutoCollapsePolicy::default(),
            notification_timeout_seconds: default_notification_timeout_seconds(),
            show_release_status: default_show_release_status(),
            terminal_sidebar: TerminalSidebar::default(),
            terminal_title_position: TerminalTitlePosition::default(),
            port_visibility: PortVisibility::default(),
            attention_priority: AttentionPriority::default(),
            memory: MemoryConfig::default(),
            refresh: RefreshConfig::default(),
            chat: ChatConfig::default(),
            skills: SkillsConfig::default(),
            roles: Roles::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectEntry {
    pub name: String,
    pub path: PathBuf,
    pub groups: Vec<String>,
    #[serde(default)]
    pub aliases: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktree_order: Vec<PathBuf>,
    /// None: the `default` profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// The profile a project without `profile` belongs to.
const DEFAULT_PROFILE: &str = "default";

/// A named owner of projects: their agent account and a web site's grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileEntry {
    pub name: String,
    /// The agents' `CLAUDE_CONFIG_DIR`; None keeps wsxd's environment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_config_dir: Option<PathBuf>,
}

/// The headless adapters a task host can drive (`crates/wsx/src/task/agent.rs`).
pub const TASK_ADAPTERS: &[&str] = &["claude", "pi", "opencode"];

/// An agent's name, and so its account file's: 1 to 64 of letters, digits, `-`, `_` and `.`.
pub fn is_agent_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// One agent the owner uses: how a session starts it, and how a task host drives it.
/// ref: docs/tasks.md "Agents"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentEntry {
    pub name: String,
    /// Typed into a new session's shell, so the pane outlives the agent.
    pub command: Vec<String>,
    /// The task host's headless adapter for this agent; None: sessions only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// The model a task host asks for; None: the task config's model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What a fallback agent other than Claude may spend in a day, in USD; default 10. Past it
    /// the agent counts as limited until midnight. ref: docs/tasks.md "Agents"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_usd_per_day: Option<u32>,
    /// An absolute path the Pi adapter loads as `-e <path>`, the lean runner's extension.
    /// Needs the `pi` adapter. ref: docs/tasks.md "Pi adapter"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension: Option<PathBuf>,
    /// The capabilities this agent passed the test for (`task::policy`); its launch group is
    /// cut down to them, and only an entry whose `may` holds `answer` stands in
    /// (`Role::filled_by`). None: all of the group's, and no stand-in job.
    /// ref: docs/tasks.md "Permissions"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may: Option<Vec<crate::policy::Capability>>,
    /// The owner's labels for this model in the web pickers, lowercase words such as `plan`,
    /// `work` or `fallback`. ref: docs/configuration.md "Models"
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The owner's rating of the model, 1 to 5, passed to a chat as its `AgentSpec.level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// The reasoning effort a chat on this model asks for, such as `high`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl AgentEntry {
    /// A headless agent wsx knows by itself, not from the owner's file (the local floor,
    /// `task::local::floor_entry`): `name` runs `model` on `adapter` and passed `may`.
    pub fn built_in(
        name: &str,
        adapter: &str,
        model: &str,
        may: Vec<crate::policy::Capability>,
    ) -> Self {
        Self {
            name: name.into(),
            command: vec![adapter.into()],
            adapter: Some(adapter.into()),
            model: Some(model.into()),
            budget_usd_per_day: None,
            extension: None,
            may: Some(may),
            tags: Vec::new(),
            level: None,
            effort: None,
        }
    }

    /// Whether a fallback choice may give this agent `role` (`Role::filled_by`).
    pub fn allows(&self, role: Role) -> bool {
        role.filled_by(self.may.as_deref())
    }
}

/// An agent's tag: 1 to 24 lowercase letters, digits and `-`.
pub fn is_agent_tag(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= 24
        && text
            .chars()
            .all(|c| c == '-' || c.is_numeric() || (c.is_alphabetic() && !c.is_uppercase()))
}

pub fn validate_agents(agents: &[AgentEntry]) -> std::result::Result<(), String> {
    for (index, agent) in agents.iter().enumerate() {
        if !is_agent_name(&agent.name) {
            return Err(format!(
                "agent name {:?} must be letters, digits, -, _ or .",
                agent.name
            ));
        }
        if agents[..index].iter().any(|seen| seen.name == agent.name) {
            return Err(format!("agent {} is declared twice", agent.name));
        }
        if agent.command.is_empty()
            || agent.command.len() > 32
            || agent.command.iter().any(|part| {
                part.is_empty() || part.len() > 4096 || part.chars().any(char::is_control)
            })
        {
            return Err(format!("agent {}: command is invalid", agent.name));
        }
        if let Some(adapter) = &agent.adapter {
            if !TASK_ADAPTERS.contains(&adapter.as_str()) {
                return Err(format!(
                    "agent {}: adapter must be one of: {}",
                    agent.name,
                    TASK_ADAPTERS.join(", ")
                ));
            }
        }
        if agent.model.as_ref().is_some_and(|model| {
            model.is_empty() || model.len() > 256 || model.chars().any(char::is_control)
        }) {
            return Err(format!("agent {}: model is invalid", agent.name));
        }
        if agent
            .budget_usd_per_day
            .is_some_and(|usd| usd == 0 || usd > 10_000)
        {
            return Err(format!(
                "agent {}: budget_usd_per_day must be 1..=10000",
                agent.name
            ));
        }
        if agent.tags.len() > 8
            || agent.tags.iter().any(|tag| !is_agent_tag(tag))
            || agent
                .tags
                .iter()
                .enumerate()
                .any(|(at, tag)| agent.tags[..at].contains(tag))
        {
            return Err(format!(
                "agent {}: tags are at most 8 distinct lowercase words of 1 to 24 letters, digits or -",
                agent.name
            ));
        }
        if agent.level.is_some_and(|level| !(1..=5).contains(&level)) {
            return Err(format!("agent {}: level must be 1..=5", agent.name));
        }
        if agent.effort.as_ref().is_some_and(|effort| {
            effort.is_empty() || effort.len() > 32 || effort.chars().any(char::is_control)
        }) {
            return Err(format!("agent {}: effort is invalid", agent.name));
        }
        if let Some(path) = &agent.extension {
            let text = path.to_string_lossy();
            if agent.adapter.as_deref() != Some("pi")
                || !path.is_absolute()
                || text.len() > 4096
                || text.chars().any(char::is_control)
            {
                return Err(format!(
                    "agent {}: extension is an absolute path and needs adapter pi",
                    agent.name
                ));
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StringList {
    One(String),
    Many(Vec<String>),
}

impl StringList {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

#[derive(Deserialize)]
struct GlobalConfigWire {
    #[serde(default)]
    groups: Option<StringList>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    tabs: Option<StringList>,
    #[serde(default)]
    profiles: Vec<ProfileEntry>,
    #[serde(default)]
    agents: Vec<AgentEntry>,
    #[serde(default)]
    projects: Vec<ProjectEntryWire>,
    #[serde(default = "default_exclude_worktree_paths")]
    exclude_worktree_paths: Vec<String>,
    #[serde(default = "default_terminal_escape_chord")]
    terminal_escape_chord: String,
    #[serde(default = "default_terminal_prefix_shows_sidebar")]
    terminal_prefix_shows_sidebar: bool,
    #[serde(default = "default_resume_agents_on_restore")]
    resume_agents_on_restore: bool,
    #[serde(default = "default_wake_mode")]
    wake_mode: bool,
    #[serde(default)]
    auto_collapse: Option<AutoCollapsePolicy>,
    #[serde(default)]
    auto_collapse_after_hours: Option<u64>,
    #[serde(default = "default_notification_timeout_seconds")]
    notification_timeout_seconds: u64,
    #[serde(default = "default_show_release_status")]
    show_release_status: bool,
    #[serde(default)]
    terminal_sidebar: TerminalSidebar,
    #[serde(default)]
    terminal_title_position: TerminalTitlePosition,
    #[serde(default)]
    port_visibility: PortVisibility,
    #[serde(default)]
    attention_priority: AttentionPriority,
    #[serde(default)]
    memory: MemoryWire,
    #[serde(default)]
    refresh: RefreshConfig,
    #[serde(default)]
    chat: ChatConfig,
    #[serde(default)]
    skills: SkillsConfig,
    #[serde(default)]
    roles: Roles,
}

#[derive(Deserialize)]
struct ProjectEntryWire {
    name: String,
    path: PathBuf,
    #[serde(default)]
    groups: Option<StringList>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    tab: Option<String>,
    #[serde(default)]
    aliases: HashMap<String, String>,
    #[serde(default)]
    worktree_order: Vec<PathBuf>,
    #[serde(default)]
    profile: Option<String>,
}

/// `~/` expands to the home folder; any other relative path is refused.
fn profile_dir(name: &str, dir: &Path) -> std::result::Result<PathBuf, String> {
    let dir = match dir.strip_prefix("~") {
        Ok(rest) => dirs::home_dir()
            .ok_or_else(|| format!("profile {name}: no home folder for {}", dir.display()))?
            .join(rest),
        Err(_) => dir.to_path_buf(),
    };
    if !dir.is_absolute() {
        return Err(format!(
            "profile {name}: claude_config_dir must be absolute or start with ~/, not {}",
            dir.display()
        ));
    }
    Ok(dir)
}

fn validate_profiles(
    profiles: &[ProfileEntry],
    projects: &[ProjectEntry],
) -> std::result::Result<(), String> {
    for (index, profile) in profiles.iter().enumerate() {
        if profile.name.is_empty() || profile.name.trim() != profile.name {
            return Err(format!("profile name {:?} must be a word", profile.name));
        }
        if profiles[..index]
            .iter()
            .any(|seen| seen.name == profile.name)
        {
            return Err(format!("profile {} is declared twice", profile.name));
        }
        if let Some(dir) = &profile.claude_config_dir {
            profile_dir(&profile.name, dir)?;
        }
    }
    for project in projects {
        let Some(name) = &project.profile else {
            continue;
        };
        if !(profiles.iter().any(|profile| &profile.name == name) || name == DEFAULT_PROFILE) {
            return Err(format!(
                "project {} names profile {name}, which no [[profiles]] declares",
                project.name
            ));
        }
    }
    Ok(())
}

fn append_unique(target: &mut Vec<String>, values: impl IntoIterator<Item = String>) {
    for value in values {
        if !target.contains(&value) {
            target.push(value);
        }
    }
}

impl<'de> Deserialize<'de> for GlobalConfig {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = GlobalConfigWire::deserialize(deserializer)?;
        let mut groups = Vec::new();
        if let Some(canonical) = wire.groups {
            append_unique(&mut groups, canonical.into_vec());
        }
        if let Some(group) = wire.group {
            append_unique(&mut groups, [group]);
        }
        if let Some(tabs) = wire.tabs {
            append_unique(&mut groups, tabs.into_vec());
        }

        let mut projects = Vec::with_capacity(wire.projects.len());
        for project in wire.projects {
            let mut project_groups = Vec::new();
            if let Some(canonical) = project.groups {
                append_unique(&mut project_groups, canonical.into_vec());
            }
            if let Some(group) = project.group {
                append_unique(&mut project_groups, [group]);
            }
            if let Some(tab) = project.tab {
                append_unique(&mut project_groups, [tab]);
            }
            projects.push(ProjectEntry {
                name: project.name,
                path: normalize_project_path(&project.path),
                groups: project_groups,
                aliases: project.aliases,
                worktree_order: project.worktree_order,
                profile: project.profile,
            });
        }
        validate_profiles(&wire.profiles, &projects).map_err(D::Error::custom)?;
        validate_agents(&wire.agents).map_err(D::Error::custom)?;

        if wire.notification_timeout_seconds == 0 {
            return Err(D::Error::custom(
                "notification_timeout_seconds must be at least 1",
            ));
        }
        if wire.auto_collapse.is_some() && wire.auto_collapse_after_hours.is_some() {
            return Err(D::Error::custom(
                "configure only auto_collapse or legacy auto_collapse_after_hours",
            ));
        }
        let auto_collapse = match (wire.auto_collapse, wire.auto_collapse_after_hours) {
            (Some(policy), None) => policy,
            (None, Some(0)) => AutoCollapsePolicy::Disabled,
            (None, Some(hours)) => AutoCollapsePolicy::Flat { hours },
            (None, None) => AutoCollapsePolicy::default(),
            (Some(_), Some(_)) => unreachable!("conflict rejected above"),
        }
        .validate()
        .map_err(D::Error::custom)?;
        let backend = wire
            .memory
            .backend
            .map(StringList::into_vec)
            .unwrap_or_default();
        if backend
            .first()
            .is_some_and(|program| program.trim().is_empty())
        {
            return Err(D::Error::custom("memory.backend: the program is empty"));
        }
        let mut config = Self {
            groups,
            profiles: wire.profiles,
            agents: wire.agents,
            projects,
            exclude_worktree_paths: wire.exclude_worktree_paths,
            terminal_escape_chord: wire.terminal_escape_chord,
            terminal_prefix_shows_sidebar: wire.terminal_prefix_shows_sidebar,
            resume_agents_on_restore: wire.resume_agents_on_restore,
            wake_mode: wire.wake_mode,
            auto_collapse,
            notification_timeout_seconds: wire.notification_timeout_seconds,
            show_release_status: wire.show_release_status,
            terminal_sidebar: wire.terminal_sidebar,
            terminal_title_position: wire.terminal_title_position,
            port_visibility: wire.port_visibility,
            attention_priority: wire.attention_priority,
            memory: MemoryConfig {
                backend,
                engine: wire.memory.engine.unwrap_or_default(),
            },
            refresh: wire.refresh,
            chat: wire.chat,
            skills: wire.skills,
            roles: wire.roles,
        };
        config.migrate_reserved_names();
        Ok(config)
    }
}

fn stored_data_needs_migration(text: &str) -> bool {
    fn contains_reserved(value: Option<&toml::Value>) -> bool {
        match value {
            Some(toml::Value::Array(values)) => values
                .iter()
                .any(|value| value.as_str().is_some_and(is_reserved_group_name)),
            Some(toml::Value::String(value)) => is_reserved_group_name(value),
            _ => false,
        }
    }

    let Ok(toml::Value::Table(root)) = text.parse::<toml::Value>() else {
        return false;
    };
    if root.contains_key("tabs")
        || root.contains_key("group")
        || root.contains_key("auto_collapse_after_hours")
        || root.get("groups").is_some_and(|value| !value.is_array())
        || contains_reserved(root.get("groups"))
    {
        return true;
    }
    root.get("projects")
        .and_then(toml::Value::as_array)
        .is_some_and(|projects| {
            projects.iter().any(|project| {
                project.as_table().is_some_and(|project| {
                    project.contains_key("tab")
                        || project.contains_key("group")
                        || project.get("groups").is_some_and(|value| !value.is_array())
                        || contains_reserved(project.get("groups"))
                })
            })
        })
}

impl GlobalConfig {
    fn migrate_reserved_names(&mut self) {
        let mut occupied: HashSet<String> = self
            .groups
            .iter()
            .chain(self.projects.iter().flat_map(|project| &project.groups))
            .filter(|name| !is_reserved_group_name(name))
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let mut replacements = HashMap::<String, String>::new();
        for name in self
            .groups
            .iter()
            .chain(self.projects.iter().flat_map(|project| &project.groups))
        {
            if !is_reserved_group_name(name) || replacements.contains_key(name) {
                continue;
            }
            let mut suffix = 2;
            let replacement = loop {
                let candidate = format!("{name}-{suffix}");
                if !occupied.contains(&candidate.to_ascii_lowercase()) {
                    occupied.insert(candidate.to_ascii_lowercase());
                    break candidate;
                }
                suffix += 1;
            };
            replacements.insert(name.clone(), replacement);
        }
        if !replacements.is_empty() {
            for name in &mut self.groups {
                if let Some(replacement) = replacements.get(name) {
                    *name = replacement.clone();
                }
            }
            for project in &mut self.projects {
                for name in &mut project.groups {
                    if let Some(replacement) = replacements.get(name) {
                        *name = replacement.clone();
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        self.groups.retain(|name| seen.insert(name.clone()));
        for project in &mut self.projects {
            let mut seen = HashSet::new();
            project.groups.retain(|name| seen.insert(name.clone()));
        }
    }

    pub(crate) fn config_path() -> Option<PathBuf> {
        crate::folders::config_dir().map(|directory| directory.join(CONFIG_V2_FILE))
    }

    fn legacy_config_path() -> Option<PathBuf> {
        crate::folders::config_dir().map(|directory| directory.join(LEGACY_CONFIG_FILE))
    }

    /// Returns `(config, warning)`. The v2 path isolates wsx 0.20 from older
    /// whole-file serializers; first load copies either legacy tabs or current
    /// group data without modifying the old path.
    ///
    /// A long-lived process reads it on every event (the web server on each change wsxd
    /// reports, wsxd on each agent report): the files are parsed again only when one of them
    /// changed (its time, length or file), so a write by any process is seen at the next call.
    pub fn load() -> Result<(Self, Option<String>)> {
        type Identity = Option<(std::time::SystemTime, u64, u64)>;
        type Loaded = (PathBuf, Identity, Identity, (GlobalConfig, Option<String>));
        static LAST: std::sync::Mutex<Option<Loaded>> = std::sync::Mutex::new(None);
        let canonical = Self::config_path().context("no config dir")?;
        let legacy = Self::legacy_config_path().context("no config dir")?;
        let identity = |path: &Path| {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(path).ok()?;
            Some((meta.modified().ok()?, meta.len(), meta.ino()))
        };
        // ^ Taken before the read: a write after it (another process's, or the migration's
        // write-back below) changes the stamp, so it costs one more parse, never a stale config.
        let (now, now_legacy) = (identity(&canonical), identity(&legacy));
        if let Some((path, kept, kept_legacy, loaded)) =
            LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        {
            if *path == canonical && *kept == now && *kept_legacy == now_legacy {
                return Ok(loaded.clone());
            }
        }
        let loaded = Self::load_from_paths(&canonical, &legacy)?;
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((canonical, now, now_legacy, loaded.clone()));
        Ok(loaded)
    }

    fn load_from_paths(canonical: &Path, legacy: &Path) -> Result<(Self, Option<String>)> {
        // A key that does not parse is dropped with a warning; a file that does not parse at all
        // gives defaults and a warning, never an error. ref: docs/saved-formats.md
        let parse = |text: &str| {
            crate::saved::tolerant_toml::<Self>(text, STRICT, RETIRED)
                .map(|(config, notes)| (config, (!notes.is_empty()).then(|| notes.join("; "))))
                .map_err(|error| format!("config parse error (using defaults): {error}"))
        };
        if canonical.exists() {
            let text = std::fs::read_to_string(canonical)
                .with_context(|| format!("reading {}", canonical.display()))?;
            let (config, warning) = match parse(&text) {
                Ok(parsed) => parsed,
                Err(warning) => return Ok((Self::default(), Some(warning))),
            };
            // ^ A file with a dropped key is not written back: the key stays for the next release.
            if warning.is_none() && stored_data_needs_migration(&text) {
                config.save_to(canonical)?;
            }
            return Ok((config, warning));
        }
        if !legacy.exists() {
            return Ok((Self::default(), None));
        }
        let text = std::fs::read_to_string(legacy)
            .with_context(|| format!("reading {}", legacy.display()))?;
        let (config, warning) = match parse(&text) {
            Ok(parsed) => parsed,
            Err(warning) => return Ok((Self::default(), Some(warning))),
        };
        if warning.is_some() {
            return Ok((config, warning));
        }
        let encoded = toml::to_string_pretty(&config)?;
        match saved::CONFIG.create_in_home(canonical, encoded.as_bytes(), true) {
            Ok(()) => Ok((config, warning)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Self::load_from_paths(canonical, legacy)
            }
            Err(error) => Err(error).with_context(|| format!("writing {}", canonical.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path().context("no config dir")?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        saved::CONFIG
            .write_in_home(path, text.as_bytes(), true)
            .with_context(|| format!("writing {}", path.display()))
    }

    /// Ensures the global config has editable content without replacing an
    /// existing nonempty or nonregular path.
    pub fn prepare_for_edit(&self) -> Result<PathBuf> {
        let path = Self::config_path().context("no config dir")?;
        let text = toml::to_string_pretty(self)?;
        prepare_private_file_for_edit(&path, text.as_bytes())
            .with_context(|| format!("preparing {}", path.display()))?;
        Ok(path)
    }

    pub(crate) fn is_worktree_excluded(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy();
        self.exclude_worktree_paths
            .iter()
            .any(|pat| path_str.contains(pat.as_str()))
    }

    pub fn ordered_group_keys(&self) -> Vec<GroupKey> {
        let mut keys = vec![GroupKey::Ungrouped];
        keys.extend(self.groups.iter().cloned().map(GroupKey::Named));
        keys
    }

    pub fn named_group_exists(&self, name: &str) -> bool {
        self.groups.iter().any(|group| group == name)
    }

    pub fn project_groups<'a>(&'a self, path: &Path) -> &'a [String] {
        self.projects
            .iter()
            .find(|entry| entry.path == path)
            .map_or(&[], |entry| entry.groups.as_slice())
    }

    pub fn add_project_to_group(&mut self, path: &Path, group: &str) -> bool {
        if !self.named_group_exists(group) {
            return false;
        }
        let Some(entry) = self.projects.iter_mut().find(|entry| entry.path == path) else {
            return false;
        };
        if !entry.groups.iter().any(|existing| existing == group) {
            entry.groups.push(group.to_owned());
        }
        true
    }

    pub fn remove_project_from_group(&mut self, path: &Path, group: &str) -> bool {
        let Some(entry) = self.projects.iter_mut().find(|entry| entry.path == path) else {
            return false;
        };
        let old_len = entry.groups.len();
        entry.groups.retain(|existing| existing != group);
        entry.groups.len() != old_len
    }

    pub(crate) fn add_project(&mut self, name: String, path: PathBuf) {
        let path = normalize_project_path(&path);
        self.projects.retain(|project| project.path != path);
        self.projects.push(ProjectEntry {
            name,
            path,
            groups: Vec::new(),
            aliases: Default::default(),
            worktree_order: Vec::new(),
            profile: None,
        });
    }

    /// The profile names, declared order; `default` comes first when a project uses it.
    pub fn profile_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let declared = |name: &str| self.profiles.iter().any(|profile| profile.name == name);
        if !declared(DEFAULT_PROFILE)
            && self.projects.iter().any(|project| {
                project.profile.as_deref().unwrap_or(DEFAULT_PROFILE) == DEFAULT_PROFILE
            })
        {
            names.push(DEFAULT_PROFILE.to_owned());
        }
        names.extend(self.profiles.iter().map(|profile| profile.name.clone()));
        names
    }

    pub fn profile_exists(&self, name: &str) -> bool {
        name == DEFAULT_PROFILE || self.profiles.iter().any(|profile| profile.name == name)
    }

    /// The profile of the project at `path`; an unregistered path is in `default`.
    pub fn project_profile(&self, path: &Path) -> &str {
        let path = normalize_project_path(path);
        self.projects
            .iter()
            .find(|entry| entry.path == path)
            .and_then(|entry| entry.profile.as_deref())
            .unwrap_or(DEFAULT_PROFILE)
    }

    /// The `CLAUDE_CONFIG_DIR` of the project's profile; None keeps the caller's environment.
    /// A configured folder that is missing is an error, never a fallback to another account.
    /// ref: docs/configuration.md "Profiles"
    pub fn claude_config_dir(&self, project: &Path) -> Result<Option<PathBuf>> {
        let name = self.project_profile(project);
        let Some(dir) = self
            .profiles
            .iter()
            .find(|profile| profile.name == name)
            .and_then(|profile| profile.claude_config_dir.as_deref())
        else {
            return Ok(None);
        };
        let dir = profile_dir(name, dir).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            dir.is_dir(),
            "profile {name}: claude_config_dir {} is missing",
            dir.display()
        );
        Ok(Some(dir))
    }

    pub(crate) fn remove_project(&mut self, path: &PathBuf) {
        self.projects.retain(|project| &project.path != path);
    }

    pub fn set_alias(&mut self, project_path: &PathBuf, branch: &str, alias: &str) {
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|project| &project.path == project_path)
        {
            if alias.is_empty() {
                entry.aliases.remove(branch);
            } else {
                entry.aliases.insert(branch.to_string(), alias.to_string());
            }
        }
    }

    pub fn set_worktree_order(&mut self, project_path: &Path, order: Vec<PathBuf>) {
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|project| project.path == project_path)
        {
            entry.worktree_order = order;
        }
    }
}

fn prepare_private_file_for_edit(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "config path is not a regular file",
                ));
            }
            let existing = std::fs::read_to_string(path)?;
            if existing.trim().is_empty() {
                saved::CONFIG.write_in_home(path, bytes, true)?;
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            saved::CONFIG.create_in_home(path, bytes, true)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::current_dir()
                .unwrap()
                .join(".work/global-config-tests")
                .join(format!("{name}-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn edit_preparation_initializes_missing_and_empty_private_files() {
        let dir = TestDir::new("edit-empty");
        let missing = dir.0.join("missing.toml");
        prepare_private_file_for_edit(&missing, b"value = 1\n").unwrap();
        assert_eq!(std::fs::read_to_string(&missing).unwrap(), "value = 1\n");

        let empty = dir.0.join("empty.toml");
        std::fs::write(&empty, " \n").unwrap();
        prepare_private_file_for_edit(&empty, b"value = 2\n").unwrap();
        assert_eq!(std::fs::read_to_string(empty).unwrap(), "value = 2\n");
    }

    #[test]
    fn edit_preparation_preserves_nonempty_private_file() {
        let dir = TestDir::new("edit-existing");
        let path = dir.0.join("config.toml");
        std::fs::write(&path, "malformed = [\n").unwrap();

        prepare_private_file_for_edit(&path, b"replacement = true\n").unwrap();

        assert_eq!(std::fs::read_to_string(path).unwrap(), "malformed = [\n");
    }

    #[test]
    fn edit_preparation_rejects_nonregular_private_path() {
        let dir = TestDir::new("edit-directory");
        let path = dir.0.join("config.toml");
        std::fs::create_dir(&path).unwrap();

        let error = prepare_private_file_for_edit(&path, b"value = 1\n").unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn path_normalization_strips_only_trailing_slashes() {
        assert_eq!(
            normalize_project_path(Path::new("/foo//bar/")),
            PathBuf::from("/foo//bar")
        );
        assert_eq!(normalize_project_path(Path::new("///")), PathBuf::from(""));
    }

    #[test]
    fn first_v2_load_migrates_legacy_tabs_without_rewriting_legacy_file() {
        let dir = TestDir::new("v2-migration");
        let canonical = dir.0.join(CONFIG_V2_FILE);
        let legacy = dir.0.join(LEGACY_CONFIG_FILE);
        let legacy_text = "tabs = [\"personal\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ntab = \"personal\"\n";
        std::fs::write(&legacy, legacy_text).unwrap();

        let (config, warning) = GlobalConfig::load_from_paths(&canonical, &legacy).unwrap();

        assert!(warning.is_none());
        assert_eq!(config.groups, ["personal"]);
        assert_eq!(config.projects[0].groups, ["personal"]);
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), legacy_text);
        let canonical_text = std::fs::read_to_string(&canonical).unwrap();
        assert!(canonical_text.contains("groups = [\"personal\"]"));
        assert!(!canonical_text.contains("tabs"));
        assert!(!canonical_text.contains("tab ="));
    }

    #[test]
    fn first_v2_load_copies_existing_group_format_without_rewriting_source() {
        let dir = TestDir::new("v2-current-copy");
        let canonical = dir.0.join(CONFIG_V2_FILE);
        let legacy = dir.0.join(LEGACY_CONFIG_FILE);
        let source = "groups = [\"personal\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ngroups = [\"personal\"]\n";
        std::fs::write(&legacy, source).unwrap();

        let (config, warning) = GlobalConfig::load_from_paths(&canonical, &legacy).unwrap();

        assert!(warning.is_none());
        assert_eq!(config.groups, ["personal"]);
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), source);
        assert_eq!(
            toml::from_str::<GlobalConfig>(&std::fs::read_to_string(canonical).unwrap())
                .unwrap()
                .groups,
            ["personal"]
        );
    }

    #[test]
    fn existing_v2_config_wins_even_when_malformed() {
        let dir = TestDir::new("v2-wins");
        let canonical = dir.0.join(CONFIG_V2_FILE);
        let legacy = dir.0.join(LEGACY_CONFIG_FILE);
        std::fs::write(&canonical, "groups = [\n").unwrap();
        std::fs::write(&legacy, "tabs = [\"personal\"]\n").unwrap();

        let (config, warning) = GlobalConfig::load_from_paths(&canonical, &legacy).unwrap();

        assert!(config.groups.is_empty());
        assert!(warning.is_some_and(|warning| warning.contains("config parse error")));
        assert_eq!(std::fs::read_to_string(canonical).unwrap(), "groups = [\n");
    }

    #[test]
    fn worktree_order_defaults_empty_and_round_trips_stable_paths() {
        let legacy: GlobalConfig =
            toml::from_str("[[projects]]\nname = \"p\"\npath = \"/p\"\n").unwrap();
        assert!(legacy.projects[0].worktree_order.is_empty());

        let configured: GlobalConfig = toml::from_str(
            "[[projects]]\nname = \"p\"\npath = \"/p\"\nworktree_order = [\"/p-feature\", \"/p\"]\n",
        )
        .unwrap();
        assert_eq!(
            configured.projects[0].worktree_order,
            [PathBuf::from("/p-feature"), PathBuf::from("/p")]
        );
        let decoded: GlobalConfig = toml::from_str(&toml::to_string(&configured).unwrap()).unwrap();
        assert_eq!(
            decoded.projects[0].worktree_order,
            configured.projects[0].worktree_order
        );
    }

    #[test]
    fn notification_timeout_defaults_and_rejects_zero() {
        let defaulted: GlobalConfig = toml::from_str("").unwrap();
        assert_eq!(defaulted.notification_timeout_seconds, 4);

        let configured: GlobalConfig =
            toml::from_str("notification_timeout_seconds = 9\n").unwrap();
        assert_eq!(configured.notification_timeout_seconds, 9);

        let error =
            toml::from_str::<GlobalConfig>("notification_timeout_seconds = 0\n").unwrap_err();
        assert!(error
            .to_string()
            .contains("notification_timeout_seconds must be at least 1"));
    }

    #[test]
    fn presentation_settings_default_and_round_trip_typed_choices() {
        let defaulted: GlobalConfig = toml::from_str("").unwrap();
        assert!(defaulted.show_release_status);
        assert!(defaulted.wake_mode);
        assert!(defaulted.terminal_prefix_shows_sidebar);
        assert_eq!(defaulted.terminal_sidebar, TerminalSidebar::Compact);
        assert_eq!(
            defaulted.terminal_title_position,
            TerminalTitlePosition::Bottom
        );
        assert_eq!(defaulted.port_visibility, PortVisibility::NonAgentic);
        assert_eq!(
            defaulted.attention_priority,
            AttentionPriority::BlockedFirst
        );
        assert!(!defaulted.port_visibility.shows_session(true));
        assert!(defaulted.port_visibility.shows_session(false));

        let configured: GlobalConfig = toml::from_str(
            "show_release_status = false\nwake_mode = false\nterminal_prefix_shows_sidebar = false\nterminal_sidebar = \"expanded\"\nterminal_title_position = \"top\"\nport_visibility = \"all\"\nattention_priority = \"workspace_order\"\n",
        )
        .unwrap();
        assert!(!configured.show_release_status);
        assert!(!configured.wake_mode);
        assert!(!configured.terminal_prefix_shows_sidebar);
        assert_eq!(configured.terminal_sidebar, TerminalSidebar::Expanded);
        assert_eq!(
            configured.terminal_title_position,
            TerminalTitlePosition::Top
        );
        assert_eq!(configured.port_visibility, PortVisibility::All);
        assert_eq!(
            configured.attention_priority,
            AttentionPriority::WorkspaceOrder
        );
        assert!(configured.port_visibility.shows_session(true));

        assert_eq!(
            (defaulted.chat.wide_columns, defaulted.chat.composer_lines),
            (110, 5)
        );
        let wide: GlobalConfig =
            toml::from_str("[chat]\nwide_columns = 90\ncomposer_lines = 8\n").unwrap();
        assert_eq!((wide.chat.wide_columns, wide.chat.composer_lines), (90, 8));
        assert!(toml::from_str::<GlobalConfig>("[chat]\nwide = 90\n").is_err());
        assert!(toml::from_str::<GlobalConfig>("port_visibility = \"sometimes\"\n").is_err());
        assert!(toml::from_str::<GlobalConfig>("attention_priority = \"done_first\"\n").is_err());
        assert!(toml::from_str::<GlobalConfig>("terminal_sidebar = \"sometimes\"\n").is_err());
        assert!(toml::from_str::<GlobalConfig>("terminal_title_position = \"middle\"\n").is_err());

        let skills: GlobalConfig = toml::from_str("[skills]\nstale_days = 30\n").unwrap();
        assert_eq!(
            (skills.skills.stale_days, skills.skills.evidence_sources),
            (30, 3)
        );
        assert!(toml::from_str::<GlobalConfig>("[skills]\ndays = 3\n").is_err());
        assert!(!toml::to_string(&defaulted).unwrap().contains("[skills]"));
    }

    #[test]
    fn legacy_tabs_and_project_tab_migrate() {
        let config: GlobalConfig = toml::from_str(
            "tabs = [\"work\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ntab = \"work\"\n",
        )
        .unwrap();
        assert_eq!(config.groups, ["work"]);
        assert_eq!(config.projects[0].groups, ["work"]);
        assert!(stored_data_needs_migration(
            "tabs = [\"work\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ntab = \"work\"\n"
        ));
    }

    #[test]
    fn mixed_canonical_and_legacy_values_merge_canonical_first() {
        let config: GlobalConfig = toml::from_str(
            "groups = [\"new\", \"shared\"]\ntabs = [\"old\", \"shared\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ngroups = [\"new\"]\ntab = \"old\"\n",
        )
        .unwrap();
        assert_eq!(config.groups, ["new", "shared", "old"]);
        assert_eq!(config.projects[0].groups, ["new", "old"]);
    }

    #[test]
    fn recent_is_a_normal_named_group_but_reserved_names_remain_rejected() {
        assert_eq!(
            GroupKey::named("recent").unwrap(),
            GroupKey::Named("recent".into())
        );
        assert_eq!(
            GroupKey::named("Recent").unwrap(),
            GroupKey::Named("Recent".into())
        );
        for name in ["ungrouped", "UNGROUPED", "default", "DeFaUlT"] {
            assert!(GroupKey::named(name).is_err(), "{name} must be reserved");
            assert!(serde_json::to_string(&GroupKey::Named(name.into())).is_err());
        }

        assert_eq!(
            serde_json::from_str::<GroupKey>(r#""UNGROUPED""#).unwrap(),
            GroupKey::Ungrouped
        );
        assert_eq!(
            serde_json::from_str::<GroupKey>(r#""recent""#).unwrap(),
            GroupKey::Named("recent".into())
        );
        assert!(serde_json::from_str::<GroupKey>(r#""default""#).is_err());
    }

    #[test]
    fn legacy_recent_group_stays_named_while_default_is_migrated() {
        let config: GlobalConfig = toml::from_str(
            "tabs = [\"recent\", \"Default\"]\n[[projects]]\nname = \"p\"\npath = \"/p\"\ntab = \"recent\"\n",
        )
        .unwrap();

        assert!(config.groups.iter().any(|group| group == "recent"));
        assert!(!config
            .groups
            .iter()
            .any(|group| group.eq_ignore_ascii_case("default")));
        assert_eq!(config.projects[0].groups, ["recent"]);
    }

    #[test]
    fn ordered_group_keys_start_with_ungrouped_and_preserve_configured_order() {
        let config = GlobalConfig {
            groups: vec!["work".into(), "recent".into()],
            ..GlobalConfig::default()
        };

        assert_eq!(
            config.ordered_group_keys(),
            vec![
                GroupKey::Ungrouped,
                GroupKey::Named("work".into()),
                GroupKey::Named("recent".into()),
            ]
        );
    }

    #[test]
    fn group_matching_uses_only_memberships_and_exact_names() {
        assert!(project_matches_group(&[], None));
        assert!(project_matches_group(&["work".into()], None));
        assert!(project_matches_group(&[], Some(&GroupKey::Ungrouped)));
        assert!(!project_matches_group(
            &["work".into()],
            Some(&GroupKey::Ungrouped)
        ));
        assert!(!project_matches_group(
            &[],
            Some(&GroupKey::Named("recent".into()))
        ));
        assert!(project_matches_group(
            &["other".into(), "recent".into()],
            Some(&GroupKey::Named("recent".into()))
        ));
        assert!(!project_matches_group(
            &["Recent".into()],
            Some(&GroupKey::Named("recent".into()))
        ));
        assert!(!project_matches_group(
            &["other".into()],
            Some(&GroupKey::Named("work".into()))
        ));
    }
}
