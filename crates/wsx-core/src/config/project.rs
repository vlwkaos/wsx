// Canonical per-project configuration and legacy .gtrconfig migration.
// ref: docs/configuration.md "Project configuration"

use crate::fs_util::{write_atomic, AtomicWrite, Publish};
use crate::model::workspace::{
    DefaultSessionConfig, OwnerReminderConfig, ProjectConfig, Scenario, TaskConfig, TurnGate,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const MAX_MIN_FREE_GB: u64 = 100_000;
const MAX_CAPTURE_BUDGET_MB: u64 = 1_048_576;

pub(super) const PROJECT_CONFIG_FILE: &str = "wsx.config.yml";
const LEGACY_CONFIG_FILE: &str = ".gtrconfig";
pub(super) const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_BRANCH_PREFIX_BYTES: usize = 256;
pub(super) const MAX_DEFAULT_COMMAND_BYTES: usize = 16 * 1024;
const MAX_TASK_WORD_BYTES: usize = 256;
/// `tasks.lead.name`: one short line the owner reads as the lead's name.
const MAX_MANAGER_NAME_BYTES: usize = 64;
const MAX_TASK_LIST_ITEMS: usize = 64;
/// Unknown keys named in one warning, and distinct warnings one process prints.
const MAX_IGNORED_KEYS: usize = 8;
const MAX_CHECK_TIMEOUT_SECS: u64 = 24 * 60 * 60;
const MIN_ROTATE_TOKENS: u64 = 1_000;
/// One day: a deploy that waits longer for a quiet branch is stuck.
const MAX_QUIET_MINUTES: u64 = 1_440;
const MAX_ROTATE_TOKENS: u64 = 2_000_000;
const MAX_ROTATE_IDLE_SECS: u64 = 24 * 60 * 60;
/// A ping later than Claude's 1-hour prompt cache keeps nothing warm.
const MAX_KEEP_WARM_SECS: u64 = 3_599;
use super::global::{is_agent_name, TASK_ADAPTERS};
const PROJECT_CONFIG_TEMPLATE: &str = "hooks:\n  postCreate:\ncopy:\n  include: []\n  exclude: []\ngit:\n  subtrees: []\nworktree:\n  branchPrefix:\n  # defaultSession:\n  #   enabled: true\n  #   command:\n";

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct ProjectConfigFile {
    hooks: HookConfig,
    copy: CopyConfig,
    git: GitConfig,
    #[serde(skip_serializing_if = "WorktreeConfig::is_empty")]
    worktree: WorktreeConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    tasks: Option<TasksFile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    panels: Vec<crate::panel::PanelFile>,
    #[serde(skip_serializing_if = "MemoryFile::is_empty")]
    memory: MemoryFile,
}

/// `memory:` of `wsx.config.yml`. ref: docs/memory.md "Start set"
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct MemoryFile {
    /// A glob of the files a task works on, and the brief file (relative to the project) that
    /// its first prompt holds.
    areas: BTreeMap<String, String>,
}

impl MemoryFile {
    fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }
}

/// Most areas a project declares.
const MAX_MEMORY_AREAS: usize = 64;

/// A relative path inside the project: not empty, no `..`, one line.
fn plain(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.starts_with('/')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == "..")
}

/// A valid glob of relative paths.
fn relative_glob(glob: &str) -> bool {
    plain(glob) && glob::Pattern::new(glob).is_ok()
}

/// `memory.areas` checked: each glob valid and relative, each brief a relative path.
fn memory_areas(file: MemoryFile) -> Result<Vec<(String, String)>, String> {
    if file.areas.len() > MAX_MEMORY_AREAS {
        return Err(format!(
            "memory.areas has {} entries; at most {MAX_MEMORY_AREAS}",
            file.areas.len()
        ));
    }
    file.areas
        .into_iter()
        .map(|(glob, brief)| {
            if !relative_glob(&glob) {
                return Err(format!("memory.areas: {glob:?} is not a relative glob"));
            }
            if !plain(&brief) {
                return Err(format!(
                    "memory.areas.{glob}: {brief:?} is not a relative file path"
                ));
            }
            Ok((glob, brief))
        })
        .collect()
}

/// `tasks.boundary` (docs/tasks.md "Permissions").
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct TaskBoundaryFile {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    writable: Vec<String>,
}

const MAX_WRITABLE: usize = 32;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TasksFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<TaskAgentFile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    checks: Vec<String>,
    #[serde(
        rename = "checkTimeoutSeconds",
        skip_serializing_if = "Option::is_none"
    )]
    check_timeout_seconds: Option<u64>,
    #[serde(rename = "minFreeGb", skip_serializing_if = "Option::is_none")]
    min_free_gb: Option<u64>,
    #[serde(rename = "reclaimBelowGb", skip_serializing_if = "Option::is_none")]
    reclaim_below_gb: Option<u64>,
    #[serde(rename = "warmCopies", skip_serializing_if = "Option::is_none")]
    warm_copies: Option<usize>,
    #[serde(rename = "dropIdleHours", skip_serializing_if = "Option::is_none")]
    drop_idle_hours: Option<u64>,
    #[serde(rename = "ownerReminder", skip_serializing_if = "Option::is_none")]
    owner_reminder: Option<OwnerReminderFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turns: Option<TurnsFile>,
    /// Read from the owner config only (`owner_writable`).
    #[serde(skip_serializing_if = "Option::is_none")]
    boundary: Option<TaskBoundaryFile>,
    #[serde(rename = "captureBudgetMb", skip_serializing_if = "Option::is_none")]
    capture_budget_mb: Option<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    scenarios: BTreeMap<String, String>,
    /// Kept beside `scenarios`, not in it, so an older wsx reads this config (it ignores an
    /// unknown key but refuses a map where it reads a command).
    #[serde(rename = "scenarioPaths", skip_serializing_if = "BTreeMap::is_empty")]
    scenario_paths: BTreeMap<String, Vec<String>>,
    #[serde(rename = "scenarioFree", skip_serializing_if = "Vec::is_empty")]
    scenario_free: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    contracts: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    profiles: BTreeMap<String, crate::task::profile::Profile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    land: Option<TaskLandFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deploy: Option<TaskCommandFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<TaskCommandFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chats: Option<TaskChatsFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lead: Option<TaskLeadFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prune: Option<TaskPruneFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<TaskWorkflowFile>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct OwnerReminderFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(rename = "firstHours", skip_serializing_if = "Option::is_none")]
    first_hours: Option<u64>,
    #[serde(rename = "everyHours", skip_serializing_if = "Option::is_none")]
    every_hours: Option<u64>,
}

/// `tasks.turns` (docs/design/scheduler.md "Turns").
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TurnsFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    headroom: Option<f64>,
    #[serde(rename = "costCores", skip_serializing_if = "Option::is_none")]
    cost_cores: Option<f64>,
    #[serde(rename = "costTurns", skip_serializing_if = "Option::is_none")]
    cost_turns: Option<u32>,
    #[serde(rename = "ramMb", skip_serializing_if = "Option::is_none")]
    ram_mb: Option<u64>,
    #[serde(rename = "watchSeconds", skip_serializing_if = "Option::is_none")]
    watch_secs: Option<u64>,
    #[serde(rename = "waitSeconds", skip_serializing_if = "Option::is_none")]
    wait_secs: Option<u64>,
    #[serde(rename = "pollSeconds", skip_serializing_if = "Option::is_none")]
    poll_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<usize>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskWorkflowFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steps: Option<Vec<crate::model::workspace::WorkflowStep>>,
}

/// At most this many workflow steps, each a turn of the worker.
const MAX_WORKFLOW_STEPS: usize = 12;

/// `tasks.chats`: the agent every chat runs on (the lead's model and limit are `tasks.lead`'s).
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskChatsFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    adapter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(rename = "eventModel", skip_serializing_if = "Option::is_none")]
    event_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(rename = "rotateTokens", skip_serializing_if = "Option::is_none")]
    rotate_tokens: Option<u64>,
    /// Agents of the global `[[agents]]` that answer lookups in a side lane while a chat's own
    /// agent is held, in order. ref: docs/tasks.md "Agents"
    #[serde(rename = "standIns", skip_serializing_if = "Option::is_none")]
    stand_ins: Option<Vec<String>>,
    #[serde(rename = "threadPastDays", skip_serializing_if = "Option::is_none")]
    thread_past_days: Option<u32>,
}

/// `tasks.lead`: the project's main chat. ref: docs/tasks.md "Lead"
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskLeadFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(rename = "rotateTokens", skip_serializing_if = "Option::is_none")]
    rotate_tokens: Option<u64>,
}

/// `[tasks.prune]`: days a session, a worktree or a `.work` entry stands idle before the
/// chat host acts; 0 is off. ref: docs/tasks.md "Stale worktrees"
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskPruneFile {
    #[serde(rename = "idleDays", skip_serializing_if = "Option::is_none")]
    idle_days: Option<f64>,
    #[serde(rename = "removeDays", skip_serializing_if = "Option::is_none")]
    remove_days: Option<f64>,
    #[serde(rename = "scratchDays", skip_serializing_if = "Option::is_none")]
    scratch_days: Option<f64>,
    #[serde(rename = "sweepMinutes", skip_serializing_if = "Option::is_none")]
    sweep_minutes: Option<f64>,
    #[serde(rename = "droppedDays", skip_serializing_if = "Option::is_none")]
    dropped_days: Option<f64>,
}

const MAX_PRUNE_DAYS: f64 = 3650.0;
/// The longest `tasks.prune.sweepMinutes`: a week.
const MAX_SWEEP_MINUTES: f64 = 7.0 * 24.0 * 60.0;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskCommandFile {
    command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    approve: Option<bool>,
    /// Deploy only: no longer a setting (a look holds no deploy); read so an old config loads.
    #[serde(skip_serializing_if = "Option::is_none")]
    public: Option<bool>,
    /// Deploy only: run after each land of the default branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    auto: Option<bool>,
    /// Deploy only: minutes the default branch stays unchanged before the deploy after a land
    /// runs; 0 deploys at each land. A fraction is allowed.
    #[serde(rename = "quietMinutes", skip_serializing_if = "Option::is_none")]
    quiet_minutes: Option<f64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskLandFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    approve: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct TaskAgentFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    adapter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(rename = "smallModel", skip_serializing_if = "Option::is_none")]
    small_model: Option<String>,
    #[serde(rename = "planOnlyModels", skip_serializing_if = "Option::is_none")]
    plan_only_models: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(rename = "rotateTokens", skip_serializing_if = "Option::is_none")]
    rotate_tokens: Option<u64>,
    #[serde(rename = "rotateIdleSeconds", skip_serializing_if = "Option::is_none")]
    rotate_idle_seconds: Option<u64>,
    #[serde(rename = "keepWarmSeconds", skip_serializing_if = "Option::is_none")]
    keep_warm_seconds: Option<u64>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct HookConfig {
    #[serde(rename = "postCreate", skip_serializing_if = "Option::is_none")]
    post_create: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct CopyConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    include: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    exclude: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct GitConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    subtrees: Vec<PathBuf>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct WorktreeConfig {
    #[serde(rename = "branchPrefix", skip_serializing_if = "Option::is_none")]
    branch_prefix: Option<String>,
    #[serde(rename = "defaultSession", skip_serializing_if = "Option::is_none")]
    default_session: Option<DefaultSessionFile>,
}

impl WorktreeConfig {
    fn is_empty(&self) -> bool {
        self.branch_prefix.is_none() && self.default_session.is_none()
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct DefaultSessionFile {
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

pub fn load_project_config(repo_path: &Path) -> ProjectConfig {
    let canonical = repo_path.join(PROJECT_CONFIG_FILE);
    if canonical.exists() {
        return load_yaml(&canonical);
    }

    let legacy = repo_path.join(LEGACY_CONFIG_FILE);
    if !legacy.exists() {
        return ProjectConfig::default();
    }
    if let Err(error) = read_bounded(&legacy) {
        return ProjectConfig {
            notice: Some(format!("Could not read {}: {error}", legacy.display())),
            ..ProjectConfig::default()
        };
    }

    let mut config = load_legacy(&legacy);
    config.notice = Some(match write_yaml(&canonical, &config) {
        Ok(()) => format!(
            "Created {PROJECT_CONFIG_FILE} from {LEGACY_CONFIG_FILE}; remove the legacy file when ready"
        ),
        Err(error) => format!(
            "Using {LEGACY_CONFIG_FILE}; could not create {PROJECT_CONFIG_FILE}: {error}"
        ),
    });
    config
}

/// Creates a useful canonical template only when editing begins. Existing
/// nonempty regular files are never replaced, including malformed files.
pub fn prepare_project_config_for_edit(repo_path: &Path) -> Result<PathBuf, String> {
    let canonical = repo_path.join(PROJECT_CONFIG_FILE);
    match fs::symlink_metadata(&canonical) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err(format!("{} is not a regular file", canonical.display()));
            }
            let text = read_bounded(&canonical)?;
            if text.trim().is_empty() {
                write_text_atomic(&canonical, PROJECT_CONFIG_TEMPLATE, Publish::Replace)?;
            }
            return Ok(canonical);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }

    let legacy = repo_path.join(LEGACY_CONFIG_FILE);
    if legacy.exists() {
        let migrated = load_project_config(repo_path);
        if canonical.exists() {
            return Ok(canonical);
        }
        return Err(migrated.notice.unwrap_or_else(|| {
            format!("could not create {PROJECT_CONFIG_FILE} from {LEGACY_CONFIG_FILE}")
        }));
    }

    write_text_atomic(&canonical, PROJECT_CONFIG_TEMPLATE, Publish::Create)?;
    Ok(canonical)
}

fn load_yaml(path: &Path) -> ProjectConfig {
    let text = match read_bounded(path) {
        Ok(text) => text,
        Err(error) => {
            return ProjectConfig {
                notice: Some(format!("Could not read {}: {error}", path.display())),
                ..ProjectConfig::default()
            };
        }
    };
    parse_yaml(path, &text).unwrap_or_else(|error| ProjectConfig {
        notice: Some(format!(
            "Could not parse {} (using defaults): {error}",
            path.display()
        )),
        ..ProjectConfig::default()
    })
}

/// Unknown keys are ignored, so a wsx older than the file still reads it; `notice` names
/// them. Known keys with a wrong type or value still fail. ref: docs/tasks.md "Config"
pub(super) fn parse_yaml(path: &Path, text: &str) -> Result<ProjectConfig, String> {
    let mut ignored = Vec::new();
    let file: ProjectConfigFile =
        serde_ignored::deserialize(yaml_serde::Deserializer::from_str(text), |key| {
            ignored.push(key_path(&key))
        })
        .map_err(|error| error.to_string())?;
    let mut config = validate_project_file(file)?;
    if !ignored.is_empty() {
        let mut keys = ignored[..ignored.len().min(MAX_IGNORED_KEYS)].join(", ");
        if ignored.len() > MAX_IGNORED_KEYS {
            keys.push_str(&format!(" and {} more", ignored.len() - MAX_IGNORED_KEYS));
        }
        // ^ The first line is the TUI notice's title, the second its body.
        config.notice = Some(format!(
            "warning: unknown keys ignored: {keys}\nin {}",
            path.display()
        ));
    }
    Ok(config)
}

/// `tasks.env`: serde_ignored's own form writes `tasks.?.env` for an `Option` field.
fn key_path(path: &serde_ignored::Path) -> String {
    use serde_ignored::Path;
    let (parent, key) = match path {
        Path::Root => return String::new(),
        Path::Seq { parent, index } => (parent, index.to_string()),
        Path::Map { parent, key } => (parent, key.clone()),
        Path::Some { parent }
        | Path::NewtypeStruct { parent }
        | Path::NewtypeVariant { parent } => {
            return key_path(parent);
        }
    };
    match key_path(parent) {
        prefix if prefix.is_empty() => key,
        prefix => format!("{prefix}.{key}"),
    }
}

/// Print a warning on stderr once per process: hosts and the web server reread the config.
fn warn_once(warning: String) {
    static WARNED: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut warned = WARNED.lock().unwrap_or_else(|poison| poison.into_inner());
    if warned.len() < MAX_IGNORED_KEYS && !warned.contains(&warning) {
        eprintln!("{warning}");
        warned.insert(warning);
    }
}

/// The task settings of a project. Unlike `load_project_config`, a file that
/// cannot be read or parsed is an error: a task must not run with default tools.
pub fn load_task_config(repo_path: &Path) -> Result<TaskConfig, String> {
    let mut tasks = read_tasks(&repo_path.join(PROJECT_CONFIG_FILE))?;
    // ^ A repository must not widen its own agents' boundary: only the owner's file does. The turn
    // gate is one queue for the whole Mac, so its numbers are the owner's too (every ticket must
    // open the same slot files and apply the same limits).
    let owner_only = |key: &str| {
        format!(
            "{key} is read only from the owner config ({}), not from {}",
            owner_config_path().map_or("~/.config/wsx/wsx.config.yml".into(), |path| path
                .display()
                .to_string()),
            repo_path.join(PROJECT_CONFIG_FILE).display()
        )
    };
    if !tasks.writable.is_empty() {
        return Err(owner_only("tasks.boundary"));
    }
    if tasks.turns != TurnGate::default() {
        return Err(owner_only("tasks.turns"));
    }
    // ^ The owner's workflow and stand-in agents apply to every project that names none of its own,
    // and the owner's reminder to every project that names none (docs/tasks.md "Workflow",
    // "Agents").
    if let Some(path) = owner_config_path() {
        let owner = read_tasks(&path)?;
        if tasks.workflow.steps.is_empty() {
            tasks.workflow.steps = owner.workflow.steps;
        }
        if tasks.chats_stand_ins.is_empty() {
            tasks.chats_stand_ins = owner.chats_stand_ins;
        }
        if !tasks.owner_reminder_own {
            tasks.owner_reminder = owner.owner_reminder;
        }
        tasks.turns = owner.turns;
    }
    Ok(tasks)
}

/// `~/.config/wsx/wsx.config.yml` (or under `$XDG_CONFIG_HOME`): only its
/// `tasks.workflow.steps`, `tasks.chats.standIns`, `tasks.ownerReminder` and `tasks.turns` are read
/// (and `tasks.boundary`, `owner_writable`).
/// ref: docs/tasks.md "Workflow", "Agents"
pub(super) fn owner_config_path() -> Option<std::path::PathBuf> {
    crate::folders::user_config_dir().map(|dir| dir.join(PROJECT_CONFIG_FILE))
}

pub(super) fn read_tasks(path: &Path) -> Result<TaskConfig, String> {
    if !path.exists() {
        return Ok(TaskConfig::default());
    }
    let text =
        read_bounded(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    parse_yaml(path, &text)
        .map(|config| {
            if let Some(warning) = config.notice {
                warn_once(warning);
            }
            config.tasks
        })
        .map_err(|error| format!("cannot parse {}: {error}", path.display()))
}

/// `tasks.boundary.writable` of the owner config: folders under `/Volumes` every agent may
/// write, which the boundary otherwise denies (docs/tasks.md "Permissions"). None by default;
/// an unreadable owner config is an error, so no agent starts with a wider boundary than meant.
pub fn owner_writable() -> Result<Vec<PathBuf>, String> {
    match owner_config_path() {
        Some(path) => Ok(read_tasks(&path)?.writable),
        None => Ok(Vec::new()),
    }
}

/// Folders under `/Volumes/<volume>/`, without `..`, at most `MAX_WRITABLE`.
fn validate_writable(paths: Vec<String>) -> Result<Vec<PathBuf>, String> {
    if paths.len() > MAX_WRITABLE {
        return Err(format!(
            "tasks.boundary.writable has {} paths; at most {MAX_WRITABLE}",
            paths.len()
        ));
    }
    paths
        .into_iter()
        .map(|text| {
            let path = match text.strip_prefix("~/") {
                Some(rest) => dirs::home_dir()
                    .ok_or("tasks.boundary.writable: no home folder for ~/")?
                    .join(rest),
                None => PathBuf::from(&text),
            };
            let parent = path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir));
            // ^ It opens what the /Volumes denial shuts, nothing else: a folder of home would
            // open the owner's own files (LaunchAgents, shell startup files).
            if !path.is_absolute() || parent || !path.starts_with("/Volumes/") || path.components().count() < 4 {
                return Err(format!(
                    "tasks.boundary.writable: {text:?} must be a folder on another volume, /Volumes/<volume>/<folder>, without .."
                ));
            }
            Ok(path)
        })
        .collect()
}

/// Names are short words, unique; each prompt is one bounded text.
fn validate_steps(
    steps: Vec<crate::model::workspace::WorkflowStep>,
) -> Result<Vec<crate::model::workspace::WorkflowStep>, String> {
    if steps.len() > MAX_WORKFLOW_STEPS {
        return Err(format!(
            "tasks.workflow.steps has {} steps; at most {MAX_WORKFLOW_STEPS}",
            steps.len()
        ));
    }
    let mut names = std::collections::HashSet::new();
    steps
        .into_iter()
        .map(|step| {
            let name = step.name.trim().to_string();
            let prompt = step.prompt.trim().to_string();
            let named = (1..=32).contains(&name.len())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !named {
                return Err(format!(
                    "tasks.workflow.steps: {name:?} must be 1 to 32 letters, digits, - or _"
                ));
            }
            if !names.insert(name.clone()) {
                return Err(format!("tasks.workflow.steps: {name:?} is named twice"));
            }
            if prompt.is_empty()
                || prompt.len() > MAX_DEFAULT_COMMAND_BYTES
                || prompt.chars().any(|c| c.is_control() && c != '\n')
            {
                return Err(format!(
                    "tasks.workflow.steps.{name}.prompt must be 1 to {MAX_DEFAULT_COMMAND_BYTES} bytes of text"
                ));
            }
            Ok(crate::model::workspace::WorkflowStep { name, prompt })
        })
        .collect()
}

/// Up to 4 agent names; they are resolved against the global `[[agents]]` when used.
fn validate_fallback(names: Option<Vec<String>>, key: &str) -> Result<Vec<String>, String> {
    let names = names.unwrap_or_default();
    if names.len() > 4 || !names.iter().all(|name| is_agent_name(name)) {
        return Err(format!("{key} must be at most 4 agent names"));
    }
    Ok(names)
}

fn validate_tasks(file: Option<TasksFile>) -> Result<TaskConfig, String> {
    let mut config = TaskConfig::default();
    let Some(file) = file else {
        return Ok(config);
    };
    if let Some(agent) = file.agent {
        validate_task_agent(agent, &mut config)?;
    }
    if let Some(workflow) = file.workflow {
        let text = |value: Option<String>, field: &str, default: &mut String| {
            let Some(value) = value else { return Ok(()) };
            if value.len() > MAX_DEFAULT_COMMAND_BYTES
                || value.chars().any(|c| c.is_control() && c != '\n')
            {
                return Err(format!(
                    "tasks.workflow.{field} must be at most {MAX_DEFAULT_COMMAND_BYTES} bytes of text"
                ));
            }
            *default = value.trim().to_string();
            Ok(())
        };
        text(workflow.build, "build", &mut config.workflow.build)?;
        text(workflow.review, "review", &mut config.workflow.review)?;
        if let Some(steps) = workflow.steps {
            config.workflow.steps = validate_steps(steps)?;
        }
    }
    config.checks = validate_list(file.checks, "tasks.checks", MAX_DEFAULT_COMMAND_BYTES)?;
    config.scenarios = validate_scenarios(file.scenarios, file.scenario_paths)?;
    config.scenario_free = validate_globs(file.scenario_free, "tasks.scenarioFree")?;
    config.contracts = validate_globs(file.contracts, "tasks.contracts")?;
    config.env = validate_env(file.env)?;
    config.profiles = validate_profiles(file.profiles)?;
    config.writable = match file.boundary {
        Some(boundary) => validate_writable(boundary.writable)?,
        None => Vec::new(),
    };
    if let Some(gb) = file.min_free_gb {
        if gb > MAX_MIN_FREE_GB {
            return Err(format!("tasks.minFreeGb must be 0..={MAX_MIN_FREE_GB}"));
        }
        config.min_free_gb = gb;
    }
    if let Some(gb) = file.reclaim_below_gb {
        if gb > MAX_MIN_FREE_GB {
            return Err(format!(
                "tasks.reclaimBelowGb must be 0..={MAX_MIN_FREE_GB}"
            ));
        }
        config.reclaim_below_gb = gb;
    }
    if let Some(copies) = file.warm_copies {
        if !(1..=64).contains(&copies) {
            return Err("tasks.warmCopies must be 1..=64".into());
        }
        config.warm_copies = copies;
    }
    if let Some(hours) = file.drop_idle_hours {
        if hours > 24 * 30 {
            return Err("tasks.dropIdleHours must be 0..=720 (0: off)".into());
        }
        config.drop_idle_hours = hours;
    }
    if let Some(reminder) = file.owner_reminder {
        config.owner_reminder_own = true;
        let set = &mut config.owner_reminder;
        set.enabled = reminder.enabled.unwrap_or(set.enabled);
        for (key, value, into) in [
            ("firstHours", reminder.first_hours, &mut set.first_hours),
            ("everyHours", reminder.every_hours, &mut set.every_hours),
        ] {
            let Some(hours) = value else { continue };
            let max = OwnerReminderConfig::MAX_HOURS;
            if !(1..=max).contains(&hours) {
                return Err(format!("tasks.ownerReminder.{key} must be 1..={max}"));
            }
            *into = hours;
        }
    }
    if let Some(turns) = file.turns {
        let set = &mut config.turns;
        if let Some(share) = turns.headroom {
            if !(0.1..=1.0).contains(&share) {
                return Err("tasks.turns.headroom must be 0.1..=1".into());
            }
            set.headroom = share;
        }
        if let Some(cores) = turns.cost_cores {
            if !(0.1..=64.0).contains(&cores) {
                return Err("tasks.turns.costCores must be 0.1..=64".into());
            }
            set.cost_cores = cores;
        }
        let within = |key: &str, value: u64, min: u64, max: u64| {
            (min..=max)
                .contains(&value)
                .then_some(value)
                .ok_or_else(|| format!("tasks.turns.{key} must be {min}..={max}"))
        };
        if let Some(n) = turns.cost_turns {
            set.cost_turns = within("costTurns", n.into(), 1, 1000)? as u32;
        }
        if let Some(mb) = turns.ram_mb {
            set.ram_mb = within("ramMb", mb, 0, 1 << 20)?;
        }
        if let Some(secs) = turns.watch_secs {
            set.watch_secs = within("watchSeconds", secs, 0, 3600)?;
        }
        if let Some(secs) = turns.wait_secs {
            set.wait_secs = within("waitSeconds", secs, 0, 86_400)?;
        }
        if let Some(secs) = turns.poll_secs {
            set.poll_secs = within("pollSeconds", secs, 1, 60)?;
        }
        if let Some(max) = turns.max {
            if !(1..=64).contains(&max) {
                return Err("tasks.turns.max must be 1..=64".into());
            }
            set.max = max;
        }
    }
    if let Some(mb) = file.capture_budget_mb {
        if !(1..=MAX_CAPTURE_BUDGET_MB).contains(&mb) {
            return Err(format!(
                "tasks.captureBudgetMb must be 1..={MAX_CAPTURE_BUDGET_MB}"
            ));
        }
        config.capture_budget_mb = mb;
    }
    if let Some(seconds) = file.check_timeout_seconds {
        if !(1..=MAX_CHECK_TIMEOUT_SECS).contains(&seconds) {
            return Err(format!(
                "tasks.checkTimeoutSeconds must be 1..={MAX_CHECK_TIMEOUT_SECS}"
            ));
        }
        config.check_timeout_secs = seconds;
    }
    if let Some(approve) = file.deploy.as_ref().and_then(|deploy| deploy.approve) {
        config.deploy_approve = approve;
    }
    if let Some(auto) = file.deploy.as_ref().and_then(|deploy| deploy.auto) {
        config.deploy_auto = auto;
    }
    if let Some(minutes) = file.deploy.as_ref().and_then(|deploy| deploy.quiet_minutes) {
        config.deploy_quiet_secs = minutes_to_secs(minutes, "tasks.deploy.quietMinutes")?;
    }
    if file
        .release
        .as_ref()
        .is_some_and(|release| release.quiet_minutes.is_some())
    {
        return Err("tasks.release.quietMinutes is not a setting: only a deploy waits".into());
    }
    if file
        .release
        .as_ref()
        .is_some_and(|release| release.auto.is_some())
    {
        return Err(
            "tasks.release.auto is not a setting: a release is the owner's decision".into(),
        );
    }
    if let Some(approve) = file.release.as_ref().and_then(|release| release.approve) {
        config.release_approve = approve;
    }
    if file
        .release
        .as_ref()
        .is_some_and(|release| release.public.is_some())
    {
        return Err("tasks.release.public is not a setting: a release is always public".into());
    }
    config.deploy_command = file
        .deploy
        .map(|deploy| {
            validate_optional_text(
                Some(deploy.command),
                "tasks.deploy.command",
                MAX_DEFAULT_COMMAND_BYTES,
            )
        })
        .transpose()?
        .flatten();
    config.release_command = file
        .release
        .map(|release| {
            validate_optional_text(
                Some(release.command),
                "tasks.release.command",
                MAX_DEFAULT_COMMAND_BYTES,
            )
        })
        .transpose()?
        .flatten();
    if let Some(chats) = file.chats {
        validate_task_chats(chats, &mut config)?;
    }
    if let Some(lead) = file.lead {
        validate_task_lead(lead, &mut config)?;
    }
    if let Some(prune) = file.prune {
        if let Some(minutes) = prune.sweep_minutes {
            if !(minutes > 0.0 && minutes <= MAX_SWEEP_MINUTES) {
                return Err(format!(
                    "tasks.prune.sweepMinutes must be more than 0 and at most {MAX_SWEEP_MINUTES}"
                ));
            }
            config.prune_sweep_secs = ((minutes * 60.0).round() as u64).max(1);
        }
        for (days, field, secs) in [
            (prune.idle_days, "idleDays", &mut config.prune_idle_secs),
            (
                prune.remove_days,
                "removeDays",
                &mut config.prune_remove_secs,
            ),
            (
                prune.scratch_days,
                "scratchDays",
                &mut config.prune_scratch_secs,
            ),
            (
                prune.dropped_days,
                "droppedDays",
                &mut config.prune_dropped_secs,
            ),
        ] {
            let Some(days) = days else { continue };
            if !(0.0..=MAX_PRUNE_DAYS).contains(&days) {
                return Err(format!(
                    "tasks.prune.{field} must be 0 (off) to {MAX_PRUNE_DAYS}"
                ));
            }
            // ^ A fraction is allowed, at least one second (a scenario prunes in seconds).
            *secs = match days {
                0.0 => 0,
                days => ((days * 86_400.0).round() as u64).max(1),
            };
        }
    }
    if let Some(land) = file.land {
        if let Some(approve) = land.approve {
            config.land_approve = approve;
        }
        if let Some(auto) = land.auto {
            config.land_auto = auto;
        }
        config.land_pr = match land.mode.as_deref() {
            None | Some("local") => false,
            Some("pr") => true,
            Some(other) => return Err(format!("tasks.land.mode must be local or pr, not {other}")),
        };
    }
    Ok(config)
}

/// `[tasks.agent]`.
fn validate_task_agent(agent: TaskAgentFile, config: &mut TaskConfig) -> Result<(), String> {
    if let Some(adapter) = agent.adapter {
        config.adapter = validate_adapter(adapter, "tasks.agent.adapter")?;
    }
    if let Some(model) = validate_word(agent.model, "tasks.agent.model")? {
        config.model = model;
    }
    if let Some(model) = validate_word(agent.small_model, "tasks.agent.smallModel")? {
        config.small_model = model;
    }
    if let Some(models) = agent.plan_only_models {
        if models.len() > MAX_TASK_LIST_ITEMS {
            return Err(format!(
                "tasks.agent.planOnlyModels has {} models; at most {MAX_TASK_LIST_ITEMS}",
                models.len()
            ));
        }
        config.plan_only_models = models
            .into_iter()
            .filter_map(|model| {
                validate_word(Some(model), "tasks.agent.planOnlyModels").transpose()
            })
            .collect::<Result<_, _>>()?;
    }
    if let Some(effort) = validate_effort(agent.effort, "tasks.agent.effort")? {
        config.effort = effort;
    }
    if let Some(tokens) = agent.rotate_tokens {
        config.rotate_tokens = validate_rotate_tokens(tokens, "tasks.agent.rotateTokens")?;
    }
    if let Some(seconds) = agent.rotate_idle_seconds {
        if seconds > MAX_ROTATE_IDLE_SECS {
            return Err(format!(
                "tasks.agent.rotateIdleSeconds must be 0..={MAX_ROTATE_IDLE_SECS}"
            ));
        }
        config.rotate_idle_seconds = seconds;
    }
    if let Some(seconds) = agent.keep_warm_seconds {
        if seconds > MAX_KEEP_WARM_SECS {
            return Err(format!(
                "tasks.agent.keepWarmSeconds must be 0..={MAX_KEEP_WARM_SECS}"
            ));
        }
        config.keep_warm_seconds = seconds;
    }
    Ok(())
}

/// `tasks.chats`.
fn validate_task_chats(chats: TaskChatsFile, config: &mut TaskConfig) -> Result<(), String> {
    if let Some(adapter) = chats.adapter {
        config.chats_adapter = validate_adapter(adapter, "tasks.chats.adapter")?;
    }
    config.chats_stand_ins = validate_fallback(chats.stand_ins, "tasks.chats.standIns")?;
    if let Some(model) = validate_word(chats.model, "tasks.chats.model")? {
        config.chats_model = model;
    }
    if let Some(effort) = validate_effort(chats.effort, "tasks.chats.effort")? {
        config.chats_effort = effort;
    }
    if let Some(model) = validate_word(chats.event_model, "tasks.chats.eventModel")? {
        config.chats_event_model = (model != "off").then_some(model);
    }
    if let Some(days) = chats.thread_past_days {
        if days == 0 {
            return Err("tasks.chats.threadPastDays must be at least 1".into());
        }
        config.chats_thread_past_days = days;
    }
    if let Some(tokens) = chats.rotate_tokens {
        config.chats_rotate_tokens =
            Some(validate_rotate_tokens(tokens, "tasks.chats.rotateTokens")?);
    }
    Ok(())
}

/// `tasks.lead`.
fn validate_task_lead(lead: TaskLeadFile, config: &mut TaskConfig) -> Result<(), String> {
    // ^ Trimmed first: an empty name is no name, and the project's name shows.
    config.lead_name = validate_optional_text(
        lead.name.map(|name| name.trim().to_string()),
        "tasks.lead.name",
        MAX_MANAGER_NAME_BYTES,
    )?;
    config.lead_model = validate_word(lead.model, "tasks.lead.model")?;
    if let Some(tokens) = lead.rotate_tokens {
        config.lead_rotate_tokens =
            Some(validate_rotate_tokens(tokens, "tasks.lead.rotateTokens")?);
    }
    Ok(())
}

fn validate_adapter(adapter: String, field: &str) -> Result<String, String> {
    match TASK_ADAPTERS.contains(&adapter.as_str()) {
        true => Ok(adapter),
        false => Err(format!(
            "{field} must be one of: {}",
            TASK_ADAPTERS.join(", ")
        )),
    }
}

fn validate_rotate_tokens(tokens: u64, field: &str) -> Result<u64, String> {
    match (MIN_ROTATE_TOKENS..=MAX_ROTATE_TOKENS).contains(&tokens) {
        true => Ok(tokens),
        false => Err(format!(
            "{field} must be {MIN_ROTATE_TOKENS}..={MAX_ROTATE_TOKENS}"
        )),
    }
}

/// 0 is off. ^ A fraction of a minute is a shorter quiet period, at least one second.
fn minutes_to_secs(minutes: f64, field: &str) -> Result<u64, String> {
    if !(0.0..=MAX_QUIET_MINUTES as f64).contains(&minutes) {
        return Err(format!("{field} must be 0 (off) to {MAX_QUIET_MINUTES}"));
    }
    Ok(match minutes {
        0.0 => 0,
        minutes => ((minutes * 60.0).round() as u64).max(1),
    })
}

/// A scenario name starts with a letter, so it never reads as a check number.
fn validate_scenarios(
    scenarios: BTreeMap<String, String>,
    mut paths: BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<String, Scenario>, String> {
    if let Some(name) = paths.keys().find(|name| !scenarios.contains_key(*name)) {
        return Err(format!(
            "tasks.scenarioPaths: {name:?} is not in tasks.scenarios"
        ));
    }
    if scenarios.len() > MAX_TASK_LIST_ITEMS {
        return Err(format!(
            "tasks.scenarios has more than {MAX_TASK_LIST_ITEMS} entries"
        ));
    }
    scenarios
        .into_iter()
        .map(|(name, command)| {
            let mut chars = name.chars();
            let word = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !word || name.len() > MAX_TASK_WORD_BYTES {
                return Err(format!("tasks.scenarios: {name:?} is not a scenario name"));
            }
            let field = format!("tasks.scenarios.{name}");
            let command = validate_optional_text(Some(command), &field, MAX_DEFAULT_COMMAND_BYTES)?
                .ok_or_else(|| format!("{field} must not be empty"))?;
            let paths = validate_globs(
                paths.remove(&name).unwrap_or_default(),
                &format!("tasks.scenarioPaths.{name}"),
            )?;
            Ok((name, Scenario { command, paths }))
        })
        .collect()
}

/// A list of relative path globs, at most `MAX_TASK_LIST_ITEMS`.
fn validate_globs(globs: Vec<String>, field: &str) -> Result<Vec<String>, String> {
    if globs.len() > MAX_TASK_LIST_ITEMS {
        return Err(format!(
            "{field} has more than {MAX_TASK_LIST_ITEMS} entries"
        ));
    }
    match globs.iter().find(|glob| !relative_glob(glob)) {
        Some(glob) => Err(format!("{field}: {glob:?} is not a relative glob")),
        None => Ok(globs),
    }
}

/// `tasks.env`: names a shell can set, never one wsx sets itself (`PATH`, `GIT_EDITOR`,
/// `WSX_*`); values are one line of text. ref: docs/tasks.md "Config"
fn validate_env(env: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    if env.len() > MAX_TASK_LIST_ITEMS {
        return Err(format!(
            "tasks.env has more than {MAX_TASK_LIST_ITEMS} entries"
        ));
    }
    for (name, value) in &env {
        let mut chars = name.chars();
        let word = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !word || name.len() > MAX_TASK_WORD_BYTES {
            return Err(format!("tasks.env: {name:?} is not a variable name"));
        }
        if matches!(name.as_str(), "PATH" | "GIT_EDITOR") || name.starts_with("WSX_") {
            return Err(format!("tasks.env: wsx sets {name} itself"));
        }
        if value.len() > MAX_DEFAULT_COMMAND_BYTES || value.chars().any(char::is_control) {
            return Err(format!(
                "tasks.env.{name} must be at most {MAX_DEFAULT_COMMAND_BYTES} bytes on one line"
            ));
        }
    }
    Ok(env)
}

/// `tasks.profiles` over the shipped ones: names are short words, globs relative, commands one
/// line, `scoped` names `{units}`, and `unit` a bare file name. ref: docs/tasks.md "Profiles"
fn validate_profiles(
    given: BTreeMap<String, crate::task::profile::Profile>,
) -> Result<BTreeMap<String, crate::task::profile::Profile>, String> {
    if given.len() > MAX_TASK_LIST_ITEMS {
        return Err(format!(
            "tasks.profiles has more than {MAX_TASK_LIST_ITEMS} entries"
        ));
    }
    let mut profiles = crate::task::profile::builtin();
    for (name, profile) in given {
        let word = (1..=32).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !word {
            return Err(format!(
                "tasks.profiles: {name:?} must be 1 to 32 letters, digits, - or _"
            ));
        }
        let field = format!("tasks.profiles.{name}");
        let entry = profiles.entry(name).or_default();
        entry.patch(profile);
        let profile = &*entry;
        validate_globs(
            profile.detect.clone().unwrap_or_default(),
            &format!("{field}.detect"),
        )?;
        validate_env(profile.env.clone())
            .map_err(|e| e.replace("tasks.env", &format!("{field}.env")))?;
        for (value, key) in [(&profile.quick, "quick"), (&profile.scoped, "scoped")] {
            validate_optional_text(
                Some(value.clone()),
                &format!("{field}.{key}"),
                MAX_DEFAULT_COMMAND_BYTES,
            )?;
        }
        if !profile.scoped.is_empty() && !profile.scoped.contains("{units}") {
            return Err(format!("{field}.scoped must hold {{units}}"));
        }
        if let Some(unit) = &profile.unit {
            let marker =
                !unit.marker.is_empty() && plain(&unit.marker) && !unit.marker.contains('/');
            let arg = !unit.arg.is_empty()
                && unit.arg.len() <= MAX_TASK_WORD_BYTES
                && !unit.arg.chars().any(char::is_control);
            if !marker
                || !arg
                || unit.name.len() > MAX_TASK_WORD_BYTES
                || unit.name.chars().any(char::is_whitespace)
            {
                return Err(format!(
                    "{field}.unit needs a marker file name (no /), an arg, and a name that is one word"
                ));
            }
        }
    }
    Ok(profiles)
}

fn validate_list(
    values: Vec<String>,
    field: &str,
    max_bytes: usize,
) -> Result<Vec<String>, String> {
    if values.len() > MAX_TASK_LIST_ITEMS {
        return Err(format!(
            "{field} must have at most {MAX_TASK_LIST_ITEMS} items"
        ));
    }
    values
        .into_iter()
        .map(|value| {
            validate_optional_text(Some(value), field, max_bytes)?
                .ok_or_else(|| format!("{field} must not contain an empty item"))
        })
        .collect()
}

fn validate_project_file(file: ProjectConfigFile) -> Result<ProjectConfig, String> {
    let git_subtrees = validate_subtree_paths(file.git.subtrees)?;
    let branch_prefix = validate_optional_text(
        file.worktree.branch_prefix,
        "worktree.branchPrefix",
        MAX_BRANCH_PREFIX_BYTES,
    )?
    .unwrap_or_default();
    let default_session = file
        .worktree
        .default_session
        .map(|session| {
            Ok::<DefaultSessionConfig, String>(DefaultSessionConfig {
                enabled: session.enabled,
                command: validate_optional_text(
                    session.command,
                    "worktree.defaultSession.command",
                    MAX_DEFAULT_COMMAND_BYTES,
                )?,
            })
        })
        .transpose()?;
    let tasks = validate_tasks(file.tasks)?;
    let panels = crate::panel::validate(file.panels)?;
    let memory_areas = memory_areas(file.memory)?;
    Ok(ProjectConfig {
        tasks,
        panels,
        memory_areas,
        post_create: file.hooks.post_create,
        copy_includes: file.copy.include,
        copy_excludes: file.copy.exclude,
        git_subtrees,
        branch_prefix,
        default_session,
        notice: None,
    })
}

fn validate_optional_text(
    value: Option<String>,
    field: &str,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.len() > max_bytes {
        return Err(format!("{field} must be at most {max_bytes} bytes"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{field} must not contain control characters"));
    }
    if value.trim() != value {
        return Err(format!("{field} must not start or end with whitespace"));
    }
    Ok((!value.is_empty()).then_some(value))
}

fn validate_effort(value: Option<String>, field: &str) -> Result<Option<String>, String> {
    use crate::model::workspace::EFFORTS;
    match value {
        Some(effort) if !EFFORTS.contains(&effort.as_str()) => {
            Err(format!("{field} must be one of: {}", EFFORTS.join(", ")))
        }
        effort => Ok(effort),
    }
}

/// `validate_optional_text` for one word, such as a model name.
fn validate_word(value: Option<String>, field: &str) -> Result<Option<String>, String> {
    let value = validate_optional_text(value, field, MAX_TASK_WORD_BYTES)?;
    if value
        .as_ref()
        .is_some_and(|value| value.contains(char::is_whitespace))
    {
        return Err(format!("{field} must be one word"));
    }
    Ok(value)
}

fn validate_subtree_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut validated = Vec::with_capacity(paths.len());
    for path in paths {
        let text = path.to_string_lossy();
        let valid = !text.is_empty()
            && !text.chars().any(char::is_control)
            && !path.is_absolute()
            && path
                .components()
                .all(|component| matches!(component, std::path::Component::Normal(_)));
        if !valid {
            return Err(format!(
                "git.subtrees path must be a normalized relative path: {}",
                path.display()
            ));
        }
        if !validated.contains(&path) {
            validated.push(path);
        }
    }
    Ok(validated)
}

pub(super) fn read_bounded(path: &Path) -> Result<String, String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_CONFIG_BYTES {
        return Err(format!(
            "file is {} bytes; maximum is {MAX_CONFIG_BYTES}",
            metadata.len()
        ));
    }
    fs::read_to_string(path).map_err(|error| error.to_string())
}

fn write_yaml(path: &Path, config: &ProjectConfig) -> Result<(), String> {
    let document = ProjectConfigFile {
        hooks: HookConfig {
            post_create: config.post_create.clone(),
        },
        copy: CopyConfig {
            include: config.copy_includes.clone(),
            exclude: config.copy_excludes.clone(),
        },
        git: GitConfig {
            subtrees: config.git_subtrees.clone(),
        },
        worktree: WorktreeConfig {
            branch_prefix: (!config.branch_prefix.is_empty()).then(|| config.branch_prefix.clone()),
            default_session: config
                .default_session
                .as_ref()
                .map(|session| DefaultSessionFile {
                    enabled: session.enabled,
                    command: session.command.clone(),
                }),
        },
        tasks: None,
        panels: Vec::new(),
        memory: MemoryFile::default(),
    };
    let text = yaml_serde::to_string(&document).map_err(|error| error.to_string())?;
    write_text_atomic(path, &text, Publish::Create)
}

fn write_text_atomic(path: &Path, text: &str, publish: Publish) -> Result<(), String> {
    let options = AtomicWrite {
        publish,
        ..AtomicWrite::replace()
    };
    write_atomic(path, text.as_bytes(), options).map_err(|error| error.to_string())
}

fn load_legacy(config_path: &Path) -> ProjectConfig {
    let path = config_path.to_string_lossy();
    ProjectConfig {
        post_create: git_config_get(&path, "hooks.postCreate"),
        copy_includes: git_config_get_all(&path, "copy.include"),
        copy_excludes: git_config_get_all(&path, "copy.exclude"),
        git_subtrees: Vec::new(),
        ..ProjectConfig::default()
    }
}

fn git_config_get(config_path: &str, key: &str) -> Option<String> {
    let output = Command::new("git")
        .args(["config", "-f", config_path, "--get", key])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn git_config_get_all(config_path: &str, key: &str) -> Vec<String> {
    let Ok(output) = Command::new("git")
        .args(["config", "-f", config_path, "--get-all", key])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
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
                .join(".work/project-config-tests")
                .join(format!("{name}-{}-{unique}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn turn_gate_has_defaults_and_takes_each_key_alone() {
        let read = |yaml: &str| {
            let dir = TestDir::new("turns");
            fs::write(dir.0.join(PROJECT_CONFIG_FILE), yaml).unwrap();
            read_tasks(&dir.0.join(PROJECT_CONFIG_FILE)).map(|config| config.turns)
        };
        let default = TurnGate::default();
        assert_eq!(read("tasks: {}\n"), Ok(default));
        assert_eq!(
            read("tasks:\n  turns: { headroom: 0.5, waitSeconds: 60, max: 4 }\n"),
            Ok(TurnGate {
                headroom: 0.5,
                wait_secs: 60,
                max: 4,
                ..default
            })
        );
        for bad in [
            "headroom: 0",
            "pollSeconds: 0",
            "max: 65",
            "costCores: .nan",
        ] {
            let yaml = format!("tasks:\n  turns: {{ {bad} }}\n");
            assert!(read(&yaml).is_err(), "{bad}");
        }
    }

    #[test]
    fn owner_reminder_has_defaults_and_takes_each_key_alone() {
        let read = |yaml: &str| {
            let dir = TestDir::new("reminder");
            fs::write(dir.0.join(PROJECT_CONFIG_FILE), yaml).unwrap();
            // ^ The project's file alone: `load_task_config` also reads the machine's owner config.
            read_tasks(&dir.0.join(PROJECT_CONFIG_FILE)).map(|config| config.owner_reminder)
        };
        let default = OwnerReminderConfig::default();
        assert_eq!(
            (default.enabled, default.first_hours, default.every_hours),
            (true, 4, 24)
        );
        assert_eq!(read("tasks: {}\n"), Ok(default));
        // ^ Only a file that names the key keeps its own against the owner's.
        let own = |yaml: &str| {
            let dir = TestDir::new("reminder-own");
            fs::write(dir.0.join(PROJECT_CONFIG_FILE), yaml).unwrap();
            read_tasks(&dir.0.join(PROJECT_CONFIG_FILE)).map(|config| config.owner_reminder_own)
        };
        assert_eq!(own("tasks: {}\n"), Ok(false));
        assert_eq!(
            own("tasks:\n  ownerReminder: { enabled: false }\n"),
            Ok(true)
        );
        assert_eq!(
            read("tasks:\n  ownerReminder: { everyHours: 72 }\n"),
            Ok(OwnerReminderConfig {
                every_hours: 72,
                ..default
            })
        );
        assert_eq!(
            read("tasks:\n  ownerReminder: { enabled: false, firstHours: 12 }\n"),
            Ok(OwnerReminderConfig {
                enabled: false,
                first_hours: 12,
                ..default
            })
        );
        for wrong in ["firstHours: 0", "everyHours: 721"] {
            let error = read(&format!("tasks:\n  ownerReminder: {{ {wrong} }}\n")).unwrap_err();
            assert!(error.contains("must be 1..=720"), "{error}");
        }
    }

    #[test]
    fn loads_canonical_yaml() {
        let dir = TestDir::new("yaml");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "hooks:\n  postCreate: cargo build\ncopy:\n  include: [.env]\n  exclude: [target]\ngit:\n  subtrees: [vendor/asched, vendor/herdr]\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert_eq!(config.post_create.as_deref(), Some("cargo build"));
        assert_eq!(config.copy_includes, [".env"]);
        assert_eq!(config.copy_excludes, ["target"]);
        assert_eq!(
            config.git_subtrees,
            [
                PathBuf::from("vendor/asched"),
                PathBuf::from("vendor/herdr")
            ]
        );
        assert!(config.notice.is_none());
    }

    #[test]
    fn loads_worktree_creation_defaults() {
        let dir = TestDir::new("worktree-defaults");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "worktree:\n  branchPrefix: feature/\n  defaultSession:\n    enabled: true\n    command: cargo watch\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert_eq!(config.branch_prefix, "feature/");
        assert_eq!(
            config.default_session,
            Some(DefaultSessionConfig {
                enabled: true,
                command: Some("cargo watch".into()),
            })
        );
        assert!(config.notice.is_none());
    }

    #[test]
    fn missing_worktree_config_preserves_unspecified_session_behavior() {
        let dir = TestDir::new("worktree-missing");
        fs::write(dir.0.join(PROJECT_CONFIG_FILE), "hooks: {}\n").unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.branch_prefix.is_empty());
        assert!(config.default_session.is_none());
        assert!(config.notice.is_none());
    }

    #[test]
    fn control_characters_in_default_command_reject_the_entire_project_config() {
        let dir = TestDir::new("worktree-command-control");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "worktree:\n  defaultSession:\n    enabled: true\n    command: \"touch one\\nsecond\"\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.default_session.is_none());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("must not contain control characters")));
    }

    #[test]
    fn oversized_branch_prefix_rejects_the_entire_project_config() {
        let dir = TestDir::new("worktree-prefix-oversized");
        let prefix = "x".repeat(MAX_BRANCH_PREFIX_BYTES + 1);
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            format!("worktree:\n  branchPrefix: {prefix}\n"),
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.branch_prefix.is_empty());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("must be at most 256 bytes")));
    }

    #[test]
    fn invalid_worktree_text_rejects_the_entire_project_config() {
        let dir = TestDir::new("worktree-invalid");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "worktree:\n  branchPrefix: \" feature/\"\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.branch_prefix.is_empty());
        assert!(config.default_session.is_none());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("must not start or end with whitespace")));
    }

    #[test]
    fn migrates_legacy_config_without_deleting_it() {
        let dir = TestDir::new("legacy");
        let legacy = dir.0.join(LEGACY_CONFIG_FILE);
        fs::write(
            &legacy,
            "[hooks]\n\tpostCreate = cargo build\n[copy]\n\tinclude = .env\n\tinclude = .tool-versions\n\texclude = target\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert_eq!(config.post_create.as_deref(), Some("cargo build"));
        assert_eq!(config.copy_includes, [".env", ".tool-versions"]);
        assert_eq!(config.copy_excludes, ["target"]);
        assert!(legacy.exists());
        assert!(dir.0.join(PROJECT_CONFIG_FILE).exists());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("Created")));

        let canonical = load_project_config(&dir.0);
        assert_eq!(canonical.post_create, config.post_create);
        assert_eq!(canonical.copy_includes, config.copy_includes);
        assert_eq!(canonical.copy_excludes, config.copy_excludes);
        assert!(canonical.notice.is_none());
    }

    #[test]
    fn oversized_legacy_config_is_not_parsed_or_migrated() {
        let dir = TestDir::new("oversized-legacy");
        fs::File::create(dir.0.join(LEGACY_CONFIG_FILE))
            .unwrap()
            .set_len(MAX_CONFIG_BYTES + 1)
            .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.post_create.is_none());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("maximum")));
        assert!(!dir.0.join(PROJECT_CONFIG_FILE).exists());
    }

    #[test]
    fn invalid_subtree_path_fails_the_strict_project_config() {
        let dir = TestDir::new("invalid-subtree");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "git:\n  subtrees: [../outside]\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.git_subtrees.is_empty());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("normalized relative path")));
    }

    #[test]
    fn duplicate_subtree_paths_are_deduplicated_in_order() {
        let dir = TestDir::new("duplicate-subtree");
        fs::write(
            dir.0.join(PROJECT_CONFIG_FILE),
            "git:\n  subtrees: [vendor/asched, vendor/asched, vendor/herdr]\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert_eq!(
            config.git_subtrees,
            [
                PathBuf::from("vendor/asched"),
                PathBuf::from("vendor/herdr")
            ]
        );
    }

    #[test]
    fn malformed_canonical_config_does_not_fall_back_to_legacy() {
        let dir = TestDir::new("invalid");
        fs::write(dir.0.join(PROJECT_CONFIG_FILE), "hooks: [invalid]\n").unwrap();
        fs::write(
            dir.0.join(LEGACY_CONFIG_FILE),
            "[hooks]\n\tpostCreate = should-not-run\n",
        )
        .unwrap();

        let config = load_project_config(&dir.0);

        assert!(config.post_create.is_none());
        assert!(config
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("Could not parse")));
    }

    #[test]
    fn edit_preparation_creates_a_valid_template_only_when_missing() {
        let dir = TestDir::new("edit-missing");

        let path = prepare_project_config_for_edit(&dir.0).unwrap();

        assert_eq!(path, dir.0.join(PROJECT_CONFIG_FILE));
        assert_eq!(fs::read_to_string(&path).unwrap(), PROJECT_CONFIG_TEMPLATE);
        let config = load_project_config(&dir.0);
        assert!(config.post_create.is_none());
        assert!(config.copy_includes.is_empty());
        assert!(config.copy_excludes.is_empty());
        assert!(config.notice.is_none());
    }

    #[test]
    fn edit_preparation_replaces_whitespace_only_config() {
        let dir = TestDir::new("edit-empty");
        let path = dir.0.join(PROJECT_CONFIG_FILE);
        fs::write(&path, "  \n\t").unwrap();

        prepare_project_config_for_edit(&dir.0).unwrap();

        assert_eq!(fs::read_to_string(path).unwrap(), PROJECT_CONFIG_TEMPLATE);
    }

    #[test]
    fn edit_preparation_preserves_nonempty_malformed_config() {
        let dir = TestDir::new("edit-invalid");
        let path = dir.0.join(PROJECT_CONFIG_FILE);
        let malformed = "hooks: [invalid]\n";
        fs::write(&path, malformed).unwrap();

        prepare_project_config_for_edit(&dir.0).unwrap();

        assert_eq!(fs::read_to_string(path).unwrap(), malformed);
    }

    #[test]
    fn edit_preparation_migrates_legacy_content_before_editing() {
        let dir = TestDir::new("edit-legacy");
        fs::write(
            dir.0.join(LEGACY_CONFIG_FILE),
            "[hooks]\n\tpostCreate = cargo check\n",
        )
        .unwrap();

        let path = prepare_project_config_for_edit(&dir.0).unwrap();
        let config = load_project_config(&dir.0);

        assert_eq!(path, dir.0.join(PROJECT_CONFIG_FILE));
        assert!(path.is_file());
        assert_eq!(config.post_create.as_deref(), Some("cargo check"));
        let serialized = fs::read_to_string(&path).unwrap();
        assert!(
            serialized.contains("postCreate: cargo check"),
            "{serialized}"
        );
    }

    #[test]
    fn edit_preparation_rejects_nonregular_canonical_path() {
        let dir = TestDir::new("edit-directory");
        let path = dir.0.join(PROJECT_CONFIG_FILE);
        fs::create_dir(&path).unwrap();

        assert!(prepare_project_config_for_edit(&dir.0).is_err());
        assert!(path.is_dir());
    }

    #[test]
    fn edit_preparation_rejects_oversized_canonical_without_replacing_it() {
        let dir = TestDir::new("edit-oversized");
        let path = dir.0.join(PROJECT_CONFIG_FILE);
        let content = "x".repeat(MAX_CONFIG_BYTES as usize + 1);
        fs::write(&path, &content).unwrap();

        assert!(prepare_project_config_for_edit(&dir.0).is_err());
        assert_eq!(fs::metadata(&path).unwrap().len(), content.len() as u64);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }
}
