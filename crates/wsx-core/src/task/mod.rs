//! Task records for lead mode: one worker, its working copy and its log.
//! ref: docs/tasks.md
//!
//! `store` owns the files under `$XDG_STATE_HOME/wsx/tasks/`. While a task's
//! host runs it is the only writer; the CLI writes only before the host starts
//! and after it has exited.

/// The environment a Claude process keeps from wsx's own: the account, the shell basics, and the
/// network and toolchain setup (a proxy, CA files) its calls and commands need.
pub const AGENT_ENV: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY",
    // ^ Network and toolchain setup a worker's own commands need.
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "CARGO_HOME",
    "RUSTUP_HOME",
];
pub use ledger::usage;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Largest prompt, steer or add, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// An agent turn runs, also one that resolves a landing conflict.
    Working,
    /// Nothing runs until what `TaskRecord::waiting` names happens.
    Waiting,
    Checking,
    Ready,
    Failed,
    /// The revision is on the default branch.
    Landed,
    Closed,
}

impl TaskState {
    /// Still part of the project's work: counted for overlap and listed by default.
    pub fn is_open(self) -> bool {
        !matches!(self, Self::Landed | Self::Closed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Checking => "checking",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Landed => "landed",
            Self::Closed => "closed",
        }
    }

    /// The one table of the moves a task makes; staying in a state is always one.
    /// ref: docs/tasks.md "Status"
    fn may_move(self, to: Self) -> bool {
        use TaskState::*;
        self == to
            || match self {
                Working => matches!(to, Waiting | Checking | Failed | Closed),
                Waiting => matches!(to, Working | Checking | Failed | Closed),
                Checking => matches!(to, Working | Waiting | Ready | Failed | Landed | Closed),
                Ready => matches!(to, Working | Waiting | Checking | Failed | Landed | Closed),
                Failed => matches!(to, Working | Waiting | Checking | Closed),
                Landed => to == Closed,
                Closed => false,
            }
    }
}

/// What a `waiting` task waits for. ref: docs/tasks.md "Store"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WaitOn {
    /// An answer: the worker asked, was stopped, or its host restarted during a turn, or a wait
    /// lost its mover (an orphan, `LogEvent::Orphan`). ref: docs/tasks.md "Chat host"
    // ^ The released 0.43.0 stored a ready task's question as `asks`.
    #[serde(alias = "asks")]
    Owner,
    /// `tasks.minFreeGb` of free disk; the host resumes by itself.
    Disk,
    /// A `--plan` task's first result is its plan: the lead reads it and answers with an
    /// `add` (go, or what to change). ref: docs/tasks.md "Workflow"
    Plan,
    /// The owner works in the working copy; nothing runs until `handback`.
    /// ref: docs/tasks.md "By hand"
    Hand,
    /// The Mac's room: a worker turn waits in the turn queue (behind the turns ahead, or until the
    /// cores in use allow, `schedule::decide_turn`); the host starts it by itself.
    /// ref: docs/design/scheduler.md
    Load,
    /// The machine's check slot: a `checking` task, or a worker's `check-run`, waits for the
    /// check runs ahead of it. ref: docs/tasks.md "Checks, revisions and report"
    CheckSlot,
    /// The agent's usage limit: the host continues its session at `until_ms`, one task at a
    /// time. ref: docs/tasks.md "Claude adapter"
    Limit,
    /// The worker's turn ended with `status: waits_on` while its check-run is out: the run's
    /// answer, pass or failure, is its next turn. ref: docs/tasks.md "Check-run"
    CheckRun,
    /// A landing that started stopped (a dirty main checkout): the task stays `ready` and the
    /// owner lands it again once that is fixed; `reason` says why. ref: docs/tasks.md "Landing"
    LandStopped,
}

impl WaitOn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Disk => "disk",
            Self::Load => "load",
            Self::Plan => "plan",
            Self::Hand => "hand",
            Self::CheckSlot => "check_slot",
            Self::Limit => "limit",
            Self::CheckRun => "check_run",
            Self::LandStopped => "land_stopped",
        }
    }

    /// Whether the host ends this wait by itself (its run's answer, a disk, load or limit
    /// timer, the check slot); the others wait on a person. A wait the host ends whose mover
    /// is gone is an orphan. ref: docs/tasks.md "No orphan"
    pub fn by_host(self) -> bool {
        match self {
            Self::Disk | Self::Load | Self::Limit | Self::CheckRun | Self::CheckSlot => true,
            Self::Owner | Self::Plan | Self::Hand | Self::LandStopped => false,
        }
    }
}

/// The wait of `wsx task after`: not a state, so it holds for a ready task and a working one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct After {
    /// The task whose land ends the wait.
    pub task: u32,
    /// What the task does then: the lead's add.
    pub text: String,
    pub since_unix_ms: u64,
    /// Why it waits. ref: docs/tasks.md "After another task"
    pub because: AfterKind,
}

/// Why a task waits for another to land (`wsx task after --because`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AfterKind {
    /// It builds on the other task's change.
    Needs,
    /// It changes the same files and lands after, to avoid a conflict.
    Files,
    /// Its checks fail on main until the other task's fix lands.
    Check,
}

impl AfterKind {
    pub const ALL: [Self; 3] = [Self::Needs, Self::Files, Self::Check];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Needs => "needs",
            Self::Files => "files",
            Self::Check => "check",
        }
    }

    /// The command line's parser: a bad kind is refused with the list.
    pub fn parse(word: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == word)
            .ok_or_else(|| {
                let list: Vec<_> = Self::ALL.iter().map(|kind| kind.as_str()).collect();
                format!("`{word}` is not a reason; use one of: {}", list.join(", "))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Waiting {
    pub on: WaitOn,
    /// What it waits for, in plain words.
    pub reason: String,
    /// When a wait on `limit` resumes, in unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<u64>,
}

/// Who acted: the owner or a chat's agent (`WSX_TASK_ACTOR=chat:<name>`). A task made by a chat
/// records it as `created_by`; its events go to that chat, or to the chat it moved to
/// (`TaskRecord::owner_chat`, `chats::owner`). ref: docs/tasks.md "Chats"
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(into = "String", try_from = "String")]
pub enum Actor {
    #[default]
    Owner,
    Chat(String),
}

impl From<Actor> for String {
    fn from(actor: Actor) -> Self {
        match actor {
            Actor::Owner => "owner".into(),
            Actor::Chat(name) => format!("chat:{name}"),
        }
    }
}

impl TryFrom<String> for Actor {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match (text.as_str(), text.strip_prefix("chat:")) {
            ("owner", _) => Ok(Self::Owner),
            (_, Some(name)) if !name.is_empty() => Ok(Self::Chat(name.into())),
            _ => Err(format!("unknown actor {text}")),
        }
    }
}

impl Actor {
    /// The actor a host's agent runs as, from `WSX_TASK_ACTOR`; anything else is the owner.
    pub fn from_env() -> Self {
        std::env::var(owner::ACTOR_ENV)
            .ok()
            .and_then(|text| Self::try_from(text).ok())
            .unwrap_or_default()
    }

    /// The chat's name, or none for the owner.
    pub fn chat(&self) -> Option<&str> {
        match self {
            Self::Chat(name) => Some(name),
            Self::Owner => None,
        }
    }
}

/// `task.json`: what the task is and where it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: u32,
    pub project: String,
    pub project_id: String,
    pub project_path: PathBuf,
    pub default_branch: String,
    pub base: String,
    pub branch: String,
    pub working_copy: PathBuf,
    pub pane_id: Option<u64>,
    pub adapter: String,
    pub model: String,
    /// The effort every launch of this task passes; empty on a record from before it.
    /// ref: docs/tasks.md "Agents"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    pub checks: Vec<String>,
    /// `tasks.workflow.steps` as they were when the task was created, and the index of the
    /// step the worker is on. ref: docs/tasks.md "Workflow"
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<crate::model::workspace::WorkflowStep>,
    #[serde(default)]
    pub step: u32,
    /// `tasks.env` as it was when the task was created: the worker's and the checks'.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    #[serde(default = "default_check_timeout_secs")]
    pub check_timeout_secs: u64,
    /// The adapter's own conversation ID, used to resume after a stop.
    pub agent_session: Option<String>,
    pub state: TaskState,
    pub revision: u32,
    /// Paths changed in `base..r<revision>`, capped; `paths_total` keeps the full count.
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub paths_total: u32,
    /// The commits of `base..r<revision>`; 0 in a record from before this field.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub commits: u32,
    /// `task new --files` and `task add --files`: the globs of the paths it expects to
    /// change; overlaps use them with `paths` (docs/tasks.md "Store").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The pull request the worker's branch is the deliverable of: the work ends there, the
    /// merge is GitHub's, and the count of `commits` and `paths` is from its `base`.
    /// ref: docs/tasks.md "Ready"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<PullRequest>,
    /// `task new --title`; without one the title comes from the prompt (`view::title`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Who ran `task new`: the chat that owns its events (`chats::owner`) and the ledger's
    /// maker. ref: docs/tasks.md "Chats"
    #[serde(default)]
    pub created_by: Actor,
    /// `task move --chat`: the chat that owns the task now, whoever made it. `created_by` stays
    /// as it was: `status` and `schedule` read it as owner or chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// The topic thread (`reply-<id>` or `message-<id>`) this task belongs to: it is listed in that
    /// thread and is never a thread of its own. None until the lead's reply that announces it is
    /// written (`chat::file_tasks`), and for a task no chat owns. ref: docs/tasks.md "Chat host"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<chat_host::Thread>,
    /// Why the owner tries this task before it lands. A held task never lands by itself.
    /// ref: docs/tasks.md "Hold"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    /// `wsx task after`: the task waits for task `after.task` to land, then gets `after.text`.
    /// ref: docs/tasks.md "After another task"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
    /// `task new --into`: the open task this one lands into, never the default branch.
    /// ref: docs/tasks.md "Parent tasks"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// `task new --plan`: the first result is a plan, with no checks; set until it arrives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// `task new --size small`: exempt from the review skill check (docs/tasks.md "Workflow").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub small: bool,
    /// The agent read a skill file the review step names, seen in its own stream.
    #[serde(
        default,
        alias = "simplified",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub reviewed: bool,
    /// The skills wsx picked for each step that has begun and the ones its worker read
    /// (`skills::route`). ref: docs/design/skill-routing/README.md
    #[serde(
        default,
        deserialize_with = "skills::read_steps",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub skills: Vec<skills::StepSkills>,
    /// The host sent the worker back once to run the review skill.
    #[serde(
        default,
        alias = "simplify_asked",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub review_asked: bool,
    /// Set while the state is `waiting`, on `check_slot` while checks wait for the slot, and on
    /// `land_stopped` while a ready task's landing stopped. Only `move_to` writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    pub created_unix_ms: u64,
    pub updated_unix_ms: u64,
    /// When the task entered its current state; 0 in a record from before this field (read as
    /// `created_unix_ms`). Unlike `updated_unix_ms`, a record save does not renew it.
    #[serde(default)]
    pub state_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Prompt,
    Steer,
    Add,
}

/// What a review decided. ref: docs/tasks.md "Review"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Land,
    Changes,
    /// The review ended with no verdict (an error, a limit, no structured answer): the owner
    /// lands the task.
    None,
}

/// A task's `result.json`: the worker's result of the latest revision, what wsx ran on it and what
/// the task host refused the worker (written by the host, read by the ledger and the web page).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct ResultFile {
    pub revision: u32,
    pub result: WorkerResult,
    pub checks: Vec<CheckResult>,
    pub denials: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CheckResult {
    pub command: String,
    pub exit: Option<i32>,
    pub timed_out: bool,
    /// The start of stdout, then of stderr, bounded.
    pub output: String,
    /// How long the check ran, in ms (docs/tasks.md "Checks, revisions and report").
    #[serde(default)]
    pub ms: u64,
    /// How long its run waited for the check slot before it, in ms.
    #[serde(default)]
    pub queued_ms: u64,
    /// The result came from an earlier run on the same tree; `ms` is that run's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stored: bool,
}

/// One line of `log.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogEvent {
    Created {
        base: String,
        branch: String,
    },
    Message {
        mode: MessageKind,
        text: String,
    },
    Agent {
        text: String,
        /// The worker's own words, not a tool call or a line of wsx.
        /// ref: docs/web-client-tasks.md "Task in its topic"
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        said: bool,
    },
    Blocked {
        denials: Vec<String>,
    },
    /// An open task lost the one who moves it on (a `waits_on` with no check-run out, a run
    /// that ended unanswered): it waits on the owner, and the chat that owns it hears it first.
    /// ref: docs/tasks.md "Check-run"
    Orphan {
        reason: String,
    },
    Result {
        status: String,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
        /// Tool calls the agent refused during the turn; the worker may have continued without them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        denials: Vec<String>,
        /// The workflow step the turn ran in, and what started it (docs/tasks.md "Usage").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<TurnTrigger>,
        /// The turn came through a deploy re-exec: `trigger` is still its real cause.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reexec: bool,
    },
    Checks {
        results: Vec<CheckResult>,
    },
    /// A land removed a stale `index.lock` (older than 5 minutes, no holder) and ran its git
    /// step again. ref: docs/tasks.md "Landing"
    LockCleared {
        path: String,
        age_s: u64,
    },
    /// The review job read ready `revision` (round `round`): `land` lands it, `changes` sends
    /// `findings` back to the worker. `agent` is `adapter/model`. ref: docs/tasks.md "Review"
    Review {
        revision: u32,
        round: u32,
        verdict: ReviewVerdict,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        findings: Vec<String>,
        agent: String,
        /// The reviewer's spend, counted in the task's usage as part `review`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
    },
    /// Failed checks of `revision` went back to the worker as turn `attempt`.
    CheckRetry {
        revision: u32,
        attempt: u32,
        commands: Vec<String>,
    },
    Revision {
        revision: u32,
        commit: String,
        #[serde(default)]
        base: String,
        #[serde(default)]
        paths_total: u32,
    },
    Stopped {
        reason: String,
    },
    Closed {
        discarded: bool,
        /// What the close dropped; none when the default branch had all of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dropped: Option<Dropped>,
    },
    /// Processes that outlived the task's working copy, recorded before they are signalled
    /// (`stale::stop_outlived`); `by` is the stopper. The repo service tells the lead of each
    /// record once. ref: docs/tasks.md "Close"
    ProcessesStopped {
        by: String,
        processes: Vec<crate::process::Stopped>,
    },
    /// Processes that hold the ended task's working copy (`stale::end_task`): it stays until
    /// they end, and none is stopped. Recorded once per set; the repo service tells the lead.
    /// ref: docs/tasks.md "Close"
    CopyHeld {
        by: String,
        processes: Vec<crate::process::Stopped>,
    },
    /// The host removed the copy's build output after the checks of its ready revision passed
    /// (`folders`, from the copy's root, as the profiles name them). The next turn or check
    /// builds again, from the seed. ref: docs/tasks.md "Build output"
    BuildRemoved {
        folders: Vec<String>,
    },
    Conflict {
        onto: String,
        paths: Vec<String>,
    },
    /// A landing that started did not finish; the task keeps its state.
    LandStopped {
        reason: String,
    },
    /// The host refused a move the table does not have (`TaskRecord::move_to`): the record
    /// stays as it was. `reason` names both states.
    MoveRefused {
        reason: String,
    },
    Landed {
        commit: String,
    },
    /// The task ended `landed` with nothing to land: its result is `artifacts`, files outside
    /// the repository (docs/tasks.md "Artifacts").
    Delivered {
        artifacts: Vec<String>,
    },
    /// A done result declared artifacts that did not end the task; `reason` says why.
    Undelivered {
        reason: String,
    },
    /// A `land: pr` land: the branch is pushed and the pull request `url` holds `commit`; the
    /// task's work ends there, the merge is GitHub's (docs/tasks.md "Landing").
    PrOpened {
        url: String,
        branch: String,
        commit: String,
    },
    /// The task waits for free disk before a turn or its checks (`tasks.minFreeGb`).
    DiskWait {
        free_mb: u64,
        min_gb: u64,
    },
    /// The worker's context reached `tasks.agent.rotateTokens`: after its handoff notes the
    /// next turn starts a fresh conversation (docs/tasks.md "Context rotation").
    Rotated {
        tokens: u64,
        /// Set when an idle gap, not the size, rotated it: the prompt cache was gone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// A ping turn (`TurnTrigger::Ping`) kept the prompt cache warm during a wait: no result,
    /// no step. ref: docs/tasks.md "Context rotation"
    Ping {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
    },
    /// The agent's usage limit ended a turn: it continues at `until_ms` (unix ms).
    LimitWait {
        until_ms: u64,
    },
    /// The checks wait for the machine's check slot (docs/tasks.md "Checks, revisions and report").
    CheckQueued {
        reason: String,
    },
    /// The worker ran checks with `wsx task check-run`; no revision is recorded.
    CheckRun {
        results: Vec<CheckResult>,
    },
    /// The owner took the task over by hand; `dropped` queued messages were not sent.
    Hand {
        by: Actor,
        #[serde(default, skip_serializing_if = "is_zero")]
        dropped: u32,
    },
    /// The owner gave the task back; `commits` were made since the last revision.
    Handback {
        by: Actor,
        commits: u32,
    },
    /// Child task `child` landed `commits` on this task's branch.
    ChildLanded {
        child: u32,
        commits: u32,
    },
    /// The task now belongs to chat `chat` (`task move`).
    Moved {
        chat: String,
        by: Actor,
    },
    /// The task is held for the owner to try (`reason`), or no longer (`None`).
    Hold {
        reason: Option<String>,
        by: Actor,
    },
    /// The task waits for `task` to land and then gets `text`, or waits no more (`None`).
    After {
        task: Option<u32>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        because: Option<AfterKind>,
        by: Actor,
    },
    /// The wait for `task` ended: it landed, or it was closed or is unknown.
    AfterEnded {
        task: u32,
        landed: bool,
    },
}

/// What started a worker turn, logged on its `result`. ref: docs/tasks.md "Usage"
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TurnTrigger {
    /// The task's first turn, or a workflow step's start.
    Step,
    /// An `add` or a steer with no running turn, or messages queued until a turn ended.
    Message,
    /// Failed checks sent back to the worker.
    CheckRetry,
    /// Only a log from before looks holds it: a turn that sent unproven Human Verify items back.
    Verify,
    /// The one turn that asks the worker to run the review skill.
    #[serde(alias = "simplify")]
    ReviewSkill,
    /// A `check-run`'s answer: a failure after the result reopens the task.
    CheckRun,
    /// A landing's rebase conflict.
    Conflict,
    /// The one turn that asks for a result the last turn left out.
    ResultRetry,
    /// The turn after a usage limit reset.
    Limit,
    /// The first turn of a fresh conversation after a rotation.
    Rotation,
    /// A turn that waited for free disk.
    Disk,
    /// The turn a host handed over when it exec'd a replaced binary.
    Restart,
    /// A no-op turn that keeps the prompt cache warm while the host waits; logged as `ping`.
    Ping,
    /// A review's findings sent back to the worker (docs/tasks.md "Review").
    Review,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl LogEvent {
    /// Agent progress may be dropped when the log is full; every other event is kept.
    pub(crate) fn is_progress(&self) -> bool {
        matches!(self, Self::Agent { .. })
    }
}

/// What one turn cost, as the adapter reported it. ref: docs/tasks.md "Claude adapter"
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct TurnUsage {
    pub duration_ms: u64,
    /// Token counts summed over every model call of the turn.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    /// This turn's cost: the difference of `session_cost_micro_usd` from the previous turn.
    pub cost_micro_usd: u64,
    /// Claude's `total_cost_usd`: the process's running total, plus the session's earlier
    /// spend when the process resumed it (Claude Code 2.1.277 and later).
    /// ref: https://code.claude.com/docs/en/agent-sdk/cost-tracking
    pub session_cost_micro_usd: u64,
    /// The context of the turn's last model call (input, cache read and cache write tokens).
    pub context_tokens: u64,
    /// The model of the turn's last model call.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The adapter that ran the turn (`claude`, `pi`); empty on a line from before it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub adapter: String,
    /// Main-conversation model calls in the turn (distinct `assistant` message ids).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub calls: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LogEntry {
    pub unix_ms: u64,
    #[serde(flatten)]
    pub event: LogEvent,
}

/// What the ready event and status say of a worker that did not run the review skill.
pub const REVIEW_MISSING: &str = "review skill did not run";

impl TaskRecord {
    /// The chat that owns the task, for `chats::owner`: the one it moved to, else its maker.
    pub fn owner_chat(&self) -> Option<&str> {
        self.moved_to.as_deref().or(self.created_by.chat())
    }

    /// What wsx picked for the review step(s): the entries of `skills`.
    fn review_entries(&self) -> impl Iterator<Item = &skills::StepSkills> {
        self.skills.iter().filter(|ran| {
            self.steps.iter().any(|step| {
                step.name == ran.step && skills::Stage::of(step) == skills::Stage::Review
            })
        })
    }

    /// The review step's own skills (named by it or of its stage), the ones the worker is sent
    /// back to read. None before that step began. ref: docs/design/skill-routing/README.md
    pub fn review_skills(&self) -> Vec<&str> {
        self.review_entries()
            .flat_map(|ran| &ran.picked)
            .filter(|pick| pick.own)
            .map(|pick| pick.skill.as_str())
            .collect()
    }

    /// The review ran: its own skill was read at any step, or any skill picked for it was read
    /// during it. A skill of the work's kind that a build step read proves nothing.
    pub fn review_proved(&self) -> bool {
        let own = self.review_skills();
        self.skills
            .iter()
            .flat_map(|ran| &ran.read)
            .any(|read| own.contains(&read.as_str()))
            || self.review_entries().any(|ran| {
                ran.read
                    .iter()
                    .any(|read| ran.picked.iter().any(|pick| &pick.skill == read))
            })
    }

    /// The worker was sent back to run the review skill and still did not.
    pub fn review_missing(&self) -> bool {
        self.review_asked && !self.reviewed
    }

    /// The one write of `state` and `waiting`: a move the table (`TaskState::may_move`) has, with
    /// a wait its state holds, else an error that names both and leaves the record as it was.
    /// `waiting` is the whole wait in the new state: `waiting` holds any wait but a check's, a
    /// stopped landing's, a check slot's holds in any other state, a stopped landing's only in
    /// `ready`.
    pub fn move_to(&mut self, to: TaskState, waiting: Option<Waiting>) -> anyhow::Result<()> {
        let from = self.state;
        let held = match waiting.as_ref().map(|waiting| waiting.on) {
            None => to != TaskState::Waiting,
            Some(WaitOn::CheckSlot) => to != TaskState::Waiting,
            Some(WaitOn::LandStopped) => to == TaskState::Ready,
            Some(_) => to == TaskState::Waiting,
        };
        let words = |state: TaskState, waiting: Option<&Waiting>| match waiting {
            Some(waiting) => format!("{} on {}", state.as_str(), waiting.on.as_str()),
            None => state.as_str().to_string(),
        };
        if !from.may_move(to) || !held {
            anyhow::bail!(
                "task t{} cannot move from {} to {}",
                self.id,
                words(from, self.waiting.as_ref()),
                words(to, waiting.as_ref())
            );
        }
        if from != to {
            self.state_unix_ms = now_unix_ms();
        }
        self.state = to;
        self.waiting = waiting;
        Ok(())
    }

    /// Whether a stop holds the task: it waits on the owner for `STOPPED_BY_REQUEST`, and
    /// nothing starts a turn until an add. A host that starts reads it from here.
    pub fn stopped_by_request(&self) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| {
            waiting.on == WaitOn::Owner && waiting.reason == status::STOPPED_BY_REQUEST
        })
    }

    /// Whether the task waits for `on`.
    pub fn waits_on(&self, on: WaitOn) -> bool {
        self.waiting
            .as_ref()
            .is_some_and(|waiting| waiting.on == on)
    }

    /// A ready revision that changed nothing in the repository. ref: docs/tasks.md "Artifacts"
    pub fn nothing_to_land(&self) -> bool {
        self.state == TaskState::Ready && self.paths_total == 0
    }

    /// Neither a turn nor checks run and nothing waits: a child task lands on such a parent
    /// only. ref: docs/tasks.md "Parent tasks"
    pub fn at_rest(&self) -> bool {
        matches!(self.state, TaskState::Ready | TaskState::Failed)
    }
}

fn default_check_timeout_secs() -> u64 {
    crate::model::workspace::DEFAULT_CHECK_TIMEOUT_SECS
}

/// `default`, or the seconds in the variable `var`: a timer's test setting, for the task
/// tests only, which would otherwise wait the real time.
pub fn test_secs(var: &str, default: std::time::Duration) -> std::time::Duration {
    std::env::var(var)
        .ok()
        .and_then(|secs| secs.parse().ok())
        .and_then(|secs| std::time::Duration::try_from_secs_f64(secs).ok())
        .unwrap_or(default)
}

/// `read` of each item, all at once, in the items' order: a read that waits (a host that does
/// not answer, a slow disk) holds back no other. A read that panics panics here.
pub fn at_once<T: Sync, R: Send>(items: &[T], read: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|threads| {
        let reads: Vec<_> = items
            .iter()
            .map(|item| threads.spawn(|| read(item)))
            .collect();
        reads
            .into_iter()
            .map(|read| {
                read.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

pub fn now_unix_ms() -> u64 {
    crate::fs_util::unix_ms(std::time::SystemTime::now()).unwrap_or(0)
}

/// One line of `deploys.jsonl`: a deploy or release of one commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployRecord {
    pub kind: DeployKind,
    pub commit: String,
    pub exit: Option<i32>,
    pub unix_ms: u64,
    pub duration_ms: u64,
    /// The end of a failed command's output (stdout, then stderr).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The landed tasks a successful run put live (`ledger::made_live`); none in a failed run's
    /// record, in one from before this field or when git could not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Vec<u32>>,
    /// The commit of the previous successful run of this kind: the commits it shipped are
    /// `since..commit`. None for the first, and in a record from before this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

/// `deploying.json`: the deploy or release that runs now, written by the `wsx` that runs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningDeploy {
    pub kind: DeployKind,
    pub commit: String,
    pub pid: u32,
    /// When that process started (`runtime::process_identity`): a pid that was given out again
    /// is not the run.
    pub process_started_ms: u64,
    pub since_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DeployKind {
    Deploy,
    Release,
}

/// One request on a task host's control socket; one JSON line per connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HostRequest {
    Status,
    Steer {
        text: String,
    },
    Add {
        text: String,
        /// More expected path globs (`task add --files`), already checked.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        /// The task's new title (`task add --title`), already checked: what it now carries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Stop,
    /// Land the ready revision.
    Land,
    /// Hold the task for the owner to try (`reason`), or release it (`None`).
    Hold {
        reason: Option<String>,
        by: Actor,
    },
    /// The task belongs to chat `chat` from now on (`task move`).
    Move {
        chat: String,
        by: Actor,
    },
    /// Wait for task `task` to land and then add `text` (`None`: wait no more).
    After {
        task: Option<u32>,
        text: String,
        #[serde(default)]
        because: Option<AfterKind>,
        by: Actor,
    },
    /// The chat host saw the wait end: with `text` the task landed and the text is added;
    /// without it the task was closed or is unknown.
    AfterEnd {
        task: u32,
        text: Option<String>,
    },
    Close {
        discard: bool,
    },
    /// The owner takes the task over: the running turn stops and no agent turn starts.
    Hand,
    /// The owner's commits become the next revision and its checks run.
    Handback,
    /// A child task landed `commits` on this task's branch: they become the next revision
    /// and its checks run. ref: docs/tasks.md "Parent tasks"
    ChildLanded {
        child: u32,
        commits: u32,
    },
    /// Another task landed files this one shares: the text joins the worker's next turn,
    /// and no turn starts for it. ref: docs/tasks.md "Landing"
    Notice {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostResponse {
    pub ok: bool,
    pub state: TaskState,
    /// What happened, or why the request was refused.
    pub message: String,
    /// The wsx file the host runs; a host older than this field sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<replace::Binary>,
}

const MAX_HOST_RESPONSE_BYTES: u64 = 64 * 1024;

/// Send one request to a running task host. An error means no host answered.
pub fn call_host(
    socket: &std::path::Path,
    request: &HostRequest,
    timeout: std::time::Duration,
) -> anyhow::Result<HostResponse> {
    call_socket(socket, request, timeout)
}

/// `call_host` for an action: a host that execs its replaced wsx binary has no socket for
/// a moment, so a connect that finds none, or a request the host closed unanswered as it
/// exec'd, is tried again for up to 3 s. Status probes use `call_host` and stay instant.
/// ref: docs/tasks.md "Host"
pub fn call_host_waiting(
    socket: &std::path::Path,
    request: &HostRequest,
    timeout: std::time::Duration,
) -> anyhow::Result<HostResponse> {
    call_retrying(socket, request, timeout, std::time::Duration::from_secs(3))
}

fn call_retrying(
    socket: &std::path::Path,
    request: &HostRequest,
    timeout: std::time::Duration,
    grace: std::time::Duration,
) -> anyhow::Result<HostResponse> {
    let deadline = std::time::Instant::now() + grace;
    loop {
        match call_socket(socket, request, timeout) {
            Err(error) if std::time::Instant::now() < deadline && not_taken(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            answer => return answer,
        }
    }
}

/// Whether a `call_socket` error says the host did not take the request: none listens, it ended
/// before the request was written (a broken pipe, or macOS's "not connected" at the shutdown),
/// or it closed with no answer.
fn not_taken(error: &anyhow::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        io_kind(error),
        Some(NotFound | ConnectionRefused | BrokenPipe | NotConnected | UnexpectedEof)
    )
}

fn io_kind(error: &anyhow::Error) -> Option<std::io::ErrorKind> {
    error
        .root_cause()
        .downcast_ref::<std::io::Error>()
        .map(std::io::Error::kind)
}

/// How long a live pane without a socket may take to bind one (a host that execs a replaced
/// wsx waits for the first-exec check of the new file) before its session is replaced.
const HOST_BIND_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// `call_host_waiting` for a task, also when its host cannot answer. A host that started
/// before this wsx cannot read the request: it answers every request it can read, so one that
/// still closes without an answer after the retries is older than this wsx. A host that is
/// gone (no socket, and a pane that exited or no session) never started or died. In both cases
/// its host session restarts on this wsx binary and the request is sent again, when no turn,
/// check or wait of the task would be lost: an older host is replaced only for a task at rest,
/// a gone host for any open task (it holds nothing). The task stays as it was. Otherwise the
/// error says when to repeat it.
/// ref: docs/tasks.md "Host"
pub fn call_task_host(
    dir: &store::TaskDir,
    request: &HostRequest,
    timeout: std::time::Duration,
) -> anyhow::Result<HostResponse> {
    use anyhow::Context;
    let socket = dir.socket_path();
    // ^ A host hung in a turn under an older wsx answers, but its code never ends the turn.
    if replace::replace_hung_task(dir)? {
        return call_retrying(&socket, request, timeout, HOST_BIND_WAIT)
            .context("the host hung in a turn under an older wsx and was replaced");
    }
    let error = match call_host_waiting(&socket, request, timeout) {
        Err(error) => error,
        answer => return answer,
    };
    let kind = io_kind(&error);
    let gone = matches!(
        kind,
        Some(std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused)
    );
    if !gone && kind != Some(std::io::ErrorKind::UnexpectedEof) {
        return Err(error);
    }
    let record = dir.read_record()?;
    if gone {
        if !record.state.is_open() {
            return Err(error);
        }
        // ^ A live pane may still bind its socket; a missing or exited one never will.
        let waited = std::time::Instant::now();
        while host_pane_live(&record).with_context(|| format!("{error:#}"))? {
            let probe = std::time::Duration::from_secs(2);
            if call_host(&socket, &HostRequest::Status, probe).is_ok() {
                return call_host_waiting(&socket, request, timeout);
            }
            if waited.elapsed() >= HOST_BIND_WAIT {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    } else {
        // ^ A restart ends a turn (it logs `stopped`) and drops a check-run, a limit or a disk
        // wait; a task at rest resumes as it was.
        let at_rest = matches!(record.state, TaskState::Ready | TaskState::Failed)
            || (record.state == TaskState::Waiting
                && (record.waits_on(WaitOn::Owner)
                    || record.waits_on(WaitOn::Plan)
                    || record.waits_on(WaitOn::CheckRun)));
        if !at_rest {
            anyhow::bail!(
                "{error:#}: the host of task t{} started before this wsx and cannot read the request while the task is {}; repeat it when the task is ready or waits for the owner",
                record.id,
                record.state.as_str()
            );
        }
    }
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    restart_host(dir, &record, &exe, || ()).with_context(|| format!("{error:#}"))?;
    // ^ The new host loads the task, binds its socket and may start the agent again.
    call_retrying(
        &socket,
        request,
        timeout,
        std::time::Duration::from_secs(20),
    )
    .with_context(|| format!("the host of task t{} was restarted on this wsx", record.id))
}

/// The sessions `label` of the worktree at `folder`; two starts at once can leave more than one.
fn sessions_in<'a>(
    snapshot: &'a crate::runtime::Snapshot,
    label: &'a str,
    folder: &'a std::path::Path,
) -> impl Iterator<Item = &'a crate::runtime::Session> {
    snapshot.sessions.iter().filter(move |session| {
        session.label == label
            && snapshot.worktrees.iter().any(|worktree| {
                worktree.id == session.worktree_id
                    && crate::fs_util::same_folder(&worktree.path, folder)
            })
    })
}

fn pane_live(snapshot: &crate::runtime::Snapshot, session: &crate::runtime::Session) -> bool {
    snapshot
        .panes
        .iter()
        .any(|pane| pane.session_id == session.id && !pane.exited)
}

/// True when a session `label` of the worktree at `folder` has a pane whose program has not
/// exited.
fn session_live(
    snapshot: &crate::runtime::Snapshot,
    label: &str,
    folder: &std::path::Path,
) -> bool {
    sessions_in(snapshot, label, folder).any(|session| pane_live(snapshot, session))
}

/// True when the host session has a pane whose program has not exited.
fn host_pane_live(record: &TaskRecord) -> anyhow::Result<bool> {
    let snapshot = crate::ops::runtime_snapshot(&crate::runtime::Client::local())?;
    Ok(session_live(
        &snapshot,
        &format!("task-{}", record.id),
        &record.working_copy,
    ))
}

/// How long a start waits for a host that is leaving to end its pane: the host removes its
/// sockets first, then stops its agent (up to 5 s), so a `say` in between finds the pane live.
const LEFT_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

/// Wait for a host that is leaving to end its pane, before the next start takes its label:
/// wsxd removes the session when the program exits (it ends with its program), so a start
/// under the same label finds the label free. A session that stays live is left alone and the
/// new host starts beside it under a suffixed label (a program that is no host, or a host
/// started outside `store::lock_start`). A wsxd that does not advertise `launch_session_ends`
/// (an older one a newer wsx runs against) keeps the exited session: it is closed here, else
/// the start would take `<label>-2` and the exited ones pile up.
fn wait_for_left_host(label: &str, folder: &std::path::Path) {
    let live = || {
        crate::ops::runtime_snapshot(&crate::runtime::Client::local())
            .is_ok_and(|snapshot| session_live(&snapshot, label, folder))
    };
    let deadline = std::time::Instant::now() + LEFT_WAIT;
    while live() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let client = crate::runtime::Client::local();
    if let Ok(snapshot) = crate::ops::runtime_snapshot(&client) {
        for id in kept_exited_sessions(&snapshot, label, folder) {
            let _ = crate::ops::kill_session(&client, id);
        }
    }
}

/// The exited sessions `label` of the worktree at `folder` that this wsx must close itself: all
/// of them when the daemon does not end a launched session with its program, none otherwise.
fn kept_exited_sessions(
    snapshot: &crate::runtime::Snapshot,
    label: &str,
    folder: &std::path::Path,
) -> Vec<crate::runtime::SessionId> {
    if snapshot.capabilities.launch_session_ends {
        return Vec::new();
    }
    sessions_in(snapshot, label, folder)
        .filter(|session| !pane_live(snapshot, session))
        .map(|session| session.id)
        .collect()
}

/// Close the sessions `label` of the worktree at `folder`; none is left to close when the
/// daemon lost them. A live pane cannot be restarted (wsxd restarts only an exited one).
fn close_session(label: &str, folder: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context;
    let client = crate::runtime::Client::local();
    let snapshot = crate::ops::runtime_snapshot(&client)?;
    for session in sessions_in(&snapshot, label, folder) {
        crate::ops::kill_session(&client, session.id)
            .with_context(|| format!("cannot close the host session {label}"))?;
    }
    Ok(())
}

/// Replace the host session `task-<n>` by a new one that runs this wsx's host: the old session
/// is closed first, `between` runs, then the new one starts; the host keeps no state the task
/// record lacks, and the new one sets its own pane.
fn restart_host(
    dir: &store::TaskDir,
    record: &TaskRecord,
    wsx: &std::path::Path,
    between: impl FnOnce(),
) -> anyhow::Result<()> {
    use anyhow::Context;
    let label = format!("task-{}", record.id);
    let argv = vec![
        wsx.to_string_lossy().into_owned(),
        "task".into(),
        "host".into(),
        dir.project_id.clone(),
        record.id.to_string(),
    ];
    let (config, _) = crate::config::global::GlobalConfig::load()?;
    close_session(&label, &record.working_copy)?;
    between();
    crate::ops::create_session_launch(
        &crate::runtime::Client::local(),
        &config,
        &record.working_copy,
        label,
        argv,
        None,
    )
    .context("the old host session is closed but its replacement did not start")?;
    Ok(())
}

/// One JSON request and one JSON answer on a host's owner-only socket.
pub fn call_socket<Request: Serialize, Response: serde::de::DeserializeOwned>(
    socket: &std::path::Path,
    request: &Request,
    timeout: std::time::Duration,
) -> anyhow::Result<Response> {
    use anyhow::Context;
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(socket)
        .with_context(|| format!("no task host answers on {}", socket.display()))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut bytes = Vec::new();
    stream
        .take(MAX_HOST_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("the task host did not answer in time")?;
    // ^ A host answers every request it takes; none at all means it ended before this one.
    if bytes.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "the task host closed without an answer",
        )
        .into());
    }
    if bytes.len() as u64 > MAX_HOST_RESPONSE_BYTES {
        anyhow::bail!("the task host answer is larger than {MAX_HOST_RESPONSE_BYTES} bytes");
    }
    serde_json::from_slice(&bytes).context("the task host answer is not valid JSON")
}

/// Whether a `call_socket` error says no host listens (no socket, or one nothing accepts on). A
/// late or broken answer is not that: the host's state is then unknown, not ended.
pub fn no_host(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .any(|error| {
            matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            )
        })
}

/// What a close dropped, and the ref that keeps it (`copy::keep_dropped`).
/// ref: docs/tasks.md "Close"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Dropped {
    /// `refs/wsx/dropped/<task>/<unix ms>`: a commit with all of it.
    pub reference: String,
    pub commits: u32,
    /// How many files differ from the default branch's history; `files` names the first ones.
    pub files_total: u32,
    pub files: Vec<String>,
    /// How long the ref is kept (`tasks.prune.droppedDays` at the close); 0 keeps it.
    pub kept_secs: u64,
}

impl Dropped {
    /// The close event's one line: what went and how to restore it.
    pub fn words(&self) -> String {
        let counted =
            |count: u32, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
        let more = self.files_total.saturating_sub(self.files.len() as u32);
        let mut named = self.files.join(", ");
        if more > 0 {
            named.push_str(&format!(", +{more}"));
        }
        if !named.is_empty() {
            named = format!(" ({named})");
        }
        let kept = match self.kept_secs {
            0 => "kept".to_string(),
            secs if secs % 86_400 == 0 => {
                format!("kept {}", counted((secs / 86_400) as u32, "day"))
            }
            secs => format!("kept {secs} s"),
        };
        let task = self.reference.split('/').nth(3).unwrap_or_default();
        format!(
            "dropped {}, {}{named}; restore: git branch t{task}-restored {} ({kept})",
            counted(self.commits, "commit"),
            counted(self.files_total, "file"),
            self.reference,
        )
    }
}

/// The structured result a worker returns at the end of each turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct WorkerResult {
    pub status: String,
    pub summary: String,
    pub decisions: Vec<Decision>,
    /// What the whole task now does for the owner, in the owner's words: one to four lines, the
    /// first at most 70 characters (the chat row's line). Every step writes it again for the whole
    /// task, so the last step's is the task's. Missing reads as empty.
    /// ref: docs/design/task-asks/README.md "Summary report of a landed task"
    pub changed: Vec<String>,
    /// What the worker proved, each with the command or capture that shows it.
    pub evidence: Vec<Evidence>,
    /// How something looks, said to the owner as a plain message in the task's topic thread
    /// (`Look`); empty when there is nothing to show. ref: docs/tasks.md "Looks"
    pub look: Look,
    pub left_open: Vec<String>,
    /// The absolute paths of deliverables outside the repository: a done result with these and
    /// no change to the repository ends the task. ref: docs/tasks.md "Artifacts"
    pub artifacts: Vec<String>,
    pub notes: String,
    /// The one question only the owner can answer; empty for none. A done result with a question
    /// is a blocked one: the task waits on the owner with this as its row.
    /// ref: docs/tasks.md "Ready"
    pub question: String,
    /// The pull request on the remote that is this task's deliverable, when the worker pushed
    /// its branch to one; both empty for none. ref: docs/tasks.md "Ready"
    pub pull_request: PullRequest,
    /// Durable project knowledge a later task needs; empty when there is none. The lead
    /// folds it into its notes on rotation. ref: docs/tasks.md "Memo"
    pub memo: String,
}

impl WorkerResult {
    /// What the owner is asked: the question, else a blocked result's summary.
    pub fn asked(&self) -> &str {
        match self.question.trim().is_empty() {
            true => &self.summary,
            false => &self.question,
        }
    }

    /// A done result that asks the owner is a blocked one: the host knows the question. The pull
    /// request's address and base are trimmed once here: every reader compares them as they are.
    pub fn normalized(mut self) -> Self {
        if self.status == "done" && !self.question.trim().is_empty() {
            self.status = "blocked".into();
        }
        self.pull_request.url = self.pull_request.url.trim().to_string();
        self.pull_request.base = self.pull_request.base.trim().to_string();
        self
    }
}

/// A pull request on the remote: its page and the commit its own commits start from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct PullRequest {
    pub url: String,
    /// The commit of the remote's default branch the branch was moved onto: an ancestor of the
    /// branch's head, so `base..head` is the pull request's own work.
    pub base: String,
}

impl PullRequest {
    /// The number at the end of its url, `33` of `.../pull/33`.
    pub fn number(&self) -> Option<&str> {
        let last = self.url.trim_end_matches('/').rsplit('/').next()?;
        (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())).then_some(last)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct Decision {
    pub choice: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct Evidence {
    pub check: String,
    /// The command that was run, or the capture's path.
    pub proof: String,
}

/// What the worker shows the owner: free words that fit the moment ("it will change like
/// this", "I'll change it like this", "it's changed, check it") and the pictures. wsx posts it as
/// one message in the task's topic thread; the owner answers in words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct Look {
    /// The words; a `![](<file name>)` line names a picture and puts it there (`pictures::parts`).
    pub say: String,
    /// The path of each image or short MP4 video under `.work/look/` in the working copy, kept
    /// with the task; never committed.
    pub pictures: Vec<String>,
}

/// The reader's pass of a review: added to the review job's prompt when the diff changes what
/// a person reads or clicks (`skills::kinds` names `ui`), not otherwise. ref: docs/tasks.md "Review"
pub const READER_PASS: &str = "The diff changes words or screens a person reads or clicks, so \
    also read them from the reader's side. Render the changed words with real current examples \
    (the status of live tasks through the changed code, or the strings the tests produce). Each \
    line must say what the thing is and what to do without opening anything. No internal term \
    (land, open, revision, r3, base) may be its only explanation. A line that fails is a finding: \
    the line, what a reader would misread, and better words.";

/// What a review job is told: it reads and changes nothing, lands what does what was asked, and
/// asks for changes otherwise. `paths`: the files of the diff, which decide the reader's pass.
/// `project`: `tasks.workflow.review`.
pub fn review_instructions(
    (default_branch, working_copy): (&str, &Path),
    project: &str,
    paths: &[String],
) -> String {
    let mut text = format!(
        "You review a task before it lands on {default_branch}. You read; you change nothing. The \
         user message holds what the task was asked and its diff; read more of the working copy \
         ({}) when the diff alone does not show whether the change is right. Land it when it \
         does what was asked, its checks prove it, and it adds no bug, no security hole and no \
         dead code. Otherwise ask for changes: each finding names the file and line, what is \
         wrong and what to do, at most 10, most important first. Do not ask for style changes \
         or for work the task was not asked to do.",
        working_copy.display()
    );
    if skills::kinds(paths).contains(&"ui") {
        text.push(' ');
        text.push_str(READER_PASS);
    }
    if !project.trim().is_empty() {
        text.push_str(&format!(" The project says: {}", project.trim()));
    }
    text
}

/// JSON Schema of a review job's answer: `land` or `changes`, with the findings a change
/// needs (empty for `land`). ref: docs/tasks.md "Review"
pub fn review_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "findings"],
        "properties": {
            "verdict": { "type": "string", "enum": ["land", "changes"] },
            "findings": { "type": "array", "items": { "type": "string" }, "maxItems": 10 },
        },
    })
}

/// A review job's answer: its structured result, else the last JSON object in its text (an
/// adapter without structured output). `None` for no answer of that shape, and for
/// `changes` with no finding to send back.
pub fn parse_review(
    structured: Option<&serde_json::Value>,
    text: &str,
) -> Option<(ReviewVerdict, Vec<String>)> {
    let from_text = || {
        let start = text.rfind("{\"verdict\"")?;
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter();
        stream.next()?.ok()
    };
    let value: serde_json::Value = structured.cloned().or_else(from_text)?;
    let findings: Vec<String> = value["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|finding| finding.as_str())
        .map(|finding| finding.trim().to_string())
        .filter(|finding| !finding.is_empty())
        .take(10)
        .collect();
    match value["verdict"].as_str()? {
        "land" => Some((ReviewVerdict::Land, Vec::new())),
        "changes" if !findings.is_empty() => Some((ReviewVerdict::Changes, findings)),
        _ => None,
    }
}

/// JSON Schema given to the adapter for `WorkerResult`.
pub fn worker_result_schema() -> serde_json::Value {
    let text = serde_json::json!({ "type": "string" });
    let pair = |a: &str, b: &str| {
        serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "required": [a, b],
            "properties": { a: text, b: text },
        })
    };
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "summary", "changed", "decisions", "evidence", "look", "left_open", "artifacts", "notes", "question", "pull_request", "memo"],
        "properties": {
            "status": { "type": "string", "enum": ["done", "blocked", "waits_on", "failed"] },
            "summary": text,
            "changed": { "type": "array", "items": text },
            "decisions": { "type": "array", "items": pair("choice", "reason") },
            "evidence": { "type": "array", "items": pair("check", "proof") },
            "look": {
                "type": "object",
                "additionalProperties": false,
                "required": ["say", "pictures"],
                "properties": { "say": text, "pictures": { "type": "array", "items": text } },
            },
            "left_open": { "type": "array", "items": text },
            "artifacts": { "type": "array", "items": text },
            "notes": text,
            "question": text,
            "pull_request": pair("url", "base"),
            "memo": text,
        },
    })
}

#[allow(dead_code)]
pub mod chains {
    //! Where each open task of a project sits among the others: the one rule for the order of the
    //! lists and for the chain a task page shows. Web and TUI draw `view::flow`'s `place`, they
    //! never sort or count again. ref: docs/tasks.md "Where a task goes"

    use super::needs;
    use super::status::{self, Holder};
    use super::store::TaskDir;
    use super::TaskRecord;
    use anyhow::Result;
    use serde::Serialize;
    use std::collections::{HashMap, HashSet};

    /// Who has the ball at the head of a chain: a worker or its checks, or nobody who acts now. A chain that
    /// waits for the owner is `Waiting`. The bands are in this order.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum Band {
        Moving,
        Waiting,
    }

    /// The depth below which a chain's rows stop moving in; the row still names what it waits for.
    const DEPTH_SHOWN: u8 = 2;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Place {
        /// The head of the chain, or of the parent's group, this task sits in.
        pub root: u32,
        /// The card the list draws it in: its chain's root, but one card for every task that waits
        /// alone in the check queue (`Holder::Queue`), so their rows sit together under one holder.
        pub card: u32,
        /// The task it nests under: the task it waits for (`after`), else its parent.
        pub under: Option<u32>,
        pub depth: u8,
        /// The open tasks that wait for it, through any number of `after` links.
        pub holds: u32,
        /// The band of the group's head.
        pub band: Band,
        /// A child's number among its parent's children that did not close: `{at, of}`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sibling: Option<Sibling>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Sibling {
        pub at: u32,
        pub of: u32,
    }

    /// The places of a project's open tasks and their list order: bands, then the chain that holds
    /// the most work, then the oldest; inside a chain the head first, each task before the tasks
    /// that wait for it, by number.
    #[derive(Debug, Default)]
    pub struct Chains {
        places: HashMap<u32, Place>,
        order: Vec<u32>,
    }

    impl Chains {
        pub fn of(tasks: &[(TaskDir, Result<TaskRecord>)], land_auto: bool) -> Self {
            let all: HashMap<u32, (&TaskDir, &TaskRecord)> = tasks
                .iter()
                .filter_map(|(dir, record)| Some((dir, record.as_ref().ok()?)))
                .map(|(dir, record)| (record.id, (dir, record)))
                .collect();
            let open: HashSet<u32> = all
                .values()
                .filter(|(_, record)| record.state.is_open())
                .map(|(_, record)| record.id)
                .collect();
            let sibling_of = |task: u32, parent: u32| all[&task].1.parent == Some(parent);
            let mut under: HashMap<u32, Option<u32>> = open
                .iter()
                .map(|id| {
                    let record = all[id].1;
                    let after = record
                        .after
                        .as_ref()
                        .map(|a| a.task)
                        .filter(|t| open.contains(t));
                    let parent = record.parent.filter(|p| open.contains(p));
                    let found = match (after, parent) {
                        (Some(after), Some(parent)) if sibling_of(after, parent) => Some(after),
                        (_, Some(parent)) => Some(parent),
                        (after, None) => after,
                    };
                    (*id, found)
                })
                .collect();
            break_cycles(&mut under);
            let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
            for (id, above) in &under {
                if let Some(above) = above {
                    kids.entry(*above).or_default().push(*id);
                }
            }
            kids.values_mut().for_each(|ids| ids.sort_unstable());
            let mut waiters: HashMap<u32, Vec<u32>> = HashMap::new();
            for id in &open {
                if let Some(after) = all[id].1.after.as_ref().filter(|a| open.contains(&a.task)) {
                    waiters.entry(after.task).or_default().push(*id);
                }
            }
            let holds = |id: u32| {
                let (mut seen, mut stack) = (HashSet::new(), vec![id]);
                while let Some(next) = stack.pop() {
                    for waiter in waiters.get(&next).into_iter().flatten() {
                        if *waiter != id && seen.insert(*waiter) {
                            stack.push(*waiter);
                        }
                    }
                }
                seen.len() as u32
            };
            let band_of = |id: u32| {
                let (dir, record) = all[&id];
                let held = matches!(
                    status::waits_on(dir, record, land_auto).map(|on| on.kind),
                    Some(Holder::Task | Holder::Queue)
                );
                // ^ A chain that waits for the owner is Waiting: the For you list holds what waits for the owner.
                match held || needs::own_ask(dir, record, land_auto).is_some() {
                    true => Band::Waiting,
                    false => Band::Moving,
                }
            };
            // ^ A task that waits alone in the check queue: no task waits for it or nests under it.
            let queued_alone = |id: u32| {
                let (dir, record) = all[&id];
                !kids.contains_key(&id)
                    && status::waits_on(dir, record, land_auto)
                        .is_some_and(|on| on.kind == Holder::Queue)
            };
            let mut roots: Vec<(Band, bool, std::cmp::Reverse<u32>, u32)> = open
                .iter()
                .filter(|id| under[id].is_none())
                .map(|id| {
                    let band = band_of(*id);
                    let alone = band == Band::Waiting && queued_alone(*id);
                    (band, !alone, std::cmp::Reverse(holds(*id)), *id)
                })
                .collect();
            roots.sort_unstable();
            let mut chains = Self::default();
            let mut queue_card = None;
            for (band, together, _, root) in roots {
                let card = match together {
                    true => root,
                    false => *queue_card.get_or_insert(root),
                };
                let mut stack = vec![(root, 0u8)];
                while let Some((id, depth)) = stack.pop() {
                    let record = all[&id].1;
                    let sibling = record.parent.filter(|p| open.contains(p)).map(|parent| {
                        let mut among: Vec<u32> = all
                            .values()
                            .filter(|(_, other)| {
                                other.parent == Some(parent)
                                    && other.state != super::TaskState::Closed
                            })
                            .map(|(_, other)| other.id)
                            .collect();
                        among.sort_unstable();
                        Sibling {
                            at: among
                                .iter()
                                .position(|other| *other == id)
                                .map_or(0, |at| at as u32 + 1),
                            of: among.len() as u32,
                        }
                    });
                    chains.order.push(id);
                    chains.places.insert(
                        id,
                        Place {
                            root,
                            card,
                            under: under[&id],
                            depth: depth.min(DEPTH_SHOWN),
                            holds: holds(id),
                            band,
                            sibling,
                        },
                    );
                    // ^ Reversed, so the lowest number is popped first.
                    for kid in kids.get(&id).into_iter().flatten().rev() {
                        stack.push((*kid, depth.saturating_add(1)));
                    }
                }
            }
            chains
        }

        pub fn place(&self, id: u32) -> Option<&Place> {
            self.places.get(&id)
        }

        /// The open tasks in list order.
        pub fn order(&self) -> &[u32] {
            &self.order
        }
    }

    /// Two tasks that wait for each other never end by themselves: the lowest number of each loop
    /// becomes a head, so the loop still shows. ref: docs/tasks.md "After another task"
    fn break_cycles(under: &mut HashMap<u32, Option<u32>>) {
        let mut ids: Vec<u32> = under.keys().copied().collect();
        ids.sort_unstable();
        for start in ids {
            let mut path = vec![start];
            while let Some(Some(above)) = under.get(path.last().unwrap()).copied() {
                if let Some(at) = path.iter().position(|id| *id == above) {
                    let lowest = *path[at..].iter().min().unwrap();
                    under.insert(lowest, None);
                    break;
                }
                path.push(above);
            }
        }
    }
}

#[allow(dead_code)]
pub mod skills {
    //! Which of the owner's skills a workflow step uses: wsx decides, from the installed skills'
    //! own text, the task's files and diff, and the flows of tasks that landed cleanly. No model
    //! call; the ranker is the memory search's BM25. ref: docs/design/skill-routing/README.md

    use crate::memory::index::{rank, terms, tokens};
    use crate::memory::{manage, Kind, NewRecord, Patch, Status, Store};
    use crate::model::workspace::WorkflowStep;
    use serde::{Deserialize, Serialize};
    use std::path::Path;

    /// A skill needs this share of the best score its query could give, and this share of the best
    /// skill's score: the second one keeps a near miss out of a step that has a clear skill.
    const CUTOFF: f64 = 0.2;
    const RELATIVE: f64 = 0.7;
    /// Most skills a step gets.
    const MAX_PICKS: usize = 3;
    /// A flow skill joins a step after this many clean landings ran it there.
    const FLOW_MIN: usize = 2;
    /// Landings a flow record keeps.
    const FLOW_LINES: usize = 5;
    const FLOW_SOURCE_PREFIX: &str = "skill-flow-";

    #[derive(Debug, Clone, PartialEq)]
    pub struct Skill {
        pub name: String,
        pub description: String,
        /// The extensions its description writes (`.tsx`): a path ending in one is its work.
        pub exts: Vec<String>,
        /// One of the project's own skills (`wsx_core::skill`), not the owner's.
        pub project: bool,
    }

    impl Skill {
        /// Same description, same skill, whatever its name is now.
        fn digest(&self) -> String {
            let mut words: Vec<String> = tokens(&self.description).into_iter().collect();
            words.sort();
            let hash = words.join(" ").bytes().fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
            format!("{hash:016x}")[..8].to_string()
        }

        fn text(&self) -> String {
            format!("{} {}", self.name, self.description)
        }
    }

    /// The skills found under a skills folder: each `<name>/SKILL.md` with a `description`. Read at
    /// every routing, so a rename or a removal is seen at once.
    #[derive(Debug, Default)]
    pub struct Index(Vec<Skill>);

    #[derive(Deserialize)]
    struct Front {
        #[serde(default)]
        description: String,
    }

    impl Index {
        pub fn scan(dir: &Path) -> Self {
            let mut skills: Vec<Skill> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    let text = std::fs::read_to_string(entry.path().join("SKILL.md")).ok()?;
                    let front = text.strip_prefix("---")?.split("\n---").next()?;
                    let front: Front = yaml_serde::from_str(front).ok()?;
                    let exts = front
                        .description
                        .split(|c: char| c.is_whitespace() || ",;()\"`".contains(c))
                        .filter(|word| {
                            word.len() > 1
                                && word.starts_with('.')
                                && word[1..].bytes().all(|b| b.is_ascii_alphanumeric())
                        })
                        .map(str::to_string)
                        .collect();
                    Some(Skill {
                        name,
                        description: front.description,
                        exts,
                        project: false,
                    })
                })
                .collect();
            skills.sort_by(|a, b| a.name.cmp(&b.name));
            Self(skills)
        }

        /// The skills of the project's folder joined to this index: the owner's skill of a name
        /// wins over a project skill of the same name.
        pub fn with_project(mut self, dir: &Path) -> Self {
            for mut skill in Self::scan(dir).0 {
                if self.get(&skill.name).is_none() {
                    skill.project = true;
                    self.0.push(skill);
                }
            }
            self.0.sort_by(|a, b| a.name.cmp(&b.name));
            self
        }

        pub fn len(&self) -> usize {
            self.0.len()
        }

        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        pub fn get(&self, name: &str) -> Option<&Skill> {
            self.0.iter().find(|skill| skill.name == name)
        }

        /// The skills of the best scores for `words`: over `CUTOFF` of the bound and of
        /// `RELATIVE` of the best, best first, with the terms each matched.
        fn ranked(&self, words: &str) -> Vec<(&Skill, String)> {
            let Ok(terms) = terms(words) else {
                return Vec::new();
            };
            let texts: Vec<String> = self.0.iter().map(Skill::text).collect();
            let ranked = rank(texts.iter().map(String::as_str), &terms);
            let best = ranked.scored.iter().map(|(s, _)| *s).fold(0.0, f64::max);
            let mut hits: Vec<(f64, usize)> = ranked
                .scored
                .into_iter()
                .filter(|(score, _)| score / ranked.bound >= CUTOFF && *score >= best * RELATIVE)
                .collect();
            hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            hits.into_iter()
                .map(|(_, at)| {
                    let have = tokens(&texts[at]);
                    let matched: Vec<&str> = terms
                        .iter()
                        .filter(|term| have.contains(*term))
                        .map(String::as_str)
                        .collect();
                    (&self.0[at], matched.join(", "))
                })
                .collect()
        }
    }

    /// What a step is for. Its name decides, else the words of its prompt.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Stage {
        Context,
        Plan,
        Build,
        Review,
        Memo,
        Other,
    }

    impl Stage {
        pub fn of(step: &WorkflowStep) -> Self {
            let named = |words: &str| {
                let name = step.name.to_lowercase();
                words.split(' ').any(|word| name == word)
            };
            let said = tokens(&step.prompt);
            let says = |words: &str| words.split(' ').any(|word| said.contains(word));
            // ^ The words of a prompt decide in this order: "implement the plan" is a build.
            for (stage, words) in Self::WORDS {
                if named(words) {
                    return stage;
                }
            }
            for (stage, words) in Self::WORDS {
                if says(words) {
                    return stage;
                }
            }
            Self::Other
        }

        const WORDS: [(Stage, &'static str); 5] = [
            (Stage::Review, "review vet"),
            (Stage::Memo, "memo"),
            (Stage::Context, "context recall"),
            (Stage::Build, "build implement"),
            (Stage::Plan, "plan"),
        ];

        pub fn as_str(self) -> &'static str {
            match self {
                Self::Context => "context",
                Self::Plan => "plan",
                Self::Build => "build",
                Self::Review => "review",
                Self::Memo => "memo",
                Self::Other => "other",
            }
        }

        /// What the stage asks of a skill, in the words skill descriptions use; none for an
        /// unknown stage, whose own prompt is the query.
        fn words(self) -> Option<&'static str> {
            Some(match self {
                Self::Context => "load project context knowledge recall prior decisions",
                Self::Plan => "implementation job code plan",
                Self::Build => "implementation job code",
                Self::Review => "review finished change diff",
                Self::Memo => "save durable knowledge decisions",
                Self::Other => return None,
            })
        }

        /// Only a step that changes or checks the work takes the skills of its kind.
        fn takes_kinds(self) -> bool {
            matches!(self, Self::Build | Self::Review)
        }
    }

    /// The kinds of work the `paths` (globs of `--files`, or the diff) are, `ui` before `test`: the
    /// cap of picks drops the later one.
    pub fn kinds(paths: &[String]) -> Vec<&'static str> {
        let mut found: Vec<&'static str> = Vec::new();
        for path in paths.iter().filter(|path| !path.starts_with("docs/")) {
            let parts: Vec<&str> = path.split('/').collect();
            let file = parts.last().copied().unwrap_or_default();
            let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
            let dirs = &parts[..parts.len().saturating_sub(1)];
            let in_dir = |names: &[&str]| dirs.iter().any(|dir| names.contains(dir));
            // ^ Words a person reads also live in files named for them (`status.rs`, `strings.json`).
            if in_dir(&[
                "ui",
                "web",
                "views",
                "components",
                "pages",
                "tui",
                "i18n",
                "locales",
            ]) || ["tsx", "jsx", "vue", "svelte", "css", "scss", "html"].contains(&ext)
                || ["status", "messages", "strings", "labels", "words"].contains(&stem)
            {
                found.push("ui");
            }
            if in_dir(&["tests", "test", "__tests__"])
                || stem == "tests"
                || ["_test", "_tests", ".test", ".spec"]
                    .iter()
                    .any(|end| stem.ends_with(end))
            {
                found.push("test");
            }
        }
        found.sort_by_key(|kind| *kind != "ui");
        found.dedup();
        found
    }

    fn kind_words(kind: &str) -> &'static str {
        match kind {
            "ui" => "ui view layout screen",
            _ => "tests verification regression scenarios",
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Pick {
        pub skill: String,
        pub why: String,
        /// The step's own skill (named by it, or of its stage), not one of its kind of work or of
        /// a flow: what the review proof asks of a read at any step.
        #[serde(default)]
        pub own: bool,
        /// A skill of the project, in its own folder (`note`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub project: bool,
    }

    /// What a task's step got and what its worker read, kept in the record.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct StepSkills {
        pub step: String,
        pub picked: Vec<Pick>,
        /// The kinds of work the step was routed for: the key of its flow, as saved and as read.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub kinds: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub read: Vec<String>,
    }

    /// `TaskRecord.skills` as stored: a record from before skill routing holds the old
    /// `task new --skills` names (removed in 5ed4bda7) under the same key, which say nothing now
    /// and are dropped, so the record still reads.
    pub fn read_steps<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<StepSkills>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Step(StepSkills),
            Name(#[allow(dead_code)] String),
        }
        Ok(Vec::<Stored>::deserialize(deserializer)?
            .into_iter()
            .filter_map(|stored| match stored {
                Stored::Step(step) => Some(step),
                Stored::Name(_) => None,
            })
            .collect())
    }

    /// One clean landing of a kind of work: the skills its worker read at a stage, each as
    /// `name@digest` of its description.
    #[derive(Debug, Clone, PartialEq)]
    pub struct FlowLine(Vec<(String, String)>);

    fn slug(kinds: &[&str], stage: Stage) -> String {
        let kinds = match kinds.is_empty() {
            true => "plain".to_string(),
            false => kinds.join("-"),
        };
        format!("{FLOW_SOURCE_PREFIX}{kinds}-{}", stage.as_str())
    }

    fn parse_flow(text: &str) -> Vec<FlowLine> {
        text.lines()
            .map(|line| {
                FlowLine(
                    line.split_whitespace()
                        .skip(1)
                        .filter_map(|word| word.split_once('@'))
                        .map(|(name, digest)| (name.to_string(), digest.to_string()))
                        .collect(),
                )
            })
            .collect()
    }

    /// The clean landings of this kind of work at this stage; none without a store or a record.
    pub fn flows(store: Option<&Store>, kinds: &[&str], stage: Stage) -> Vec<FlowLine> {
        store
            .and_then(|store| store.get(&slug(kinds, stage)).ok())
            .filter(|record| record.status == Status::Active)
            .map_or_else(Vec::new, |record| parse_flow(&record.text))
    }

    /// The step's skills and the lines to tell the log: a skill that is gone.
    #[derive(Debug, Default, PartialEq)]
    pub struct Routed {
        pub picks: Vec<Pick>,
        pub notices: Vec<String>,
    }

    /// The skills of `step` for a task whose work is `paths`: the ones the step names, else the
    /// stage's; at build and review also the skills of the work's kinds and of its extensions;
    /// then those that clean landings ran there. At most `MAX_PICKS`, each with its reason.
    pub fn route(
        index: &Index,
        step: &WorkflowStep,
        paths: &[String],
        flows: &[FlowLine],
    ) -> Routed {
        let stage = Stage::of(step);
        let mut routed = Routed::default();
        let add = |picks: &mut Vec<Pick>, skill: &str, why: String, own: bool| {
            if !picks.iter().any(|pick| pick.skill == skill) {
                picks.push(Pick {
                    skill: skill.to_string(),
                    why,
                    own,
                    project: index.get(skill).is_some_and(|s| s.project),
                });
            }
        };
        for name in step.skills() {
            match index.get(name) {
                Some(_) => add(&mut routed.picks, name, "the step names it".into(), true),
                None => routed.notices.push(format!(
                    "step {:?} names /{name}, which is not installed: left out",
                    step.name
                )),
            }
        }
        if routed.picks.is_empty() {
            let words = match stage.words() {
                Some(words) => words.to_string(),
                None => step.prompt.replace("owner:", ""),
            };
            for (skill, matched) in index.ranked(&words) {
                add(
                    &mut routed.picks,
                    &skill.name,
                    format!("{} step: {matched}", stage.as_str()),
                    true,
                );
            }
        }
        if stage.takes_kinds() {
            for kind in kinds(paths) {
                for (skill, matched) in index.ranked(kind_words(kind)) {
                    add(
                        &mut routed.picks,
                        &skill.name,
                        format!("{kind} work: {matched}"),
                        false,
                    );
                }
            }
            for skill in &index.0 {
                if let Some(path) = paths
                    .iter()
                    .find(|path| skill.exts.iter().any(|ext| path.ends_with(ext.as_str())))
                {
                    add(
                        &mut routed.picks,
                        &skill.name,
                        format!("its description names the extension of {path}"),
                        false,
                    );
                }
            }
        }
        let mut ran: Vec<(String, usize)> = Vec::new();
        for line in flows {
            for (name, digest) in &line.0 {
                match index
                    .0
                    .iter()
                    .find(|s| &s.name == name && &s.digest() == digest)
                {
                    Some(skill) => bump(&mut ran, &skill.name),
                    None => match index.0.iter().find(|skill| &skill.digest() == digest) {
                        // ^ A skill renamed with its description kept.
                        Some(skill) => bump(&mut ran, &skill.name),
                        None if index.get(name).is_some() => bump(&mut ran, name),
                        None => {
                            let note = format!("skill /{name} is gone: left out of the flows");
                            if !routed.notices.contains(&note) {
                                routed.notices.push(note);
                            }
                        }
                    },
                }
            }
        }
        ran.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (name, count) in ran.into_iter().filter(|(_, count)| *count >= FLOW_MIN) {
            add(
                &mut routed.picks,
                &name,
                format!("it ran here in {count} clean landings"),
                false,
            );
        }
        // ^ A skill that is an entry to another picked one (its description names it) is left out.
        let picked: Vec<String> = routed.picks.iter().map(|p| p.skill.clone()).collect();
        routed.picks.retain(|pick| {
            let have = tokens(
                &index
                    .get(&pick.skill)
                    .map_or_else(String::new, |s| s.description.clone()),
            );
            !picked
                .iter()
                .any(|other| other != &pick.skill && have.contains(other))
        });
        routed.picks.truncate(MAX_PICKS);
        routed
    }

    fn bump(ran: &mut Vec<(String, usize)>, name: &str) {
        match ran.iter_mut().find(|(have, _)| have == name) {
            Some((_, count)) => *count += 1,
            None => ran.push((name.to_string(), 1)),
        }
    }

    /// Add a clean landing to the flow of `kinds` at `stage`: the skills read at its steps of that
    /// stage, as the index knows them. Nothing when none was read. The record keeps the last
    /// `FLOW_LINES` landings.
    pub fn record_flow(
        store: &Store,
        index: &Index,
        task: u32,
        kinds: &[&str],
        stage: Stage,
        read: &[String],
    ) -> Result<(), crate::memory::Error> {
        // ^ A skill read in two steps of the stage is one run of it: a landing counts once.
        let mut known: Vec<String> = read
            .iter()
            .filter_map(|name| index.get(name))
            .map(|skill| format!("{}@{}", skill.name, skill.digest()))
            .collect();
        let mut seen = std::collections::HashSet::new();
        known.retain(|word| seen.insert(word.clone()));
        if known.is_empty() {
            return Ok(());
        }
        let line = format!("t{task} {}", known.join(" "));
        let slug = slug(kinds, stage);
        let source = format!("task:{task}");
        match store.get(&slug) {
            Ok(old) => {
                let mut lines: Vec<&str> = old
                    .text
                    .lines()
                    .filter(|l| l.split(' ').next() != line.split(' ').next())
                    .collect();
                lines.push(&line);
                let skip = lines.len().saturating_sub(FLOW_LINES);
                manage::update(
                    store,
                    Patch {
                        slug,
                        text: Some(lines[skip..].join("\n")),
                        source,
                        ..Patch::default()
                    },
                )?;
            }
            Err(_) => {
                manage::add(
                    store,
                    NewRecord {
                        kind: Kind::Fact,
                        slug,
                        text: line,
                        title: Some(format!(
                            "skills that ran in {} work at {}",
                            kinds.join(" "),
                            stage.as_str()
                        )),
                        source,
                        verified_by: Some(format!("task:{task}")),
                        commit: None,
                        description: None,
                        keywords: Vec::new(),
                        paths: Vec::new(),
                        words: None,
                    },
                    None,
                )?;
            }
        }
        Ok(())
    }

    /// The sentence a step's turn gets: the picked skills' files and why. `dir` holds the owner's
    /// skills, `project_dir` the project's.
    pub fn note(dir: &Path, project_dir: &Path, picks: &[Pick]) -> Option<String> {
        (!picks.is_empty()).then(|| {
            let files: Vec<String> = picks
                .iter()
                .map(|pick| {
                    let from = if pick.project { project_dir } else { dir };
                    format!(
                        "`{}/SKILL.md` ({})",
                        from.join(&pick.skill).display(),
                        pick.why
                    )
                })
                .collect();
            format!(
                "Skills for this step, chosen by wsx: read each before you start: {}.",
                files.join("; ")
            )
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[derive(Deserialize)]
        struct Record {
            #[serde(default, deserialize_with = "read_steps")]
            skills: Vec<StepSkills>,
        }

        /// A record written before skill routing (`"skills": ["<name>"]`) still reads; a routed
        /// step reads whole.
        #[test]
        fn old_skill_names_read_as_no_steps() {
            let old: Record = serde_json::from_str(r#"{"skills":["ui-view-standards"]}"#).unwrap();
            assert!(old.skills.is_empty());
            let new: Record = serde_json::from_str(
            r#"{"skills":[{"step":"review","picked":[{"skill":"vet","why":"named"}],"read":["vet"]}]}"#,
        )
        .unwrap();
            assert_eq!(new.skills[0].step, "review");
            assert_eq!(new.skills[0].read, ["vet"]);
        }
    }
}

#[allow(dead_code)]
pub mod thread {
    //! Threads of a chat: a view over its rows, keyed by the root row's key. Each entry stores the
    //! thread it is in; what a thread is (its root, state, bar) is derived here, so the web and the
    //! TUI draw one rule. ref: docs/design/chat-places.md

    use self::feed::{plain, title_of, LINE_CHARS};
    use super::chat::{ChatRow, Last, RowKind, Speaker, TaskChip};
    use super::chat_host::{
        first_line, Author, ChatEntry, ChatEvent, Quote, Thread, STOPPED_BY_OWNER,
    };
    use super::needs::{self, Ask, Card, TopicTask, Word};
    use super::owner::Asked;
    use super::view::clip;
    use serde::Serialize;
    use std::collections::{HashMap, HashSet};

    /// Where a thread stands, derived from its rows: nothing stores it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum ThreadState {
        /// A row of it asks the owner.
        YourTurn,
        /// A message of the owner in it waits or was read and has no answer, or its task is still
        /// in progress.
        LeadWorking,
        /// A message of the owner in it waits for the lead, which is at its usage limit.
        Held,
        /// The lead wrote last, nothing asks and its task is not in progress.
        Done,
    }

    impl ThreadState {
        pub fn words(self) -> &'static str {
            match self {
                Self::YourTurn => "Your turn",
                Self::LeadWorking => "Lead working",
                Self::Held => "Waits for the lead",
                Self::Done => "Done",
            }
        }
    }

    /// Where one owner message stands, derived from the log alone (`message_states`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum MessageState {
        /// Logged, for the next turn.
        Waiting,
        /// A turn holds it and has not answered it.
        Read,
        /// The lead is at its usage limit (`limit` with a time, not yet lifted): the message waits
        /// for it, also when a stand-in answered meanwhile.
        Held,
        /// A reply names it.
        Answered,
    }

    /// The state of each owner message of `log`: `Delivered` makes it read, a reply that names it
    /// (not a stand-in's) answered, and a turn that ends with no reply leaves it waiting. None for
    /// a message moved to another chat, and for one a stop or a later turn passed by: no turn
    /// takes it again. ref: docs/tasks.md "Chat host"
    pub fn message_states<'a>(
        log: impl IntoIterator<Item = &'a ChatEntry>,
    ) -> HashMap<u64, MessageState> {
        let Delivery {
            mut states, others, ..
        } = delivery(log);
        states.retain(|id, _| !others.contains(id));
        states
    }

    /// The messages a restarted chat host queues again: each one, of any author, that no turn ended
    /// with, except what the account's limit holds (`held`) and what a stand-in answered.
    pub fn to_queue(log: &[ChatEntry], held: &[u64]) -> HashSet<u64> {
        let Delivery {
            states, stood_in, ..
        } = delivery(log);
        states
            .into_iter()
            .filter(|(id, state)| {
                *state != MessageState::Answered && !stood_in.contains(id) && !held.contains(id)
            })
            .map(|(id, _)| id)
            .collect()
    }

    #[derive(Default)]
    struct Delivery {
        states: HashMap<u64, MessageState>,
        /// The messages that are not the owner's: events and other chats' words.
        others: HashSet<u64>,
        /// What a stand-in's reply answered: its turn is held, so the screens' state stays.
        stood_in: HashSet<u64>,
    }

    /// The one walk of `message_states` and `to_queue`: which messages a turn still takes.
    fn delivery<'a>(log: impl IntoIterator<Item = &'a ChatEntry>) -> Delivery {
        let mut found = Delivery::default();
        let (mut taken, mut routed) = (HashSet::new(), Vec::new());
        // ^ The usage limit lasts from a `limit` with a time to the one without or the lead's next reply.
        let mut limited = false;
        for entry in log {
            let states = &mut found.states;
            match &entry.event {
                ChatEvent::Message { id, from, .. } => {
                    states.insert(*id, MessageState::Waiting);
                    if *from != Author::Owner {
                        found.others.insert(*id);
                    }
                }
                ChatEvent::Delivered { ids } => {
                    for id in ids {
                        if let Some(state) = states.get_mut(id) {
                            taken.insert(*id);
                            if *state != MessageState::Answered {
                                *state = MessageState::Read;
                            }
                        }
                    }
                }
                ChatEvent::Reply {
                    answers,
                    usage,
                    provisional,
                    ..
                } => {
                    if provisional.is_some() {
                        found.stood_in.extend(answers);
                        continue;
                    }
                    limited = limited && usage.is_none();
                    for id in answers {
                        if let Some(state) = states.get_mut(id) {
                            *state = MessageState::Answered;
                        }
                    }
                    // ^ A turn's own reply: its last entry has the usage; a post has none.
                    if usage.is_some() {
                        drop_unanswered(states, &taken);
                    }
                }
                // ^ The owner's stop is a cut: before it, only owner messages never delivered stay.
                // ref: docs/tasks.md "Stop all"
                ChatEvent::Stopped { reason } if reason == STOPPED_BY_OWNER => {
                    limited = false;
                    drop_unanswered(states, &taken);
                    states.retain(|id, state| {
                        *state == MessageState::Answered || !found.others.contains(id)
                    });
                }
                ChatEvent::Limit { until, .. } => {
                    limited = until.is_some();
                    for state in states.values_mut() {
                        if *state == MessageState::Read && limited {
                            *state = MessageState::Waiting;
                        }
                    }
                }
                ChatEvent::Stopped { .. } => {
                    // ^ A hold's `stopped` comes before its `limit`, which sets the limit again.
                    limited = false;
                    for state in states.values_mut() {
                        if *state == MessageState::Read {
                            *state = MessageState::Waiting;
                        }
                    }
                }
                ChatEvent::Routed { message, .. } => routed.push(*message),
                _ => {}
            }
        }
        for id in routed {
            found.states.remove(&id);
        }
        if limited {
            for state in found.states.values_mut() {
                if *state == MessageState::Waiting {
                    *state = MessageState::Held;
                }
            }
        }
        found
    }

    /// Forget the messages a turn took and did not answer: no turn takes them again.
    fn drop_unanswered(states: &mut HashMap<u64, MessageState>, taken: &HashSet<u64>) {
        states.retain(|id, state| *state == MessageState::Answered || !taken.contains(id));
    }

    /// Give each owner message among `rows` its state, and each thread's root the state that follows.
    pub(super) fn set_message_states(rows: &mut [ChatRow], states: &HashMap<u64, MessageState>) {
        for row in rows
            .iter_mut()
            .filter(|row| row.author == Some(Speaker::Owner))
        {
            row.message_state = row.id.and_then(|id| states.get(&id).copied());
        }
        set_states(rows);
    }

    /// The places with an owner message a turn holds and has not answered: a thread by its root's
    /// key, the main chat as `None`. The chats draw their typing dots there.
    pub fn reading(rows: &[ChatRow]) -> Vec<Option<&str>> {
        places_in(rows, MessageState::Read)
    }

    /// The places `reading` finds for the messages in `state`.
    fn places_in(rows: &[ChatRow], state: MessageState) -> Vec<Option<&str>> {
        let mut places: Vec<Option<&str>> = rows
            .iter()
            .filter(|row| row.message_state == Some(state))
            .map(|row| row.thread.as_deref())
            .collect();
        places.sort_unstable();
        places.dedup();
        places
    }

    /// Where the lead answers while its turn reads messages of threads alone: the main chat's end
    /// names the first such thread and opens it.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Replying {
        pub thread: String,
        /// A task's `#n`, else its root's first words.
        pub title: String,
        /// The other threads the turn reads.
        pub more: usize,
        /// The lead does not read them: its usage limit holds the messages there.
        pub held: bool,
    }

    /// None while nothing is read, or while the main chat is read too: its own typing says it. With
    /// no turn reading, the threads that hold a message for the lead's limit, the same way.
    pub fn replying(rows: &[ChatRow]) -> Option<Replying> {
        let mut places = reading(rows);
        let held = places.is_empty();
        if held {
            // ^ A held message of the main chat is marked where it is: only threads are named.
            places = places_in(rows, MessageState::Held);
            places.retain(Option::is_some);
        }
        // ^ The main chat (`None`) sorts first.
        let key = (*places.first()?)?;
        let title = rows
            .iter()
            .find(|row| row.key == key)
            .map(title_of)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| key.to_string());
        Some(Replying {
            thread: key.to_string(),
            title,
            more: places.len() - 1,
            held,
        })
    }

    /// How much of a thread root's first line names the thread outside its chat.
    const THREAD_WORDS: usize = 32;

    /// The key of a task's card row: the row of its topic's thread that stands for the task. A row
    /// key, never a thread's.
    pub fn card_key(task: u32) -> String {
        format!("task-{task}")
    }

    /// Group `rows` (time order) into the threads their entries name (`ChatRow::thread`, set from the
    /// stored field): a post about a task folds into one row, its newest, a root older than the rows
    /// read gets a line in its place, and each root gets its thread's state. No place is worked out
    /// here. ref: docs/design/chat-places.md "Read path"
    pub(super) fn place(rows: &mut Vec<ChatRow>) {
        fold_tasks(rows);
        add_roots(rows);
        set_states(rows);
    }

    /// A thread whose root is older than the rows read still has its way in: a line in the root's
    /// place, which a page fills with the root's words (`quoted_id`).
    fn add_roots(rows: &mut Vec<ChatRow>) {
        let keys: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        let mut missing: Vec<ChatRow> = Vec::new();
        for row in rows.iter() {
            let Some(key) = row.thread.as_deref().filter(|key| !keys.contains(key)) else {
                continue;
            };
            let Ok(Thread::Message(id) | Thread::Reply(id)) = key.parse() else {
                continue;
            };
            if missing.iter().all(|root| root.key != key) {
                let words = "An earlier message".into();
                missing.push(ChatRow {
                    quoted_id: Some(id),
                    ..ChatRow::line(key.to_string(), row.unix_ms, words)
                });
            }
        }
        for root in missing {
            let at = rows.partition_point(|row| row.unix_ms < root.unix_ms);
            rows.insert(at, root);
        }
    }

    /// The key of the thread entry `id` of `log` is in, else of the one it roots as a reply.
    pub fn of_reply(log: &[ChatEntry], id: u64) -> String {
        let entry = log.iter().find(|entry| entry.id() == Some(id));
        let thread = entry.and_then(ChatEntry::thread);
        thread.unwrap_or(Thread::Reply(id)).to_string()
    }

    pub(super) fn first_words(text: &str, chars: usize) -> String {
        clip(&first_line(text), chars)
    }

    /// The entry that speaks for the newest reply `counts` accepts: of the entries written with it,
    /// one that asks, else that reply. A pointer speaks for nothing.
    pub fn news(log: &[ChatEntry], counts: impl Fn(&ChatEntry) -> bool) -> Option<&ChatEntry> {
        let end = log.iter().rposition(|entry| {
            matches!(entry.event, ChatEvent::Reply { see: None, .. }) && counts(entry)
        })?;
        let together = log[..=end]
            .iter()
            .rev()
            .take_while(|entry| matches!(entry.event, ChatEvent::Reply { .. }));
        let mut asking = together.filter(|entry| {
            matches!(entry.event, ChatEvent::Reply { asks: true, .. }) && counts(entry)
        });
        Some(asking.next().unwrap_or(&log[end]))
    }

    /// A reply as one line outside its chat (Home's row and its news): its first words, and for one
    /// in a thread, `in thread: <root>` ahead of them and the key a tap opens.
    pub fn preview(log: &[ChatEntry], entry: &ChatEntry, chars: usize) -> (String, Option<String>) {
        let words = first_words(entry.text().unwrap_or_default(), chars);
        let Some((key, root)) = within(log, entry) else {
            return (words, None);
        };
        let said = format!("in thread: {root} · {words}");
        (clip(&said, chars), Some(key))
    }

    /// The thread `entry` is in, as its key and the first words of its root; none in the main chat.
    pub fn within(log: &[ChatEntry], entry: &ChatEntry) -> Option<(String, String)> {
        let thread = entry.thread()?;
        let (Thread::Message(id) | Thread::Reply(id)) = thread;
        let root = log
            .iter()
            .find(|entry| entry.id() == Some(id))
            .and_then(ChatEntry::text)
            .map_or_else(String::new, |text| first_words(text, THREAD_WORDS));
        Some((thread.to_string(), root))
    }

    /// The words a thread's bar shows of its newest row: a pointer has only its quote line.
    pub fn bar_words(row: &ChatRow) -> &str {
        match row.text.is_empty() {
            true => row.quoted.as_deref().unwrap_or_default(),
            false => &row.text,
        }
    }

    /// Set `thread_state` on each root that has replies: `Asks` when a row of the thread asks, else
    /// `Working` when an owner message of it waits or was read and has no answer, else `Done`.
    fn set_states(rows: &mut [ChatRow]) {
        let mut members: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, row) in rows.iter().enumerate() {
            if let Some(root) = &row.thread {
                members.entry(root.clone()).or_default().push(index);
            }
        }
        for (root, replies) in members {
            let Some(at) = rows.iter().position(|row| row.key == root) else {
                continue;
            };
            let group: Vec<&ChatRow> = replies
                .iter()
                .map(|&i| &rows[i])
                .chain([&rows[at]])
                .collect();
            let unanswered = |row: &&ChatRow| {
                matches!(
                    row.message_state,
                    Some(MessageState::Waiting | MessageState::Read)
                )
            };
            let held = |row: &&ChatRow| row.message_state == Some(MessageState::Held);
            let state = if group.iter().any(|row| row.asks) {
                ThreadState::YourTurn
            } else if group.iter().any(unanswered) {
                ThreadState::LeadWorking
            } else if group.iter().any(held) {
                ThreadState::Held
            } else {
                ThreadState::Done
            };
            rows[at].thread_state = Some(state);
        }
    }

    /// Set `unread` on each thread root whose newest lead row is newer than the owner's last row in
    /// the thread and than the thread's last `ThreadRead` of `log` (`chat::mark_read`). `log` is the
    /// whole log: a mark is no row, so the chat's window does not hold it.
    pub fn mark_unread(rows: &mut [ChatRow], log: &[ChatEntry]) {
        let mut read: HashMap<&str, u64> = HashMap::new();
        for entry in log {
            if let ChatEvent::ThreadRead { key } = &entry.event {
                read.insert(key, entry.unix_ms);
            }
        }
        let roots: Vec<(usize, String)> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.thread_state.is_some())
            .map(|(index, row)| (index, row.key.clone()))
            .collect();
        for (at, root) in roots {
            let seen = read.get(root.as_str()).copied().unwrap_or(0);
            let own = |row: &&ChatRow| row.author == Some(Speaker::Owner);
            let members = || {
                rows.iter()
                    .filter(|row| row.thread.as_deref() == Some(&root))
            };
            // ^ A muted line (an event, a quiet post) is nothing to read. A lead's message elsewhere
            // that links to the thread brings it up again.
            let lead = members()
                .chain(rows.iter().filter(|row| brings_up(row, &root)))
                .filter(|row| !own(row) && row.kind == RowKind::Message)
                .map(|row| row.unix_ms)
                .max();
            let owner = members()
                .filter(own)
                .map(|row| row.unix_ms)
                .max()
                .unwrap_or(0);
            rows[at].unread = lead.is_some_and(|lead| lead > owner.max(seen));
        }
    }

    /// Whether `row` is the lead's word of the thread `key` outside it: a message that links to it.
    fn brings_up(row: &ChatRow, key: &str) -> bool {
        row.author == Some(Speaker::Agent)
            && row.kind == RowKind::Message
            && row.about.as_ref().is_some_and(|about| about.thread == key)
            && row.thread.as_deref() != Some(key)
    }

    /// Whether the owner read the thread `key` at or after `unix_ms` (`chat::mark_read`).
    pub fn read_since(log: &[ChatEntry], key: &str, unix_ms: u64) -> bool {
        log.iter().any(|entry| {
            entry.unix_ms >= unix_ms
                && matches!(&entry.event, ChatEvent::ThreadRead { key: of } if of == key)
        })
    }

    /// Where a thread is in its life: the one value that decides the Threads list, the Home feed, a
    /// chat's own feed and pushes. It is read from the stored log, tasks and asks; `Past` also from
    /// the clock, so no second copy of it is stored. ref: docs/design/approve-feedback/README.md
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum ThreadLife {
        /// Something waits on the owner or the lead, or a message the owner has not read.
        Active,
        /// Nothing waits and all is read: listed by its newest message among the others.
        Quiet,
        /// Quiet with no message for `tasks.chats.threadPastDays`: not listed, found by
        /// `wsx chat search` and the list's "Past threads".
        Past,
    }

    /// Where a thread opens, decided by what the owner reads next: the one rule both clients follow
    /// (docs/web-client-tasks.md "Task in its topic"). The web's `ThreadPage` reads it from the thread's
    /// root and does not decide it; the TUI's thread opens at its head (`ui::chat_head`) for `Top`,
    /// and at its newest line for the others, where an ask is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum Opens {
        /// At the row that asks: the owner's turn is there.
        Ask,
        /// At the top: a landed or closed task, whose title, what changed and proof come first.
        Top,
        /// At the newest message: the thread is still going.
        End,
    }

    impl Opens {
        /// A thread that asks opens at its ask; a landed or closed task at its top; any other at its
        /// end. A task's detail (`TaskDetail::opens`) names the same rule for a task whose root is not
        /// among the rows read.
        pub fn pick(asks: bool, ended: bool) -> Self {
            match (asks, ended) {
                (true, _) => Self::Ask,
                (_, true) => Self::Top,
                _ => Self::End,
            }
        }
    }

    const DAY_MS: u64 = 24 * 60 * 60 * 1000;

    /// Set `life` on each thread root of `rows`, after its state (`mark_asks`, `task_roots`) and
    /// `unread` (`mark_unread`) are set. A new message of anyone in the thread, or the lead's word of
    /// it outside, starts its days again.
    pub fn set_life(rows: &mut [ChatRow], now: u64, past_days: u32) {
        let mut newest: HashMap<String, u64> = HashMap::new();
        let mut last: HashMap<String, Last> = HashMap::new();
        for row in rows.iter() {
            let said = match &row.turn {
                Some(turn) if row.kind == RowKind::Line => turn.line.as_str(),
                _ => bar_words(row),
            };
            let own = row.thread.as_deref().unwrap_or(&row.key);
            let linked = row.about.as_ref().map(|about| about.thread.as_str());
            for key in [Some(own), linked.filter(|key| brings_up(row, key))] {
                let Some(key) = key else { continue };
                let at = newest.entry(key.to_string()).or_default();
                *at = (*at).max(row.unix_ms);
                // ^ The root's words are the thread's title: its last line is what came after.
                let older = last.get(key).is_some_and(|last| last.unix_ms > row.unix_ms);
                if key == row.key || older || said.trim().is_empty() {
                    continue;
                }
                // ^ The lead is who answers in a thread: only the others are named.
                let line = Last {
                    who: row
                        .name
                        .clone()
                        .filter(|_| row.author != Some(Speaker::Agent)),
                    line: plain(said, LINE_CHARS),
                    unix_ms: row.unix_ms,
                };
                last.insert(key.to_string(), line);
            }
        }
        let past = u64::from(past_days).saturating_mul(DAY_MS);
        for row in rows.iter_mut().filter(|row| row.thread_state.is_some()) {
            let at = newest.get(&row.key).copied().unwrap_or(row.unix_ms);
            row.last = last.remove(&row.key);
            // ^ Line 2 is what waits on the owner, else what happened last: a task that waits or works
            // says so in it, counted; a question of the thread stands in it when no task asks; a
            // thread of tasks all done keeps the last message.
            let waits = row
                .tasks
                .iter()
                .any(|task| matches!(task.word, Word::YourTurn | Word::Stopped));
            let works = row.tasks.iter().any(|task| task.word == Word::InProgress);
            let asked = row.thread_state == Some(ThreadState::YourTurn);
            if waits || (works && !asked) {
                let unix_ms = row.last.as_ref().map_or(at, |last| last.unix_ms);
                row.last = Some(Last {
                    who: None,
                    line: tasks_line(&row.tasks),
                    unix_ms,
                });
            }
            let asks = row.thread_state == Some(ThreadState::YourTurn);
            row.opens = Some(Opens::pick(asks, false));
            row.life = Some(if is_open(row) || row.unread {
                ThreadLife::Active
            } else if now.saturating_sub(at) < past {
                ThreadLife::Quiet
            } else {
                ThreadLife::Past
            });
        }
    }

    /// What a topic's tasks come to, in the words of its Threads line: "1 task needs your answer
    /// (#718)", "3 tasks, all put into main", "3 tasks: 1 needs your answer, 2 put into main". The count first,
    /// the numbers while they are few. The one place these words are made: the web and the TUI draw
    /// the line as it is.
    pub fn tasks_line(tasks: &[TaskChip]) -> String {
        let count = |words: &[Word]| {
            tasks
                .iter()
                .filter(|task| words.contains(&task.word))
                .count()
        };
        let asks = count(&[Word::YourTurn]);
        let stopped = count(&[Word::Stopped]);
        let working = count(&[Word::InProgress]);
        let live = count(&[Word::Live]);
        let total = tasks.len();
        let noun = |n: usize| if n == 1 { "task" } else { "tasks" };
        let verb = |n: usize, one: &str, many: &str| {
            if n == 1 {
                one.to_string()
            } else {
                many.to_string()
            }
        };
        let parts: Vec<(usize, String)> = [
            (asks, verb(asks, "needs your answer", "need your answer")),
            (stopped, verb(stopped, "is stopped", "are stopped")),
            (working, "in progress".to_string()),
            (live, "put into main".to_string()),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .collect();
        let numbers = || {
            let ids: Vec<String> = tasks.iter().map(|task| format!("#{}", task.id)).collect();
            format!(" ({})", ids.join(", "))
        };
        match parts.as_slice() {
            [(_, what)] if live == total && total > 1 => format!("{total} tasks, all {what}"),
            [(_, what)] if live == total => format!("{total} task, {what}"),
            [(_, what)] if total <= 3 => format!("{total} {} {what}{}", noun(total), numbers()),
            [(_, what)] => format!("{total} tasks {what}"),
            parts => {
                let said: Vec<String> = parts
                    .iter()
                    .map(|(n, what)| format!("{n} {what}"))
                    .collect();
                format!("{total} tasks: {}", said.join(", "))
            }
        }
    }

    /// The threads of `rows`: those whose turn is the owner's (a question, a stopped task) first,
    /// then every other one by its newest message, so a reply in a thread brings it up; the past
    /// ones last. A reader leaves the past ones behind "Past threads".
    pub fn listed(rows: &[ChatRow]) -> Vec<&ChatRow> {
        let owners = |row: &ChatRow| row.thread_state == Some(ThreadState::YourTurn);
        let newest = |row: &ChatRow| {
            row.last
                .as_ref()
                .map_or(0, |last| last.unix_ms)
                .max(row.unix_ms)
        };
        let mut list: Vec<&ChatRow> = rows.iter().filter(|row| row.life.is_some()).collect();
        list.sort_by_key(|row| {
            (
                row.life == Some(ThreadLife::Past),
                !owners(row),
                std::cmp::Reverse(newest(row)),
            )
        });
        list
    }

    /// The open threads of `rows`: the owner's turn or the lead's. The Threads pill counts them.
    pub fn open_count(rows: &[ChatRow]) -> usize {
        rows.iter().filter(|row| is_open(row)).count()
    }

    fn is_open(row: &ChatRow) -> bool {
        matches!(
            row.thread_state,
            Some(ThreadState::YourTurn | ThreadState::LeadWorking)
        )
    }

    /// A look that still waits for the owner: the newest look of a task (`Short::look`) with no owner message
    /// in the task's topic, and no owner quote of the task, after it. Nothing is stored; a task
    /// that ended asks nothing (the caller reads open tasks only).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Look {
        pub task: u32,
        pub unix_ms: u64,
        /// The worker's words.
        pub say: String,
    }

    /// The looks of `log` that wait, one at most for each task (the newest), oldest first. The owner
    /// answers by writing in the task's topic (`topic_of`), or by quoting the task.
    pub fn waiting_looks(log: &[ChatEntry], topic_of: impl Fn(u32) -> Option<Thread>) -> Vec<Look> {
        let mut waiting: Vec<Look> = Vec::new();
        for entry in log {
            let ChatEvent::Message { from, short, .. } = &entry.event else {
                continue;
            };
            match from {
                Author::Events => {
                    for look in short.iter().filter(|short| !short.pictures.is_empty()) {
                        let Some(task) = look.task else { continue };
                        waiting.retain(|waits| waits.task != task);
                        waiting.push(Look {
                            task,
                            unix_ms: entry.unix_ms,
                            say: look.text.clone(),
                        });
                    }
                }
                Author::Owner => {
                    let quoted = match entry.quote() {
                        Some(Quote::Task { task, .. }) => Some(*task),
                        _ => None,
                    };
                    let thread = entry.thread();
                    waiting.retain(|waits| {
                        Some(waits.task) != quoted
                            && (thread.is_none() || topic_of(waits.task) != thread)
                    });
                }
                _ => {}
            }
        }
        waiting
    }

    /// A thread that asks the owner says so on its root, and holds its asks whole. A task's root is
    /// one row saying what to do; another thread's is the message that asked. `rows`: the chat's
    /// newest window; `asks`: the chat's (`needs::Attention::of`).
    pub fn mark_asks(rows: &mut Vec<ChatRow>, asks: &[Ask]) {
        // ^ A task asks in its topic: its card row (`task_cards`) says what it needs, and the topic's
        // root says it is the owner's turn.
        for ask in asks.iter().filter(|ask| ask.task.is_some()) {
            let Some(task) = ask.task else { continue };
            if matches!(ask.kind.card(), Card::Look) {
                continue;
            }
            let at = rows
                .iter()
                .rposition(|row| row.task == Some(task) && (row.kind == RowKind::Line || row.post))
                .unwrap_or_else(|| {
                    let at = rows.partition_point(|row| row.unix_ms <= ask.since_unix_ms);
                    rows.insert(
                        at,
                        ChatRow::line(card_key(task), ask.since_unix_ms, ask.line.clone()),
                    );
                    at
                });
            let card = &mut rows[at];
            card.kind = RowKind::Line;
            card.key = card_key(task);
            card.thread = Some(ask.thread.clone());
            card.task = Some(task);
            card.text = ask.line.clone();
            card.note = Some(ask.check.clone()).filter(|check| !check.is_empty());
            card.need = Some(match ask.lands.as_str() {
                "" => ask.title.clone(),
                lands => format!("{lands} · {}", ask.title),
            });
            card.turn = Some(Box::new(ask.clone()));
        }
        for turn in needs::rows(asks) {
            let key = turn.thread.clone();
            let at = rows
                .iter()
                .rposition(|row| row.key == key)
                .unwrap_or_else(|| {
                    let at = rows.partition_point(|row| row.unix_ms <= turn.since_unix_ms);
                    let root = ChatRow::line(key.clone(), turn.since_unix_ms, turn.line.clone());
                    rows.insert(at, root);
                    at
                });
            let root = &mut rows[at];
            root.thread = None;
            root.thread_state = Some(ThreadState::YourTurn);
            // ^ The row of this thread that carries `ask`'s buttons, by the kind's card.
            let in_thread = |row: &ChatRow| row.key == key || row.thread.as_deref() == Some(&key);
            let mut nth = 0;
            for ask in asks
                .iter()
                .filter(|ask| ask.chat == turn.chat && ask.thread == key)
            {
                let card = ask.kind.card();
                nth += usize::from(card != Card::Look);
                match card {
                    Card::Look => continue,
                    Card::Carrier => {
                        let carried = ask.id.as_deref().is_some_and(|id| {
                            rows.iter().any(|row| {
                                in_thread(row) && row.approvals.iter().any(|asked| asked == id)
                            })
                        });
                        if carried {
                            continue;
                        }
                    }
                    Card::Reply => {
                        let said = |row: &ChatRow| {
                            ask.ask.is_some() && row.id == ask.ask && in_thread(row)
                        };
                        if let Some(reply) = rows.iter_mut().find(|row| said(row)) {
                            // ^ Also the root of a question of no task: its thread draws the buttons.
                            // A task's card says its need instead.
                            if reply.thread.is_some() || ask.task.is_none() {
                                reply.turn = Some(Box::new(ask.clone()));
                            }
                            continue;
                        }
                    }
                }
                if ask.text.is_empty() && ask.options.is_empty() {
                    continue;
                }
                let choices: String = ask
                    .options
                    .iter()
                    .enumerate()
                    .map(|(nth, option)| format!("\n{}) {option}", nth + 1))
                    .collect();
                let name = ask
                    .task
                    .map_or_else(|| "wsx".into(), |task| format!("#{task}"));
                let mut row = ChatRow::line(
                    format!("ask-{key}-{}", nth - 1),
                    ask.since_unix_ms,
                    format!("{}\n{choices}", ask.text).trim().to_string(),
                );
                row.kind = RowKind::Message;
                row.author = Some(Speaker::Agent);
                row.name = Some(name);
                row.thread = Some(key.clone());
                row.turn = Some(Box::new(ask.clone()));
                rows.push(row);
            }
        }
    }

    /// The key of the line a press leaves in a thread, where its buttons were: `done-<what>`.
    const DONE_KEY: &str = "done-";

    /// A question the owner dismissed keeps one line in its thread.
    pub(super) fn dismissed_rows(rows: &mut Vec<ChatRow>, log: &[ChatEntry]) {
        for entry in log {
            let ChatEvent::Answered {
                id,
                dismissed: true,
            } = entry.event
            else {
                continue;
            };
            let Some(asked) = rows.iter().find(|row| row.id == Some(id)) else {
                continue;
            };
            let key = asked
                .thread
                .clone()
                .unwrap_or_else(|| Thread::Reply(id).to_string());
            let mut row = ChatRow::line(
                format!("{DONE_KEY}reply-{id}"),
                entry.unix_ms,
                "Dismissed".into(),
            );
            row.thread = Some(key);
            let at = rows.partition_point(|other| other.unix_ms <= entry.unix_ms);
            rows.insert(at, row);
        }
    }

    /// A landed or closed task's card says so in its topic, where its button was.
    fn ended_rows(rows: &mut Vec<ChatRow>, tasks: &[TopicTask]) {
        for task in tasks {
            let key = card_key(task.id);
            let Some(ended) = task.ended else { continue };
            if rows.iter().all(|row| row.key != key) {
                continue;
            }
            let mut row = ChatRow::line(
                format!("{DONE_KEY}{key}"),
                task.since_unix_ms,
                format!("{ended} #{}", task.id),
            );
            row.thread = Some(task.topic.to_string());
            let at = rows.partition_point(|other| other.unix_ms <= task.since_unix_ms);
            rows.insert(at, row);
        }
    }

    /// A task's decided approval stays in its thread, where its ask was.
    fn decided_rows(rows: &mut Vec<ChatRow>, approvals: &[Asked], tasks: &[TopicTask]) {
        for asked in approvals.iter().filter(|asked| asked.done.is_some()) {
            let Some(key) = asked
                .task
                .and_then(|task| tasks.iter().find(|of| of.id == task))
                .map(|task| task.topic.to_string())
            else {
                continue;
            };
            let there = rows.iter().any(|row| {
                row.thread.as_ref() == Some(&key) && row.approvals.contains(&asked.approval)
            });
            // ^ A task whose topic is not among the rows is old: its approval is too.
            if there || rows.iter().all(|row| row.key != key) {
                continue;
            }
            let at = rows.partition_point(|row| row.unix_ms <= asked.asked_unix_ms);
            let mut row = ChatRow::line(
                format!("{DONE_KEY}{}", asked.approval),
                asked.asked_unix_ms,
                asked.done.clone().unwrap_or_default(),
            );
            row.thread = Some(key);
            row.approvals = vec![asked.approval.clone()];
            rows.insert(at, row);
        }
    }

    /// A task's own rows (its looks and its state lines) are rows of its topic's thread, never of the
    /// main chat. The one place a row gets its task's topic: `chat::read_for` calls it on every read, so
    /// no client draws a row of a task unplaced, and `arrange` again for rows that came by another way.
    pub fn place_tasks(rows: &mut [ChatRow], tasks: &[TopicTask]) {
        for task in tasks {
            for row in rows.iter_mut().filter(|row| {
                row.task == Some(task.id)
                    && row.thread.is_none()
                    && matches!(row.kind, RowKind::Message | RowKind::Line)
            }) {
                row.thread = Some(task.topic.to_string());
            }
        }
    }

    /// Give each of the chat's tasks its card: the task's newest line (or post) is the row that stands
    /// for it in its topic's thread, saying the task's word, and its looks are rows of that thread.
    /// A task with no line in the window has no card here: its topic's chip says it.
    fn task_cards(rows: &mut [ChatRow], tasks: &[TopicTask]) {
        place_tasks(rows, tasks);
        for task in tasks {
            let topic = task.topic.to_string();
            let Some(at) = rows.iter().rposition(|row| {
                row.task == Some(task.id) && (row.kind == RowKind::Line || row.post)
            }) else {
                continue;
            };
            let card = &mut rows[at];
            card.key = card_key(task.id);
            card.thread = Some(topic);
            card.word = Some(task.word);
            card.opens = Some(Opens::pick(false, task.ended.is_some()));
        }
    }

    /// The rows as the chats list them: each ask marked on its thread (`mark_asks`), each task a
    /// card in its topic (`task_cards`) and each thread's life (`set_life`). The web and the TUI draw this.
    pub fn arrange(
        rows: &mut Vec<ChatRow>,
        asks: &[Ask],
        approvals: &[Asked],
        tasks: &[TopicTask],
        now: u64,
        past_days: u32,
    ) {
        mark_asks(rows, asks);
        task_cards(rows, tasks);
        decided_rows(rows, approvals, tasks);
        ended_rows(rows, tasks);
        for row in rows.iter_mut().filter(|row| !row.approvals.is_empty()) {
            let own = approvals
                .iter()
                .filter(|asked| row.approvals.contains(&asked.approval));
            row.asked = own.cloned().collect();
        }
        topics(rows, tasks);
        set_life(rows, now, past_days);
        name_tasks(rows, tasks);
    }

    /// A task's card says what it is about (`#<n> <title>`, as its `quote`, which the lists and the
    /// feed draw before its `text`); one that waits for the owner stands at its ask's words, without
    /// the `#<n>: ` the name line has (`last`).
    fn name_tasks(rows: &mut [ChatRow], tasks: &[TopicTask]) {
        for task in tasks {
            let key = card_key(task.id);
            let Some(card) = rows.iter_mut().find(|row| row.key == key) else {
                continue;
            };
            if card.kind == RowKind::Line {
                card.quote = Some(task.name());
            }
            if let Some(turn) = &card.turn {
                let own = format!("#{}: ", task.id);
                let line = turn.line.strip_prefix(&own).unwrap_or(&turn.line);
                card.last = Some(Last {
                    who: None,
                    line: line.to_string(),
                    unix_ms: turn.since_unix_ms,
                });
            }
        }
    }

    /// A task is a chip on its topic's row of the Threads list: the thread's `tasks` hold them, the
    /// owner's turn first (a task that asks or stopped), then working, then the rest newest first, and
    /// the thread stands at the most urgent one (`YourTurn`, active while any task is open). A topic
    /// that is not among the rows has no chips here (`chat::read_for` reads every topic's root).
    fn topics(rows: &mut [ChatRow], tasks: &[TopicTask]) {
        let mut by_topic: HashMap<String, Vec<&TopicTask>> = HashMap::new();
        for task in tasks.iter().filter(|task| task.word != Word::Closed) {
            by_topic
                .entry(task.topic.to_string())
                .or_default()
                .push(task);
        }
        for (topic, mut group) in by_topic {
            let Some(root) = rows.iter().position(|row| row.key == topic) else {
                continue;
            };
            let rank = |task: &TopicTask| match task.word {
                Word::YourTurn | Word::Stopped => 0,
                Word::InProgress => 1,
                _ => 2,
            };
            group.sort_by_key(|task| (rank(task), std::cmp::Reverse(task.since_unix_ms)));
            let row = &mut rows[root];
            let open = group.iter().any(|task| rank(task) < 2);
            if rank(group[0]) == 0 {
                row.thread_state = Some(ThreadState::YourTurn);
            } else if open && row.thread_state != Some(ThreadState::YourTurn) {
                row.thread_state = Some(ThreadState::LeadWorking);
            }
            // ^ A thread with tasks and no replies is listed too.
            row.thread_state.get_or_insert(ThreadState::Done);
            row.opens = Some(Opens::pick(
                row.thread_state == Some(ThreadState::YourTurn),
                false,
            ));
            if open {
                row.life = Some(ThreadLife::Active);
            } else {
                row.life.get_or_insert(ThreadLife::Quiet);
            }
            row.tasks = group
                .iter()
                .map(|task| TaskChip {
                    id: task.id,
                    title: task.title.clone(),
                    word: task.word,
                })
                .collect();
        }
    }

    /// What is open in a chat now, placed, for a view that holds the rows of earlier reads and
    /// replaces this with each read: the rows to lay over its own (a task's card, an ask in its
    /// thread, a thread that asks) and the Threads list. `rows`: the chat's
    /// newest window, arranged (`arrange`). A mark has the
    /// `kind` it is drawn as (`Need`, `Ask`). A task's card carries its `task` and its topic as
    /// `thread`: the view puts it in place of the task's one line, whatever read holds it.
    pub fn open_now(rows: Vec<ChatRow>) -> (Vec<ChatRow>, Vec<ChatRow>) {
        let threads = listed(&rows).into_iter().cloned().collect();
        let marks: Vec<ChatRow> = rows
            .into_iter()
            .filter(|row| {
                row.turn.is_some()
                    || row.word.is_some()
                    || row.key.starts_with(DONE_KEY)
                    || (row.thread.is_none() && row.thread_state == Some(ThreadState::YourTurn))
            })
            // ^ The list's line: on a placed row it would only draw the row again at each read. What
            // asks draws as a card (a task's card) or in its thread (an ask).
            .map(|row| ChatRow {
                last: None,
                kind: match (&row.turn, &row.thread, row.task) {
                    (Some(_), _, Some(_)) if row.kind == RowKind::Line => RowKind::Need,
                    (Some(_), Some(_), _) => RowKind::Ask,
                    _ => row.kind,
                },
                ..row
            })
            .collect();
        (marks, threads)
    }

    /// Rows follow their tasks, the one place a task's word reaches them (the read, `chat::read_for`,
    /// and the feed's, both before `arrange`): a topic is in progress while one of its tasks is, not
    /// when the lead wrote last; a task's card and a root no log entry wrote say its `#<n> <title>`
    /// unless it asks (`mark_asks` words it); a card of its topic
    /// says its title.
    pub fn follow_tasks(rows: &mut [ChatRow], words: &HashMap<u32, Word>, tasks: &[TopicTask]) {
        for row in rows.iter_mut() {
            let task = row.task.filter(|_| row.kind == RowKind::Line);
            if row.thread_state == Some(ThreadState::Done)
                && task.is_some_and(|task| words.get(&task) == Some(&Word::InProgress))
            {
                row.thread_state = Some(ThreadState::LeadWorking);
            }
            let named = tasks.iter().find(|task| row.task == Some(task.id));
            if let (Some(task), Some(unnamed), None) = (named, &row.unnamed, &row.turn) {
                row.text = format!("{}{unnamed}", task.name());
            }
        }
    }

    /// Keep only the newest post about each task (a pushed need is the task's row again).
    fn fold_tasks(rows: &mut Vec<ChatRow>) {
        let mut seen = HashSet::new();
        let mut keep: Vec<bool> = rows
            .iter()
            .rev()
            .map(|row| {
                row.post
                    .then_some(row.task)
                    .flatten()
                    .is_none_or(|task| seen.insert(task))
            })
            .collect();
        keep.reverse();
        let mut keep = keep.into_iter();
        rows.retain(|_| keep.next().unwrap_or(true));
    }

    /// Whether `row` shows in the main chat: it is in no thread, or its root is not among `shown`
    /// (the keys of the rows the chat draws). A task's root stays as the record of
    /// the task, also once it needs nothing; only the cards for the owner's turn come and go. A thread
    /// that asks shows as its root's bar, where the root is.
    pub fn in_main(row: &ChatRow, shown: &HashSet<&str>) -> bool {
        row.thread
            .as_deref()
            .is_none_or(|root| !shown.contains(root))
    }

    /// The root of the thread that `key` names: the key of a root, of a row in it, or of a task of it
    /// (its card, a row of its topic; else its chip on the root, `ChatRow::tasks`, for a task with no
    /// line in the window). Where a message written in that thread goes, and what its page shows.
    pub fn root_key<'a>(rows: &'a [ChatRow], key: &'a str) -> &'a str {
        match rows
            .iter()
            .find(|row| row.key == key)
            .and_then(|row| row.thread.as_deref())
        {
            Some(above) => root_key(rows, above),
            None => rows
                .iter()
                .find(|row| row.tasks.iter().any(|task| card_key(task.id) == key))
                .map_or(key, |root| root.key.as_str()),
        }
    }

    /// The rows of the thread that `key` names: its root's key, or the key of a row in it. The root
    /// first, then its rows in time order, a task's card among them.
    pub fn rows_of<'a>(rows: &'a [ChatRow], key: &str) -> Vec<&'a ChatRow> {
        let root = root_key(rows, key);
        let mut shown: Vec<&ChatRow> = rows
            .iter()
            .filter(|row| row.key == root || row.thread.as_deref() == Some(root))
            .collect();
        shown.sort_by_key(|row| (row.key != root, row.unix_ms));
        shown
    }

    /// What a thread's root shows under it: how many replies, and the newest one.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Bar<'a> {
        pub replies: usize,
        pub newest: &'a ChatRow,
        pub state: Option<ThreadState>,
        pub unread: bool,
    }

    /// The bar of each thread with replies, by its root's key.
    pub fn bars(rows: &[ChatRow]) -> HashMap<&str, Bar<'_>> {
        let mut bars: HashMap<&str, Bar> = HashMap::new();
        for row in rows {
            let Some(root) = row.thread.as_deref() else {
                continue;
            };
            let bar = bars.entry(root).or_insert(Bar {
                replies: 0,
                newest: row,
                state: None,
                unread: false,
            });
            bar.replies += 1;
            if row.unix_ms >= bar.newest.unix_ms {
                bar.newest = row;
            }
        }
        for row in rows {
            if let Some(bar) = bars.get_mut(row.key.as_str()) {
                (bar.state, bar.unread) = (row.thread_state, row.unread);
            }
        }
        bars
    }

    #[allow(dead_code)]
    mod feed {
        //! The activity feed: what was last said to the owner in each place of a chat (the main chat or
        //! one thread). Read from the stored chat rows alone, so nothing keeps a second copy of them; Home
        //! reads every chat's, a chat its own. ref: docs/web-client-tasks.md "Activity"
        use crate::task::chat::{ChatRow, RowKind, Speaker, Window};
        use crate::task::store::ChatDir;
        use crate::task::thread::{first_words, ThreadLife};
        use serde::Serialize;
        use std::collections::HashMap;

        /// One place's newest line.
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct Event {
            /// The thread's key; none for the main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub thread: Option<String>,
            /// The thread's first words, a task's `#n title`, else "main".
            pub title: String,
            pub who: String,
            pub line: String,
            pub unix_ms: u64,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            pub unread: bool,
        }

        /// The most places a feed holds.
        const EVENTS: usize = 30;
        pub(super) const LINE_CHARS: usize = 90;
        const TITLE_CHARS: usize = 40;

        /// The first line of `text` without its markdown marks.
        pub(super) fn plain(text: &str, chars: usize) -> String {
            first_words(&text.replace(['*', '`'], ""), chars)
        }

        /// A thread's name outside it: the first words of its root.
        pub(super) fn title_of(root: &ChatRow) -> String {
            plain(root.quote.as_deref().unwrap_or(&root.text), TITLE_CHARS)
        }

        /// The feed of a chat from its arranged rows (`thread::arrange`), the newest first: replies, posts
        /// and asks; not the owner's own messages, quiet lines or pointers to an answer elsewhere, and
        /// nothing of a past thread (`ThreadLife`).
        pub fn of_chat(rows: &[ChatRow]) -> Vec<Event> {
            let mut newest: HashMap<Option<&str>, (&ChatRow, &str)> = HashMap::new();
            for row in rows {
                let said = match &row.turn {
                    Some(turn) if row.kind == RowKind::Line => turn.line.as_str(),
                    _ if row.kind == RowKind::Message && row.author != Some(Speaker::Owner) => {
                        row.text.as_str()
                    }
                    _ => continue,
                };
                if said.trim().is_empty() || row.pointer || row.queued {
                    continue;
                }
                // ^ A thread's root that asks is in its own thread.
                let own = row.turn.is_some().then_some(row.key.as_str());
                let place = row.thread.as_deref().or(own);
                let entry = newest.entry(place).or_insert((row, said));
                if row.unix_ms >= entry.0.unix_ms {
                    *entry = (row, said);
                }
            }
            let root_of =
                |place: Option<&str>| place.and_then(|key| rows.iter().find(|row| row.key == key));
            newest.retain(|place, _| {
                root_of(*place).is_none_or(|root| root.life != Some(ThreadLife::Past))
            });
            let mut events: Vec<Event> = newest
                .into_iter()
                .map(|(place, (row, said))| {
                    let root = root_of(place);
                    let title = match place {
                        None => "main".into(),
                        Some(key) => root
                            .map(title_of)
                            .filter(|title| !title.is_empty())
                            .unwrap_or_else(|| key.to_string()),
                    };
                    Event {
                        thread: place.map(str::to_string),
                        title,
                        who: row.name.clone().unwrap_or_default(),
                        line: plain(said, LINE_CHARS),
                        unix_ms: row.unix_ms,
                        unread: root.is_some_and(|root| root.unread),
                    }
                })
                .collect();
            events.sort_by(|a, b| b.unix_ms.cmp(&a.unix_ms).then(a.thread.cmp(&b.thread)));
            events.truncate(EVENTS);
            events
        }

        /// The feed of the chat `dir` (none: the lead's, not made yet) of project `ids` (name, store id),
        /// read as its chat view reads it.
        pub fn read(
            dir: Option<&ChatDir>,
            ids: (&str, &str),
            settings: &crate::model::workspace::TaskConfig,
        ) -> anyhow::Result<Vec<Event>> {
            let mut read = crate::task::chat::read_for(dir, ids, settings, &Window::Tail, |_| {})?;
            let asked = crate::task::owner::asked(&read.approvals);
            let (now, past) = (crate::task::now_unix_ms(), settings.chats_thread_past_days);
            let rows = &mut read.page.rows;
            crate::task::thread::arrange(rows, &read.asks, &asked, &read.tasks, now, past);
            Ok(of_chat(rows))
        }
    }
}

#[allow(dead_code)]
pub mod needs {
    //! What a project needs from the owner: the one rule (`own_ask`), the one list of asks (`Ask`),
    //! the task words (`word`) and their one reading (`Attention`) behind the web's For you and Home rows, the chat rows, the TUI's
    //! items and Workspace marks, the ledger and the push. ref: docs/tasks.md "Asks"
    use super::{
        chat,
        chat_host::{pending_approvals, waiting_approvals, ApprovalLine, ChatEntry, Thread},
        chats, owner,
        status::{self, Holder},
        store::{self, ChatDir, TaskDir},
        thread, view, DeployKind, DeployRecord, TaskRecord, TaskState, WaitOn,
    };
    use crate::config::project::load_task_config;
    use crate::model::workspace::TaskConfig;
    use std::cell::OnceCell;
    use std::collections::HashMap;

    /// The word the owner reads for a task, by whose move it is; the store keeps the rest.
    /// ref: docs/tasks.md "Words"
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum Word {
        YourTurn,
        #[default]
        InProgress,
        /// Only the owner can move it on, and its lead has tried.
        Stopped,
        /// Landed, and deployed where the project has a deploy command.
        Live,
        /// Ended without landing: no list holds it.
        Closed,
    }

    impl Word {
        pub fn name(self) -> &'static str {
            match self {
                Self::YourTurn => "your_turn",
                Self::InProgress => "in_progress",
                Self::Stopped => "stopped",
                Self::Live => "live",
                Self::Closed => "closed",
            }
        }

        pub fn words(self) -> &'static str {
            match self {
                Self::YourTurn => "Your turn",
                Self::InProgress => "In progress",
                Self::Stopped => "Stopped",
                Self::Live => "Live",
                Self::Closed => "Closed",
            }
        }
    }

    /// Which landed tasks of a project are live: all of them where it has no deploy command
    /// (`tasks.deploy.command`), else those a successful deploy put live (`deploys.jsonl`).
    #[derive(Debug, Clone, Default)]
    pub struct Live(Option<Vec<DeployRecord>>);

    impl Live {
        pub fn read(project_id: &str, settings: &TaskConfig) -> Self {
            Self(settings.deploy_command.is_some().then(|| {
                let mut records = store::read_deploys(project_id).unwrap_or_default();
                records
                    .retain(|deploy| deploy.kind == DeployKind::Deploy && deploy.exit == Some(0));
                records
            }))
        }

        pub fn has(&self, record: &TaskRecord) -> bool {
            // ^ A task that changed nothing in the repository has nothing a deploy could carry.
            let Some(deploys) = self.0.as_ref().filter(|_| record.paths_total > 0) else {
                return true;
            };
            let started = |deploy: &DeployRecord| deploy.unix_ms.saturating_sub(deploy.duration_ms);
            let landed = record.state_unix_ms;
            deploys
                .iter()
                .enumerate()
                .any(|(nth, deploy)| match &deploy.live {
                    Some(live) => {
                        // ^ Landed before the oldest deploy read: its own record is out of the window.
                        live.contains(&record.id) || (nth == 0 && landed <= started(deploy))
                    }
                    // ^ A record from before `live`: a deploy that started after the land has it.
                    None => landed <= started(deploy),
                })
        }
    }

    /// The word of a task: `own` is what it asks by its record (`own_ask`), `asks` what the project
    /// asks (its approvals, questions and looks count too).
    pub fn word(record: &TaskRecord, own: Option<AskKind>, asks: &[Ask], live: &Live) -> Word {
        let of_task = asks.iter().filter(|ask| ask.task == Some(record.id));
        let mut stopped = false;
        for kind in own.into_iter().chain(of_task.map(|ask| ask.kind)) {
            if kind != AskKind::Stopped {
                return Word::YourTurn;
            }
            stopped = true;
        }
        match record.state {
            _ if stopped => Word::Stopped,
            TaskState::Closed => Word::Closed,
            TaskState::Landed if live.has(record) => Word::Live,
            _ => Word::InProgress,
        }
    }

    /// What the owner does about an ask, the most urgent first.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum AskKind {
        /// Answer it.
        #[default]
        Question,
        /// Free the disk or sign in again; the task then goes on by itself.
        Fix,
        /// Say what a stopped task does: try again or close.
        Stopped,
        /// Approve or deny.
        Approval,
        /// Land a ready task, or close one that changed nothing.
        Land,
        /// Look at what a task showed and answer in words.
        Look,
    }

    impl AskKind {
        pub fn name(self) -> &'static str {
            match self {
                Self::Question => "question",
                Self::Fix => "fix",
                Self::Stopped => "stopped",
                Self::Approval => "approval",
                Self::Land => "land",
                Self::Look => "look",
            }
        }

        /// Where its buttons are drawn in its thread (`Card`): one answer for each kind, so a kind
        /// added later has to say where its ask lives.
        pub(super) fn card(self) -> Card {
            match self {
                Self::Look => Card::Look,
                Self::Approval => Card::Carrier,
                Self::Question | Self::Fix | Self::Stopped | Self::Land => Card::Reply,
            }
        }

        /// The ask of a task in a state that waits on the owner.
        fn of(state: TaskState) -> Option<Self> {
            match state {
                TaskState::Waiting => Some(Self::Question),
                TaskState::Failed => Some(Self::Stopped),
                TaskState::Ready => Some(Self::Land),
                _ => None,
            }
        }
    }

    /// Where an ask is drawn in its thread (`thread::mark_asks`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Card {
        /// A look is a row of its thread already.
        Look,
        /// The row that carries the approval; else a row made for the ask.
        Carrier,
        /// The lead's reply that asks (`Ask::ask`); else a row made for the ask.
        Reply,
    }

    /// A button wsx puts on an ask's bubble; the choices the ask itself ends with are its `options`.
    /// Serialized with its words (`label`, and `doing` while it runs): web and TUI draw them as they
    /// are, so a button says the same everywhere.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(
        feature = "ts",
        ts(type = "{ press: string, label: string, doing: string }")
    )]
    pub enum Press {
        Deny,
        Approve,
        Dismiss,
        /// Put the ready change into the default branch.
        Land,
        /// The task changed nothing: end it.
        Close,
        /// A pull request task's end: it is merged on the remote, and this ends the task here.
        Merged,
    }

    impl Press {
        /// The key the web sends back as the action.
        fn press(self) -> &'static str {
            match self {
                Self::Deny => "deny",
                Self::Approve => "approve",
                Self::Dismiss => "dismiss",
                Self::Land => "land",
                Self::Close => "close",
                Self::Merged => "merged",
            }
        }

        /// What the button says: what it does, in plain words.
        pub fn label(self) -> &'static str {
            match self {
                Self::Deny => "Deny",
                Self::Approve => "Approve",
                Self::Dismiss => "Dismiss",
                Self::Land => "Put into main",
                Self::Close => "Close: it changed nothing",
                Self::Merged => "I merged it: end the task",
            }
        }

        /// `label`, with the task it is for named by its number: "Put #718 into main". A client
        /// that shows one press for one chosen task says this.
        pub fn label_for(self, task: u32) -> String {
            match self {
                Self::Land => format!("Put #{task} into main"),
                Self::Close => format!("Close #{task}: it changed nothing"),
                Self::Merged => format!("I merged #{task}: end the task"),
                Self::Deny | Self::Approve | Self::Dismiss => self.label().to_string(),
            }
        }

        /// What it says while the host runs it.
        pub fn doing(self) -> &'static str {
            match self {
                Self::Deny => "Denying…",
                Self::Approve => "Approving…",
                Self::Dismiss => "Dismissing…",
                Self::Land => "Putting into main…",
                Self::Close => "Closing…",
                Self::Merged => "Ending…",
            }
        }
    }

    impl serde::Serialize for Press {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeStruct;
            let mut press = serializer.serialize_struct("Press", 3)?;
            press.serialize_field("press", self.press())?;
            press.serialize_field("label", self.label())?;
            press.serialize_field("doing", self.doing())?;
            press.end()
        }
    }

    impl AskKind {
        /// The one table of what each kind offers where it is answered, read by the web and the TUI.
        /// No default arm: a new kind does not compile until it says. `closes`: the task changed
        /// nothing; `of_task`: the question is a task's own.
        pub fn buttons(self, (closes, merges): (bool, bool), of_task: bool) -> &'static [Press] {
            match self {
                Self::Approval => &[Press::Deny, Press::Approve],
                // ^ A task's question stands until its task goes on: only another one can be dropped.
                Self::Question if !of_task => &[Press::Dismiss],
                Self::Question => &[],
                Self::Land if closes => &[Press::Close],
                Self::Land if merges => &[Press::Merged],
                Self::Land => &[Press::Land],
                // ^ Its choices are its `options`.
                Self::Stopped => &[],
                // ^ The owner frees the disk or signs in; the task then goes on by itself.
                Self::Fix => &[],
                // ^ The owner answers a look in words.
                Self::Look => &[],
            }
        }
    }

    /// The one rule for what a task asks by its own record: an open task needs the owner when it
    /// waits on the owner (`status::waits_on`), on disk or on a failed sign-in, which nobody else can
    /// act on. Every count, list, band and push of a task reads this. ref: docs/tasks.md "Status"
    pub fn own_ask(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Option<AskKind> {
        // ^ Ended, or the owner works on it by hand.
        if !record.state.is_open() || record.waits_on(WaitOn::Hand) {
            return None;
        }
        match status::waits_on(dir, record, land_auto).map(|on| on.kind) {
            Some(Holder::Owner) => match status::lead_ask(record) {
                // ^ The lead's question is a question, whatever stopped the task; a ready one's
                // keeps its own button (`AskKind::buttons`).
                Some(_) if record.state != TaskState::Ready => Some(AskKind::Question),
                None if status::stopped(dir, record) => Some(AskKind::Stopped),
                _ => AskKind::of(record.state),
            },
            // ^ Only the owner can free the disk or sign an account in again. A usage limit ends by
            // itself.
            Some(Holder::Disk) => Some(AskKind::Fix),
            Some(Holder::Limit) if sign_in_asks_owner(record).is_some() => Some(AskKind::Fix),
            _ => None,
        }
    }

    /// Whether what a task asks is news for a push: an answer, or what only the owner can fix. Not
    /// a ready task (the page shows it) or a stopped one (the reminder reaches it).
    pub fn pushes(own: Option<AskKind>) -> bool {
        matches!(own, Some(AskKind::Question | AskKind::Fix))
    }

    /// When the failed sign-in of a task's account began, once it asks the owner: one failure from
    /// the first try to the success, so a reader pushes it once (`pushes`). ref: docs/tasks.md "Agents"
    pub fn sign_in_asks_owner(record: &TaskRecord) -> Option<u64> {
        store::sign_in_asks_owner(&store::account(&record.adapter, &record.model))
    }

    /// One thing that waits for the owner. Derived at each read; nothing stores it. An ask always
    /// says what the owner does: a line, and for all but a look a text or an action.
    /// ref: docs/design/owner-state/README.md "The model"
    #[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Ask {
        /// The open chat that owns it (`chats::owner`).
        pub chat: String,
        pub kind: AskKind,
        pub task: Option<u32>,
        /// The key of the thread it is answered in: the task's topic, else the thread of the message
        /// that asks (`reply-<id>`).
        pub thread: String,
        /// Its row: "#598: pick 4 layout choices", an approval's action, a question's line, a look's
        /// words.
        pub line: String,
        /// The task's title; empty without one.
        pub title: String,
        /// Of a task that waits to land (`status::ReadyAsk`): what to check first, and what lands.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub check: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub lands: String,
        /// It changed nothing: its button is Close, not Land.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub close: bool,
        /// Its deliverable is a pull request: its button is Merged, which ends the task.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub merge: bool,
        pub since_unix_ms: u64,
        /// The ask whole, in markdown; empty for a look.
        pub text: String,
        /// The choices the ask ends with, each a button that sends its words.
        pub options: Vec<String>,
        /// wsx's own buttons of its kind (`AskKind::buttons`).
        pub buttons: &'static [Press],
        /// The id of the reply that asks it: it is then the ask, and an answer quotes it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ask: Option<u64>,
        /// The approval's id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub id: Option<String>,
    }

    /// The longest "what to do" of a task's first line.
    const ASK_CHARS: usize = 70;
    /// How many choices make buttons, and the longest one.
    const OPTIONS: std::ops::RangeInclusive<usize> = 2..=6;
    const OPTION_CHARS: usize = 80;

    /// The first line of `text` as "what to do": no markdown marks, no `#<n>:` of its own.
    pub(super) fn what(task: u32, text: &str) -> Option<String> {
        let line = text
            .lines()
            .map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim())
            .find(|line| !line.is_empty())?;
        let own = format!("{task}");
        let line = line
            .strip_prefix(&own)
            .and_then(|rest| rest.strip_prefix(": ").or_else(|| rest.strip_prefix(' ')))
            .unwrap_or(line);
        Some(view::clip(&line.replace(['*', '`'], ""), ASK_CHARS))
    }

    /// `text` and the choices of the list it ends with; a list that is too long, too short or has a
    /// long item is part of the words.
    fn split_options(text: &str) -> (String, Vec<String>) {
        let lines: Vec<&str> = text.trim_end().lines().collect();
        let item = |line: &str| {
            let line = line.trim_end();
            let numbered = || {
                let (n, rest) = line.split_once(". ")?;
                (!n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit())).then_some(rest)
            };
            line.strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(numbered)
                .map(|rest| rest.replace(['*', '`'], "").trim().to_string())
        };
        let mut options: Vec<String> = lines.iter().rev().map_while(|line| item(line)).collect();
        options.reverse();
        let fits = OPTIONS.contains(&options.len())
            && options
                .iter()
                .all(|option| !option.is_empty() && option.chars().count() <= OPTION_CHARS);
        if !fits {
            return (text.trim().to_string(), Vec::new());
        }
        let words = lines[..lines.len() - options.len()].join("\n");
        (words.trim().to_string(), options)
    }

    /// The choices of a stopped task: each is sent to its chat as the owner's answer.
    const STOPPED_CHOICES: [&str; 2] = ["Try again", "Close it"];

    /// What a stopped task says: why in a line, and the whole the owner reads, which ends with what
    /// its lead did. Never empty.
    fn halted(dir: &TaskDir, record: &TaskRecord, summary: &str) -> (String, String) {
        let why = match &record.waiting {
            Some(waiting) if !waiting.reason.trim().is_empty() => waiting.reason.trim().to_string(),
            _ if record.state == TaskState::Failed => "it failed".into(),
            _ => "it cannot go on".into(),
        };
        let mut read = vec![why.clone()];
        if record.state == TaskState::Failed && !summary.trim().is_empty() {
            read.push(summary.trim().to_string());
        }
        // ^ A task of the owner's own has no lead, and someone's own stop asked none to try.
        let asked = status::wakes_its_chat(dir, record);
        match asked.then(|| status::lead_tried(record)).flatten() {
            Some(words) if words.trim().is_empty() => {
                read.push("Its chat has not answered.".into())
            }
            Some(words) => read.push(format!("Its chat said: {}", words.trim())),
            None => {}
        }
        (why, read.join("\n\n"))
    }

    /// A task's own ask, `chat` still to be set.
    fn task_ask(dir: &TaskDir, record: &TaskRecord, kind: AskKind) -> Ask {
        let result = view::read_result(dir);
        let summary = result
            .as_ref()
            .and_then(|result| result["result"]["summary"].as_str())
            .unwrap_or_default();
        let waiting = record.waiting.as_ref();
        let reason = waiting.map(|waiting| waiting.reason.as_str());
        // ^ A stop the lead could not answer is asked in the lead's own words.
        let lead = status::lead_ask(record);
        let led = lead.as_ref().map(|ask| ask.text.as_str());
        // ^ A question, the lead's or the result's own, keeps its words.
        let ready = (kind == AskKind::Land && led.is_none()).then(|| {
            let outcomes = result.as_ref().map(view::check_outcomes);
            status::ready_ask(dir, record, &outcomes.unwrap_or_default())
        });
        let halted = (kind == AskKind::Stopped).then(|| halted(dir, record, summary));
        let words = match kind {
            _ if led.is_some() => what(record.id, led.unwrap_or_default()),
            AskKind::Land => ready.as_ref().map(|ready| ready.row.clone()),
            AskKind::Stopped => halted
                .as_ref()
                .and_then(|(why, _)| what(record.id, &format!("stopped: {why}"))),
            AskKind::Fix if record.waits_on(WaitOn::Limit) => {
                Some(format!("sign {} in again", record.adapter))
            }
            AskKind::Fix => Some("free disk space".into()),
            _ => what(record.id, reason.unwrap_or_default()),
        };
        let whole = led.or(reason).unwrap_or(summary);
        let (mut text, mut options) = split_options(whole);
        if let Some((_, read)) = halted {
            (text, options) = (read, STOPPED_CHOICES.map(str::to_string).to_vec());
        }
        if let Some(ready) = &ready {
            let lands = match (ready.lands.as_str(), &record.pull_request) {
                ("", _) => String::new(),
                (lands, Some(pr)) => format!("{} has {lands}.\n\n", status::pull_request_name(pr)),
                (lands, None) => format!("Lands {lands} {}.\n\n", status::target(record)),
            };
            text = format!("**{}**\n\n{lands}{text}", ready.head);
        }
        let (check, lands, close, merge) = ready.map_or_else(Default::default, |ready| {
            (ready.check, ready.lands, ready.close, ready.merge)
        });
        Ask {
            chat: String::new(),
            kind,
            task: Some(record.id),
            thread: record
                .topic
                .map(|topic| topic.to_string())
                .unwrap_or_default(),
            line: format!(
                "#{}: {}",
                record.id,
                words.unwrap_or_else(|| "answer it".into())
            ),
            title: view::readable_title(dir, record).unwrap_or_default(),
            check,
            lands,
            close,
            merge,
            since_unix_ms: lead.as_ref().map_or_else(
                || record.state_unix_ms.max(record.created_unix_ms),
                |ask| ask.unix_ms,
            ),
            text,
            options,
            // ^ Set once the ask's thread is known (`Attention::read`).
            buttons: &[],
            ask: lead.as_ref().map(|ask| ask.id),
            id: None,
        }
    }

    fn title_of(project_id: &str, task: u32) -> String {
        TaskDir::open(project_id, task)
            .ok()
            .and_then(|dir| view::readable_title(&dir, &dir.read_record().ok()?))
            .unwrap_or_default()
    }

    /// An approval's ask. One of a task is in the task's topic thread; any other in the thread of the
    /// reply that asked it, else in one of its own.
    fn approval_ask(dir: &ChatDir, line: &ApprovalLine, log: &[ChatEntry]) -> Option<Ask> {
        let ApprovalLine::Request {
            id,
            task,
            unix_ms,
            run,
            ..
        } = line
        else {
            return None;
        };
        let label = owner::approval_label(line);
        let why = run.as_ref().map_or("", |run| run.why.as_str());
        let thread = match (task, chat::asked_by(log, *unix_ms)) {
            (Some(task), _) if chat::task_topic(dir, *task).is_some() => {
                chat::task_topic(dir, *task).map_or_else(String::new, |topic| topic.to_string())
            }
            (_, Some(reply)) => thread::of_reply(log, reply),
            (_, None) => format!("approval-{id}"),
        };
        Some(Ask {
            chat: dir.chat.clone(),
            kind: AskKind::Approval,
            task: *task,
            thread,
            title: task.map_or_else(String::new, |task| title_of(&dir.project_id, task)),
            text: format!("{label}\n\n{why}").trim().to_string(),
            line: label,
            since_unix_ms: *unix_ms,
            id: Some(id.clone()),
            ..Ask::default()
        })
    }

    /// The For you list: one row for each thread that asks (and each task of it, a task being data of
    /// its topic), with its most urgent ask. `asks` in `Attention`'s order. The one place a count of "your turn" comes from.
    pub fn rows(asks: &[Ask]) -> Vec<Ask> {
        let mut rows: Vec<Ask> = Vec::new();
        for ask in asks {
            let same = |other: &Ask| {
                other.chat == ask.chat && other.thread == ask.thread && other.task == ask.task
            };
            if rows.iter().any(same) {
                continue;
            }
            rows.push(ask.clone());
        }
        rows
    }

    /// What an open chat has for the owner, as the Tasks and For you marks count it, by the one
    /// ownership rule (`chats::owner`): the tasks the chat made, its own approvals and open
    /// questions, and the looks of its tasks. ref: docs/web-client-tasks.md "Home"
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(default)]
    pub struct ChatCounts {
        pub running: usize,
        /// The Tasks tray: every open task, also one that waits, and the approved actions that run
        /// when a task lands.
        pub open: usize,
        /// The For you rows (`rows`), one per thread or task that asks.
        pub turns: usize,
        /// Of `turns`, those that wait for the owner.
        pub needs: usize,
        /// Of `turns`, the questions.
        pub asks: usize,
        /// The Threads pill's count; set by the web's overview only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub threads: Option<usize>,
    }

    impl ChatCounts {
        /// Whether anything waits for the owner.
        pub fn waits(&self) -> bool {
            self.needs > 0
        }
    }

    /// What waits for the owner and what runs in a project's open chats, read once: the asks and the
    /// counts of every chat, by the one ownership rule (`chats::owner`). Every screen reads this, so
    /// they cannot disagree. ref: docs/tasks.md "Asks"
    #[derive(Debug, Clone, Default)]
    pub struct Attention {
        /// Every ask of every open chat, the most urgent kind first, then the one that has waited
        /// longest.
        pub asks: Vec<Ask>,
        /// The counts of every open chat, by name.
        pub counts: HashMap<String, ChatCounts>,
        /// What no open chat owns (a project whose main chat is closed or unset): in the project's
        /// total, in no chat's row and in no For you row.
        pub unowned: ChatCounts,
        /// The word of every task of the project.
        pub words: HashMap<u32, Word>,
        /// Each open chat's tasks, by chat name.
        pub tasks: HashMap<String, Vec<TopicTask>>,
    }

    /// What Home shows of one project: its `Attention` and one row per open chat (`chats::open_rows`)
    /// with that attention's counts. Files only, no git and no task's result: the TUI's Home and the
    /// web's Home both read it, so they list the same chats. ref: docs/web-client-tasks.md "Home"
    pub struct Home {
        pub attention: Attention,
        pub chats: Vec<(ChatDir, chats::ChatRow)>,
    }

    impl Home {
        pub fn read(project_id: &str, land_auto: bool) -> Self {
            let attention = Attention::read(project_id, land_auto);
            let chats = chats::open_rows(project_id, &attention);
            Self { attention, chats }
        }
    }

    /// A task as data of its topic thread: what the Threads list needs of one with no row in the
    /// chat's window.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TopicTask {
        pub id: u32,
        pub title: String,
        pub word: Word,
        /// When it came to its state.
        pub since_unix_ms: u64,
        /// "Landed" or "Closed": the line its thread keeps where Land or Close was.
        pub ended: Option<&'static str>,
        /// The thread it belongs to (`TaskRecord::topic`): a task not filed in one is no thread data.
        pub topic: Thread,
    }

    impl TopicTask {
        /// What it is called in its topic: `#<n> <title>`.
        pub(super) fn name(&self) -> String {
            let name = format!("#{} {}", self.id, self.title);
            name.trim_end().to_string()
        }
    }

    /// The tasks with a pending approval of their own: such a task asks through the approval, with
    /// Approve and Deny, and not a second time.
    fn approving(approvals: &[ApprovalLine]) -> Vec<u32> {
        pending_approvals(approvals)
            .into_iter()
            .filter_map(|line| match line {
                ApprovalLine::Request { task, .. } => *task,
                _ => None,
            })
            .collect()
    }

    impl Attention {
        pub fn read(project_id: &str, land_auto: bool) -> Self {
            let mut attention = Self::default();
            let dirs = chats::open_chats(project_id);
            let open = chats::open_names();
            let main = store::main_chat(project_id);
            let approvals = store::read_approvals(project_id).unwrap_or_default();
            let approving = approving(&approvals);
            // ^ The lead's questions that are a task's ask: not an ask of their own.
            let mut told: Vec<(String, u64)> = Vec::new();
            // ^ Each task and what it asks by its record: its word needs the project's other asks too.
            let mut tasks: Vec<(TaskRecord, Option<AskKind>)> = Vec::new();
            for (dir, record) in view::project_tasks(project_id).unwrap_or_default() {
                let Ok(record) = record else { continue };
                // ^ A task no open chat owns is nobody's ask, but the project's marks count it.
                let owner = chats::owner(record.owner_chat(), &open, main.as_deref())
                    .filter(|owner| dirs.iter().any(|dir| dir.chat == *owner));
                let own = own_ask(&dir, &record, land_auto);
                tasks.push((record.clone(), own));
                // ^ The word is set once every ask is known.
                if let (Some(owner), Some(topic)) = (owner, record.topic) {
                    let thread = TopicTask {
                        id: record.id,
                        title: view::readable_title(&dir, &record).unwrap_or_default(),
                        word: Word::default(),
                        since_unix_ms: record.state_unix_ms,
                        ended: match record.state {
                            TaskState::Landed => Some("Landed"),
                            TaskState::Closed => Some("Closed"),
                            _ => None,
                        },
                        topic,
                    };
                    let own = attention.tasks.entry(owner.to_string()).or_default();
                    own.push(thread);
                }
                if !record.state.is_open() {
                    continue;
                }
                let counts = match owner {
                    Some(owner) => attention.counts.entry(owner.to_string()).or_default(),
                    None => &mut attention.unowned,
                };
                counts.open += 1;
                counts.running += usize::from(own.is_none());
                let Some(kind) = own else { continue };
                // ^ A task no chat owns, or not filed in a topic yet, is counted but asks nowhere.
                let (Some(owner), Some(_)) = (owner, record.topic) else {
                    counts.needs += usize::from(!approving.contains(&record.id));
                    continue;
                };
                told.extend(status::lead_ask(&record).map(|ask| (owner.to_string(), ask.id)));
                if !approving.contains(&record.id) {
                    attention.asks.push(Ask {
                        chat: owner.to_string(),
                        ..task_ask(&dir, &record, kind)
                    });
                }
            }
            let now = super::now_unix_ms();
            let requests = |lines: Vec<&ApprovalLine>| {
                lines
                    .into_iter()
                    .filter(|line| matches!(line, ApprovalLine::Request { .. }))
                    .count()
            };
            let (mut owned_pending, mut owned_waiting) = (0, 0);
            for dir in &dirs {
                let viewer = chats::Viewer::named(&dir.chat, open.clone(), main.as_deref());
                let own = chats::approvals_of(approvals.clone(), &viewer);
                owned_pending += requests(pending_approvals(&own));
                owned_waiting += requests(waiting_approvals(&own));
                // ^ The tail of the log: read once for each open chat, for an ask whose thread the log decides
                // and for the looks that wait (`thread::waiting_looks`).
                let log = OnceCell::new();
                let log = || {
                    log.get_or_init(|| {
                        chat::read_chat(dir, &chat::Window::Tail).unwrap_or_default()
                    })
                };
                for line in pending_approvals(&own) {
                    attention.asks.extend(approval_ask(dir, line, log()));
                }
                let mut asked = chat::asking(dir, now).unwrap_or_default();
                asked.retain(|ask| !told.contains(&(dir.chat.clone(), ask.id)));
                for ask in asked {
                    let thread = ask.thread.unwrap_or(Thread::Reply(ask.id));
                    attention.asks.push(Ask {
                        chat: dir.chat.clone(),
                        thread: thread.to_string(),
                        text: ask.text.trim().to_string(),
                        line: ask.quote,
                        since_unix_ms: ask.unix_ms,
                        ask: Some(ask.id),
                        ..Ask::default()
                    });
                }
                // ^ A look waits while its task is open: a task that ended asks nothing.
                let topic_of = |task: u32| {
                    tasks
                        .iter()
                        .find(|(record, _)| record.id == task)
                        .and_then(|(record, _)| record.topic)
                };
                for look in thread::waiting_looks(log(), topic_of) {
                    if !tasks
                        .iter()
                        .any(|(record, _)| record.id == look.task && record.state.is_open())
                    {
                        continue;
                    }
                    let Some(topic) = topic_of(look.task) else {
                        continue;
                    };
                    attention.asks.push(Ask {
                        chat: dir.chat.clone(),
                        kind: AskKind::Look,
                        task: Some(look.task),
                        thread: topic.to_string(),
                        title: title_of(project_id, look.task),
                        line: format!(
                            "#{}: {}",
                            look.task,
                            what(look.task, &look.say).unwrap_or_default()
                        ),
                        since_unix_ms: look.unix_ms,
                        ..Ask::default()
                    });
                }
                let counts = attention.counts.entry(dir.chat.clone()).or_default();
                // ^ The approved actions run when their task lands: a running item of the chat.
                let waiting = requests(waiting_approvals(&own));
                counts.running += waiting;
                counts.open += waiting;
            }
            attention
                .asks
                .sort_by_key(|ask| (ask.kind, ask.since_unix_ms));
            for row in rows(&attention.asks) {
                let counts = attention.counts.entry(row.chat).or_default();
                counts.turns += 1;
                counts.needs += 1;
                counts.asks += usize::from(row.kind == AskKind::Question);
            }
            // ^ What no open chat owns still counts in the project's marks.
            let loose = requests(pending_approvals(&approvals)).saturating_sub(owned_pending);
            let waiting = requests(waiting_approvals(&approvals)).saturating_sub(owned_waiting);
            attention.unowned.needs += loose;
            attention.unowned.running += waiting;
            attention.unowned.open += waiting;
            for ask in &mut attention.asks {
                ask.buttons = ask.kind.buttons((ask.close, ask.merge), ask.task.is_some());
            }
            let settings = tasks
                .first()
                .map(|(record, _)| load_task_config(&record.project_path).unwrap_or_default());
            let live =
                settings.map_or_else(Live::default, |settings| Live::read(project_id, &settings));
            attention.words = tasks
                .iter()
                .map(|(record, own)| (record.id, word(record, *own, &attention.asks, &live)))
                .collect();
            for thread in attention.tasks.values_mut().flatten() {
                thread.word = attention.words.get(&thread.id).copied().unwrap_or_default();
            }
            attention
        }

        /// The asks of one chat.
        pub fn of(&self, chat: &str) -> Vec<Ask> {
            let own = self.asks.iter().filter(|ask| ask.chat == chat);
            own.cloned().collect()
        }

        /// The counts of all the project's open chats and what none owns, together: the Workspace
        /// row's marks.
        pub fn total(&self) -> ChatCounts {
            self.counts
                .values()
                .chain([&self.unowned])
                .fold(ChatCounts::default(), |all, own| ChatCounts {
                    running: all.running + own.running,
                    open: all.open + own.open,
                    turns: all.turns + own.turns,
                    needs: all.needs + own.needs,
                    asks: all.asks + own.asks,
                    threads: None,
                })
        }
    }
}

#[allow(dead_code)]
pub mod status {
    //! A task's status in words: a short label for a row or a pill, and a sentence that says what
    //! the task waits for, why, how long, and what comes next. The web client, the TUI, `wsx task`
    //! and the lead's events all show these words; none makes its own. Decisions never read
    //! them: they test the record. ref: docs/tasks.md "Status"

    use super::chat_host::ApprovalLine;
    use super::needs::what;
    use super::store::TaskDir;
    use super::view::{check_outcomes, clip, read_result, readable_title, resolving_conflict};
    use super::{
        AfterKind, LogEvent, PullRequest, ReviewVerdict, TaskRecord, TaskState, WaitOn, Waiting,
    };
    use crate::config::project::load_task_config;
    use serde::Serialize;
    use serde_json::Value;

    const FACT_CHARS: usize = 240;
    /// The reason the host gives a stop the owner asked for. ref: crates/wsx/src/task/host.rs `stop`
    pub const STOPPED_BY_REQUEST: &str = "stopped by request";

    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Status {
        /// Which row of the table in docs/tasks.md "Status" matched: "check_slot", "review",
        /// "owner". A client picks its tone or icon by it, never by the words.
        pub kind: &'static str,
        /// "Waiting for the check slot", "Ready: check 2 things, then put it into main".
        pub label: String,
        /// The label, how long, the facts and what comes next: "Waiting for the scenario test
        /// slot for 4 min: #233 runs its scenario tests now, 2 more tasks ahead. Its scenario
        /// tests start when the slot is free."
        pub sentence: String,
        /// When the wait the sentence counts began: a page that shows the sentence reads it again
        /// as minutes pass.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub since_unix_ms: Option<u64>,
        /// What an open task that waits for another task (`wsx task after`) adds to its row, in few
        /// words (`kind_words`): "its checks fail".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub wait: Option<String>,
        /// The open tasks that wait for this one (`Facts::waiters`); the sentence names them too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub waited_by: Vec<Waiter>,
        /// Who the open task waits on now (`waits_on`); none for a landed or closed one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub waits_on: Option<WaitsOn>,
        /// Where the label and the time end in `sentence`, and the facts `words` put after them.
        #[serde(skip)]
        head_len: usize,
        #[serde(skip)]
        facts: String,
    }

    impl Status {
        /// The sentence after the label and the time, for a page that shows the label and the age
        /// itself: the facts, then what comes next, and the notes added after them.
        pub fn rest(&self) -> String {
            let tail = self.sentence[self.head_len..].trim_start_matches([':', '.']);
            // ^ A question to the owner is shown on its own line, so the rest starts after it.
            let tail = if self.asks() {
                tail.trim_start()
                    .strip_prefix(clip(&self.facts, FACT_CHARS).as_str())
                    .unwrap_or(tail)
            } else {
                tail
            };
            upper_first(tail.trim_start_matches('.').trim_start())
        }

        /// The question a task that waits for the owner's answer, or for an approval, asks (`rest` leaves it out).
        pub fn ask(&self) -> Option<String> {
            (self.asks() && !self.facts.is_empty()).then(|| upper_first(&self.facts))
        }

        fn asks(&self) -> bool {
            matches!(self.kind, "owner" | "approval")
        }
    }

    fn upper_first(text: &str) -> String {
        let mut chars = text.chars();
        chars.next().map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        })
    }

    /// Who holds an open task now: whose deed, or which resource, it waits on.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum Holder {
        Owner,
        /// The lead of the chat that owns it, woken to answer it (`wakes_its_chat`).
        Lead,
        /// The review job of a ready task runs (docs/tasks.md "Review").
        Review,
        /// Another task's landing (`after`): `WaitsOn::task` names it.
        Task,
        /// Its own host: the worker's turn runs.
        Host,
        /// Its checks or its own check-run run now.
        Check,
        /// Its checks or its own check-run wait in a queue for the machine's slot.
        /// `WaitsOn::since_unix_ms` is when it began to wait.
        Queue,
        Limit,
        Disk,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct WaitsOn {
        pub kind: Holder,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub task: Option<u32>,
        pub since_unix_ms: u64,
    }

    /// The one rule of who an open task waits on, read from its `state`, `waiting`, `hold` and
    /// `after`; none for a landed or closed task. A ready task waits for its review job while the
    /// project lands by itself (`land_auto`, `tasks.land.auto`), checks prove it and no review of
    /// this revision has ended (`under_review`); a held one and a stopped landing wait on the owner,
    /// a wait on its check-run is the check's. A stop its chat is woken to answer (`wakes_its_chat`:
    /// blocked, an orphan, an interrupted turn, a plan, a failure, a result that asks, nothing to
    /// land) waits on that chat's lead until the lead has tried (`lead_tried`) or asks the owner
    /// about it (`lead_ask`). One parked on another task (`after`) waits on that task, unless the
    /// lead asks. ref: docs/tasks.md "Status", "Landing", "Review"
    pub fn waits_on(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Option<WaitsOn> {
        let entered = entered(record);
        let on = |kind| WaitsOn {
            kind,
            task: None,
            since_unix_ms: entered,
        };
        let after = || {
            record.after.as_ref().map(|after| WaitsOn {
                kind: Holder::Task,
                task: Some(after.task),
                since_unix_ms: after.since_unix_ms,
            })
        };
        let asked = || {
            lead_ask(record).map(|ask| WaitsOn {
                kind: Holder::Owner,
                task: None,
                since_unix_ms: ask.unix_ms,
            })
        };
        let answerer = || {
            asked().unwrap_or_else(|| {
                let leads = lead_chat(record).is_some()
                    && wakes_its_chat(dir, record)
                    && lead_tried(record).is_none();
                on(if leads { Holder::Lead } else { Holder::Owner })
            })
        };
        Some(
            match (record.state, record.waiting.as_ref().map(|w| w.on)) {
                (TaskState::Landed | TaskState::Closed, _) => return None,
                (TaskState::Checking, _) | (_, Some(WaitOn::CheckSlot)) => {
                    match queued_since(dir, record, entered) {
                        Some(since_unix_ms) => WaitsOn {
                            kind: Holder::Queue,
                            task: None,
                            since_unix_ms,
                        },
                        None => on(Holder::Check),
                    }
                }
                (_, Some(WaitOn::CheckRun)) => on(Holder::Check),
                (_, Some(WaitOn::Disk)) => on(Holder::Disk),
                (_, Some(WaitOn::Load)) => on(Holder::Queue),
                (_, Some(WaitOn::Limit)) => on(Holder::Limit),
                (_, Some(WaitOn::Hand | WaitOn::LandStopped)) => on(Holder::Owner),
                (_, Some(WaitOn::Plan)) => asked().or_else(after).unwrap_or_else(answerer),
                (_, Some(WaitOn::Owner)) if owner_waits_after(dir, record) => {
                    asked().or_else(after).unwrap_or(on(Holder::Owner))
                }
                (_, Some(WaitOn::Owner)) => answerer(),
                (TaskState::Ready, None) if record.hold.is_some() => on(Holder::Owner),
                (TaskState::Ready, None) if record.after.is_some() => {
                    asked().or_else(after).unwrap_or(on(Holder::Owner))
                }
                (TaskState::Ready, None) => match under_review(dir, record, land_auto) {
                    true => on(Holder::Review),
                    false => answerer(),
                },
                (TaskState::Failed, None) => answerer(),
                (TaskState::Working | TaskState::Waiting, None) => on(Holder::Host),
            },
        )
    }

    /// When the task entered its state; its creation in a record from before that field.
    fn entered(record: &TaskRecord) -> u64 {
        record.state_unix_ms.max(record.created_unix_ms)
    }

    /// The open chat whose lead answers for the task (`chats::owner`), none when no chat is open.
    fn lead_chat(record: &TaskRecord) -> Option<super::store::ChatDir> {
        let main = super::store::main_chat(&record.project_id);
        let open = super::chats::open_names();
        let chat = super::chats::owner(record.owner_chat(), &open, main.as_deref())?;
        super::store::ChatDir::existing(chat).ok()?
    }

    /// How far back a chat log is read for what its lead did about a stop: a task that waits longer
    /// reads as one whose lead has not answered, and the log is not read whole at each look.
    const STOP_READ_MS: u64 = 30 * 24 * 3_600_000;

    fn since_stop(since: u64) -> u64 {
        since.max(super::now_unix_ms().saturating_sub(STOP_READ_MS))
    }

    /// The open question to the owner by that lead that answers an event of this task and names it
    /// alone (`chat::lead_asked`), asked since the task stopped. Older than a chat question may be: it
    /// asks while the task stays so, up to `STOP_READ_MS`.
    pub fn lead_ask(record: &TaskRecord) -> Option<super::chat::OpenAsk> {
        super::chat::lead_asked(
            &lead_chat(record)?,
            record.id,
            since_stop(record.state_unix_ms),
        )
        .ok()?
    }

    /// The lead's try at the task's stop: the words of its reply to an event of this task since the
    /// task entered its state, empty when it had `tasks.ownerReminder.firstHours` and gave none (a
    /// usage limit, a closed laptop). None while it may still try.
    /// ref: docs/design/owner-state/README.md "Who holds a stop"
    pub fn lead_tried(record: &TaskRecord) -> Option<String> {
        let since = entered(record);
        let chat = lead_chat(record)?;
        if let Ok(Some(words)) = super::chat::lead_replied(&chat, record.id, since_stop(since)) {
            return Some(words);
        }
        let hours = load_task_config(&record.project_path)
            .unwrap_or_default()
            .owner_reminder
            .first_hours;
        let waited = super::now_unix_ms().saturating_sub(since);
        (waited >= hours.saturating_mul(3_600_000)).then(String::new)
    }

    /// Whether the owner's move on a task that waits on the owner and has no question is `Stopped`:
    /// its checks failed, someone stopped it, or its lead tried a stop and asks nothing. A task
    /// whose worker stopped to ask (`blocked`) keeps the worker's question and its choices, whoever
    /// made it and whatever its lead did.
    pub fn stopped(dir: &TaskDir, record: &TaskRecord) -> bool {
        match (record.state, record.waiting.as_ref().map(|w| w.on)) {
            (TaskState::Failed, _) => true,
            (TaskState::Waiting, Some(WaitOn::Owner))
                if stop_reason(dir).as_deref() == Some(STOPPED_BY_REQUEST) =>
            {
                true
            }
            (TaskState::Waiting, Some(WaitOn::Owner | WaitOn::Plan)) => {
                wakes_its_chat(dir, record)
                    && lead_chat(record).is_some()
                    && !matches!(turn_end(dir), Some(TurnEnd::Blocked))
            }
            _ => false,
        }
    }

    /// Whether the task's project lands by itself (`tasks.land.auto`); an unreadable config does
    /// not. ref: docs/tasks.md "Landing"
    pub fn land_auto(record: &TaskRecord) -> bool {
        // ^ A pull request is merged on the remote by the owner: nothing lands by itself.
        record.pull_request.is_none()
            && load_task_config(&record.project_path).is_ok_and(|settings| settings.land_auto)
    }

    /// Whether a ready task is the review job's: the project lands by itself, it changed the
    /// repository, checks prove it, nothing holds it, and no review of this revision has ended. The host starts the job
    /// on these same terms (host.rs `start_review`). ref: docs/tasks.md "Review"
    pub fn under_review(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> bool {
        land_auto
            && record.state == TaskState::Ready
            && record.waiting.is_none()
            && record.hold.is_none()
            && record.after.is_none()
            && !record.nothing_to_land()
            && !record.checks.is_empty()
            && last_review(dir, record.revision).is_none()
    }

    /// The review that ended on `revision`, if any: its verdict and findings.
    fn last_review(dir: &TaskDir, revision: u32) -> Option<(ReviewVerdict, Vec<String>)> {
        dir.last_event(|event| match event {
            LogEvent::Review {
                revision: of,
                verdict,
                findings,
                ..
            } if *of == revision => Some((*verdict, findings.clone())),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// When the task's checks began to wait for the check slot (`waiting` on `check_slot`, since
    /// its `check_queued`), or none while they run. The one place that tells a queued check from a
    /// running one. ref: docs/tasks.md "Status"
    fn queued_since(dir: &TaskDir, record: &TaskRecord, entered: u64) -> Option<u64> {
        record
            .waits_on(WaitOn::CheckSlot)
            .then(|| slot_since(dir, entered))
    }

    /// An open task that waits for another task to land, and why.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Waiter {
        pub task: u32,
        pub because: AfterKind,
    }

    /// The open tasks of `records` that wait for task `id`, by number.
    pub fn waiters<'a>(records: impl IntoIterator<Item = &'a TaskRecord>, id: u32) -> Vec<Waiter> {
        let mut found: Vec<Waiter> = records
            .into_iter()
            .filter(|record| record.state.is_open())
            .filter_map(|record| {
                let after = record.after.as_ref().filter(|after| after.task == id)?;
                Some(Waiter {
                    task: record.id,
                    because: after.because,
                })
            })
            .collect();
        found.sort_by_key(|waiter| waiter.task);
        found
    }

    /// Why a task waits for `other`, as a phrase: "its checks fail on main until #283 lands".
    fn because_phrase(kind: AfterKind, other: u32) -> String {
        match kind {
            AfterKind::Needs => format!("it builds on #{other}'s change"),
            AfterKind::Files => {
                format!("it changes the same files as #{other}, so it lands after it")
            }
            AfterKind::Check => format!("its checks fail on main until #{other} lands"),
        }
    }

    /// `because_phrase` as a sentence: "Its checks fail on main until #283 lands."
    fn because_sentence(kind: AfterKind, other: u32) -> String {
        let phrase = because_phrase(kind, other);
        let mut chars = phrase.chars();
        let first = chars.next().map(|c| c.to_uppercase().to_string());
        format!("{}{}.", first.unwrap_or_default(), chars.as_str())
    }

    /// The reason of a wait in few words, for a row and for "Waited for by #279 (same files)".
    pub fn kind_words(kind: AfterKind) -> &'static str {
        match kind {
            AfterKind::Needs => "builds on it",
            AfterKind::Files => "same files",
            AfterKind::Check => "its checks fail",
        }
    }

    /// "Waited for by #279, #282."; the kinds follow each number when they differ.
    fn waited_by_sentence(waiters: &[Waiter]) -> String {
        let differ = waiters
            .iter()
            .any(|waiter| waiter.because != waiters[0].because);
        let list: Vec<String> = waiters
            .iter()
            .map(|waiter| match differ {
                true => format!("#{} ({})", waiter.task, kind_words(waiter.because)),
                false => format!("#{}", waiter.task),
            })
            .collect();
        format!("Waited for by {}.", list.join(", "))
    }

    /// What a caller knows beyond the task's own files.
    #[derive(Default)]
    pub struct Facts<'a> {
        /// The project's pending approval requests (`chat_host::pending_approvals`).
        pub approvals: &'a [&'a ApprovalLine],
        /// `stall::stuck`: it asks the task host, so only a view of one task passes it.
        pub stuck: Option<&'a str>,
        /// For a landed task: whether the project's last deploy has it. None when the project
        /// does not deploy or the caller does not know.
        pub deployed: Option<bool>,
        /// `waiters` of the project's tasks; none when the caller has no list of them.
        pub waiters: &'a [Waiter],
    }

    /// The status of one task now.
    pub fn status(dir: &TaskDir, record: &TaskRecord, facts: &Facts, now_ms: u64) -> Status {
        status_with_result(dir, record, facts, None, now_ms)
    }

    /// `status` for a caller that has read `result.json` already: `Some(&None)` is a task
    /// without one, `None` lets the status read it when it needs it.
    pub fn status_with_result(
        dir: &TaskDir,
        record: &TaskRecord,
        facts: &Facts,
        result: Option<&Option<Value>>,
        now_ms: u64,
    ) -> Status {
        let land_auto = record.state == TaskState::Ready && land_auto(record);
        let waits_on = waits_on(dir, record, land_auto);
        let mut status = status_of(dir, record, facts, result, waits_on, now_ms);
        status.waits_on = waits_on;
        if let (Some(after), true) = (&record.after, record.state.is_open()) {
            // ^ A ready row already says "Waiting for #m to land"; the reason is what it adds.
            status.wait = Some(
                match record.state == TaskState::Ready || status.kind == "after" {
                    true => kind_words(after.because).to_string(),
                    false => format!(
                        "then waits for #{}: {}",
                        after.task,
                        kind_words(after.because)
                    ),
                },
            );
        }
        if !facts.waiters.is_empty() && record.state.is_open() {
            status.sentence.push(' ');
            status.sentence.push_str(&waited_by_sentence(facts.waiters));
            status.waited_by = facts.waiters.to_vec();
        }
        status
    }

    /// What wsx ran on the task's latest revision: the caller's read of `result.json`, else a read.
    fn outcomes(dir: &TaskDir, result: Option<&Option<Value>>) -> Vec<(String, &'static str)> {
        match result {
            Some(read) => read.as_ref().map(check_outcomes),
            None => read_result(dir).map(|read| check_outcomes(&read)),
        }
        .unwrap_or_default()
    }

    fn status_of(
        dir: &TaskDir,
        record: &TaskRecord,
        facts: &Facts,
        result: Option<&Option<Value>>,
        waits_on: Option<WaitsOn>,
        now_ms: u64,
    ) -> Status {
        let entered = entered(record);
        let main = &record.default_branch;
        let approval = facts.approvals.iter().find_map(|line| match line {
            ApprovalLine::Request {
                task: Some(task),
                unix_ms,
                ..
            } if *task == record.id => Some((super::owner::approval_label(line), *unix_ms)),
            _ => None,
        });
        if let (Some((label, asked)), true) = (approval, record.state.is_open()) {
            return words(
                "approval",
                "Waiting for your approval",
                Some(asked),
                &format!("its chat asks: {label}"),
                "It goes on when you approve or deny it.",
                now_ms,
            );
        }
        if let (Some(why), true) = (facts.stuck, record.state.is_open()) {
            return words(
                "stuck",
                "Stuck",
                None,
                why,
                "Its chat hears of the stall and decides what to do.",
                now_ms,
            );
        }
        let lead = waits_on.is_some_and(|on| on.kind == Holder::Lead);
        let tried = waits_on.is_some_and(|on| on.kind == Holder::Owner)
            && record.state.is_open()
            && stopped(dir, record)
            && lead_ask(record).is_none();
        let mut status = match (record.state, record.waiting.as_ref()) {
            (TaskState::Failed, _) if lead => words(
                "lead",
                "Waiting for its chat",
                Some(entered),
                "it failed",
                "Its chat answers it, or asks you.",
                now_ms,
            ),
            // ^ Someone's own stop keeps its words (`waiting_on`).
            (TaskState::Waiting, Some(waiting)) if tried && stop_reason(dir).is_none() => words(
                "stopped",
                "Stopped",
                Some(entered),
                &waiting.reason,
                "Try again or close it.",
                now_ms,
            ),
            (_, Some(waiting)) if lead => words(
                "lead",
                "Waiting for its chat",
                Some(entered),
                &waiting.reason,
                "Its chat answers it, or asks you.",
                now_ms,
            ),
            // ^ A check wait holds in any state, a stopped landing and a question also in Ready; every
            // other wait only in Waiting.
            (state, Some(waiting))
                if state == TaskState::Waiting
                    || matches!(
                        waiting.on,
                        WaitOn::CheckSlot | WaitOn::LandStopped | WaitOn::Owner
                    ) =>
            {
                waiting_on(dir, record, waiting, entered, now_ms)
            }
            (TaskState::Checking, _) => words(
                "checking",
                "Running checks",
                Some(entered),
                &format!(
                    "{} of r{} run now",
                    count(record.checks.len(), "check"),
                    record.revision
                ),
                "When they pass it is ready; a failed check goes back to the worker.",
                now_ms,
            ),
            (TaskState::Working, _) if resolving_conflict(dir) => words(
                "conflict",
                "Resolving a conflict",
                None,
                &format!("the worker rebases it onto {main}"),
                "It lands when its checks pass.",
                now_ms,
            ),
            (TaskState::Working | TaskState::Waiting, _) => working(record, now_ms),
            (TaskState::Ready, _) => ready(dir, record, result, entered, waits_on, now_ms),
            (TaskState::Failed, _) => failed(dir, result, now_ms),
            (TaskState::Landed, _) => match delivered(dir) {
                Some(artifacts) => words(
                    "landed",
                    "Delivered",
                    None,
                    &format!(
                        "its result is outside the repository: {}",
                        artifacts.join(", ")
                    ),
                    "",
                    now_ms,
                ),
                None => words(
                    "landed",
                    "Landed",
                    None,
                    &match facts.deployed {
                        Some(false) => format!("on {main}; the last deploy does not have it yet"),
                        _ => format!("on {main}"),
                    },
                    "",
                    now_ms,
                ),
            },
            (TaskState::Closed, _) => words(
                "closed",
                "Closed",
                None,
                "it ended without landing",
                "",
                now_ms,
            ),
        };
        // ^ A hold matters once it is ready; before, the sentence says it is coming.
        if let (Some(hold), true) = (&record.hold, record.state.is_open()) {
            if record.state != TaskState::Ready {
                status.sentence.push_str(&format!(
                    " Held: {}.",
                    clip(hold.trim_end_matches('.'), FACT_CHARS)
                ));
            }
        }
        // ^ A wait for another task matters once it is ready; before, the sentence says it follows.
        if let (Some(after), true) = (&record.after, record.state.is_open()) {
            if record.state != TaskState::Ready && status.kind != "after" {
                status
                    .sentence
                    .push_str(&format!(" Then it waits for #{} to land.", after.task));
                status.sentence.push(' ');
                status
                    .sentence
                    .push_str(&because_sentence(after.because, after.task));
            }
        }
        status
    }

    /// How the task's last turn ended: stopped without the worker's answer (a stop, a host restart),
    /// or the worker's own `blocked` or result.
    enum TurnEnd {
        Stopped(String),
        Blocked,
        Orphan,
        Result,
    }

    fn turn_end(dir: &TaskDir) -> Option<TurnEnd> {
        dir.last_event(|event| match event {
            LogEvent::Stopped { reason } => Some(TurnEnd::Stopped(reason.clone())),
            LogEvent::Blocked { .. } => Some(TurnEnd::Blocked),
            LogEvent::Orphan { .. } => Some(TurnEnd::Orphan),
            LogEvent::Result { .. } => Some(TurnEnd::Result),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// Why the task stopped without the worker's answer: the reason of its last `stopped`, none when
    /// the worker answered last (blocked, or a result).
    fn stop_reason(dir: &TaskDir) -> Option<String> {
        match turn_end(dir)? {
            TurnEnd::Stopped(reason) => Some(reason),
            TurnEnd::Blocked | TurnEnd::Orphan | TurnEnd::Result => None,
        }
    }

    /// Whether the task is stopped by request and a check-run of its worker ended after the stop:
    /// nothing wakes the worker, so its event line says so. The answer joins the
    /// worker's next turn. ref: docs/tasks.md "Check-run"
    pub fn answered_after_stop(dir: &TaskDir, record: &TaskRecord) -> bool {
        record.state == TaskState::Waiting
            && record.stopped_by_request()
            && dir
                .last_event(|event| match event {
                    LogEvent::CheckRun { .. } => Some(true),
                    LogEvent::Stopped { .. } => Some(false),
                    _ => None,
                })
                .ok()
                .flatten()
                == Some(true)
    }

    /// Whether the task is parked on another (`after`): its worker is idle, or it was parked after
    /// its stop, which answers the stop. It asks nobody and wakes nobody; `waiting_on` says
    /// "Waiting for #m to land". A question asked while it already waited is a stop like any other,
    /// and so is a stop or an interrupted host.
    pub fn owner_waits_after(dir: &TaskDir, record: &TaskRecord) -> bool {
        let Some(after) = &record.after else {
            return false;
        };
        record.state == TaskState::Waiting
            && record.waits_on(WaitOn::Owner)
            && match turn_end(dir) {
                Some(TurnEnd::Stopped(_)) => false,
                Some(TurnEnd::Blocked | TurnEnd::Orphan) => after.since_unix_ms >= entered(record),
                Some(TurnEnd::Result) | None => true,
            }
    }

    /// The artifacts of a task that ended as delivered.
    pub fn delivered(dir: &TaskDir) -> Option<Vec<String>> {
        dir.last_event(|event| match event {
            LogEvent::Delivered { artifacts } => Some(artifacts.clone()),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// What the task's close dropped and kept under a ref.
    pub fn dropped(dir: &TaskDir) -> Option<super::Dropped> {
        dir.last_event(|event| match event {
            LogEvent::Closed { dropped, .. } => dropped.clone(),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// How many stops of a task its lead may answer with `add`: from the next, its event tells it
    /// to ask the owner or close the task (`stops`).
    pub const CHAT_ANSWERS: usize = 2;

    /// Whether a task's new state starts a turn of the chat that owns it: it cannot go on by itself.
    /// Its worker stopped on a need (a `blocked` result, which a done result with a `question` becomes),
    /// wrote a plan, lost its mover (`LogEvent::Orphan`) or its turn was
    /// interrupted, it failed, or it is ready with nothing to land where the project lands by itself.
    /// Every such stop, on a task a chat owns. The chat answers with `add`, closes it or asks the
    /// owner. A stop someone asked for, a wait for another task and a task of the owner's own wake
    /// nobody. A closed owner's lines go to the main chat (`chats::owner`), which then answers in its
    /// place. ref: docs/tasks.md "Chat host"
    pub fn wakes_its_chat(dir: &TaskDir, record: &TaskRecord) -> bool {
        if record.owner_chat().is_none() {
            return false;
        }
        match (record.state, record.waiting.as_ref().map(|w| w.on)) {
            (TaskState::Failed, None) => true,
            (TaskState::Ready, None) => {
                record.nothing_to_land()
                    && record.hold.is_none()
                    && record.after.is_none()
                    && land_auto(record)
            }
            (TaskState::Waiting, Some(WaitOn::Plan)) => record.after.is_none(),
            (TaskState::Waiting, Some(WaitOn::Owner)) => {
                !owner_waits_after(dir, record)
                    && match turn_end(dir) {
                        Some(TurnEnd::Blocked | TurnEnd::Orphan) => true,
                        Some(TurnEnd::Stopped(reason)) => reason != STOPPED_BY_REQUEST,
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    /// The task's stops on a need, each counted once: a `blocked` event, an orphan, a done result
    /// whose summary asks (host.rs `on_result`), also one that went on to a next step, or, under auto
    /// land, a revision with nothing to land whose result asked nothing.
    pub fn stops(dir: &TaskDir, record: &TaskRecord) -> usize {
        let auto = land_auto(record);
        let mut asked = false;
        dir.read_log()
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| match &entry.event {
                LogEvent::Blocked { .. } | LogEvent::Orphan { .. } => true,
                LogEvent::Result {
                    status, summary, ..
                } => {
                    asked = status == "done" && super::chat_host::asks_owner(summary);
                    asked
                }
                LogEvent::Revision { paths_total, .. } => {
                    !std::mem::take(&mut asked) && *paths_total == 0 && auto
                }
                _ => false,
            })
            .count()
    }

    /// The tone a chat draws a state word in (`Short::state`): the web's `data-tone` and the TUI's
    /// color. A word with none is drawn plain.
    pub fn tone(word: &str) -> Option<&'static str> {
        match word {
            "working" | "checking" => Some("working"),
            "failed" => Some("danger"),
            "landed" => Some("accent"),
            _ => None,
        }
    }

    /// A task that waits on `waiting`: the owner, its plan reviewed, the owner's hand, disk,
    /// the usage limit, a slot for its checks or a check run.
    fn waiting_on(
        dir: &TaskDir,
        record: &TaskRecord,
        waiting: &Waiting,
        entered: u64,
        now_ms: u64,
    ) -> Status {
        match waiting.on {
            WaitOn::LandStopped => words(
                "land_stopped",
                "Landing stopped",
                Some(entered),
                &waiting.reason,
                "Land it again when that is fixed.",
                now_ms,
            ),
            WaitOn::Owner => {
                match stop_reason(dir) {
                    Some(reason) if reason == STOPPED_BY_REQUEST => words(
                        "stopped",
                        "Stopped",
                        Some(entered),
                        STOPPED_BY_REQUEST,
                        "Tell its chat to resume or close it.",
                        now_ms,
                    ),
                    Some(reason) => words(
                        "interrupted",
                        "Interrupted",
                        Some(entered),
                        &reason,
                        "Its chat resumes it or tells you why not.",
                        now_ms,
                    ),
                    // ^ A worker that answered blocked or idle while its task waits for another has
                    // no question: the wait for that task is the status.
                    None if owner_waits_after(dir, record) => after_wait(record, now_ms),
                    None => words(
                        "owner",
                        "Waiting for your answer",
                        Some(entered),
                        &waiting.reason,
                        "Answer its chat; the worker goes on then.",
                        now_ms,
                    ),
                }
            }
            // ^ The worker's turn ended on its run: no question, and no owner need.
            WaitOn::CheckRun => words(
                "checking",
                "Running checks",
                Some(entered),
                &waiting.reason,
                "Its answer is the worker's next turn.",
                now_ms,
            ),
            WaitOn::Plan => words(
                "plan",
                "Plan ready, waiting for you",
                Some(entered),
                "the worker wrote its plan",
                "Answer go or what to change, then the build starts.",
                now_ms,
            ),
            WaitOn::Hand => words(
                "hand",
                "Waiting for you to hand it back",
                Some(entered),
                "you work on it in its session and no agent runs",
                "Commit, then hand it back: its checks run and it lands as usual.",
                now_ms,
            ),
            WaitOn::Disk => words(
                "disk",
                "Waiting for disk space",
                Some(entered),
                &queue_words(record, &waiting.reason, "goes on first"),
                "It goes on by itself once there is space.",
                now_ms,
            ),
            // ^ A reason with no note beyond the queue is the queue alone; a note is what the Mac lacks (its
            // cores, memory or the most turns at once), which `queue_words` says.
            WaitOn::Load if queue(&waiting.reason).is_some_and(|queue| queue.note.is_none()) => {
                words(
                    "queue",
                    "Waiting for its turn to start",
                    Some(entered),
                    &queue_words(record, &waiting.reason, "goes on first"),
                    "It starts by itself once the turns ahead of it have.",
                    now_ms,
                )
            }
            WaitOn::Load => words(
                "load",
                "Waiting for room on the Mac",
                Some(entered),
                &queue_words(record, &waiting.reason, "goes on first"),
                "Its turn starts by itself once the Mac has room.",
                now_ms,
            ),
            // ^ No elapsed time: it reads as the time left. The reason names the window and the
            // reset the account's record holds, which the provider confirmed.
            WaitOn::Limit => words(
                "limit",
                "Waiting for the usage limit",
                None,
                &queue_words(record, &waiting.reason, "goes on first"),
                "It goes on by itself when the account answers again, one task at a time.",
                now_ms,
            ),
            WaitOn::CheckSlot => slot(dir, record, &waiting.reason, entered, now_ms),
        }
    }

    /// A working task: the step it is on and what follows its result.
    fn working(record: &TaskRecord, now_ms: u64) -> Status {
        let label = match record.steps.get(record.step as usize) {
            Some(step) => format!(
                "Working on {} ({} of {})",
                step.name,
                record.step + 1,
                record.steps.len()
            ),
            None => "Working".into(),
        };
        let next = if record.plan {
            "Its plan goes to its chat after its result."
        } else if record.checks.is_empty() {
            "It is ready after its result."
        } else {
            "Its checks run after its result."
        };
        words(
            "working",
            &label,
            None,
            "the worker runs its turn",
            next,
            now_ms,
        )
    }

    /// A failed task: how many of its checks failed after the worker's retries.
    fn failed(dir: &TaskDir, result: Option<&Option<Value>>, now_ms: u64) -> Status {
        let outcomes = outcomes(dir, result);
        let failed = outcomes.iter().filter(|(_, o)| *o != "passed").count();
        match failed {
            0 => words(
                "failed",
                "Failed",
                None,
                "the worker could not finish",
                "Tell its chat what to do next.",
                now_ms,
            ),
            _ => words(
                "failed",
                "Failed",
                None,
                &format!(
                    "{failed} of {} failed after the worker's retries",
                    count(outcomes.len(), "check")
                ),
                "Tell its chat, so the worker fixes it.",
                now_ms,
            ),
        }
    }

    /// A task that waits for another to land (`wsx task after`), ready or with an idle worker.
    fn after_wait(record: &TaskRecord, now_ms: u64) -> Status {
        let after = record.after.as_ref().expect("the caller checked `after`");
        let other = TaskDir::open(&record.project_id, after.task)
            .and_then(|dir| dir.read_record())
            .map_or("unknown", |other| other.state.as_str());
        words(
        "after",
        &format!("Waiting for #{} to land", after.task),
        Some(after.since_unix_ms),
        &format!("#{} is {other}", after.task),
        &format!(
            "{} When it lands, wsx sends the task its chat's next instruction. If it is closed instead, its chat is told.",
            because_sentence(after.because, after.task)
        ),
        now_ms,
    )
    }

    /// A ready task: its landing stopped, it is held, it waits for another task, the lead
    /// reviews it, or the owner lands it.
    fn ready(
        dir: &TaskDir,
        record: &TaskRecord,
        result: Option<&Option<Value>>,
        entered: u64,
        waits_on: Option<WaitsOn>,
        now_ms: u64,
    ) -> Status {
        // ^ A hold keeps a change from landing: a task that changed nothing is closed as any other.
        if let Some(hold) = record.hold.as_ref().filter(|_| !record.nothing_to_land()) {
            return words(
                "held",
                "Held",
                Some(entered),
                hold,
                "It lands only when you say so.",
                now_ms,
            );
        }
        if record.after.is_some() {
            return after_wait(record, now_ms);
        }
        let outcomes = outcomes(dir, result);
        let passed = outcomes.iter().filter(|(_, o)| *o == "passed").count();
        let mut checks = match outcomes.len() {
            0 => "no checks prove it".to_string(),
            total => format!("checks {passed} of {total} passed"),
        };
        if record.review_missing() {
            checks.push_str(&format!("; {}", super::REVIEW_MISSING));
        }
        if waits_on.is_some_and(|on| on.kind == Holder::Review) {
            return words(
                "review",
                "Ready, under review",
                Some(entered),
                &checks,
                "A reviewer reads the diff, then lands it or sends its findings to the worker.",
                now_ms,
            );
        }
        // ^ A review that ended without a land leaves the task to the owner: say why.
        if let Some((verdict, findings)) = last_review(dir, record.revision) {
            match (verdict, findings.first()) {
                (ReviewVerdict::Changes, Some(first)) => checks.push_str(&format!(
                    "; the review still asks for changes: {}",
                    clip(first, FACT_CHARS)
                )),
                (ReviewVerdict::Land, _) => {}
                (_, Some(why)) => checks.push_str(&format!(
                    "; the review ended without a verdict: {}",
                    clip(why, FACT_CHARS)
                )),
                _ => checks.push_str("; the review ended without a verdict"),
            }
        }
        let ask = ready_ask(dir, record, &outcomes);
        let mut checks = clip(&checks, FACT_CHARS);
        if !ask.lands.is_empty() {
            // ^ GitHub merges a pull request: wsx lands nothing there.
            checks.push_str(&match &record.pull_request {
                Some(pr) => format!("; {} has {}", pull_request_name(pr), ask.lands),
                None => format!("; it lands {} {}", ask.lands, target(record)),
            });
        }
        // ^ The label says what to do; the sentence says it after the time, so `rest` starts at
        // the checks.
        let mut status = words("ready", "Ready", Some(entered), "", "", now_ms);
        status.sentence.pop();
        status.sentence.push_str(&format!(": {}", ask.label));
        status.head_len = status.sentence.len();
        // ^ A label that is a question ends itself: no full stop after its mark.
        let stop = if ask.label.ends_with('?') { "" } else { "." };
        status.sentence.push_str(&format!(
            "{stop} {}.",
            upper_first(&checks).trim_end_matches('.')
        ));
        status.label = format!("Ready: {}", ask.label);
        // ^ A plain close ends it, not a land (`view::owner_actions`).
        if ask.close {
            status.kind = "unchanged";
        }
        status
    }

    /// What a ready task asks of the owner: the one place of these words. The chat's row, For you,
    /// Home, the task's card and its status all read them. ref: docs/tasks.md "Ready"
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ReadyAsk {
        /// After the task's number in its row: "check <the first item> · +1 more".
        pub row: String,
        /// After "Ready: " where the task is already open.
        pub label: String,
        /// The first line of the ask on the task's card.
        pub head: String,
        /// "First: <item>", or what there is to know instead; empty for none.
        pub check: String,
        /// "2 commits, 3 files"; empty when nothing lands.
        pub lands: String,
        /// It changed nothing: a close ends it.
        pub close: bool,
        /// Its deliverable is a pull request: the owner merges it there, and the button then ends
        /// the task here (`Press::Merged`).
        pub merge: bool,
    }

    /// The longest "what it is" of a ready ask's line.
    const READY_WHAT_CHARS: usize = 60;

    /// "GitHub PR 33", or "its pull request" when the url has no number.
    pub fn pull_request_name(pr: &PullRequest) -> String {
        pr.number()
            .map_or_else(|| "its pull request".into(), |n| format!("GitHub PR {n}"))
    }

    /// Where a ready task's change goes: "on main", "into #4" for a child, or "in GitHub PR 33".
    pub fn target(record: &TaskRecord) -> String {
        match (&record.pull_request, record.parent) {
            (Some(pr), _) => format!("in {}", pull_request_name(pr)),
            (None, Some(parent)) => format!("into #{parent}"),
            (None, None) => format!("on {}", record.default_branch),
        }
    }

    /// `outcomes`: what wsx ran on the revision (`view::check_outcomes`).
    pub fn ready_ask(
        dir: &TaskDir,
        record: &TaskRecord,
        outcomes: &[(String, &'static str)],
    ) -> ReadyAsk {
        let short = |text: &str| what(record.id, text).unwrap_or_default();
        let unchanged = record.nothing_to_land();
        let lands = match (record.paths_total, record.commits) {
            (0, _) => String::new(),
            (files, 0) => count(files as usize, "file"),
            (files, commits) => format!(
                "{}, {}",
                count(commits as usize, "commit"),
                count(files as usize, "file")
            ),
        };
        let merge = record.pull_request.is_some() && !unchanged;
        let ask = |row: &str, label: &str, head: &str, check: String| ReadyAsk {
            row: row.into(),
            label: label.into(),
            head: head.into(),
            check,
            lands: lands.clone(),
            close: false,
            merge,
        };
        if let Some(waiting) = &record.waiting {
            if waiting.on == WaitOn::LandStopped {
                return ask(
                    "open: the land stopped",
                    "the land stopped",
                    "The land stopped.",
                    short(&waiting.reason),
                );
            }
        }
        // ^ The head is one line, whatever the hold's or the finding's text.
        let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(hold) = record.hold.as_deref().filter(|_| !unchanged) {
            return ask(
                "open, try it, then put it into main",
                "try it, then put it into main",
                &format!("Try it, then put it into main: {}", line(hold)),
                short(hold),
            );
        }
        if let Some((verdict, findings)) = last_review(dir, record.revision) {
            let did = match verdict {
                ReviewVerdict::Land => None,
                ReviewVerdict::Changes => Some("the review did not pass"),
                ReviewVerdict::None => Some("the review gave no verdict"),
            };
            if let Some(did) = did {
                let first = findings.first().map_or("", String::as_str);
                let head = format!("{}: {}", upper_first(did), line(first));
                return ask(
                    &format!("open: {did}"),
                    did,
                    head.trim_end_matches([':', ' ']),
                    short(first),
                );
            }
        }
        let found = match unchanged {
            true => ask(
                "open and close it, it changed nothing",
                "close it, it changed nothing",
                "Close it: it changed nothing.",
                record.hold.as_deref().map(short).unwrap_or_default(),
            ),
            false => {
                let passed = outcomes.iter().filter(|(_, o)| *o == "passed").count();
                let ran = match outcomes.len() {
                    0 => "no checks ran".to_string(),
                    total if total == passed => "the checks passed".into(),
                    total => format!("{passed} of {total} checks passed"),
                };
                // ^ What it is, in one line the owner reads without opening the task.
                let what = clip(
                    &readable_title(dir, record).unwrap_or_else(|| format!("task #{}", record.id)),
                    READY_WHAT_CHARS,
                );
                match &record.pull_request {
                    Some(pr) => {
                        let name = pull_request_name(pr);
                        // ^ Only wsx's own checks prove anything here; GitHub's CI is not read.
                        let proof = match outcomes.len() {
                            0 => "no check proves it".to_string(),
                            _ => ran.clone(),
                        };
                        let head = format!("{name} ({what}): {proof}; merge it?");
                        ask(
                            &head,
                            &format!("{name}: merge it?"),
                            &head,
                            upper_first(&ran),
                        )
                    }
                    None => {
                        let decision = match load_task_config(&record.project_path)
                            .is_ok_and(|settings| settings.land_pr && record.parent.is_none())
                        {
                            true => format!("open a pull request into {}?", record.default_branch),
                            false => format!("land it {}?", target(record)),
                        };
                        let head = format!("{what}: {decision}");
                        ask(&head, &decision, &head, upper_first(&ran))
                    }
                }
            }
        };
        let close = unchanged;
        ReadyAsk { close, ..found }
    }

    /// The checks after a result wait for the machine's check slot, since their `check_queued`.
    /// A `check-run` never holds the task, so its queue is no status (docs/tasks.md "Check-run").
    fn slot(dir: &TaskDir, record: &TaskRecord, reason: &str, entered: u64, now_ms: u64) -> Status {
        words(
            "check_slot",
            "Waiting for the check slot",
            Some(slot_since(dir, entered)),
            &queue_words(record, reason, "runs its checks now"),
            "Its checks start when the slot is free.",
            now_ms,
        )
    }

    /// When the run's `check_queued` was logged, else when the task entered its state.
    fn slot_since(dir: &TaskDir, entered: u64) -> u64 {
        dir.last_entry(|entry| match entry.event {
            LogEvent::CheckQueued { .. } => Some(entry.unix_ms),
            _ => None,
        })
        .ok()
        .flatten()
        .unwrap_or(entered)
    }

    /// A queue reason as "#233 runs its checks now, 2 more tasks ahead; <note>"; any other reason as is.
    fn queue_words(record: &TaskRecord, reason: &str, holder_does: &str) -> String {
        let Some(queue) = queue(reason) else {
            return reason.to_string();
        };
        let holder = match task_label(queue.holder) {
            Some((project, id)) if project == record.project => format!("#{id} {holder_does}"),
            Some((project, id)) => format!("{project} #{id} {holder_does}"),
            // ^ Every holder is a task (`Host::slot_label`): with no label, none holds the slot.
            None => queue.holder.to_string(),
        };
        let ahead = match (holder.is_empty(), queue.ahead) {
            (_, 0) => String::new(),
            (true, 1) => "1 task goes first".into(),
            (true, n) => format!("{n} tasks go first"),
            (false, 1) => ", 1 more task ahead".into(),
            (false, n) => format!(", {n} more tasks ahead"),
        };
        let first = format!("{holder}{ahead}");
        match queue.note {
            Some(note) if first.is_empty() => note.to_string(),
            Some(note) => format!("{first}; {note}"),
            None => first,
        }
    }

    fn count(n: usize, what: &str) -> String {
        match n {
            1 => format!("1 {what}"),
            n => format!("{n} {what}s"),
        }
    }

    /// "<label> for <span>: <facts>. <next>"; facts and next may be empty. `kind`: `Status::kind`.
    fn words(
        kind: &'static str,
        label: &str,
        since: Option<u64>,
        facts: &str,
        next: &str,
        now_ms: u64,
    ) -> Status {
        let mut sentence = label.to_string();
        if let Some(since) = since {
            sentence.push_str(&format!(" for {}", span(now_ms.saturating_sub(since))));
        }
        let head_len = sentence.len();
        // ^ The sentence has one line; `facts` keeps the whole text, a question for the owner.
        let facts = facts.trim().to_string();
        let shown = clip(&facts, FACT_CHARS);
        if !shown.is_empty() {
            sentence.push_str(": ");
            sentence.push_str(&shown);
        }
        if !sentence.ends_with(['.', '?', '!', '…']) {
            sentence.push('.');
        }
        if !next.is_empty() {
            sentence.push(' ');
            sentence.push_str(next);
        }
        Status {
            kind,
            label: label.to_string(),
            sentence,
            since_unix_ms: since,
            wait: None,
            waited_by: Vec::new(),
            waits_on: None,
            head_len,
            facts,
        }
    }

    /// A slot's queue reason, made by crates/wsx/src/task/slot.rs `try_take`:
    /// "queued for the check slot behind demo t3 and 2 more".
    pub(crate) struct Queue<'a> {
        /// The holders' labels; empty when no run holds a slot (the Mac's load holds this one).
        pub holder: &'a str,
        pub ahead: u32,
        /// Why it waits beyond the queue: urgency, the load.
        pub note: Option<&'a str>,
    }

    /// `queued for <slot>[ behind <holders>[ and <n> more]][; <n> more ahead][; <note>]` (`slot.rs`).
    pub(crate) fn queue(reason: &str) -> Option<Queue<'_>> {
        let rest = reason.strip_prefix("queued for ")?;
        let (rest, note) = match rest.split_once("; ") {
            Some((rest, note)) => (rest, Some(note)),
            None => (rest, None),
        };
        let holder = rest.split_once(" behind ").map_or("", |(_, holder)| holder);
        let more = holder
            .rsplit_once(" and ")
            .and_then(|(holder, more)| Some((holder, more.strip_suffix(" more")?.parse().ok()?)));
        let (holder, ahead) = more.unwrap_or((holder, 0));
        // ^ No holder: the waiters ahead come first in the note.
        let (note, ahead) = match (holder.is_empty(), note) {
            (true, Some(note)) => {
                let (first, after) = note
                    .split_once("; ")
                    .map_or((note, None), |(first, after)| (first, Some(after)));
                match first.strip_suffix(" more ahead").map(str::parse) {
                    Some(Ok(n)) => (after, n),
                    _ => (Some(note), ahead),
                }
            }
            _ => (note, ahead),
        };
        Some(Queue {
            holder,
            ahead,
            note,
        })
    }

    /// A holder's label as the task it names: "demo t3" is ("demo", 3).
    pub(crate) fn task_label(holder: &str) -> Option<(&str, u32)> {
        let (project, id) = holder.rsplit_once(" t")?;
        Some((project, id.parse().ok()?))
    }

    /// "Claude 5-hour limit, resets 03:20": the account's limit as the provider reported it.
    /// Without a window the reset is wsx's own backoff: "Claude usage limit, tries again at 03:20".
    pub fn limit_reason(adapter: &str, window: Option<&str>, until_ms: u64, now_ms: u64) -> String {
        let mut name = adapter.to_string();
        name[..1].make_ascii_uppercase();
        let time = resume_time(until_ms, now_ms);
        match window {
            Some("five_hour") => format!("{name} 5-hour limit, resets {time}"),
            Some("seven_day") => format!("{name} 7-day limit, resets {time}"),
            Some(window) => format!("{name} {} limit, resets {time}", window.replace('_', " ")),
            None => format!("{name} usage limit, tries again at {time}"),
        }
    }

    /// The time of day (and the date when it is not within a day) a wait ends.
    pub fn resume_time(until_ms: u64, now_ms: u64) -> String {
        crate::routine::local::local_tm((until_ms / 1000) as i64).map_or_else(
            || {
                format!(
                    "in {} min",
                    until_ms.saturating_sub(now_ms).div_ceil(60_000)
                )
            },
            |tm| {
                let clock = format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
                match until_ms.saturating_sub(now_ms) < 20 * 3_600_000 {
                    true => clock,
                    false => format!("{} {} {clock}", MONTHS[tm.tm_mon as usize % 12], tm.tm_mday),
                }
            },
        )
    }

    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    /// "45 min", "3 h 10 min", "2 d 4 h".
    pub fn span(ms: u64) -> String {
        let minutes = ms / 60_000;
        match minutes {
            0 => "less than a minute".into(),
            1..60 => format!("{minutes} min"),
            60..1440 => format!("{} h {} min", minutes / 60, minutes % 60),
            _ => format!("{} d {} h", minutes / 1440, minutes % 1440 / 60),
        }
    }
}

#[allow(dead_code)]
pub mod build {
    //! A checkout's cargo build folder: what a task copy's clone leaves out and what goes stale.
    //! ref: docs/tasks.md "Build output"

    use anyhow::{Context, Result};
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    /// The sources to clone into each destination: every top-level entry of `source` that `keep`
    /// names (not `.git`), with `target/<profile>/incremental` left out. A copy builds with
    /// `CARGO_INCREMENTAL=0` and never reads it, and once main's next build replaces it the
    /// clone's blocks are the copy's own (5.4 GB for wsx).
    pub(super) fn clone_groups(
        source: &Path,
        copy: &Path,
        keep: impl Fn(&str) -> bool,
    ) -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
        let mut top = entries(source, |name| name != ".git" && keep(name))?;
        let target = source.join("target");
        // ^ Only a real folder is cloned by profile; a `target` link or file is cloned as it is.
        let folder = fs::symlink_metadata(&target).is_ok_and(|metadata| metadata.is_dir());
        if folder {
            top.retain(|entry| entry != &target);
        }
        let mut groups = vec![(top, copy.to_path_buf())];
        if folder && keep("target") {
            groups.extend(target_groups(&target, &copy.join("target"))?);
        }
        groups.retain(|(sources, _)| !sources.is_empty());
        Ok(groups)
    }

    /// The groups that clone a build folder into `destination`, without `incremental`.
    pub(super) fn target_groups(
        target: &Path,
        destination: &Path,
    ) -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
        if !fs::symlink_metadata(target).is_ok_and(|metadata| metadata.is_dir()) {
            return Ok(Vec::new());
        }
        let mut groups = Vec::new();
        let mut plain = Vec::new();
        for entry in entries(target, |_| true)? {
            if entry.join("incremental").is_dir() {
                let destination = destination.join(entry.file_name().unwrap_or_default());
                groups.push((entries(&entry, |name| name != "incremental")?, destination));
            } else {
                plain.push(entry);
            }
        }
        groups.push((plain, destination.to_path_buf()));
        Ok(groups)
    }

    /// The project's seed: `<parent>/<repo>-seed`, a clone of the copy whose checks passed last, built
    /// with the tasks' settings. A new copy clones from it, not from main, so cargo finds main's
    /// new tree already built (docs/design/parallel-copies.md "What keeps a clone valid").
    pub fn seed_path(main: &Path) -> Option<PathBuf> {
        super::copy::working_copy_path_named(main, "seed").ok()
    }

    /// The file `seed()` writes first into the seed (and into the folder it builds the seed in):
    /// the seed's identity. Only a folder that holds it is the seed; a project of the user's own
    /// named `<repo>-seed` has none and is never read, replaced or removed.
    pub(super) const SEED_MARK: &str = ".wsx-seed";

    /// The seed's identity, when `<repo>-seed` is one wsx made and holds build output.
    pub(super) fn seed_id(main: &Path) -> Option<String> {
        let seed = seed_path(main)?;
        seed.join("target").is_dir().then_some(())?;
        fs::read_to_string(seed.join(SEED_MARK)).ok()
    }

    /// The marker a copy gets when its build folder was cloned from the seed: the seed's identity.
    /// A build folder not built in since holds none of its own blocks, so there is nothing to give
    /// back; once a land makes another seed, the copy is the only holder of what it built.
    const SEEDED: &str = ".seeded";

    pub(super) fn mark_seeded(copy: &Path, seed_id: &str) {
        let target = copy.join("target");
        if target.is_dir() {
            let _ = fs::write(target.join(SEEDED), seed_id);
        }
    }

    fn built_since_seeded(main: &Path, target: &Path) -> bool {
        let marker = target.join(SEEDED);
        let Some(seeded) = fs::metadata(&marker).ok().and_then(|m| m.modified().ok()) else {
            return true;
        };
        if fs::read_to_string(&marker).ok() != seed_id(main) {
            return true;
        }
        fs::read_dir(target)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .any(|profile| {
                ["", "deps", ".fingerprint"].iter().any(|folder| {
                    fs::metadata(profile.path().join(folder))
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .is_some_and(|at| at > seeded)
                })
            })
    }

    /// Give a copy's own build output back: its build folder goes and, when the project has a
    /// seed, is cloned from it again, so the next build stays warm. False when it could not go.
    pub fn reset_target(main: &Path, copy: &Path) -> bool {
        if !built_since_seeded(main, &copy.join("target")) {
            return false;
        }
        if fs::remove_dir_all(copy.join("target")).is_err() {
            return false;
        }
        clone_seeded_target(main, copy);
        true
    }

    /// Clone the seed's build folder into `copy`, which has none. Nothing is left of a failed clone.
    fn clone_seeded_target(main: &Path, copy: &Path) {
        if let (Some(seed), Some(id)) = (seed_path(main), seed_id(main)) {
            let cloned = target_groups(&seed.join("target"), &copy.join("target"))
                .and_then(|groups| super::copy::clone_all(&groups, true));
            match cloned {
                Ok(()) => mark_seeded(copy, &id),
                Err(_) => {
                    let _ = fs::remove_dir_all(copy.join("target"));
                }
            }
        }
    }

    /// A copy whose build folder the host removed after its last check (`BuildRemoved`) gets the
    /// seed's again before it builds, as a new copy does; with no seed it builds from scratch. Does
    /// nothing for a copy that has a build folder. ref: docs/tasks.md "Build output"
    pub fn warm(main: &Path, copy: &Path) {
        if fs::symlink_metadata(copy.join("target")).is_err() {
            clone_seeded_target(main, copy);
        }
    }

    /// Remove the seed once no passing check refreshed it for `drop_after` (never when it is zero), and any
    /// half-made seed of a host that ended. True when a seed went.
    pub fn drop_seed(main: &Path, drop_after: Duration) -> bool {
        let Some(seed) = seed_path(main) else {
            return false;
        };
        let old = |path: &Path, age: Duration| {
            path.join(SEED_MARK).is_file()
                && fs::metadata(path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|at| SystemTime::now().duration_since(at).ok())
                    .is_some_and(|since| since >= age)
        };
        if let (Some(parent), Some(name)) = (seed.parent(), seed.file_name()) {
            let half = format!("{}-new-", name.to_string_lossy());
            for entry in entries(parent, |n| n.starts_with(&half)).unwrap_or_default() {
                if old(&entry, Duration::from_secs(3600)) {
                    let _ = crate::fs_util::remove_tree(&entry);
                }
            }
        }
        !drop_after.is_zero()
            && old(&seed, drop_after)
            && crate::fs_util::remove_tree(&seed).is_ok()
    }

    fn entries(dir: &Path, keep: impl Fn(&str) -> bool) -> Result<Vec<PathBuf>> {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .with_context(|| format!("cannot list {}", dir.display()))?
            .filter_map(|entry| entry.ok())
            .filter(|entry| keep(&entry.file_name().to_string_lossy()))
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        Ok(entries)
    }

    /// Remove the build output in `target/*/deps` that no build of this copy uses, and return
    /// the bytes it took. Best effort: a file that cannot be read or removed stays.
    ///
    /// 1. A unit (`<name>-<hash>`: its rlib, rmeta, binary, `.d` and objects) older than `since`,
    ///    the copy's birth, when a unit of the same name was built since: the clone's units of
    ///    main's other settings (main builds incrementally, so its workspace crates and test
    ///    binaries have other hashes). A wrong guess only costs a rebuild: cargo rebuilds a unit
    ///    whose output is gone.
    /// 2. In a unit, the objects of all but the newest rustc session. On macOS the dev profile's
    ///    `split-debuginfo=unpacked` keeps a binary's `.rcgu.o` files beside it for its debug
    ///    info, and an incremental build names them by session and never removes the old ones
    ///    (about 0.2 GB per wsx rebuild). The binary refers only to its last session's objects.
    pub fn prune(copy: &Path, since: SystemTime) -> u64 {
        let Ok(profiles) = fs::read_dir(copy.join("target")) else {
            return 0;
        };
        profiles
            .filter_map(|entry| entry.ok())
            .map(|entry| prune_deps(&entry.path().join("deps"), since, None))
            .sum()
    }

    /// Prune the main checkout's own build folder, a profile only while no cargo holds its lock, and
    /// return how many `incremental/` folders went. ref: docs/tasks.md "Build output"
    ///
    /// 1. An `incremental/<crate>-<hash>` folder that no compile wrote for `drop_after` (zero: off),
    ///    or for `IDLE_FOR` when `low_disk`. Each package selection, test build and toolchain has
    ///    its own, which rustc never removes. A wrong guess costs one compile from scratch.
    /// 2. In `deps`, the objects of old rustc sessions (`prune`'s second rule), and a unit older
    ///    than `drop_after` with a source that changed since: cargo builds it again before any use.
    ///    A unit that is only old stays, since a build may still use it.
    pub fn prune_main(main: &Path, drop_after: Duration, low_disk: bool) -> usize {
        let now = SystemTime::now();
        // ^ Zero is off: nothing is older than the epoch.
        let before = |age: Duration| match age.is_zero() {
            true => SystemTime::UNIX_EPOCH,
            false => now.checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH),
        };
        let since = before(drop_after);
        let unused = before(if low_disk { IDLE_FOR } else { drop_after });
        let Ok(profiles) = fs::read_dir(main.join("target")) else {
            return 0;
        };
        let mut removed = 0;
        for profile in profiles.filter_map(|entry| entry.ok()) {
            let profile = profile.path();
            let Some(_locks) = cargo_locks(&profile) else {
                continue;
            };
            prune_deps(&profile.join("deps"), since, Some(main));
            let Ok(folders) = fs::read_dir(profile.join("incremental")) else {
                continue;
            };
            removed += folders
                .filter_map(|entry| entry.ok())
                // ^ rustc adds a session folder on each compile, which moves the folder's time.
                .filter(|entry| {
                    entry
                        .metadata()
                        .and_then(|metadata| metadata.modified())
                        .is_ok_and(|at| at < unused)
                })
                .filter(|entry| fs::remove_dir_all(entry.path()).is_ok())
                .count();
        }
        removed
    }

    /// Cargo's build locks of a profile folder, held until dropped, so a cargo that starts waits.
    /// `None` while a cargo holds one, and for a folder with none (no cargo profile). Cargo 1.93
    /// takes `.cargo-lock`; 1.96 takes `.cargo-build-lock` too.
    fn cargo_locks(profile: &Path) -> Option<Vec<fs::File>> {
        let mut held = Vec::new();
        for name in [".cargo-lock", ".cargo-build-lock"] {
            let Ok(file) = fs::File::open(profile.join(name)) else {
                continue;
            };
            if !crate::fs_util::flock(file.as_raw_fd(), true).unwrap_or(false) {
                return None;
            }
            held.push(file);
        }
        (!held.is_empty()).then_some(held)
    }

    /// Free disk (MiB) under which the build folders of idle copies go: the cleaner starts below
    /// this and stops once it is free again. `tasks.reclaimBelowGb` is `reclaim_below_gb`;
    /// `tasks.minFreeGb` (the refusal) is lower.
    /// `WSX_TEST_RECLAIM_BELOW_MB` is the task scenario's: its warm-copy sections failed on a Mac
    /// with 10 GB free, where the real cleaner took the copies they keep (2026-11-28).
    pub fn reclaim_below_mb(reclaim_below_gb: u64) -> u64 {
        std::env::var("WSX_TEST_RECLAIM_BELOW_MB")
            .ok()
            .and_then(|mb| mb.parse().ok())
            .unwrap_or(reclaim_below_gb * 1024)
    }

    /// What a turn needs free: `tasks.minFreeGb` and the build its copy will still write.
    /// ref: docs/tasks.md "Free disk"
    pub struct DiskNeed {
        pub min_mb: u64,
        /// What a built copy of the project holds: the median of the copies that hold a build, else
        /// the last one measured. 0: none seen yet.
        pub expected_mb: u64,
        /// What this copy has built itself.
        pub held_mb: u64,
    }

    impl DiskNeed {
        pub fn total_mb(&self) -> u64 {
            self.min_mb + self.expected_mb.saturating_sub(self.held_mb)
        }

        /// "3.2 GB free of the 7.1 GB a task needs (3 GB minimum + 4.1 GB for its build: ...)".
        pub fn reason(&self, free_mb: u64) -> String {
            let gb = |mb: u64| mb as f64 / 1024.0;
            let mut reason = format!(
                "{:.1} GB free of the {:.0} GB a task needs",
                gb(free_mb),
                gb(self.total_mb()).ceil()
            );
            let add = self.total_mb() - self.min_mb;
            if add > 0 {
                reason.push_str(&format!(
                " ({:.0} GB minimum + {:.1} GB for its build: a built copy holds {:.1} GB, this one {:.1} GB)",
                gb(self.min_mb),
                gb(add),
                gb(self.expected_mb),
                gb(self.held_mb)
            ));
            }
            reason
        }
    }

    /// The disk `record`'s copy needs before a turn. `tasks.minFreeGb` 0 turns the check off.
    pub fn disk_need(record: &super::TaskRecord, min_gb: u64) -> DiskNeed {
        let held = |record: &super::TaskRecord| {
            let born = SystemTime::UNIX_EPOCH + Duration::from_millis(record.created_unix_ms);
            held_bytes(&record.working_copy.join("target"), born) / (1024 * 1024)
        };
        if min_gb == 0 {
            return DiskNeed {
                min_mb: 0,
                expected_mb: 0,
                held_mb: 0,
            };
        }
        let mut built: Vec<u64> = super::view::project_tasks(&record.project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, other)| other.ok())
            .map(|other| held(&other))
            .filter(|mb| *mb > 0)
            .collect();
        built.sort();
        // ^ The last measure outlives the copies: a reclaim takes their build folders.
        let remembered = super::store::project_dir(&record.project_id)
            .map(|dir| dir.join("build-mb"))
            .ok();
        let expected_mb = match built.get(built.len() / 2) {
            Some(mb) => {
                if let Some(file) = remembered.as_ref().filter(|file| {
                    fs::read_to_string(file).ok().as_deref() != Some(mb.to_string().as_str())
                }) {
                    let _ = fs::write(file, mb.to_string());
                }
                *mb
            }
            None => remembered
                .and_then(|file| fs::read_to_string(file).ok())
                .and_then(|mb| mb.trim().parse().ok())
                .unwrap_or(0),
        };
        DiskNeed {
            min_mb: min_gb * 1024,
            expected_mb,
            held_mb: held(record),
        }
    }

    /// The bytes of the files in `dir` written at or after `since`: what a copy built itself. A clone
    /// keeps its source's modification times, so what the copy was born with does not count.
    fn held_bytes(dir: &Path, since: SystemTime) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        entries
            .filter_map(|entry| entry.ok())
            .map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => held_bytes(&entry.path(), since),
                Ok(kind) if kind.is_file() => entry
                    .metadata()
                    .ok()
                    .filter(|metadata| metadata.modified().is_ok_and(|at| at >= since))
                    .map_or(0, |metadata| metadata.len()),
                _ => 0,
            })
            .sum()
    }
    /// A copy whose build folder nothing touched this long counts as idle.
    const IDLE_FOR: Duration = Duration::from_secs(30 * 60);

    /// The newest change of a copy's build folder (the folder, each profile and its `deps`), which a
    /// cargo run in it always moves.
    fn built_at(target: &Path) -> Option<SystemTime> {
        let mut newest = fs::metadata(target).ok()?.modified().ok()?;
        for profile in fs::read_dir(target).ok()?.filter_map(|e| e.ok()) {
            for folder in [
                profile.path(),
                profile.path().join("deps"),
                profile.path().join(".fingerprint"),
            ] {
                if let Some(at) = fs::metadata(&folder).ok().and_then(|m| m.modified().ok()) {
                    newest = newest.max(at);
                }
            }
        }
        Some(newest)
    }

    /// A task that waits on what runs no cargo in its copy (the owner, the plan's go, the disk, the
    /// load or the check slot) or failed: the low-disk pass may take its build folder at once, not
    /// only after `IDLE_FOR`. A wait on its own check-run, by hand or on the usage limit (a turn cut
    /// mid-command) is not parked, and neither is a ready task, whose landing may rerun checks.
    fn parked(record: &super::TaskRecord) -> bool {
        use super::{TaskState, WaitOn};
        match record.state {
            TaskState::Failed => true,
            TaskState::Waiting => record.waiting.as_ref().is_some_and(|wait| {
                matches!(
                    wait.on,
                    WaitOn::Owner | WaitOn::Plan | WaitOn::Disk | WaitOn::Load | WaitOn::CheckSlot
                )
            }),
            _ => false,
        }
    }

    /// Give back the build output of the project's idle or parked task copies, the longest idle
    /// first, while `free_mb` stays under `goal_mb`; return the copies cleaned. A cleaned copy
    /// is cloned from the seed again, or builds from scratch without one. `except` is the copy that asks. ref: docs/tasks.md "Build output"
    pub fn reclaim(
        project_id: &str,
        except: Option<&Path>,
        goal_mb: u64,
        free_mb: impl Fn() -> Option<u64>,
    ) -> Vec<PathBuf> {
        let now = SystemTime::now();
        let mut idle: Vec<(SystemTime, PathBuf, PathBuf)> = super::view::project_tasks(project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, record)| record.ok())
            .filter(|record| Some(record.working_copy.as_path()) != except)
            .filter_map(|record| {
                let at = built_at(&record.working_copy.join("target"))?;
                let idle = now.duration_since(at).unwrap_or_default() >= IDLE_FOR;
                (idle || parked(&record)).then_some((at, record.project_path, record.working_copy))
            })
            .collect();
        idle.sort();
        let mut cleaned = Vec::new();
        for (_, main, copy) in idle {
            if free_mb().is_none_or(|free| free >= goal_mb) {
                break;
            }
            if reset_target(&main, &copy) {
                cleaned.push(copy);
            }
        }
        cleaned
    }

    /// Keep at most `warm` of the project's task copies with a build folder, and none idle for
    /// `drop_after` or longer (none when it is zero): remove the build folder of the others, the
    /// longest idle first, at any free disk; return the copies cleaned. A copy built within
    /// `IDLE_FOR` is never cleaned, so a running build keeps its folder. `reclaim` is the low-disk
    /// pass. ref: docs/tasks.md "Build output"
    pub fn trim(project_id: &str, warm: usize, drop_after: Duration) -> Vec<PathBuf> {
        let now = SystemTime::now();
        let mut built: Vec<(SystemTime, PathBuf, PathBuf)> = super::view::project_tasks(project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, record)| record.ok())
            // ^ A copy whose worker or checks run keeps its build folder, however long they take.
            .filter(|record| {
                !matches!(
                    record.state,
                    super::TaskState::Working | super::TaskState::Checking
                )
            })
            .filter_map(|record| {
                let at = built_at(&record.working_copy.join("target"))?;
                Some((at, record.project_path, record.working_copy))
            })
            .collect();
        // ^ Newest first: the first `warm` stay; any older copy goes once it is idle.
        built.sort_by_key(|b| std::cmp::Reverse(b.0));
        let mut cleaned = Vec::new();
        for (rank, (at, main, copy)) in built.into_iter().enumerate() {
            let idle = now.duration_since(at).unwrap_or_default();
            let stale = !drop_after.is_zero() && idle >= drop_after;
            if idle >= IDLE_FOR && (rank >= warm || stale) && reset_target(&main, &copy) {
                cleaned.push(copy);
            }
        }
        cleaned
    }

    struct File {
        path: PathBuf,
        bytes: u64,
        modified: SystemTime,
        /// The rustc session of an incremental object (`<unit>.<cgu>.<session>.rcgu.o`); empty
        /// for any other file.
        session: String,
    }

    /// One `deps`: units older than `since` and the objects of old rustc sessions. Which old unit
    /// goes: of a task copy (`main` `None`) one whose name was built since, of the main checkout
    /// one that is `outdated`.
    fn prune_deps(deps: &Path, since: SystemTime, main: Option<&Path>) -> u64 {
        let Ok(read) = fs::read_dir(deps) else {
            return 0;
        };
        // ^ name -> hash -> files
        let mut units: BTreeMap<String, BTreeMap<String, Vec<File>>> = BTreeMap::new();
        for entry in read.filter_map(|entry| entry.ok()) {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let Some((name, hash, session)) = unit_of(&file_name) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            units
                .entry(name)
                .or_default()
                .entry(hash)
                .or_default()
                .push(File {
                    path: entry.path(),
                    bytes: metadata.len(),
                    modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    session,
                });
        }
        let newest = |files: &[File]| files.iter().map(|file| file.modified).max();
        let mut stale = Vec::new();
        for hashes in units.into_values() {
            let rebuilt = hashes
                .values()
                .any(|files| newest(files).is_some_and(|time| time >= since));
            for files in hashes.into_values() {
                let gone = newest(&files)
                    .filter(|time| *time < since)
                    .is_some_and(|built| match main {
                        Some(main) => outdated(&files, main, built),
                        None => rebuilt,
                    });
                if gone {
                    stale.extend(files);
                    continue;
                }
                // ^ A session reuses the unchanged objects of the one before with their times, so
                // two sessions can end at the same time: both stay.
                let mut ends: BTreeMap<&str, SystemTime> = BTreeMap::new();
                for file in files.iter().filter(|file| !file.session.is_empty()) {
                    let end = ends.entry(&file.session).or_insert(file.modified);
                    *end = (*end).max(file.modified);
                }
                let last = ends.values().max().copied();
                let old: Vec<String> = ends
                    .iter()
                    .filter(|(_, end)| Some(**end) != last)
                    .map(|(session, _)| session.to_string())
                    .collect();
                stale.extend(files.into_iter().filter(|file| old.contains(&file.session)));
            }
        }
        stale
            .into_iter()
            .filter(|file| fs::remove_file(&file.path).is_ok())
            .map(|file| file.bytes)
            .sum()
    }

    /// Whether a source that the unit's dep-info lists (a `<path>:` line, relative to the workspace
    /// root) changed after the unit was built. A registry dependency's never does.
    fn outdated(files: &[File], main: &Path, built: SystemTime) -> bool {
        files
            .iter()
            .filter(|file| file.path.extension().is_some_and(|e| e == "d"))
            .filter_map(|file| fs::read_to_string(&file.path).ok())
            .any(|dep_info| {
                dep_info
                    .lines()
                    .filter_map(|line| line.strip_suffix(':'))
                    .any(|source| {
                        fs::metadata(main.join(source.replace("\\ ", " ")))
                            .and_then(|metadata| metadata.modified())
                            .is_ok_and(|changed| changed > built)
                    })
            })
    }

    /// `(name, hash, session)` of a file in `deps`: `lib<name>-<hash>.rlib`, `<name>-<hash>`,
    /// `<name>-<hash>.d`, `<name>-<hash>.<cgu>.<session>.rcgu.o` (incremental) or
    /// `<name>-<hash>.<crate>.<cgu>-cgu.<n>.rcgu.o`.
    fn unit_of(file_name: &str) -> Option<(String, String, String)> {
        let (stem, rest) = file_name.split_once('.').unwrap_or((file_name, ""));
        let (name, hash) = stem.rsplit_once('-')?;
        if hash.len() != 16 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let name = match rest {
            "rlib" | "rmeta" | "dylib" | "so" | "a" => name.strip_prefix("lib").unwrap_or(name),
            _ => name,
        };
        let session = rest
            .strip_suffix(".rcgu.o")
            .and_then(|object| object.split_once('.'))
            .filter(|(_, session)| !session.contains('.') && !session.contains("-cgu"))
            .map(|(_, session)| session.to_string())
            .unwrap_or_default();
        Some((name.to_string(), hash.to_string(), session))
    }

    #[cfg(test)]
    mod tests {
        use super::{held_bytes, parked, prune_main, DiskNeed};
        use serde_json::json;
        use std::fs::{self, File};
        use std::os::fd::AsRawFd;
        use std::path::Path;
        use std::time::{Duration, SystemTime};

        fn record(state: &str, on: Option<&str>) -> crate::task::TaskRecord {
            let mut record = json!({
                "id": 1, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
                "default_branch": "main", "base": "abc", "branch": "wsx/t1",
                "working_copy": "/p-t1", "pane_id": null, "adapter": "claude", "model": "m",
                "checks": [], "agent_session": null, "state": state, "revision": 0,
                "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
            });
            if let Some(on) = on {
                record["waiting"] = json!({ "on": on, "reason": "because" });
            }
            serde_json::from_value(record).unwrap()
        }

        // ^ The low-disk pass takes a parked copy's build at once; a copy that may run cargo keeps it
        // until it is idle (2026-12-02: a disk-waiting task's 16 GB stayed while every task waited).
        #[test]
        fn only_a_copy_that_runs_no_cargo_is_parked() {
            for on in ["owner", "plan", "disk", "load", "check_slot"] {
                assert!(parked(&record("waiting", Some(on))), "{on}");
            }
            assert!(parked(&record("failed", None)));
            for on in ["hand", "check_run", "limit"] {
                assert!(!parked(&record("waiting", Some(on))), "{on}");
            }
            for state in ["working", "checking", "ready", "landed", "closed"] {
                assert!(!parked(&record(state, None)), "{state}");
            }
        }

        // ^ A clone keeps its source's times: only what a copy wrote itself is what it built, and a
        // copy that built as much as a built copy holds adds nothing.
        #[test]
        fn a_copy_holds_what_it_wrote_since_its_birth_and_adds_the_rest() {
            let tmp = tempfile::tempdir().unwrap();
            let deps = tmp.path().join("debug/deps");
            fs::create_dir_all(&deps).unwrap();
            let born = SystemTime::now() - Duration::from_secs(60);
            for (name, age) in [("cloned", 3600), ("built", 10)] {
                let file = File::create(deps.join(name)).unwrap();
                file.set_len(3 * 1024 * 1024).unwrap();
                file.set_modified(SystemTime::now() - Duration::from_secs(age))
                    .unwrap();
            }
            assert_eq!(held_bytes(tmp.path(), born), 3 * 1024 * 1024);
            let need = |held_mb| DiskNeed {
                min_mb: 3072,
                expected_mb: 2048,
                held_mb,
            };
            assert_eq!(need(0).total_mb(), 5120);
            assert_eq!(need(512).total_mb(), 4608);
            assert_eq!(need(4096).total_mb(), 3072);
        }

        const HOUR: Duration = Duration::from_secs(60 * 60);

        fn aged(path: &Path, age: Duration) {
            File::open(path)
                .unwrap()
                .set_modified(SystemTime::now() - age)
                .unwrap();
        }

        // ^ The main checkout's target/ grew until someone deleted it (5.5 GB of incremental,
        // 2026-12-10).
        #[test]
        fn main_loses_old_build_output_and_keeps_what_builds_use() {
            let _tmp_main = tempfile::tempdir().unwrap();
            let main = _tmp_main.path().to_path_buf();
            let profile = main.join("target/debug");
            let deps = profile.join("deps");
            let incremental = profile.join("incremental");
            fs::create_dir_all(&deps).unwrap();
            let folders = [("app-old", 48), ("app-today", 2), ("app-now", 0)];
            for (folder, hours) in folders {
                fs::create_dir_all(incremental.join(folder).join("s-1")).unwrap();
                aged(&incremental.join(folder), hours * HOUR);
            }
            let unit = |name: &str, hours: u32| {
                let path = deps.join(name);
                fs::write(&path, "x").unwrap();
                aged(&path, hours * HOUR);
            };
            // ^ A source changed a day ago: a unit built before it is built again before any use, and
            // the one built since has the objects of two sessions. A dependency never changes.
            fs::write(main.join("lib.rs"), "x").unwrap();
            aged(&main.join("lib.rs"), 36 * HOUR);
            let dep_info = |name: &str, source: &str, hours: u32| {
                let path = deps.join(name);
                fs::write(&path, format!("x.d: {source}\n\n{source}:\n")).unwrap();
                aged(&path, hours * HOUR);
            };
            dep_info("app-1111111111111111.d", "lib.rs", 48);
            unit("libapp-1111111111111111.rlib", 48);
            dep_info("app-2222222222222222.d", "lib.rs", 30);
            unit("app-2222222222222222.cgu.s1.rcgu.o", 31);
            unit("app-2222222222222222.cgu.s2.rcgu.o", 30);
            dep_info("dep-3333333333333333.d", "/nowhere/dep.rs", 48);
            unit("libdep-3333333333333333.rlib", 48);
            unit("libdep-4444444444444444.rlib", 0);
            let kept = |folder: &Path| {
                let mut names: Vec<String> = fs::read_dir(folder)
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect();
                names.sort();
                names
            };

            // ^ No cargo lock: not a profile cargo made.
            assert_eq!(prune_main(&main, 24 * HOUR, true), 0);
            let lock = profile.join(".cargo-lock");
            let build = File::create(&lock).unwrap();
            assert!(crate::fs_util::flock(build.as_raw_fd(), true).unwrap());
            assert_eq!(prune_main(&main, 24 * HOUR, true), 0, "cargo builds");
            assert_eq!(kept(&deps).len(), 8);
            drop(build);

            assert_eq!(prune_main(&main, Duration::ZERO, false), 0);
            assert_eq!(kept(&incremental), ["app-now", "app-old", "app-today"]);
            assert_eq!(prune_main(&main, 24 * HOUR, false), 1);
            assert_eq!(kept(&incremental), ["app-now", "app-today"]);
            assert_eq!(
                kept(&deps),
                [
                    "app-2222222222222222.cgu.s2.rcgu.o",
                    "app-2222222222222222.d",
                    "dep-3333333333333333.d",
                    "libdep-3333333333333333.rlib",
                    "libdep-4444444444444444.rlib",
                ]
            );
            assert_eq!(prune_main(&main, 24 * HOUR, true), 1, "low disk");
            assert_eq!(kept(&incremental), ["app-now"]);
        }
    }
}

#[allow(dead_code)]
pub mod replace {
    //! A host whose own code cannot end its turn: a deploy reaches a host only before its next
    //! turn, so one that hangs inside a turn under an older wsx never follows. Callers replace it:
    //! a deploy, a starting chat host, `call_task_host` and `ensure_lead` find a host that runs an older wsx and whose
    //! turn shows no agent output past `stall::turn_quiet_ms`, stop it and its agent's tree, and
    //! start one on this wsx. ref: docs/tasks.md "Host" (A host hung in a turn)

    use super::chat_host::{ChatEvent, ChatResponse};
    use super::status::span;
    use super::store::{self, ChatDir, TaskDir};
    use super::{stall, HostRequest, LogEvent, TaskRecord, TaskState};
    use crate::config::project::load_task_config;
    use crate::model::workspace::TaskConfig;
    use serde::{Deserialize, Serialize};
    use std::path::{Path, PathBuf};

    /// The turn a host hands over to the next one, in its task folder.
    pub const HANDOFF_FILE: &str = "handoff.txt";
    /// Set on every agent, `<host pid>-<n>`: the processes of its tree that left its process
    /// group still carry it, so a host's agents are found by its pid.
    pub const TREE_ENV: &str = "WSX_AGENT_TREE";

    /// The wsx file a host was started as. A deploy that replaces it makes a running host
    /// exec the new file before its next agent start, so the agent gets the new launch. A host
    /// sends it in its status answer, so a caller can tell a host that runs an older wsx.
    /// ref: docs/tasks.md "Host"
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Binary {
        path: PathBuf,
        identity: String,
    }

    impl Binary {
        /// The path the host was started with (its argv[0], which `task new` and `say` make
        /// absolute), else the running file.
        pub fn capture() -> Option<Self> {
            let path = std::env::args_os()
                .next()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| std::env::current_exe().ok())?;
            let identity = crate::runtime::binary_identity(&path).ok()?;
            Some(Self { path, identity })
        }

        /// True when another file is now at the path (`behind`).
        pub fn replaced(&self) -> bool {
            behind(Some(self))
        }

        /// Replace this process with the file now at the path and the same arguments; the
        /// pane and its pid stay. Returns only when that file could not start.
        pub fn exec(&self) -> std::io::Error {
            use std::os::unix::process::CommandExt;
            std::process::Command::new(&self.path)
                .args(std::env::args_os().skip(1))
                .exec()
        }
    }

    /// True when a host that answered with `binary` runs an older wsx than the file now at its
    /// path; a host from before this answer names none, and is older. A missing file is not
    /// followed.
    pub fn behind(binary: Option<&Binary>) -> bool {
        binary.is_none_or(|binary| {
            crate::runtime::binary_identity(&binary.path).is_ok_and(|now| now != binary.identity)
        })
    }

    /// A turn with no agent output past the quiet bound: when it started and how long it is quiet.
    struct Hung {
        started_ms: u64,
        quiet_ms: u64,
    }

    impl Hung {
        /// The one log entry of a replacement.
        fn reason(&self, now_ms: u64) -> String {
            format!(
            "the host ran an older wsx and its turn, started {} ago, had no agent output for {}: replaced by a host on this wsx",
            span(now_ms.saturating_sub(self.started_ms)),
            span(self.quiet_ms)
        )
        }
    }

    /// The quiet bound of a host's own turn in the project at `main`; `fallback_secs` is the check
    /// timeout when its settings cannot be read.
    fn bound_ms(main: &Path, fallback_secs: Option<u64>) -> u64 {
        let timeout = load_task_config(main).map_or_else(
            |_| fallback_secs.unwrap_or_else(|| TaskConfig::default().check_timeout_secs),
            |config| config.check_timeout_secs,
        );
        stall::turn_quiet_ms(timeout)
    }

    /// The task's turn when it is hung in a host that runs an older wsx: `working`, with no output
    /// of its worker (`stall::progress_ms`) past the bound, and a host that answers as older.
    fn task_hung(dir: &TaskDir, record: &TaskRecord, now_ms: u64) -> Option<Hung> {
        if record.state != TaskState::Working {
            return None;
        }
        let quiet_ms = now_ms.saturating_sub(stall::progress_ms(dir, record));
        if quiet_ms <= bound_ms(&record.project_path, Some(record.check_timeout_secs)) {
            return None;
        }
        let answer =
            super::call_host(&dir.socket_path(), &HostRequest::Status, stall::PROBE).ok()?;
        behind(answer.binary.as_ref()).then_some(Hung {
            started_ms: record.state_unix_ms,
            quiet_ms,
        })
    }

    /// Replace the task's host when its turn hangs in an older wsx (`task_hung`): close its
    /// session, stop its agent's tree, log one `stopped` entry, hand the turn over and start a
    /// host on this wsx, which resumes the conversation as a host that followed a deploy does.
    /// True when it did.
    pub(super) fn replace_hung_task(dir: &TaskDir) -> anyhow::Result<bool> {
        let Ok(record) = dir.read_record() else {
            return Ok(false);
        };
        let now_ms = super::now_unix_ms();
        let Some(hung) = task_hung(dir, &record, now_ms) else {
            return Ok(false);
        };
        let id = record.id.to_string();
        let pid = host_pid(&["task", "host", &dir.project_id, &id]);
        let exe = std::env::current_exe()?;
        super::restart_host(dir, &record, &exe, || {
            stop_tree(pid);
            let reason = hung.reason(now_ms);
            let _ = dir.append(LogEvent::Stopped {
                reason: reason.clone(),
            });
            let text = format!(
                "{reason}. Your last turn was stopped. Continue the task from where it stopped."
            );
            let _ = dir.write_file(HANDOFF_FILE, text.as_bytes());
        })?;
        Ok(true)
    }

    /// The lead's or a chat's turn when it is hung in a host that runs an older wsx: it
    /// answered `busy` and as older, and its log has no agent line, delivery or reply past the
    /// bound.
    fn chat_hung(dir: &ChatDir, main: &Path, answer: &ChatResponse) -> Option<Hung> {
        if !answer.busy || !behind(answer.binary.as_ref()) {
            return None;
        }
        let log = dir.read_log().ok()?;
        let started_ms = log
            .iter()
            .rev()
            .find(|entry| matches!(entry.event, ChatEvent::Delivered { .. }))?
            .unix_ms;
        let output_ms = log
            .iter()
            .rev()
            .find(|entry| {
                matches!(
                    entry.event,
                    ChatEvent::Delivered { .. }
                        | ChatEvent::Agent { .. }
                        | ChatEvent::Reply { usage: Some(_), .. }
                )
            })?
            .unix_ms;
        let quiet_ms = super::now_unix_ms().saturating_sub(output_ms);
        (quiet_ms > bound_ms(main, None)).then_some(Hung {
            started_ms,
            quiet_ms,
        })
    }

    /// Close the lead's or the chat's host when its turn hangs in an older wsx
    /// (`chat_hung`), stop its agent's tree and log one `stopped` entry; the caller starts the
    /// new host, whose restore queues the turn's messages again. True when it did.
    pub(super) fn close_hung_chat(
        dir: &ChatDir,
        main: &Path,
        answer: &ChatResponse,
    ) -> anyhow::Result<bool> {
        let Some(hung) = chat_hung(dir, main, answer) else {
            return Ok(false);
        };
        stop_host(dir, main)?;
        dir.append(ChatEvent::Stopped {
            reason: hung.reason(super::now_unix_ms()),
        })?;
        Ok(true)
    }

    /// Close the chat's host session and stop its agent's tree: a hung host, or a fork whose first
    /// message did not reach it (the owner's `/new`).
    pub fn stop_host(dir: &ChatDir, main: &Path) -> anyhow::Result<()> {
        let args = dir.host_args();
        let pid = host_pid(&args.iter().map(String::as_str).collect::<Vec<_>>());
        super::close_session(&format!("task-{}", dir.name()), main)?;
        stop_tree(pid);
        Ok(())
    }

    /// After a wsxd cold start: bring back what the cold start did not restore, since a session
    /// wsx launched for its own program is not recreated (docs/daemon-state-store.md "Sessions that
    /// end with their program"). The host of every open task of the registered projects among
    /// `projects` whose session is gone starts again (it resumes its wait: a usage limit, the
    /// check queue, an `after` dependency, an auto land), and so does the repo service of each
    /// project that has a task store. `wsx` is the file the sessions run. Each error names the
    /// task or service that did not start. `keep_going` is asked before each project, task and
    /// service: a daemon that is stopping ends the pass.
    /// ref: docs/tasks.md "Host" (After a wsxd cold start)
    pub fn revive(wsx: &Path, projects: &[PathBuf], keep_going: &dyn Fn() -> bool) -> Vec<String> {
        let mut errors = Vec::new();
        let Ok((config, _)) = crate::config::global::GlobalConfig::load() else {
            return errors;
        };
        for project in &config.projects {
            if !keep_going() {
                break;
            }
            if !projects
                .iter()
                .any(|known| crate::fs_util::same_folder(known, &project.path))
            {
                continue;
            }
            let project_id = store::project_id(&project.name, &project.path);
            for (dir, record) in super::view::project_tasks(&project_id).unwrap_or_default() {
                if !keep_going() {
                    return errors;
                }
                let Ok(record) = record else { continue };
                let silent = || {
                    super::call_host(
                        &dir.socket_path(),
                        &HostRequest::Status,
                        std::time::Duration::from_secs(2),
                    )
                    .is_err()
                };
                if record.state.is_open()
                    && !super::host_pane_live(&record).unwrap_or(true)
                    && silent()
                {
                    if let Err(error) = super::restart_host(&dir, &record, wsx, || ()) {
                        errors.push(format!("task t{}: {error:#}", dir.id));
                    }
                }
            }
            if keep_going() && store::project_dir(&project_id).is_ok_and(|dir| dir.is_dir()) {
                let launch = |label, argv| {
                    crate::ops::create_session_launch(
                        &crate::runtime::Client::local(),
                        &config,
                        &project.path,
                        label,
                        argv,
                        None,
                    )
                    .map(drop)
                };
                if let Err(error) =
                    super::owner::ensure_repo(&project.name, &project.path, wsx, launch)
                {
                    errors.push(format!("repo service of {}: {error:#}", project.name));
                }
            }
        }
        errors
    }

    /// After a deploy and when a project's chat host starts: replace each hung host that runs
    /// an older wsx, of every registered project.
    /// A host that answers no status is left to `call_task_host` and `ensure_lead`.
    pub fn sweep() -> Vec<String> {
        let mut errors = Vec::new();
        let Ok((config, _)) = crate::config::global::GlobalConfig::load() else {
            return errors;
        };
        let Ok(exe) = std::env::current_exe() else {
            return errors;
        };
        for project in &config.projects {
            let project_id = store::project_id(&project.name, &project.path);
            for (dir, record) in super::view::project_tasks(&project_id).unwrap_or_default() {
                if record.is_ok_and(|record| record.state == TaskState::Working) {
                    if let Err(error) = replace_hung_task(&dir) {
                        errors.push(format!("task t{}: {error:#}", dir.id));
                    }
                }
            }
            // ^ The repo's service: one that runs but answers nothing is closed and started again.
            // Only a repo with a store has one (`project_dir` exists once a task or a chat made it).
            if store::project_dir(&project_id).is_ok_and(|dir| dir.is_dir()) {
                let launch = |label, argv| {
                    crate::ops::create_session_launch(
                        &crate::runtime::Client::local(),
                        &config,
                        &project.path,
                        label,
                        argv,
                        None,
                    )
                    .map(drop)
                };
                if let Err(error) =
                    super::owner::ensure_repo_with(&project.name, &project.path, &exe, launch, true)
                {
                    errors.push(format!("repo service of {}: {error:#}", project.name));
                }
            }
            for dir in super::chats::open_chats(&project_id) {
                let answer = super::call_socket::<_, ChatResponse>(
                    &dir.socket_path(),
                    &super::chat_host::ChatRequest::Status,
                    stall::PROBE,
                );
                if answer.is_ok_and(|answer| chat_hung(&dir, &project.path, &answer).is_some()) {
                    let launch = |label, argv| {
                        crate::ops::create_session_launch(
                            &crate::runtime::Client::local(),
                            &config,
                            &project.path,
                            label,
                            argv,
                            None,
                        )
                        .map(drop)
                    };
                    let chat = dir.named();
                    if let Err(error) =
                        super::owner::ensure_lead(&project.name, &project.path, &exe, chat, launch)
                    {
                        errors.push(format!("{} of {}: {error:#}", dir.name(), project.name));
                    }
                }
            }
        }
        errors
    }

    /// The pid of the running host whose arguments after the program are `args`. A host and its
    /// callers share `TMPDIR` (`store::socket_dir`), so a host with another one is of another
    /// store (a second scenario on the machine with the same project name) and is not matched.
    pub(super) fn host_pid(args: &[&str]) -> Option<libc::pid_t> {
        use std::os::unix::ffi::OsStrExt;
        let tmpdir = std::env::var_os("TMPDIR");
        crate::process::find(|argv, env| {
            argv.len() == args.len() + 1
                && argv[1..]
                    .iter()
                    .zip(args)
                    .all(|(have, want)| *have == want.as_bytes())
                && env
                    .iter()
                    .find_map(|variable| variable.strip_prefix(b"TMPDIR="))
                    == tmpdir.as_deref().map(|value| value.as_bytes())
        })
        .into_iter()
        .next()
    }

    /// Stop every process that carries the agent mark of the host `pid` (`TREE_ENV`): its agents
    /// and their tool processes, which a closed host session leaves running.
    pub(super) fn stop_tree(pid: Option<libc::pid_t>) {
        let Some(pid) = pid else {
            return;
        };
        let prefix = format!("{TREE_ENV}={pid}-");
        crate::process::stop_found(
            |_, env| {
                env.iter()
                    .any(|variable| variable.starts_with(prefix.as_bytes()))
            },
            crate::process::STOP_GRACE,
        );
    }
}

#[allow(dead_code)]
pub mod stall {
    //! Stalls: an open task that stays in one state while its cause is gone or nothing moves.
    //! A state change is an event already; this finds what produces none. The chat host looks
    //! every `SWEEP` and reports each stall once. ref: docs/tasks.md "Chat host" (Stalls)

    use super::status::{self, span};
    use super::store::{self, TaskDir};
    use super::{call_host, test_secs, view, HostRequest, LogEvent, TaskRecord, TaskState, WaitOn};
    use crate::config::project::load_task_config;
    use crate::model::workspace::OwnerReminderConfig;
    use serde::{Deserialize, Serialize};
    use std::path::Path;
    use std::time::Duration;

    const SWEEP: Duration = Duration::from_secs(10);
    /// `SWEEP`, or the seconds in `WSX_TEST_STALL_SWEEP_SECS`: for the task scenario only.
    pub fn sweep() -> Duration {
        test_secs("WSX_TEST_STALL_SWEEP_SECS", SWEEP)
    }
    /// A stall seen only in the present must last this long: two disk polls of the task host
    /// (30 s each), and longer than a host's exec handoff or a land's rebase holds its socket.
    const GRACE: Duration = Duration::from_secs(60);
    /// `GRACE`, or the seconds in `WSX_TEST_STALL_GRACE_SECS`: for the task scenario only, which
    /// would otherwise wait a minute per stall. ref: docs/tasks.md "Chat host" (Stalls)
    pub fn grace() -> Duration {
        test_secs("WSX_TEST_STALL_GRACE_SECS", GRACE)
    }
    /// The event name of the owner's reminder post; the web server pushes such a post as a reminder.
    pub const REMINDER_EVENT: &str = "waits on you";
    /// A wait for another task to land that lasts this long is a stall.
    const AFTER_STALL_SECS: u64 = 24 * 60 * 60;
    /// The longest silence of a worker that still runs: a background job's wait or one check
    /// (`tasks.checkTimeoutSeconds`), plus one Bash call (Claude's 10 minute maximum).
    const BASH_MAX_SECS: u64 = 10 * 60;
    pub(super) const PROBE: Duration = Duration::from_secs(2);
    const LAST_ENTRY_CHARS: usize = 120;
    const REMINDER_REASON_CHARS: usize = 160;

    pub struct Stall {
        /// The same stall keeps its marker; progress or a new wait makes a new one.
        pub marker: String,
        /// `waiting on disk for 3 h 10 min; free 53.0 GB, it needs 7.1 GB (tasks.minFreeGb is 3)`.
        pub words: String,
        /// The cause alone, for the owner: never a quoted log line.
        pub why: String,
    }

    /// The stall of an open task, if it has one now.
    pub fn find(dir: &TaskDir, record: &TaskRecord, now_ms: u64) -> Option<Stall> {
        running(dir, record, now_ms).or_else(|| after_wait(record, now_ms))
    }

    /// A reminder due for the owner: one push per `step` of an owner wait.
    pub struct OwnerReminder {
        /// 0 after `first_hours` of the wait, then one more each `every_hours`.
        pub step: u64,
        /// How long a step lasts: how long its sent key counts.
        pub every_secs: u64,
        /// When the wait began: with the task and the step, the push's key (a new wait is a new key).
        pub since_unix_ms: u64,
        /// The push's one line: the wait's time and its reason line; no path, log or env text of ours.
        pub words: String,
    }

    /// The owner's reminder of an open task that waits on the owner (`status::waits_on`, not a
    /// guess from state names) for `first_hours`, and again each `every_hours` while it waits.
    /// A wait that ended (answered, closed, landed) has none. ref: docs/tasks.md "Chat host" (Stalls)
    /// An owner wait is no stall. `set` is the project's `tasks.ownerReminder`.
    pub fn owner_wait(
        dir: &TaskDir,
        record: &TaskRecord,
        set: &OwnerReminderConfig,
        now_ms: u64,
    ) -> Option<OwnerReminder> {
        if !set.enabled {
            return None;
        }
        let on = status::waits_on(dir, record, status::land_auto(record))
            .filter(|on| on.kind == status::Holder::Owner)?;
        let waited = Duration::from_millis(now_ms.saturating_sub(on.since_unix_ms));
        let after_first = waited.checked_sub(Duration::from_secs(set.first_hours * 3600))?;
        let every_secs = set.every_hours * 3600;
        // ^ The reason line is the worker's or host's own first line, clipped: never the log.
        let reason = match (status::lead_ask(record), &record.waiting) {
            (Some(ask), _) => ask.quote,
            (None, Some(waiting)) => waiting.reason.clone(),
            (None, None) => status::status(dir, record, &Default::default(), now_ms).label,
        };
        Some(OwnerReminder {
            step: after_first.as_secs() / every_secs,
            every_secs,
            since_unix_ms: on.since_unix_ms,
            words: format!(
                "{REMINDER_EVENT} for {}: {}",
                span(waited.as_millis() as u64),
                view::clip(&reason, REMINDER_REASON_CHARS)
            ),
        })
    }

    /// A wait for another task (`wsx task after`) still open after `AFTER_STALL_SECS`: reported
    /// once. The wait ends by itself when that task lands or closes.
    /// ref: docs/tasks.md "After another task"
    fn after_wait(record: &TaskRecord, now_ms: u64) -> Option<Stall> {
        let after = record.after.as_ref()?;
        let waited = now_ms.saturating_sub(after.since_unix_ms);
        (waited >= AFTER_STALL_SECS * 1000).then(|| Stall {
            marker: format!("after {}", after.since_unix_ms),
            words: format!(
                "{} for {}; waiting for #{} to land",
                record.state.as_str(),
                span(waited),
                after.task
            ),
            why: format!("waiting for #{} to land", after.task),
        })
    }

    /// The stall of an open task the host runs or queues (a disk or limit wait), if it has one now.
    fn running(dir: &TaskDir, record: &TaskRecord, now_ms: u64) -> Option<Stall> {
        let waiting = record.waiting.as_ref();
        let hosted = match record.state {
            TaskState::Working | TaskState::Checking => true,
            TaskState::Waiting => waiting.is_some_and(|w| w.on.by_host()),
            // ^ Its host runs the review job (docs/tasks.md "Review").
            TaskState::Ready => status::under_review(dir, record, status::land_auto(record)),
            _ => false,
        };
        if !hosted {
            return None;
        }
        let state = match waiting {
            Some(w) if record.state == TaskState::Waiting => {
                format!("waiting on {}", w.on.as_str())
            }
            Some(w) => format!("{}, waiting on {}", record.state.as_str(), w.on.as_str()),
            None => record.state.as_str().to_string(),
        };
        let lasted = span(now_ms.saturating_sub(record.state_unix_ms.max(record.created_unix_ms)));
        let stall = |marker: String, evidence: String, why: String| Stall {
            marker,
            words: format!("{state} for {lasted}; {evidence}"),
            why,
        };
        let progress = progress_ms(dir, record);
        if !host_answers(dir) {
            return Some(stall(
                format!("host {progress}"),
                format!(
                    "its host does not answer; {}",
                    last_entry(dir, progress, now_ms)
                ),
                "its host does not answer".into(),
            ));
        }
        let Some(waiting) = waiting else {
            return Turn::overdue(&dir.path, now_ms).map(|turn| {
                let why = format!("no output for {}", span(now_ms - turn.output_ms));
                let evidence = format!("its {}", silent(dir, &turn, now_ms));
                stall(format!("quiet {}", turn.output_ms), evidence, why)
            });
        };
        // ^ What shows the wait's cause is gone: a disk wait queues only once there is space.
        let cause = match waiting.on {
            WaitOn::Disk => {
                let min_gb = load_task_config(&record.project_path)
                    .map_or(5, |settings| settings.min_free_gb);
                let need = super::build::disk_need(record, min_gb).total_mb();
                store::free_mb(&record.working_copy)
                    .filter(|free_mb| *free_mb >= need)
                    .map(|free_mb| {
                        format!(
                            "free {:.1} GB, it needs {:.1} GB (tasks.minFreeGb is {min_gb})",
                            free_mb as f64 / 1024.0,
                            need as f64 / 1024.0
                        )
                    })
            }
            WaitOn::Limit => waiting
                .until_ms
                .filter(|until_ms| *until_ms < now_ms)
                .map(|until_ms| format!("its usage limit reset {} ago", span(now_ms - until_ms))),
            _ => None,
        };
        match status::queue(&waiting.reason).and_then(|queue| status::task_label(queue.holder)) {
            Some((project, id)) => {
                let holder = holder_stall(&record.project_id, project, id, now_ms)?;
                let queued = format!("queued behind {project} t{id}, {holder}");
                let why = format!("queued behind {project} t{id}, which does not move");
                Some(stall(
                    format!(
                        "{} {} behind {project} t{id}",
                        waiting.on.as_str(),
                        record.state_unix_ms
                    ),
                    cause.map_or(queued.clone(), |cause| format!("{cause}; {queued}")),
                    why,
                ))
            }
            None => cause.map(|cause| {
                stall(
                    format!("{} {}", waiting.on.as_str(), record.state_unix_ms),
                    cause.clone(),
                    cause,
                )
            }),
        }
    }

    /// Why an open task is stuck now, for a page that reads it once: `find`, after `GRACE` with no
    /// write and past a limit's reset, as a read has no sweep that saw it before.
    /// ref: docs/web-client-tasks.md "Task in its topic"
    pub fn stuck(dir: &TaskDir, record: &TaskRecord, now_ms: u64) -> Option<String> {
        let stall = running(dir, record, now_ms)?;
        let until = record.waiting.as_ref().and_then(|waiting| waiting.until_ms);
        let settled = progress_ms(dir, record).max(until.unwrap_or(0));
        (now_ms.saturating_sub(settled) > grace().as_millis() as u64).then_some(stall.why)
    }

    /// How long a turn may run with no output before its host ends it: one check
    /// (`check_timeout_secs`, `tasks.checkTimeoutSeconds`) plus one Bash call, or the seconds in the
    /// file `WSX_TEST_TURN_QUIET_FILE` names while it exists (for the task scenario only, around its
    /// hung turns: its other fixtures keep a turn quiet on a gate longer than that). The host puts
    /// it in the turn's record (`Turn`). ref: docs/tasks.md "Agents"
    pub fn turn_quiet_ms(check_timeout_secs: u64) -> u64 {
        std::env::var_os("WSX_TEST_TURN_QUIET_FILE")
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|secs| secs.trim().parse::<u64>().ok())
            .map_or((check_timeout_secs + BASH_MAX_SECS) * 1000, |secs| {
                secs * 1000
            })
    }

    /// The turn record's file in a task's, the lead's or a chat's folder.
    pub(super) const TURN_FILE: &str = "turn.json";

    /// The one record of an agent turn, for workers, the lead and chats alike: its host writes
    /// it at the start, at each line of the agent and at the end, as `turn.json` in its folder (the
    /// next turn overwrites it). The host ends a turn whose `deadline_ms` passes (`hung_turn`); the
    /// stall sweep, `stuck` and `wsx task why` read the same record, so liveness has one clock and
    /// one bound. ref: docs/tasks.md "Agents" (Turn record)
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Turn {
        pub started_ms: u64,
        /// `<adapter>/<model>` that runs the turn.
        pub agent: String,
        /// The agent's last line, or the turn's start.
        pub output_ms: u64,
        /// The quiet bound the turn started with (`turn_quiet_ms`).
        pub quiet_ms: u64,
        /// `output_ms` plus `quiet_ms`: past it with no line, the host ends the turn.
        pub deadline_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ended: Option<TurnEnd>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct TurnEnd {
        pub unix_ms: u64,
        /// The result's first line, the error, or what ended the turn (a stop, a close).
        pub reason: String,
    }

    impl Turn {
        /// A turn that starts now on `agent` in `folder`, ended by its host after `quiet_ms` with
        /// no line from the agent.
        pub fn start(folder: &Path, agent: String, quiet_ms: u64) -> Self {
            let now = super::now_unix_ms();
            let turn = Self {
                started_ms: now,
                agent,
                output_ms: now,
                quiet_ms,
                deadline_ms: now + quiet_ms,
                ended: None,
            };
            turn.save(folder);
            turn
        }

        /// A line of the agent: the quiet clock starts again. Only the agent's own lines call it,
        /// so what the lead or the host writes never moves the deadline.
        pub fn output(&mut self, folder: &Path) {
            self.output_ms = super::now_unix_ms();
            self.deadline_ms = self.output_ms + self.quiet_ms;
            self.save(folder);
        }

        /// End the turn with `reason`; the record stays until the next turn.
        pub fn end(mut self, folder: &Path, reason: &str) {
            self.ended = Some(TurnEnd {
                unix_ms: super::now_unix_ms(),
                reason: view::clip(reason.lines().next().unwrap_or_default(), LAST_ENTRY_CHARS),
            });
            self.save(folder);
        }

        /// How long until the deadline.
        pub fn left(&self) -> Duration {
            Duration::from_millis(self.deadline_ms.saturating_sub(super::now_unix_ms()))
        }

        /// How long the agent has written no line.
        pub fn quiet(&self) -> Duration {
            Duration::from_millis(super::now_unix_ms().saturating_sub(self.output_ms))
        }

        /// The record in `folder`, if a turn ran there.
        pub fn read(folder: &Path) -> Option<Self> {
            let path = folder.join(TURN_FILE);
            crate::saved::tolerant(&std::fs::read(&path).ok()?, &path, &[]).ok()
        }

        /// The open turn in `folder` past its deadline: its host did not end it (an older host,
        /// or one whose loop does not run).
        fn overdue(folder: &Path, now_ms: u64) -> Option<Self> {
            Self::read(folder).filter(|turn| turn.ended.is_none() && now_ms > turn.deadline_ms)
        }

        /// ^ A failed write leaves the readers the last record; the host keeps its own in memory.
        fn save(&self, folder: &Path) {
            let written = serde_json::to_vec(self)
                .map_err(anyhow::Error::from)
                .and_then(|bytes| {
                    crate::workspace::replace_private_file(&folder.join(TURN_FILE), &bytes)
                });
            if let Err(error) = written {
                eprintln!("cannot write the turn record: {error:#}");
            }
        }
    }

    /// "turn on claude/opus is past its quiet bound of 30 min; its last output 2 h ago; ...".
    fn silent(dir: &TaskDir, turn: &Turn, now_ms: u64) -> String {
        format!(
            "turn on {} is past its quiet bound of {}; {}",
            turn.agent,
            span(turn.quiet_ms),
            last_entry(dir, turn.output_ms, now_ms)
        )
    }

    /// Why the holder a task queues behind does not hold its slot as it should, or `None`.
    /// A dead holder frees its `flock` at once, so what stalls a queue is a holder that holds
    /// without running, whose host is gone or that makes no progress.
    fn holder_stall(own_project_id: &str, project: &str, id: u32, now_ms: u64) -> Option<String> {
        let (dir, holder) = holder_record(own_project_id, project, id)?;
        if !matches!(holder.state, TaskState::Working | TaskState::Checking) {
            return Some(format!("which is {}", holder.state.as_str()));
        }
        if !host_answers(&dir) {
            return Some("whose host does not answer".into());
        }
        Turn::overdue(&dir.path, now_ms)
            .map(|turn| format!("whose {}", silent(&dir, &turn, now_ms)))
    }

    /// The record of `<project> t<id>`: this project first, else any project with that name.
    fn holder_record(
        own_project_id: &str,
        project: &str,
        id: u32,
    ) -> Option<(TaskDir, TaskRecord)> {
        let mut ids = vec![own_project_id.to_string()];
        if let Ok(entries) = std::fs::read_dir(crate::workspace::project_runtime_root()) {
            ids.extend(
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_string)),
            );
        }
        ids.iter().find_map(|project_id| {
            let dir = TaskDir::open(project_id, id).ok()?;
            let record = dir.read_record().ok()?;
            (record.project == project).then_some((dir, record))
        })
    }

    fn host_answers(dir: &TaskDir) -> bool {
        call_host(&dir.socket_path(), &HostRequest::Status, PROBE).is_ok()
    }

    /// The newest output of the task's worker, in unix ms: the last agent, blocked, result, checks
    /// or check-run entry of the log, or the state's start (a new turn). An entry the lead or
    /// the host wrote (a message of any kind, `after`, `hold`, a land notice) is no progress: it
    /// would restart the quiet clock of a hung worker. ref: docs/tasks.md "Chat host" (Stalls)
    pub fn progress_ms(dir: &TaskDir, record: &TaskRecord) -> u64 {
        let output = dir
            .last_entry(|entry| {
                matches!(
                    entry.event,
                    LogEvent::Agent { .. }
                        | LogEvent::Blocked { .. }
                        | LogEvent::Result { .. }
                        | LogEvent::Checks { .. }
                        | LogEvent::CheckRun { .. }
                )
                .then_some(entry.unix_ms)
            })
            .ok()
            .flatten()
            .unwrap_or(0);
        output.max(record.state_unix_ms.max(record.created_unix_ms))
    }

    /// "its last output 2 h ago; its log ends with agent \"cargo build\"".
    fn last_entry(dir: &TaskDir, progress: u64, now_ms: u64) -> String {
        let ago = span(now_ms.saturating_sub(progress));
        let entry = dir
            .last_entry(|entry| serde_json::to_value(entry).ok())
            .ok()
            .flatten()
            .unwrap_or_default();
        match entry["kind"].as_str() {
            Some(kind) => {
                let text = entry["text"].as_str().or(entry["reason"].as_str());
                let text = text.map_or(String::new(), |text| {
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    format!(" \"{}\"", view::clip(&text, LAST_ENTRY_CHARS))
                });
                format!("its last output {ago} ago; its log ends with {kind}{text}")
            }
            None => format!("its last output {ago} ago"),
        }
    }
}

#[allow(dead_code)]
pub mod copy {
    //! A task's working copy: its own git worktree holding a copy-on-write clone
    //! of the main checkout's files, so builds start warm.
    //! ref: docs/tasks.md "Working copy"

    use super::view::short_commit;
    use super::{now_unix_ms, Dropped, TaskRecord, TaskState};
    use crate::config::project::load_task_config;
    use crate::git::{git_cmd, run_clearing_stale_lock, worktree::list_worktrees, LockCleared};
    use anyhow::{bail, Context, Result};
    use serde::Serialize;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::SystemTime;

    /// The scratch folder of a checkout (the owner's convention for temp and generated files).
    pub const SCRATCH_DIR: &str = ".work";

    #[derive(Debug, Clone)]
    pub struct WorkingCopy {
        pub path: PathBuf,
        pub branch: String,
        pub base: String,
    }

    fn branch_name(id: u32) -> String {
        format!("wsx/t{id}")
    }

    /// `<parent>/<repo>-t<n>`: the main checkout's volume, so the clone shares blocks.
    fn working_copy_path(main: &Path, id: u32) -> Result<PathBuf> {
        working_copy_path_named(main, &format!("t{id}"))
    }

    /// `<parent>/<repo>-<suffix>` beside the main checkout.
    pub fn working_copy_path_named(main: &Path, suffix: &str) -> Result<PathBuf> {
        let parent = main
            .parent()
            .context("the main checkout has no parent folder")?;
        let name = main
            .file_name()
            .context("the main checkout has no name")?
            .to_string_lossy();
        Ok(parent.join(format!("{name}-{suffix}")))
    }

    /// The main repository's git folder, as `git rev-parse --git-common-dir` names it.
    pub fn git_common_dir(repo: &Path) -> Result<PathBuf> {
        let text = git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        Ok(PathBuf::from(text.trim()))
    }

    fn git(repo: &Path, args: &[&str]) -> Result<String> {
        let output = git_cmd(repo)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .with_context(|| format!("cannot run git {}", args.join(" ")))?;
        finished(args, output)
    }

    /// How long a read-only git call of the ledger and the land check waits.
    pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

    /// `git` that reads and gives up after `READ_TIMEOUT`: a git that hangs is an error (an
    /// `io::Error` of kind `TimedOut` at the root), not a caller that waits for ever.
    pub fn read(repo: &Path, args: &[&str]) -> Result<String> {
        let output = crate::git::output_with_timeout(git_cmd(repo).args(args), READ_TIMEOUT)
            .with_context(|| format!("cannot run git {}", args.join(" ")))?;
        finished(args, output)
    }

    /// `git` for a step that takes the checkout's index lock; a stale one is cleared and the
    /// step runs again. ref: docs/tasks.md "Landing"
    fn git_clearing_lock(repo: &Path, args: &[&str]) -> Result<(String, Option<LockCleared>)> {
        let (output, cleared) = run_clearing_stale_lock(repo, args)
            .with_context(|| format!("cannot run git {}", args.join(" ")))?;
        let text = finished(args, output).map_err(|error| match &cleared {
            // ^ The caller never sees `cleared` of a step that failed: say it here.
            Some(lock) => anyhow::anyhow!(
                "{error:#}; wsx had removed the stale {} ({} s old) first",
                lock.path.display(),
                lock.age_s
            ),
            None => error,
        })?;
        Ok((text, cleared))
    }

    fn finished(args: &[&str], output: std::process::Output) -> Result<String> {
        if !output.status.success() {
            bail!(
                "git {} exited {}: {}",
                args.join(" "),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub fn resolve_commit(repo: &Path, revision: &str) -> Result<String> {
        git(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{revision}^{{commit}}"),
            ],
        )
        .with_context(|| format!("{revision} is not a commit in {}", repo.display()))
    }

    pub fn tree(repo: &Path, revision: &str) -> Result<String> {
        git(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{revision}^{{tree}}"),
            ],
        )
        .with_context(|| format!("{revision} has no tree in {}", repo.display()))
    }

    /// HEAD's tree when the checkout has no change, untracked files included; otherwise `None`.
    pub fn clean_tree(checkout: &Path) -> Result<Option<String>> {
        if !git(
            checkout,
            &["status", "--porcelain", "--untracked-files=all"],
        )?
        .is_empty()
        {
            return Ok(None);
        }
        tree(checkout, "HEAD").map(Some)
    }

    /// Create the working copy. On failure nothing is left: no folder, worktree or branch.
    pub fn create(main: &Path, base_revision: &str, id: u32) -> Result<WorkingCopy> {
        let path = working_copy_path(main, id)?;
        let branch = branch_name(id);
        if crate::git::worktree::branch_exists(main, &branch) {
            bail!(
                "branch {branch} already exists in {}; delete it first",
                main.display()
            );
        }
        let base = make(main, base_revision, &path, Some(&branch))?;
        Ok(WorkingCopy { path, branch, base })
    }

    /// A working copy at `path` with no branch, for a run on one commit (a deploy, a release, a
    /// commit's checks). It gets none of the main checkout's `.work`, so what its own holds is the
    /// run's. Returns the commit.
    pub fn create_detached(main: &Path, revision: &str, path: &Path) -> Result<String> {
        make(main, revision, path, None)
    }

    /// Make the worktree at `path` and fill it. On failure nothing is left: no folder,
    /// worktree or branch.
    fn make(main: &Path, revision: &str, path: &Path, branch: Option<&str>) -> Result<String> {
        if main.join(".gitmodules").exists() {
            bail!(
                "{} has submodules; task working copies do not support them yet",
                main.display()
            );
        }
        let base = resolve_commit(main, revision)?;
        if fs::symlink_metadata(path).is_ok() {
            bail!(
                "{} already exists; remove it or close its task first",
                path.display()
            );
        }
        let path_text = path.to_string_lossy().to_string();
        git(
            main,
            &[
                "worktree",
                "add",
                "--no-checkout",
                "--detach",
                &path_text,
                &base,
            ],
        )?;
        if let Err(error) = fill(main, path, &base, branch) {
            return match remove(main, path, branch) {
                Ok(()) => Err(error.context("nothing was left behind")),
                Err(cleanup) => Err(error.context(format!(
                    "cleanup also failed, remove {} by hand: {cleanup:#}",
                    path.display()
                ))),
            };
        }
        Ok(base)
    }

    fn fill(main: &Path, path: &Path, base: &str, branch: Option<&str>) -> Result<()> {
        // ^ Best effort: a copy never fails for it; the land refuses a committed copy of a look picture anyway.
        let _ = exclude_scratch(main);
        let seed = super::build::seed_path(main).zip(super::build::seed_id(main));
        let groups_of = |source: &Path| -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
            let mut groups = if source == main {
                super::build::clone_groups(main, path, |_| true)?
            } else {
                // ^ The seed has the landed copy's files and build output; what git ignores comes
                // from main (a `.env`, an installed `node_modules`).
                let ignored = ignored_entries(main);
                let mut groups = super::build::clone_groups(source, path, |name| {
                    name != super::build::SEED_MARK && !ignored.iter().any(|i| i == name)
                })?;
                let mut from_main: Vec<PathBuf> =
                    ignored.iter().map(|name| main.join(name)).collect();
                from_main.push(main.join(SCRATCH_DIR));
                groups.push((from_main, path.to_path_buf()));
                groups
            };
            if branch.is_none() {
                let scratch = main.join(SCRATCH_DIR);
                for (sources, _) in &mut groups {
                    sources.retain(|source| *source != scratch);
                }
            }
            for (sources, _) in &mut groups {
                sources.retain(|source| fs::symlink_metadata(source).is_ok());
            }
            groups.retain(|(sources, _)| !sources.is_empty());
            Ok(groups)
        };
        // ^ The seed first, then main, each by clone; a volume that cannot clone copies main plainly.
        let from_seed = seed.as_ref().map(|(seed, _)| (seed.as_path(), true));
        let attempts = from_seed.into_iter().chain([(main, true), (main, false)]);
        let mut filled = Err(anyhow::anyhow!("nothing to copy"));
        for (source, copy_on_write) in attempts {
            filled = groups_of(source).and_then(|groups| clone_all(&groups, copy_on_write));
            if filled.is_ok() {
                if let Some((_, id)) = seed.as_ref().filter(|_| source != main) {
                    super::build::mark_seeded(path, id);
                }
                break;
            }
            clear_except_git(path)?;
        }
        filled?;
        // ^ A worktree nested in the main checkout keeps a `.git` file pointing at
        // the main repository's admin folder. Its copy must not exist here.
        for nested in list_worktrees(main)? {
            if let Ok(relative) = nested.path.strip_prefix(main) {
                if !relative.as_os_str().is_empty() {
                    let _ = crate::fs_util::remove_tree(&path.join(relative));
                }
            }
        }
        // ^ Fill the empty index first: `reset --hard` on it rewrites every file with a new
        // mtime, and cargo then rebuilds every workspace crate instead of reusing the clone.
        git(path, &["reset", "--quiet", base])?;
        git(path, &["reset", "--hard", "--quiet", base])?;
        git(path, &["clean", "-fdq"])?;
        if let Some(branch) = branch {
            git(path, &["switch", "--quiet", "-c", branch])?;
        }
        Ok(())
    }

    /// Clone each group's entries into its destination.
    pub(super) fn clone_all(groups: &[(Vec<PathBuf>, PathBuf)], copy_on_write: bool) -> Result<()> {
        groups.iter().try_for_each(|(sources, destination)| {
            clone_entries(sources, destination, copy_on_write)
        })
    }

    /// The top-level entries of `main` that git ignores whole, but its build folder and scratch
    /// folder: what a copy takes from main, not from the seed.
    fn ignored_entries(main: &Path) -> Vec<String> {
        let listed = read(
            main,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
            ],
        )
        .unwrap_or_default();
        listed
            .lines()
            .map(|line| line.trim_end_matches('/'))
            .filter(|name| !name.contains('/') && *name != "target" && *name != SCRATCH_DIR)
            .map(str::to_string)
            .collect()
    }

    /// Make the seed of `main`'s project from `landed`, a copy that just landed: its files and the
    /// build output its checks made with the tasks' settings, without `.work`. A host that cannot
    /// clone copy-on-write makes none. The old seed goes after the new one is whole. A copy whose
    /// build folder is gone (`LogEvent::BuildRemoved`) leaves the seed as it is: one without build
    /// output would take the place of a warm one.
    pub fn seed(main: &Path, landed: &Path) -> Result<()> {
        use super::build::SEED_MARK;
        if fs::symlink_metadata(landed.join("target")).is_err() {
            return Ok(());
        }
        let seed = super::build::seed_path(main).context("no place for the seed")?;
        let next = working_copy_path_named(main, &format!("seed-new-{}", std::process::id()))?;
        // ^ A folder of these names without the mark is not wsx's: it stays and there is no seed.
        for folder in [&seed, &next] {
            if folder.symlink_metadata().is_ok() && !folder.join(SEED_MARK).is_file() {
                bail!("{} is not a seed, it stays", folder.display());
            }
        }
        let _ = crate::fs_util::remove_tree(&next);
        // ^ The identity goes in first, so a half-made seed is still known as one.
        let id = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |at| at.as_nanos())
        );
        let built = fs::create_dir_all(&next)
            .and_then(|()| fs::write(next.join(SEED_MARK), &id))
            .map_err(anyhow::Error::from)
            .and_then(|()| super::build::clone_groups(landed, &next, |name| name != SCRATCH_DIR))
            .and_then(|groups| clone_all(&groups, true));
        if let Err(error) = built {
            let _ = crate::fs_util::remove_tree(&next);
            return Err(error.context("the seed was not made"));
        }
        let _ = crate::fs_util::remove_tree(&seed);
        // ^ Two hosts whose last checks pass at once both get here: the later rename meets the
        // other's seed, and its own half-made one goes rather than wait for `drop_seed`'s hour.
        fs::rename(&next, &seed).or_else(|error| {
            let _ = crate::fs_util::remove_tree(&next);
            Err(error).context("cannot put the seed in place")
        })
    }

    fn clone_entries(entries: &[PathBuf], destination: &Path, copy_on_write: bool) -> Result<()> {
        fs::create_dir_all(destination)
            .with_context(|| format!("cannot make {}", destination.display()))?;
        let mut command = Command::new("cp");
        if copy_on_write {
            command.arg(if cfg!(target_os = "macos") {
                "-c"
            } else {
                "--reflink=always"
            });
        }
        // ^ `-p` keeps the folders' mtimes: a build script that watches a folder reruns when it moves.
        let output = command
            .arg("-R")
            .arg("-p")
            .args(entries)
            .arg(destination)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .context("cannot run cp")?;
        if !output.status.success() {
            bail!(
                "cp exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .next()
                    .unwrap_or_default()
            );
        }
        Ok(())
    }

    fn clear_except_git(path: &Path) -> Result<()> {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if entry.file_name() == ".git" {
                continue;
            }
            if entry.file_type()?.is_dir() {
                crate::fs_util::remove_tree(&entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Remove the worktree at `path` and its branch, if it has one.
    pub fn remove(main: &Path, path: &Path, branch: Option<&str>) -> Result<()> {
        remove_folder(main, path)?;
        branch.map_or(Ok(()), |branch| delete_branch(main, branch))
    }

    /// Remove a run copy ([`create_detached`]). With `keep`, for a run that failed or was killed,
    /// what it left in `.work` (a scenario's diagnostics) first moves to
    /// `<main>/.work/<copy's name>`, with `-<unix ms>` added when that is taken, which the scratch
    /// sweep bounds; returns that folder.
    /// ref: docs/tasks.md "Deploy and release"
    pub fn remove_run(main: &Path, path: &Path, keep: bool) -> Result<Option<PathBuf>> {
        let scratch = path.join(SCRATCH_DIR);
        let left = keep && fs::read_dir(&scratch).is_ok_and(|mut entries| entries.next().is_some());
        let kept = match path.file_name() {
            Some(name) if left => {
                let mut kept = main.join(SCRATCH_DIR).join(name);
                // ^ A copy's name ends in a process id, which gets reused: an earlier run's folder
                // may still have it.
                if fs::symlink_metadata(&kept).is_ok() {
                    kept.as_mut_os_string().push(format!("-{}", now_unix_ms()));
                }
                fs::create_dir_all(main.join(SCRATCH_DIR))
                    .and_then(|()| fs::rename(&scratch, &kept))
                    .with_context(|| {
                        format!("cannot move {} to {}", scratch.display(), kept.display())
                    })?;
                Some(kept)
            }
            _ => None,
        };
        remove_folder(main, path)?;
        Ok(kept)
    }

    /// Remove the worktree's folder, then let git forget it (`git worktree prune`): git forgets a
    /// copy only once its folder is gone, so a folder that cannot go (a process wrote into it) stays
    /// in `git worktree list` and the call fails. ref: docs/tasks.md "Close"
    pub fn remove_folder(main: &Path, path: &Path) -> Result<()> {
        if fs::symlink_metadata(path).is_ok() {
            crate::fs_util::remove_tree(path)
                .with_context(|| format!("cannot remove {}", path.display()))?;
        }
        crate::stale::crash_point("files");
        git(main, &["worktree", "prune"])?;
        Ok(())
    }

    /// Delete `branch` when it exists.
    pub fn delete_branch(main: &Path, branch: &str) -> Result<()> {
        if crate::git::worktree::branch_exists(main, branch) {
            git(main, &["branch", "-D", branch])?;
        }
        Ok(())
    }

    /// Most paths a record keeps, and most bytes they may take together.
    const MAX_PATHS: usize = 500;
    const MAX_PATH_BYTES: usize = 32 * 1024;

    /// Paths changed between two commits: the first ones that fit the caps, and the full count.
    pub fn changed_paths(repo: &Path, from: &str, to: &str) -> Result<(Vec<String>, u32)> {
        let output = crate::git::output_with_timeout_limit(
            git_cmd(repo).args(["diff", "--name-only", "-z", "--no-renames", from, to]),
            std::time::Duration::from_secs(60),
            4 * 1024 * 1024,
        )
        .context("cannot run git diff")?;
        if !output.status.success() {
            bail!(
                "git diff {from} {to} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let mut paths = Vec::new();
        let (mut total, mut bytes) = (0u32, 0usize);
        for path in output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            total += 1;
            bytes += path.len();
            if paths.len() < MAX_PATHS && bytes <= MAX_PATH_BYTES {
                paths.push(String::from_utf8_lossy(path).into_owned());
            }
        }
        Ok((paths, total))
    }

    /// Whether the change of commit `head` since it left `default_branch` touches each scenario that
    /// declares `paths`: a changed path a scenario's glob names touches it. A changed path that no
    /// scenario and no `scenarioFree` glob names, or a list past the caps, touches every one. A
    /// scenario without `paths` is not in the map: it runs only by name.
    /// ref: docs/tasks.md "Scenarios"
    pub fn touched_scenarios(
        repo: &Path,
        head: &str,
        default_branch: &str,
        config: &crate::model::workspace::TaskConfig,
    ) -> Result<std::collections::BTreeMap<String, bool>> {
        if config.scenarios.values().all(|s| s.paths.is_empty()) {
            return Ok(Default::default());
        }
        let base = fork_point(repo, head, default_branch)?;
        touched_since(repo, &base, head, config)
    }

    /// `touched_scenarios` for the change from `since` to `head`. A `since` git does not know (a
    /// rewritten history) touches every scenario with paths.
    pub fn touched_since(
        repo: &Path,
        since: &str,
        head: &str,
        config: &crate::model::workspace::TaskConfig,
    ) -> Result<std::collections::BTreeMap<String, bool>> {
        if resolve_commit(repo, &format!("{since}^{{commit}}")).is_err() {
            return Ok(config
                .scenarios
                .iter()
                .filter(|(_, scenario)| !scenario.paths.is_empty())
                .map(|(name, _)| (name.clone(), true))
                .collect());
        }
        let (paths, total) = changed_paths(repo, since, head)?;
        let names =
            |globs: &[String], path: &str| globs.iter().any(|glob| super::view::meet(glob, path));
        let scenarios = config.scenarios.iter().filter(|(_, s)| !s.paths.is_empty());
        let unknown = paths.len() < total as usize
            || paths.iter().any(|path| {
                !names(&config.scenario_free, path)
                    && !config.scenarios.values().any(|s| names(&s.paths, path))
            });
        Ok(scenarios
            .map(|(name, scenario)| {
                let touched = unknown || paths.iter().any(|path| names(&scenario.paths, path));
                (name.clone(), touched)
            })
            .collect())
    }

    /// What the change of `head` since it left `default_branch` does to the files `globs` name:
    /// `changed`, the ones where a line went or changed (a binary file counts); `stricter`, the ones
    /// that only gained lines. Both empty with no glob. ref: docs/tasks.md "Contracts"
    pub fn contract_change(
        repo: &Path,
        head: &str,
        default_branch: &str,
        globs: &[String],
    ) -> Result<(Vec<String>, Vec<String>)> {
        if globs.is_empty() {
            return Ok(Default::default());
        }
        let base = fork_point(repo, head, default_branch)?;
        // ^ `-z`: paths as they are, not quoted (a non-ASCII name would not meet its glob).
        let text = read(
            repo,
            &["diff", "--numstat", "--no-renames", "-z", &base, head],
        )?;
        let (mut changed, mut stricter) = (Vec::new(), Vec::new());
        for line in text.split('\0').filter(|line| !line.is_empty()) {
            let mut fields = line.splitn(3, '\t');
            let (Some(_added), Some(deleted), Some(path)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if !globs.iter().any(|glob| super::view::meet(glob, path)) {
                continue;
            }
            match deleted {
                "0" => stricter.push(path.to_string()),
                _ => changed.push(path.to_string()),
            }
        }
        Ok((changed, stricter))
    }

    /// The files that any commit of `fork..head` adds, even one a later commit deletes, whose bytes
    /// are one of `sent` (the pictures wsx sent the owner for the task: `pictures::files`), under
    /// any name or path. Compared by git's own blob id, so no blob is read. Sorted.
    /// ref: docs/tasks.md "Looks"
    pub fn sent_pictures_added(
        repo: &Path,
        head: &str,
        default_branch: &str,
        sent: &[PathBuf],
    ) -> Result<Vec<String>> {
        if sent.is_empty() {
            return Ok(Vec::new());
        }
        let files: Vec<&str> = sent.iter().filter_map(|file| file.to_str()).collect();
        let mut args = vec!["hash-object", "--no-filters", "--"];
        args.extend(&files);
        let ids = read(repo, &args)?;
        let ids: Vec<&str> = ids.lines().collect();
        let range = format!("{}..{head}", fork_point(repo, head, default_branch)?);
        let text = read(
            repo,
            &[
                "log",
                "--no-renames",
                "--diff-filter=A",
                "--raw",
                "--no-abbrev",
                "-z",
                "--format=",
                &range,
            ],
        )?;
        // ^ `-z --raw`: `:<modes> <old id> <new id> A` then the path, each ended by NUL.
        let mut found = Vec::new();
        let mut fields = text.split('\0').map(|field| field.trim_matches('\n'));
        while let Some(meta) = fields.next() {
            let Some(path) = fields.next() else { break };
            if meta.split(' ').nth(3).is_some_and(|id| ids.contains(&id)) {
                found.push(path.to_string());
            }
        }
        found.sort();
        found.dedup();
        Ok(found)
    }

    /// The folders where an agent keeps skills in a repository: a project's skills are wsx's own
    /// data (`wsx_core::skill`), never the repository's.
    const SKILL_FOLDERS: [&str; 2] = [".claude/skills/", ".agents/skills/"];

    /// The files that any commit of `fork..head` adds under `SKILL_FOLDERS`, even one a later commit
    /// deletes: a skill written there would go out with the code, around the skill store's content
    /// check. Sorted. ref: docs/skills.md "Store"
    pub fn project_skills_added(
        repo: &Path,
        head: &str,
        default_branch: &str,
    ) -> Result<Vec<String>> {
        let range = format!("{}..{head}", fork_point(repo, head, default_branch)?);
        let text = read(
            repo,
            &[
                "log",
                "--no-renames",
                "--diff-filter=A",
                "--name-only",
                "-z",
                "--format=",
                &range,
            ],
        )?;
        let mut found: Vec<String> = text
            .split('\0')
            .map(|path| path.trim_matches('\n'))
            .filter(|path| SKILL_FOLDERS.iter().any(|folder| path.starts_with(folder)))
            .map(str::to_string)
            .collect();
        found.sort();
        found.dedup();
        Ok(found)
    }

    /// Keep `.work` out of git in every copy and the main checkout (the common `info/exclude`), so
    /// a worker's look pictures there are never committed or shown as changes. Idempotent.
    fn exclude_scratch(main: &Path) -> Result<()> {
        let file = git_common_dir(main)?.join("info/exclude");
        let line = format!("/{SCRATCH_DIR}/");
        let text = fs::read_to_string(&file).unwrap_or_default();
        if text.lines().any(|have| have == line) {
            return Ok(());
        }
        let sep = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        fs::create_dir_all(file.parent().context("info/exclude has no folder")?)?;
        fs::write(&file, format!("{text}{sep}{line}\n"))
            .with_context(|| format!("cannot write {}", file.display()))
    }

    /// The commit where `head` left `target`.
    fn merge_base(repo: &Path, head: &str, target: &str) -> Result<String> {
        git(repo, &["merge-base", head, target])
    }

    /// Where `head` (a task's branch or commit) leaves its default branch now: `fork..head` is the
    /// task's own work. A record's stored `base` is this as of its last revision or move.
    pub fn fork_point(repo: &Path, head: &str, default_branch: &str) -> Result<String> {
        merge_base(repo, head, &format!("refs/heads/{default_branch}"))
    }

    pub fn is_ancestor(repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
        let status = git_cmd(repo)
            .args(["merge-base", "--is-ancestor", ancestor, descendant])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("cannot run git merge-base")?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => bail!("git merge-base --is-ancestor {ancestor} {descendant} failed"),
        }
    }

    /// Tracked files with changes in a checkout (untracked files are left to git's own checks).
    pub fn tracked_changes(checkout: &Path) -> Result<Vec<String>> {
        // ^ Paths only: porcelain status columns would be cut by the helper's trim.
        let changed = git(checkout, &["diff", "--name-only", "--no-renames", "HEAD"])?;
        Ok(changed
            .lines()
            .take(MAX_LISTED_CHANGES)
            .map(str::to_string)
            .collect())
    }

    const MAX_LISTED_CHANGES: usize = 50;

    pub enum Rebase {
        Done,
        /// The rebase was aborted; these paths conflicted.
        Conflict(Vec<String>),
    }

    /// Rebase the checked-out branch of `working_copy` onto `onto`. A conflict is aborted,
    /// so the branch is left as it was.
    pub fn rebase(working_copy: &Path, onto: &str) -> Result<Rebase> {
        let output = git_cmd(working_copy)
            .args(["rebase", "--quiet", onto])
            .env("GIT_EDITOR", "true")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .context("cannot run git rebase")?;
        if output.status.success() {
            return Ok(Rebase::Done);
        }
        let conflicted =
            git(working_copy, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
        git(working_copy, &["rebase", "--abort"])
            .context("git rebase failed and could not be aborted; finish it by hand")?;
        if conflicted.is_empty() {
            bail!(
                "git rebase onto {onto} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(Rebase::Conflict(
            conflicted
                .lines()
                .take(MAX_LISTED_CHANGES)
                .map(str::to_string)
                .collect(),
        ))
    }

    /// The worktree that has `branch` checked out, if one has.
    fn checkout_of(main: &Path, branch: &str) -> Result<Option<PathBuf>> {
        Ok(list_worktrees(main)?
            .into_iter()
            .find(|worktree| worktree.branch == branch)
            .map(|worktree| worktree.path))
    }

    /// The files `checkout` has changed: tracked ones that differ from its HEAD, then new ones
    /// git does not ignore, as paths from its top. ref: docs/tasks.md "Landing", "Lead"
    pub fn uncommitted(checkout: &Path) -> Result<Vec<String>> {
        let tracked = read(checkout, &["diff", "--name-only", "--no-renames", "HEAD"])?;
        let new = read(
            checkout,
            &["ls-files", "--others", "--exclude-standard", "--full-name"],
        )?;
        Ok(tracked
            .lines()
            .chain(new.lines())
            .map(str::to_string)
            .collect())
    }

    /// Files `checkout` has changed (tracked or new) that `landing` (a `git diff` range from its
    /// HEAD) changes too, as (those the move would overwrite, those that already have `commit`'s
    /// content). Other changes stay as they are. ref: docs/tasks.md "Landing"
    fn overlapping_changes(
        checkout: &Path,
        landing: &str,
        commit: &str,
    ) -> Result<(Vec<String>, Vec<String>)> {
        let landing = read(checkout, &["diff", "--name-only", "--no-renames", landing])?;
        let landing: std::collections::HashSet<&str> = landing.lines().collect();
        let (mut blocked, mut same) = (Vec::new(), Vec::new());
        for path in uncommitted(checkout)?
            .iter()
            .filter(|p| landing.contains(p.as_str()))
        {
            let list = if same_as_commit(checkout, commit, path)? {
                &mut same
            } else {
                &mut blocked
            };
            if list.len() < MAX_LISTED_CHANGES {
                list.push(path.to_string());
            }
        }
        Ok((blocked, same))
    }

    /// Whether `path` in `checkout` has the content it has in `commit` (both absent counts).
    fn same_as_commit(checkout: &Path, commit: &str, path: &str) -> Result<bool> {
        let spec = format!("{commit}:{path}");
        let committed = read(checkout, &["rev-parse", "--verify", "--quiet", &spec]).ok();
        let on_disk = match checkout.join(path).is_file() {
            true => Some(read(checkout, &["hash-object", "--", path])?),
            false => None,
        };
        Ok(committed == on_disk)
    }

    /// What would stop `commit` from landing on `default_branch`: the checkout's changed files
    /// it overlaps, or none when the branch is not checked out. ref: docs/tasks.md "Ledger"
    pub fn land_blockers(main: &Path, default_branch: &str, commit: &str) -> Result<Vec<String>> {
        match checkout_of(main, default_branch)? {
            // ^ Three dots: from where `commit` left HEAD, so a task that still needs its rebase
            // shows the files its own commits change.
            Some(checkout) => overlapping_changes(&checkout, &format!("HEAD...{commit}"), commit)
                .map(|(blocked, _)| blocked),
            None => Ok(Vec::new()),
        }
    }

    /// Refuse to move `branch` to `commit` (a `what`: land, push or sync) when its checkout has
    /// changed files that differ between its HEAD and `commit`: the move would overwrite them.
    /// Other changes stay, and so do files that already have `commit`'s content. Nothing to check
    /// when the branch is not checked out.
    pub fn check_move(main: &Path, branch: &str, commit: &str, what: &str) -> Result<()> {
        checked_move(main, branch, commit, what).map(drop)
    }

    /// `check_move`, and the checkout with the files that already have `commit`'s content.
    fn checked_move(
        main: &Path,
        branch: &str,
        commit: &str,
        what: &str,
    ) -> Result<Option<(PathBuf, Vec<String>)>> {
        let Some(checkout) = checkout_of(main, branch)? else {
            return Ok(None);
        };
        let (blocked, same) = overlapping_changes(&checkout, &format!("HEAD..{commit}"), commit)?;
        if !blocked.is_empty() {
            // ^ Words first: a path at the start of the line lost its `/` when the owner
            // copied the message from the page (2026-10-25).
            bail!(
            "{branch} has uncommitted changes in {} that this {what} changes too; commit or stash them in {}, then {what} again",
            blocked.join(", "),
            checkout.display(),
        );
        }
        Ok(Some((checkout, same)))
    }

    /// Move `branch` from `old_tip` to `commit`: a fast-forward, or any commit with `force` (a
    /// push that rewrites the default branch). Where the branch is checked out, its changed
    /// files that the move also changes refuse it (`check_move`); other changes stay (`git merge
    /// --ff-only` and `git reset --keep` keep them), and a file that has `commit`'s content is
    /// staged first, which both steps need. Elsewhere the ref moves with `old_tip` as
    /// guard, so a branch that moved meanwhile is never overwritten. Nothing stashes or commits
    /// the owner's files. Gives back the stale index lock it cleared, if any.
    /// ref: docs/tasks.md "Landing"
    pub fn move_branch(
        main: &Path,
        branch: &str,
        old_tip: &str,
        commit: &str,
        force: bool,
    ) -> Result<Option<LockCleared>> {
        move_as(
            main,
            branch,
            old_tip,
            commit,
            force,
            if force { "push" } else { "land" },
        )
    }

    fn move_as(
        main: &Path,
        branch: &str,
        old_tip: &str,
        commit: &str,
        force: bool,
        what: &str,
    ) -> Result<Option<LockCleared>> {
        match checked_move(main, branch, commit, what)? {
            Some((checkout, same)) => {
                // ^ `reset --keep` has no guard of its own: a land that moved the branch since
                // `old_tip` was read would be dropped by it.
                if force && resolve_commit(main, &format!("refs/heads/{branch}"))? != old_tip {
                    bail!("{branch} moved since {} was read", short_commit(old_tip));
                }
                if !same.is_empty() {
                    let mut add = vec!["add", "--all", "--"];
                    add.extend(same.iter().map(String::as_str));
                    git_clearing_lock(&checkout, &add)?;
                }
                let step: &[&str] = if force {
                    &["reset", "--keep", "--quiet", commit]
                } else {
                    &["merge", "--ff-only", "--quiet", commit]
                };
                git_clearing_lock(&checkout, step).map(|(_, cleared)| cleared)
            }
            None => git(
                main,
                &[
                    "update-ref",
                    &format!("refs/heads/{branch}"),
                    commit,
                    old_tip,
                ],
            )
            .map(|_| None),
        }
    }

    /// A commit of the main checkout's `files` as they are on disk, on top of `branch`'s tip,
    /// which must be the checkout's HEAD; the checkout, its index and the branch stay as they are.
    /// Gives back the commit and the tip it is on; `take_commit` moves the branch there.
    /// ref: docs/tasks.md "Chat host"
    pub fn commit_files(
        main: &Path,
        branch: &str,
        files: &[String],
        message: &str,
    ) -> Result<(String, String)> {
        let head = git(main, &["symbolic-ref", "--quiet", "HEAD"]).unwrap_or_default();
        if head.trim() != format!("refs/heads/{branch}") {
            bail!(
                "{} has {} checked out, not {branch}",
                main.display(),
                head.trim().trim_start_matches("refs/heads/")
            );
        }
        if let Some(bad) = files.iter().find(|file| {
            let path = Path::new(file);
            file.is_empty()
                || path.is_absolute()
                || path
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
        }) {
            bail!("{bad:?} is not a path inside the checkout");
        }
        let tip = resolve_commit(main, "HEAD")?;
        // ^ A private index, so the owner's staged changes stay out of the commit and in place.
        let index = std::env::temp_dir().join(format!("wsx-commit-index-{}", std::process::id()));
        let with_index = |args: &[&str]| git_on_index(main, &index, args);
        let tree = (|| {
            with_index(&["read-tree", &tip])?;
            let mut add = vec!["update-index", "--add", "--remove", "--"];
            add.extend(files.iter().map(String::as_str));
            with_index(&add)?;
            let changed = with_index(&[
                "diff-index",
                "--cached",
                "--name-only",
                "--no-renames",
                &tip,
            ])?;
            let changed: std::collections::HashSet<&str> = changed.lines().collect();
            let unchanged: Vec<&str> = files
                .iter()
                .map(String::as_str)
                .filter(|file| !changed.contains(file))
                .collect();
            if !unchanged.is_empty() {
                bail!("{} has no change to commit", unchanged.join(", "));
            }
            with_index(&["write-tree"])
        })();
        let _ = fs::remove_file(&index);
        let tree = tree?;
        let commit = git(
            main,
            &["commit-tree", tree.trim(), "-p", &tip, "-m", message],
        )?;
        Ok((commit.trim().to_string(), tip))
    }

    /// Move `branch`, checked out in `main`, from `tip` to `commit` of `commit_files` (refused when
    /// the branch moved meanwhile), and match the index of `files` to it; the files on disk and
    /// the owner's other staged changes stay.
    pub fn take_commit(
        main: &Path,
        branch: &str,
        tip: &str,
        commit: &str,
        files: &[String],
    ) -> Result<()> {
        let reflog = format!(
            "commit: {}",
            read(main, &["log", "-1", "--format=%s", commit])?.trim()
        );
        git(
            main,
            &[
                "update-ref",
                "-m",
                &reflog,
                &format!("refs/heads/{branch}"),
                commit,
                tip,
            ],
        )
        .context("nothing was committed")?;
        let mut reset = vec!["reset", "--quiet", commit, "--"];
        reset.extend(files.iter().map(String::as_str));
        git_clearing_lock(main, &reset)
            .with_context(|| format!("{branch} is at {commit}, but the index of the files is not"))
            .map(drop)
    }

    /// How long a call to the remote may take: `git_cmd`'s ssh never asks (BatchMode), but a
    /// server can stall after it connects. ref: docs/tasks.md "Push"
    const REMOTE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

    fn remote_git(main: &Path, args: &[&str]) -> Result<String> {
        let (mut command, refused) = crate::git::remote_cmd(main);
        let output = crate::git::output_with_timeout(command.args(args), REMOTE_TIMEOUT)
            .with_context(|| {
                format!(
                    "git {} did not end within {} s",
                    args.join(" "),
                    REMOTE_TIMEOUT.as_secs()
                )
            })?;
        // ^ OpenSSH's words when no offered key is taken: say which agent was asked, or none.
        let keys_refused = !output.status.success()
            && String::from_utf8_lossy(&output.stderr).contains("Permission denied (publickey");
        finished(args, output).map_err(|error| match keys_refused {
            true => anyhow::anyhow!("{error}; {refused}"),
            false => error,
        })
    }

    /// `branch`'s tip on `remote`, or none when the remote has no such branch.
    pub fn remote_tip(main: &Path, remote: &str, branch: &str) -> Result<Option<String>> {
        let text = remote_git(
            main,
            &[
                "ls-remote",
                "--heads",
                remote,
                &format!("refs/heads/{branch}"),
            ],
        )?;
        Ok(text
            .lines()
            .find_map(|line| line.split_whitespace().next())
            .map(str::to_string))
    }

    /// Push `commit` to `remote`'s `branch`. With `lease` the push may rewrite the branch, but
    /// only while the remote still has that tip (empty: no such branch): `--force-with-lease`.
    pub fn push(
        main: &Path,
        remote: &str,
        branch: &str,
        commit: &str,
        lease: Option<&str>,
    ) -> Result<()> {
        let target = format!("refs/heads/{branch}");
        let lease = lease.map(|tip| format!("--force-with-lease={target}:{tip}"));
        let refspec = format!("{commit}:{target}");
        let mut args = vec!["push", "--quiet"];
        args.extend(lease.as_deref());
        args.extend([remote, refspec.as_str()]);
        remote_git(main, &args).map(|_| ())
    }

    /// Push `commit` to `remote`'s `branch` (only when the branch is not there, or holds `commit` or
    /// a commit before it: another branch of the same name is never overwritten) and give the URL of the
    /// pull request from `branch` into `base`: the open one GitHub has, else a new one with `title`
    /// and `body` (`gh pr create`). `gh` runs in `main` and must be signed in; each step gives up
    /// after a minute. A `land: pr` project's land. ref: docs/tasks.md "Landing"
    pub fn open_pr(
        main: &Path,
        remote: &str,
        (branch, base): (&str, &str),
        commit: &str,
        (title, body): (&str, &str),
    ) -> Result<String> {
        let tip = remote_tip(main, remote, branch)?;
        if let Some(tip) = tip.as_deref() {
            if tip != commit && !is_ancestor(main, tip, commit).unwrap_or(false) {
                bail!(
                "{remote} has a branch {branch} at {tip:.12} that this task's work does not contain: delete it there, then land again. Nothing was pushed"
            );
            }
        }
        push(
            main,
            remote,
            branch,
            commit,
            Some(tip.as_deref().unwrap_or("")),
        )?;
        let gh = |args: &[&str]| -> Result<String> {
            let mut command = std::process::Command::new("gh");
            command.args(args).current_dir(main);
            let run = crate::process::run_bounded(
                &mut command,
                &crate::process::Options {
                    timeout: std::time::Duration::from_secs(60),
                    stdout: crate::process::Bound::Tail(64 * 1024),
                    stderr: crate::process::Stderr::Own(crate::process::Bound::Tail(8 * 1024)),
                    reap: false,
                },
            )
            .with_context(|| {
                format!(
                    "cannot run gh {}; is the GitHub CLI installed?",
                    args[..2].join(" ")
                )
            })?;
            let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
            if run.timed_out || !run.status.success() {
                bail!(
                    "gh {} failed{}: {}",
                    args[..2].join(" "),
                    if run.timed_out {
                        " (after a minute)"
                    } else {
                        ""
                    },
                    said(&run.stderr)
                );
            }
            Ok(said(&run.stdout))
        };
        let open = gh(&[
            "pr", "list", "--head", branch, "--state", "open", "--json", "url", "--jq", ".[0].url",
        ])?;
        if open.starts_with("https://") {
            return Ok(open);
        }
        let made = gh(&[
            "pr", "create", "--base", base, "--head", branch, "--title", title, "--body", body,
        ])?;
        made.lines()
            .rev()
            .find(|line| line.starts_with("https://"))
            .map(str::to_string)
            .with_context(|| format!("gh pr create gave no URL: {made}"))
    }

    /// What `sync` did to the local branch.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Synced {
        /// The local branch has the remote's tip already, or more.
        Current,
        Moved {
            from: String,
            to: String,
        },
    }

    impl Synced {
        /// What happened, in a line.
        pub fn words(&self, branch: &str, remote: &str) -> String {
            match self {
                Self::Current => format!("{branch} has {remote}'s tip already"),
                Self::Moved { from, to } => format!(
                    "{branch} moved from {} to {}, {remote}'s tip; the old tip stays in the reflog",
                    short_commit(from),
                    short_commit(to)
                ),
            }
        }
    }

    /// Fetch `remote`'s `branch` into its remote-tracking ref and give its tip.
    pub fn fetch_tip(main: &Path, remote: &str, branch: &str) -> Result<String> {
        let tracking = format!("refs/remotes/{remote}/{branch}");
        let refspec = format!("+refs/heads/{branch}:{tracking}");
        remote_git(main, &["fetch", "--quiet", remote, &refspec])?;
        resolve_commit(main, &tracking)
    }

    /// Move the local `branch` to `target` (a fetched remote tip) when no work is lost: the
    /// branch is behind it, or each of its own commits is on `target` already (`git cherry`: a
    /// rebase merge) or its files equal `target`'s (a squash merge); and the checkout has no
    /// changed file that the move would overwrite with other content. Else refuse and name the
    /// commits or files. Takes no approval and no `--force`. ref: docs/tasks.md "Sync"
    pub fn sync(main: &Path, branch: &str, target: &str) -> Result<Synced> {
        let from = resolve_commit(main, &format!("refs/heads/{branch}"))?;
        if is_ancestor(main, target, &from)? {
            return Ok(Synced::Current);
        }
        let fast_forward = is_ancestor(main, &from, target)?;
        if !fast_forward {
            let lost = unmerged_work(main, &from, target)?;
            if !lost.is_empty() {
                bail!(
                    "local {branch} ({}) has work that {} lacks: {}; nothing was moved",
                    short_commit(&from),
                    short_commit(target),
                    lost.join("; ")
                );
            }
        }
        move_as(main, branch, &from, target, !fast_forward, "sync")?;
        Ok(Synced::Moved {
            from,
            to: target.to_string(),
        })
    }

    /// The work of `local` that `target` lacks, one line each: its commits that are not patch
    /// equivalent on `target`, when files they changed differ there. None when `target` has it all.
    fn unmerged_work(main: &Path, local: &str, target: &str) -> Result<Vec<String>> {
        let cherry = read(main, &["cherry", target, local])?;
        let ahead: Vec<&str> = cherry
            .lines()
            .filter_map(|l| l.strip_prefix("+ "))
            .collect();
        if ahead.is_empty() {
            return Ok(Vec::new());
        }
        let base = merge_base(main, local, target)?;
        let changed = read(main, &["diff", "--name-only", "--no-renames", &base, local])?;
        let differ = read(
            main,
            &["diff", "--name-only", "--no-renames", local, target],
        )?;
        let differ: std::collections::HashSet<&str> = differ.lines().collect();
        let files: Vec<&str> = changed
            .lines()
            .filter(|path| differ.contains(path))
            .collect();
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut lost: Vec<String> = Vec::new();
        for commit in ahead.iter().take(MAX_LISTED_CHANGES) {
            let line = read(main, &["log", "-1", "--format=%h %s", commit])?;
            lost.push(line);
        }
        lost.push(format!(
            "differing files: {}",
            files
                .iter()
                .take(MAX_LISTED_CHANGES)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        ));
        Ok(lost)
    }

    /// The refs that keep what closes dropped.
    const DROPPED_REFS: &str = "refs/wsx/dropped/";

    /// Keep what a close of the task drops under `refs/wsx/dropped/<id>/<unix ms>`: the copy's
    /// changed and new files (as a commit), its HEAD, the task's branch and its last revision.
    /// None when the default branch has all of it, and for a plain close of a landed task. The
    /// copy and its index stay as they are; a copy git no longer knows gives its branch and
    /// revision. ref: docs/tasks.md "Close"
    pub fn keep_dropped(record: &TaskRecord, discard: bool) -> Result<Option<Dropped>> {
        if !discard && record.state == TaskState::Landed {
            return Ok(None);
        }
        let main = &record.project_path;
        let copy = &record.working_copy;
        let head = copy
            .join(".git")
            .exists()
            .then(|| resolve_commit(copy, "HEAD").ok())
            .flatten();
        let mut tips: Vec<String> = Vec::new();
        let branch = format!("refs/heads/{}", record.branch);
        let revision = format!("refs/wsx/task/{}/r{}", record.id, record.revision);
        for tip in head
            .clone()
            .into_iter()
            .chain(resolve_commit(main, &branch).ok())
            .chain(resolve_commit(main, &revision).ok())
        {
            if !tips.contains(&tip) {
                tips.push(tip);
            }
        }
        let Some(first) = tips.first().cloned() else {
            return Ok(None);
        };
        let changed = match &head {
            Some(_) if !uncommitted(copy)?.is_empty() => Some(tree_of_files(copy)?),
            _ => None,
        };
        let default = resolve_commit(main, &format!("refs/heads/{}", record.default_branch))
            .unwrap_or_else(|_| record.base.clone());
        let mut count = vec!["rev-list", "--count"];
        count.extend(tips.iter().map(String::as_str));
        count.extend(["--not", default.as_str()]);
        let commits: u32 = git(main, &count)?
            .parse()
            .context("git rev-list returned no count")?;
        if commits == 0 && changed.is_none() {
            return Ok(None);
        }
        let mut parents = vec![first.clone()];
        for tip in &tips[1..] {
            if !is_ancestor(main, tip, &first)? {
                parents.push(tip.clone());
            }
        }
        let kept = match (changed, parents.len()) {
            (None, 1) => first,
            (changed, _) => {
                let tree = match changed {
                    Some(tree) => tree,
                    None => tree(main, &first)?,
                };
                let mut args = vec!["commit-tree", tree.as_str()];
                for parent in &parents {
                    args.extend(["-p", parent.as_str()]);
                }
                let message = format!("wsx: what the close of task t{} dropped", record.id);
                args.extend(["-m", message.as_str()]);
                // ^ wsx's own commit, on no branch: it must not fail where git has no identity.
                let output = git_cmd(main)
                    .envs(["AUTHOR", "COMMITTER"].into_iter().flat_map(|who| {
                        [
                            (format!("GIT_{who}_NAME"), "wsx"),
                            (format!("GIT_{who}_EMAIL"), "wsx@localhost"),
                        ]
                    }))
                    .args(&args)
                    .output()
                    .context("cannot run git commit-tree")?;
                finished(&args, output)?
            }
        };
        let base = merge_base(main, &kept, &default).unwrap_or(default);
        let differ = git(main, &["diff", "--name-only", "--no-renames", &base, &kept])?;
        let reference = format!("{DROPPED_REFS}{}/{}", record.id, now_unix_ms());
        git(main, &["update-ref", &reference, &kept])?;
        let settings = load_task_config(main).unwrap_or_default();
        Ok(Some(Dropped {
            reference,
            commits,
            files_total: differ.lines().count() as u32,
            files: differ
                .lines()
                .take(NAMED_DROPPED)
                .map(str::to_string)
                .collect(),
            kept_secs: settings.prune_dropped_secs,
        }))
    }

    const NAMED_DROPPED: usize = 3;
    const ADD_TRIES: usize = 5;

    /// The tree of the checkout's files as they are, new ones included, ignored ones not, built
    /// in a copy of its index.
    fn tree_of_files(checkout: &Path) -> Result<String> {
        let index = PathBuf::from(git(
            checkout,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )?);
        let spare = index.with_extension(format!("wsx-dropped-{}", std::process::id()));
        let built = (|| {
            fs::copy(&index, &spare).context("cannot copy the index")?;
            // ^ A file rewritten while git reads it fails the whole add ("short read"), and a
            // process the task left may still write its copy: read again.
            let add = || git_on_index(checkout, &spare, &["add", "-A"]);
            (1..ADD_TRIES).fold(add(), |added, _| added.or_else(|_| add()))?;
            git_on_index(checkout, &spare, &["write-tree"])
        })();
        let _ = fs::remove_file(&spare);
        built
    }

    /// Run git in `repo` with `index` as its index: the checkout's own stays as it is.
    fn git_on_index(repo: &Path, index: &Path, args: &[&str]) -> Result<String> {
        let output = git_cmd(repo)
            .env("GIT_INDEX_FILE", index)
            .args(args)
            .output()
            .with_context(|| format!("cannot run git {}", args.join(" ")))?;
        finished(args, output)
    }

    /// Delete the refs of closes kept longer than `keep_ms`.
    pub fn expire_dropped(main: &Path, keep_ms: u64) -> Result<()> {
        let listed = read(main, &["for-each-ref", "--format=%(refname)", DROPPED_REFS])?;
        let now = now_unix_ms();
        for reference in listed.lines() {
            let kept_since = reference.rsplit('/').next().and_then(|ms| ms.parse().ok());
            if kept_since.is_some_and(|since: u64| now.saturating_sub(since) > keep_ms) {
                git(main, &["update-ref", "-d", reference])?;
            }
        }
        Ok(())
    }

    /// Commits on `branch` that `target` does not have.
    pub fn unlanded_commits(main: &Path, branch: &str, target: &str) -> Result<u32> {
        commits_after(main, Some(target), branch)
    }

    /// Commits in `from..to`, or all of `to` when `from` is none.
    pub fn commits_after(main: &Path, from: Option<&str>, to: &str) -> Result<u32> {
        let count = git(main, &["rev-list", "--count", &commit_range(from, to)])?;
        count
            .parse()
            .with_context(|| format!("git rev-list returned {count:?}"))
    }

    /// The commits in `from..to` (all of `to` when `from` is none), newest first, full ids.
    pub fn commits_in(main: &Path, from: Option<&str>, to: &str) -> Result<Vec<String>> {
        let list = git(main, &["rev-list", &commit_range(from, to)])?;
        Ok(list.lines().map(str::to_string).collect())
    }

    /// How many commits `commit_lines` lists.
    const MAX_LISTED_COMMITS: usize = 50;

    /// The commits in `from..to` (all of `to` when `from` is none), newest first, as `(short id,
    /// subject)`: at most `MAX_LISTED_COMMITS`, and whether there were more.
    pub fn commit_lines(
        main: &Path,
        from: Option<&str>,
        to: &str,
    ) -> Result<(Vec<(String, String)>, bool)> {
        let max = format!("--max-count={}", MAX_LISTED_COMMITS + 1);
        let list = read(
            main,
            &["log", &max, "--format=%h%x09%s", &commit_range(from, to)],
        )?;
        let mut lines: Vec<(String, String)> = list
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(id, subject)| (id.to_string(), subject.to_string()))
            .collect();
        let more = lines.len() > MAX_LISTED_COMMITS;
        lines.truncate(MAX_LISTED_COMMITS);
        Ok((lines, more))
    }

    /// What a deploy's end note opens onto (`GET api/tasks/<project>/deploy`): the commits it
    /// shipped, `since..commit`, newest first, and a failed run's output from its record.
    #[derive(Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct DeployView {
        pub commits: Vec<DeployCommit>,
        /// More commits than `commits` lists.
        pub more: bool,
        pub output: Option<String>,
    }

    #[derive(Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct DeployCommit {
        pub id: String,
        pub subject: String,
    }

    /// What a deploy's end note shows (`GET api/tasks/<project>/deploy`, the TUI's Deploy sheet):
    /// `since..commit` of `main`, and a failed run's output from the record of `project_id` whose
    /// `unix_ms` is `at` (0 when the note has none). A commit git no longer has lists nothing.
    pub fn deploy_view(
        main: &Path,
        project_id: &str,
        commit: &str,
        since: Option<&str>,
        at: u64,
    ) -> Result<DeployView> {
        let (lines, more) = commit_lines(main, since, commit).unwrap_or_default();
        let output = match at {
            0 => None,
            at => super::store::read_deploys(project_id)?
                .into_iter()
                .find(|record| record.unix_ms == at)
                .and_then(|record| record.output),
        };
        Ok(DeployView {
            commits: lines
                .into_iter()
                .map(|(id, subject)| DeployCommit { id, subject })
                .collect(),
            more,
            output,
        })
    }

    fn commit_range(from: Option<&str>, to: &str) -> String {
        from.map_or_else(|| to.to_string(), |from| format!("{from}..{to}"))
    }
}

#[allow(dead_code)]
pub mod ledger {
    //! The ledger: the bounded project state the lead reads before it acts, and the web
    //! client's project brief. ref: docs/tasks.md "Ledger"

    use super::chains::Chains;
    use super::chat_host::ApprovalLine;
    use super::store::TaskDir;
    use super::view::{
        check_outcomes, clip, overlaps, project_tasks, read_result, task_agent, task_summary,
    };
    use super::{copy, status, store, DeployKind, DeployRecord, TaskRecord, TaskState};
    use crate::config::project::load_task_config;
    use crate::model::workspace::TaskConfig;
    use crate::{ops, runtime, stale};
    use anyhow::Result;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    /// The whole ledger fits in this many bytes of JSON.
    const MAX_LEDGER_BYTES: usize = 16 * 1024;
    const RECENT_TASKS: usize = 10;
    const SUMMARY_CHARS: usize = 240;
    const TITLE_CHARS: usize = 80;
    pub const MEMO_CHARS: usize = 600;
    const STRAY_WORKTREES: usize = 20;

    /// The ledger's git calls, each bounded. A folder whose git timed out is not asked again in
    /// this build, and the timeout is a note on the ledger, so a hung git costs one wait and a
    /// line, not a list that stops updating.
    #[derive(Default)]
    struct Git {
        hung: Vec<PathBuf>,
        notes: Vec<String>,
    }

    impl Git {
        /// `args` in `dir`: its stdout when git succeeded, else none.
        fn run(&mut self, dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
            if self.hung.iter().any(|hung| hung == dir) {
                return None;
            }
            match crate::git::output_with_timeout(
                crate::git::git_cmd(dir).args(args),
                copy::READ_TIMEOUT,
            ) {
                Ok(output) => output.status.success().then_some(output.stdout),
                Err(error) => {
                    self.timed_out(dir, &error);
                    None
                }
            }
        }

        /// Note a timeout of git in `dir`; any other error is not one.
        fn timed_out(&mut self, dir: &Path, error: &std::io::Error) {
            if error.kind() == std::io::ErrorKind::TimedOut {
                self.hung.push(dir.to_path_buf());
                self.notes.push(format!(
                    "git did not answer in {} s in {}; its facts are left out",
                    copy::READ_TIMEOUT.as_secs(),
                    dir.display()
                ));
            }
        }
    }

    /// The census's items the ledger names; `total` and `by_kind` count them all.
    const CENSUS_ITEMS: usize = 10;

    /// The ledger of one project. ref: docs/tasks.md "Ledger"
    pub fn build(project_name: &str, main: &Path) -> Result<Value> {
        build_with(project_name, main, true, false)
    }

    /// `build` with the census of this Mac (`leftovers`), for `wsx chat ledger` alone: the census
    /// reads every project's git, wsxd and every process, too much for the web's brief, which is
    /// read every 2 s. ref: docs/tasks.md "Close"
    pub fn build_with_census(project_name: &str, main: &Path) -> Result<Value> {
        build_with(project_name, main, true, true)
    }

    /// The ledger as an agent reads it (`wsx chat ledger`): a private chat is its name and a mark,
    /// and what waits in it for the owner keeps its kind but not its words
    /// (`chats::hide_private`).
    pub fn for_agent(mut ledger: Value) -> Value {
        let private: Vec<String> = ledger["chats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["private"] == true)
            .filter_map(|row| row["name"].as_str().map(str::to_string))
            .collect();
        if let Some(rows) = ledger["chats"].as_array_mut() {
            super::chats::hide_private(rows);
        }
        for item in ledger["for_you"].as_array_mut().into_iter().flatten() {
            if item["chat"]
                .as_str()
                .is_some_and(|chat| private.iter().any(|name| name == chat))
            {
                for words in ["line", "title", "text", "check"] {
                    if let Some(value) = item.get_mut(words) {
                        *value = "".into();
                    }
                }
                if let Some(options) = item.get_mut("options") {
                    *options = Value::Array(Vec::new());
                }
            }
        }
        ledger
    }

    /// The ledger without its `usage`, for the TUI, which sums the spend on its own timer: the sum
    /// parses each changed chat log whole, and the TUI's ledger is read again on every change, so a
    /// new message in a 7.5 MiB chat parsed it all (2026-11-28).
    pub fn build_without_usage(project_name: &str, main: &Path) -> Result<Value> {
        build_with(project_name, main, false, false)
    }

    fn build_with(
        project_name: &str,
        main: &Path,
        with_usage: bool,
        with_census: bool,
    ) -> Result<Value> {
        let settings = load_task_config(main).map_err(|error| anyhow::anyhow!(error))?;
        let project_id = super::store::project_id(project_name, main);
        let tasks = project_tasks(&project_id)?;
        let records: Vec<&TaskRecord> = tasks
            .iter()
            .filter_map(|(_, record)| record.as_ref().ok())
            .collect();
        let approvals = super::store::read_approvals(&project_id).unwrap_or_default();
        let pending = super::chat_host::pending_approvals(&approvals);
        let waiting = super::chat_host::waiting_approvals(&approvals);
        let now = super::now_unix_ms();
        let chains = Chains::of(&tasks, settings.land_auto);
        let mut git = Git::default();
        // ^ The chat each open task belongs to (`chats::owner`): the TUI's chat shows its own tasks.
        let (open_chats, main_chat) = (
            super::chats::open_names(),
            super::store::main_chat(&project_id),
        );
        let mut open = Vec::new();
        let mut recent = Vec::new();
        let mut broken = Vec::new();
        for (dir, record) in &tasks {
            let record = match record {
                Ok(record) => record,
                // ^ A record that does not parse stays on the ledger: one bad file hides no task.
                Err(error) => {
                    broken.push(json!({
                        "id": dir.id,
                        "path": dir.file(store::RECORD_FILE),
                        "error": error.root_cause().to_string(),
                    }));
                    continue;
                }
            };
            if !record.state.is_open() {
                // ^ Its title and result are read after the cut: only the `RECENT_TASKS` kept need them.
                recent.push((record.updated_unix_ms, dir, record));
                continue;
            }
            let summary = task_summary(dir, record);
            let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
            // ^ Read once; the memo, the counts and the status all come from it.
            let result = read_result(dir);
            let mut row = open_row(
                dir,
                record,
                &title,
                &result,
                &Around {
                    records: &records,
                    pending: &pending,
                    chains: &chains,
                    settings: &settings,
                },
                now,
            );
            row["chat"] = json!(super::chats::owner(
                record.owner_chat(),
                &open_chats,
                main_chat.as_deref()
            ));
            // ^ The main checkout's changed files this land would overwrite: pressing
            // Land refuses until they are committed or stashed (docs/tasks.md "Ledger").
            if record.state == TaskState::Ready {
                row["land_blocked_by"] = json!(land_blockers_noted(record, &mut git));
            }
            open.push((
                chains.order().iter().position(|id| *id == record.id),
                record.id,
                row,
            ));
        }
        // ^ Chain order, the one rule of every list (`chains::Chains`).
        open.sort_by_key(|(order, id, _)| (*order, *id));
        recent.sort_by_key(|(updated, _, _)| std::cmp::Reverse(*updated));
        recent.truncate(RECENT_TASKS);
        let recent: Vec<Value> = recent
            .into_iter()
            .map(|(_, dir, record)| {
                let summary = task_summary(dir, record);
                let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
                let mut row = closed_row(record, &title, &read_result(dir));
                row["usage"] = json!(usage::task(dir));
                row
            })
            .collect();
        let copies: Vec<&Path> = records
            .iter()
            .filter(|record| record.state.is_open())
            .map(|record| record.working_copy.as_path())
            .collect();
        let main_checkout = main_checkout(main, &mut git);
        let (strays, stray_omitted) = stray_worktrees(main, &copies, &mut git);
        // ^ Open chats with their pill counts (`chats::open_rows`), the main chat is marked (`main`): the
        // TUI's chat rows mark them as the web's Home rows do. A closed chat is history
        // (docs/tasks.md "Chats").
        let attention = super::needs::Attention::read(&project_id, settings.land_auto);
        let chats: Vec<Value> = super::chats::open_rows(&project_id, &attention)
            .into_iter()
            .map(|(_, row)| json!(row))
            .collect();
        let mut ledger = json!({
            "project": project_name,
            // ^ A ready task lands by itself unless this is false (docs/tasks.md "Landing").
            "auto_land": settings.land_auto,
            // ^ Everything that waits for the owner in the project's chats (the TUI's For you list).
            "for_you": super::needs::rows(&attention.asks),
            // ^ Spend today and in 7 days, workers and lead apart (docs/tasks.md "Usage").
            "usage": if with_usage { json!(usage::project(&project_id, now)) } else { Value::Null },
            "main": main_checkout,
            "stray_worktrees": strays,
            "stray_worktrees_omitted": stray_omitted,
            "deploys": deploy_status(project_name, main, &settings).unwrap_or(Value::Null),
            "routines": routines(main),
            // ^ Where the story of a closed task lives; the ledger keeps none (docs/tasks.md "Search").
            "history": "wsx chat search --task <n> | <words>",
            "recent": recent,
            "open": open.iter().map(|(_, _, row)| row.clone()).collect::<Vec<_>>(),
            "open_omitted": 0,
            // ^ Each request in words, as the web and the TUI show it ("Approve push #319 (2 commits)");
            // one the owner approved in the chat that waits for a land reads "release after #382,
            // approved by the owner" (docs/tasks.md "Approvals").
            "approvals": pending
                .iter()
                .map(|line| (line, super::owner::approval_label(line)))
                .chain(waiting.iter().map(|line| (line, super::owner::waiting_label(line))))
                .map(|(line, label)| {
                    let mut row = json!(line);
                    row["label"] = json!(label);
                    row
                })
                .collect::<Vec<_>>(),
            // ^ Open chats; a closed one is history (docs/tasks.md "Chats").
            "chats": chats,
        });
        // ^ Set after `fit_size` counted the rest, and kept: a few short lines.
        if !git.notes.is_empty() {
            ledger["notes"] = json!(git.notes);
        }
        if !broken.is_empty() {
            ledger["broken"] = json!(broken);
        }
        if with_census {
            ledger["leftovers"] = census();
        }
        fit_size(&mut ledger)?;
        Ok(ledger)
    }

    /// The census of every project on this Mac (`stale::census`): the count of what wsx made that
    /// no live owner needs, by kind, and the first `CENSUS_ITEMS`. ref: docs/tasks.md "Close"
    fn census() -> Value {
        let projects: Vec<(String, PathBuf)> = crate::config::global::GlobalConfig::load()
            .map(|(config, _)| config.projects)
            .unwrap_or_default()
            .into_iter()
            .map(|project| (project.name, project.path))
            .collect();
        let found = crate::stale::census(&projects);
        let mut by_kind = std::collections::BTreeMap::new();
        for (_, leftover) in &found {
            *by_kind.entry(leftover.kind).or_insert(0usize) += 1;
        }
        json!({
            "total": found.len(),
            "by_kind": by_kind,
            "items": found
                .iter()
                .take(CENSUS_ITEMS)
                .map(|(project, leftover)| {
                    let mut row = json!(leftover);
                    row["project"] = json!(project);
                    row
                })
                .collect::<Vec<_>>(),
        })
    }

    /// The most lines of a landed row's `changed` and `left_open`.
    const REPORT_LINES: usize = 4;

    /// The row of a landed or closed task; its usage is added once the row stays.
    fn closed_row(record: &TaskRecord, title: &str, result: &Option<Value>) -> Value {
        let mut row = json!({ "id": record.id, "title": title, "state": record.state, "revision": record.revision });
        // ^ The worker's memo, also in its land or close event (docs/tasks.md "Memo").
        if let Some(memo) = result
            .as_ref()
            .and_then(|r| r["result"]["memo"].as_str().map(str::trim))
            .filter(|memo| !memo.is_empty())
        {
            row["memo"] = json!(clip_lines(memo, MEMO_CHARS));
        }
        // ^ A landed task's report in the TUI: what changed, what proves it and what is left.
        let Some(result) = result
            .as_ref()
            .filter(|_| record.state == TaskState::Landed)
        else {
            return row;
        };
        let lines = |values: &Value, field: Option<&str>, most: usize| -> Vec<String> {
            values
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| field.map_or(value, |field| &value[field]).as_str())
                .take(most)
                .map(|line| clip(line, SUMMARY_CHARS))
                .collect()
        };
        row["changed"] = json!(lines(&result["result"]["changed"], None, REPORT_LINES));
        row["evidence"] = json!(lines(&result["result"]["evidence"], Some("check"), 2));
        row["left_open"] = json!(lines(&result["result"]["left_open"], None, REPORT_LINES));
        row["checks"] = check_outcomes(result)
            .into_iter()
            .map(|(command, outcome)| json!({ "command": command, "outcome": outcome }))
            .collect();
        row
    }

    /// The row of one task for the head of its thread (`wsx chat`'s TUI), read from its own folder:
    /// the ledger caps its size and drops rows, a thread's head must not depend on that. A landed
    /// task has its report's lists; an open one has its status as the ledger's row has it, without
    /// what only the whole project knows (approvals, waiters, chains).
    pub fn head_row(project_id: &str, id: u32) -> Option<Value> {
        let dir = TaskDir::open(project_id, id).ok()?;
        let record = dir.read_record().ok()?;
        let summary = task_summary(&dir, &record);
        let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
        let result = read_result(&dir);
        let mut row = closed_row(&record, &title, &result);
        let settings = load_task_config(&record.project_path).unwrap_or_default();
        row["agent"] = json!(task_agent(&record, &settings));
        if record.state.is_open() {
            let facts = status::Facts::default();
            let now = super::now_unix_ms();
            row["status"] = json!(status::status_with_result(
                &dir,
                &record,
                &facts,
                Some(&result),
                now
            ));
        }
        Some(row)
    }

    /// What an open row reads of the other tasks: the project's records, the pending approvals and
    /// the chains (`chains::Chains`).
    #[derive(Clone, Copy)]
    struct Around<'a> {
        records: &'a [&'a TaskRecord],
        pending: &'a [&'a ApprovalLine],
        chains: &'a Chains,
        settings: &'a TaskConfig,
    }

    /// The row of an open task, with `result` as it read `result.json`.
    fn open_row(
        dir: &TaskDir,
        record: &TaskRecord,
        title: &str,
        result: &Option<Value>,
        around: &Around,
        now: u64,
    ) -> Value {
        let Around {
            records,
            pending,
            chains,
            settings,
        } = *around;
        let waiters = status::waiters(records.iter().copied(), record.id);
        let facts = status::Facts {
            approvals: pending,
            waiters: &waiters,
            ..Default::default()
        };
        let status = status::status_with_result(dir, record, &facts, Some(result), now);
        let mut row = json!({
            "id": record.id,
            "title": title,
            "state": record.state,
            "revision": record.revision,
            "agent": task_agent(record, settings),
            "overlaps": overlaps(record, records, false),
            "pictures": result.as_ref().map_or(0, |r| r["result"]["look"]["pictures"].as_array().map_or(0, Vec::len)),
            "summary": result.as_ref().and_then(|r| r["result"]["summary"].as_str()).map(|s| clip(s, SUMMARY_CHARS)),
            // ^ What the host ran; it outranks the worker's summary (docs/tasks.md "Ledger").
            // ^ With each check's run time and its run's wait for the check slot, in ms.
            "checks": result.as_ref().map(|result| check_outcomes(result).into_iter()
                .zip(result["checks"].as_array().into_iter().flatten())
                .map(|((command, outcome), check)| json!({
                    "command": command, "outcome": outcome,
                    "ms": check["ms"].as_u64().unwrap_or(0),
                    "queued_ms": check["queued_ms"].as_u64().unwrap_or(0),
                }))
                .collect::<Vec<_>>()).unwrap_or_default(),
            // ^ What a waiting task waits for: the owner, disk, the check slot or a person's hands.
            "waiting": record.waiting,
            // ^ The same words as every other view (docs/tasks.md "Status").
            "status": status,
            // ^ Held for the owner to try before it lands (docs/tasks.md "Hold").
            "hold": record.hold,
            // ^ Its deliverable is a pull request: the owner's land only ends it (docs/tasks.md "Ready").
            "pull_request": record.pull_request,
            "after": record.after,
            // ^ Held, after, parent, children and where it goes, in the words of every view.
            "flow": super::view::flow(record, records, &status, chains),
            "usage": usage::task(dir),
        });
        // ^ A parent task and its open children (docs/tasks.md "Parent tasks").
        if let Some(parent) = record.parent {
            row["parent"] = json!(parent);
        }
        let children = records
            .iter()
            .filter(|other| other.parent == Some(record.id) && other.state.is_open())
            .count();
        if children > 0 {
            row["children"] = json!(children);
        }
        row
    }

    /// ^ Memos go first, then the least urgent open tasks, when the ledger is over its size.
    fn fit_size(ledger: &mut Value) -> Result<()> {
        if serde_json::to_vec(&*ledger)?.len() > MAX_LEDGER_BYTES {
            for row in ledger["recent"].as_array_mut().into_iter().flatten() {
                row.as_object_mut().map(|fields| fields.remove("memo"));
            }
        }
        let mut omitted = 0;
        while serde_json::to_vec(&*ledger)?.len() > MAX_LEDGER_BYTES {
            if ledger["open"].as_array_mut().and_then(Vec::pop).is_none() {
                ledger["recent"] = json!([]);
                break;
            }
            omitted += 1;
            ledger["open_omitted"] = json!(omitted);
        }
        Ok(())
    }

    /// The main checkout's changed files that landing `record`'s revision would overwrite;
    /// none when that cannot be told. ref: docs/tasks.md "Landing"
    pub fn land_blockers(record: &TaskRecord) -> Vec<String> {
        land_blockers_noted(record, &mut Git::default())
    }

    fn land_blockers_noted(record: &TaskRecord, git: &mut Git) -> Vec<String> {
        if git.hung.contains(&record.project_path) {
            return Vec::new();
        }
        copy::resolve_commit(&record.working_copy, "HEAD")
            .and_then(|head| {
                copy::land_blockers(&record.project_path, &record.default_branch, &head)
            })
            .unwrap_or_else(|error| {
                if let Some(io) = error.root_cause().downcast_ref::<std::io::Error>() {
                    git.timed_out(&record.project_path, io);
                }
                Vec::new()
            })
    }

    /// At most `chars` characters of `text`, its lines kept.
    fn clip_lines(text: &str, chars: usize) -> String {
        match text.char_indices().nth(chars) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text.to_string(),
        }
    }

    /// The main checkout's branch and how many files it has changed (tracked or new).
    fn main_checkout(main: &Path, git: &mut Git) -> Value {
        let mut text = |args: &[&str]| {
            git.run(main, args)
                .map(|stdout| String::from_utf8_lossy(&stdout).into_owned())
        };
        json!({
            "path": main,
            "branch": text(&["rev-parse", "--abbrev-ref", "HEAD"]).map(|branch| branch.trim().to_string()),
            "changed_files": text(&["status", "--porcelain"]).map(|status| status.lines().count()),
        })
    }

    /// The project's worktrees, from git and wsxd, that are neither the main checkout nor an
    /// open task's working copy: the owner's cleanup candidates. Nothing here deletes one.
    /// ref: docs/tasks.md "Ledger"
    fn stray_worktrees(main: &Path, copies: &[&Path], git: &mut Git) -> (Vec<Value>, usize) {
        let same = crate::fs_util::same_folder;
        let mut found: Vec<(PathBuf, String)> = crate::git::worktree::list_worktrees(main)
            .unwrap_or_else(|error| {
                if let Some(io) = error.root_cause().downcast_ref::<std::io::Error>() {
                    git.timed_out(main, io);
                }
                Vec::new()
            })
            .into_iter()
            .map(|entry| (entry.path, entry.branch))
            .collect();
        // ^ wsxd keeps a worktree it knows with its sessions, also after git forgot it.
        let snapshot = runtime::Client::new(runtime::default_socket_path())
            .call(&runtime::Request::Snapshot)
            .ok()
            .and_then(|response| match response {
                runtime::Response::Snapshot(snapshot) => Some(snapshot),
                _ => None,
            });
        if let Some(snapshot) = &snapshot {
            let project = snapshot
                .projects
                .iter()
                .find(|project| same(&project.path, main));
            for worktree in snapshot
                .worktrees
                .iter()
                .filter(|worktree| project.is_some_and(|project| project.id == worktree.project_id))
            {
                if !found.iter().any(|(path, _)| same(path, &worktree.path)) {
                    found.push((worktree.path.clone(), worktree.branch.clone()));
                }
            }
        }
        found.retain(|(path, _)| !same(path, main) && !copies.iter().any(|copy| same(path, copy)));
        found.sort();
        let omitted = found.len().saturating_sub(STRAY_WORKTREES);
        let rows = found
            .into_iter()
            .take(STRAY_WORKTREES)
            .map(|(path, branch)| {
                let missing = !path.is_dir();
                // ^ The sweep's rule (`stale::loss`) with this ledger's git runs, which keep their
                // timeout notes. Git silent: dirty and unmerged are null.
                let loss = stale::loss_with(main, &path, &branch, &mut |dir, args| {
                    git.run(dir, args)
                        .map(|stdout| String::from_utf8_lossy(&stdout).into_owned())
                });
                let sessions = snapshot.as_ref().map_or(0, |snapshot| {
                    snapshot
                        .worktrees
                        .iter()
                        .filter(|worktree| same(&worktree.path, &path))
                        .map(|worktree| {
                            snapshot
                                .sessions
                                .iter()
                                .filter(|session| session.worktree_id == worktree.id)
                                .count()
                        })
                        .sum::<usize>()
                });
                json!({
                    "path": path,
                    "branch": branch,
                    "dirty": loss.as_ref().map(|loss| loss.dirty_total),
                    "unmerged": loss.as_ref().map(|loss| loss.unmerged),
                    "missing": missing,
                    "sessions": sessions,
                })
            })
            .collect();
        (rows, omitted)
    }

    /// The ref a deploy defaults to and `behind` counts against: the local default branch.
    pub fn default_ref(main: &Path) -> String {
        format!("refs/heads/{}", ops::detect_default_branch(main))
    }

    pub fn kind_name(kind: DeployKind) -> &'static str {
        match kind {
            DeployKind::Deploy => "deploy",
            DeployKind::Release => "release",
        }
    }

    /// The routines `routine_rows` lists, or why it cannot: an `error` when the scheduler does not
    /// answer and the project has routines.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(untagged)]
    pub enum RoutineList {
        Rows(Vec<RoutineRow>),
        Failed { error: String },
    }

    /// One routine as the scheduler lists it. `command` and the last run's `finished_unix_ms` come
    /// with `full`, its `message` with a `chat`.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct RoutineRow {
        pub name: String,
        pub enabled: bool,
        pub post: bool,
        pub trigger: String,
        pub next_run_unix_ms: Option<i64>,
        pub running: bool,
        pub last: Option<RoutineLast>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub findings_exit: Vec<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub command: Option<Vec<String>>,
    }

    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct RoutineLast {
        pub status: crate::routine::RunStatus,
        pub exit: Option<i32>,
        pub unix_ms: i64,
        pub duration_ms: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub finished_unix_ms: Option<i64>,
        /// The id of the events message that told of the run's end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub message: Option<u64>,
    }

    /// The ledger lists at most this many routines.
    const ROUTINES: usize = 20;

    /// A full row's command keeps this many words, each cut to this many characters.
    const ARGV_WORDS: usize = 40;
    const ARGV_CHARS: usize = 200;

    /// The project's routines as wsxd's scheduler lists them, without starting it: name, trigger,
    /// next run and the last run; `{error}` when the scheduler does not answer and the project
    /// has routines. ref: docs/tasks.md "Routines"
    pub fn routines(main: &Path) -> Value {
        json!(routine_rows(main, ROUTINES, false, None).0)
    }

    /// The counts of the project's routines (`routine::Counts`), zero when the scheduler does not
    /// answer. ref: docs/web-client-tasks.md "Home"
    pub fn routine_counts(main: &Path) -> crate::routine::Counts {
        routine_rows(main, 0, false, None).1
    }

    /// `routines` for at most `limit` routines; `full` adds each row's `command` (clipped) and the
    /// last run's `finished_unix_ms`; `chat` adds its `message`, the id of the events message that
    /// told of its end (`chat::run_messages`, null for none). The web client's routine list reads
    /// it that way; the agent's ledger does not, so the id costs no tokens. The counts are those of
    /// all the routines, not only the rows shown.
    pub fn routine_rows(
        main: &Path,
        limit: usize,
        full: bool,
        chat: Option<&super::store::ChatDir>,
    ) -> (RoutineList, crate::routine::Counts) {
        let none = crate::routine::Counts::default();
        use crate::routine::{request, store, Action, Response};
        let listed = request(&crate::runtime::Client::local(), main, Action::List);
        let views = match listed {
            Ok(Response::Routines { routines, .. }) => routines,
            Ok(other) => {
                return (
                    RoutineList::Failed {
                        error: format!("unexpected answer: {other:?}"),
                    },
                    none,
                )
            }
            Err(error) => {
                // ^ No routine file: nothing to schedule, so a stopped scheduler is not news.
                let defined = store::canonical_project(main)
                    .is_ok_and(|project| store::project_file(&store::root(), &project).exists());
                return match defined {
                    true => (
                        RoutineList::Failed {
                            error: format!("the routine scheduler does not answer: {error}"),
                        },
                        none,
                    ),
                    false => (RoutineList::Rows(Vec::new()), none),
                };
            }
        };
        let shown: Vec<&crate::routine::RoutineView> = views.iter().take(limit).collect();
        let messages = chat.map(|dir| {
            let runs: Vec<_> = shown
                .iter()
                .filter_map(|view| view.latest_run.as_ref())
                .collect();
            let found = super::chat::run_messages(dir, &runs);
            let mut found = found.into_iter();
            shown
                .iter()
                .map(|view| {
                    view.latest_run
                        .as_ref()
                        .and_then(|_| found.next().flatten())
                })
                .collect::<Vec<_>>()
        });
        let rows: Vec<RoutineRow> = shown
            .iter()
            .enumerate()
            .map(|(at, view)| RoutineRow {
                name: view.routine.name.clone(),
                enabled: view.routine.enabled,
                post: view.routine.post,
                trigger: crate::routine::local::trigger_text(&view.routine.trigger),
                next_run_unix_ms: view.next_run_epoch.map(|epoch| epoch * 1000),
                running: view.running,
                last: view.latest_run.as_ref().map(|run| RoutineLast {
                    status: run.status,
                    exit: run.exit_code,
                    unix_ms: run.started_epoch * 1000,
                    duration_ms: run
                        .finished_epoch
                        .map(|end| (end - run.started_epoch) * 1000),
                    finished_unix_ms: run
                        .finished_epoch
                        .filter(|_| full)
                        .map(|epoch| epoch * 1000),
                    message: messages.as_ref().and_then(|messages| messages[at]),
                }),
                findings_exit: view.routine.findings_exit.clone(),
                command: full.then(|| {
                    view.routine
                        .command
                        .iter()
                        .take(ARGV_WORDS)
                        .map(|word| word.chars().take(ARGV_CHARS).collect())
                        .collect()
                }),
            })
            .collect();
        (RoutineList::Rows(rows), crate::routine::Counts::of(&views))
    }

    /// The ledger's `deploys` show this many last lines of a failed attempt's output.
    const FAILED_LINES: usize = 40;

    /// ... and at most this many bytes of them, so the ledger stays small.
    const FAILED_BYTES: usize = 4 * 1024;

    /// The last `lines` lines of `text`.
    pub fn tail_lines(text: &str, lines: usize) -> String {
        let all: Vec<&str> = text.trim_end().lines().collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }

    /// The end of a failed attempt's output as the ledger shows it.
    fn failed_tail(text: &str) -> String {
        let tail = tail_lines(text, FAILED_LINES);
        let mut start = tail.len().saturating_sub(FAILED_BYTES);
        while !tail.is_char_boundary(start) {
            start += 1;
        }
        tail[start..].to_string()
    }

    /// The commit of the newest successful run of `kind` among `records`: where what the next run
    /// ships begins.
    pub fn previous_success(records: &[DeployRecord], kind: DeployKind) -> Option<&str> {
        records
            .iter()
            .rev()
            .find(|record| record.kind == kind && record.exit == Some(0))
            .map(|record| record.commit.as_str())
    }

    /// The landed tasks a deploy or release of `commit` puts live: those whose landed commit it
    /// holds and the previous success of its kind did not. `records`: the ones before this run. None
    /// when git cannot list them. ref: docs/tasks.md "Deploy and release"
    pub fn made_live(
        _project_id: &str,
        main: &Path,
        records: &[DeployRecord],
        kind: DeployKind,
        commit: &str,
    ) -> Option<Vec<u32>> {
        let previous = previous_success(records, kind);
        let _ = copy::commits_in(main, previous, commit).ok()?;
        Some(Vec::new())
    }

    /// The deploy or release that runs now, as `{kind, commit, since_unix_ms}`, or `null`.
    pub fn running_deploy(project_id: &str) -> Option<RunningNow> {
        store::running_deploy(project_id).map(|run| RunningNow {
            kind: run.kind,
            commit: run.commit,
            since_unix_ms: run.since_unix_ms,
        })
    }

    /// The deploy or release that runs now.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct RunningNow {
        pub kind: DeployKind,
        pub commit: String,
        pub since_unix_ms: u64,
    }

    /// The last successful deploy and release, how far each is behind the default branch,
    /// how many attempts failed since, and what runs now.
    pub fn deploy_status(
        project_name: &str,
        main: &Path,
        settings: &TaskConfig,
    ) -> Result<serde_json::Value> {
        let project_id = store::project_id(project_name, main);
        let records = store::read_deploys(&project_id)?;
        let default = default_ref(main);
        let tip = copy::resolve_commit(main, &default).ok();
        let running = running_deploy(&project_id);
        let mut out = json!({ "default_branch": default, "tip": tip, "running": running });
        for kind in [DeployKind::Deploy, DeployKind::Release] {
            let configured = match kind {
                DeployKind::Deploy => settings.deploy_command.is_some(),
                DeployKind::Release => settings.release_command.is_some(),
            };
            // ^ Newest first: attempts that failed until the last success of this kind.
            let (mut last, mut failed_since, mut failed) = (None, 0, None);
            for record in records.iter().rev().filter(|record| record.kind == kind) {
                if record.exit == Some(0) {
                    last = Some(record);
                    break;
                }
                failed_since += 1;
                failed = failed.or(Some(record));
            }
            let name = kind_name(kind);
            out[name] = match last {
                None => {
                    json!({ "commit": null, "failed_since": failed_since, "configured": configured })
                }
                Some(record) => json!({
                    "commit": record.commit,
                    "unix_ms": record.unix_ms,
                    "behind": tip
                        .as_deref()
                        .and_then(|tip| copy::unlanded_commits(main, tip, &record.commit).ok()),
                    "failed_since": failed_since,
                    "configured": configured,
                }),
            };
            // ^ What the newest failed attempt ended with: the end of its output.
            if let Some(failed) = failed {
                out[name]["failed"] = json!({
                    "commit": failed.commit,
                    "exit": failed.exit,
                    "unix_ms": failed.unix_ms,
                    "output": failed.output.as_deref().map(failed_tail),
                });
            }
        }
        Ok(out)
    }

    #[allow(dead_code)]
    pub mod usage {
        //! Token use and cost summed from the task and lead logs' `usage`, for `task show`, the
        //! ledger, the TUI and the web client. ref: docs/tasks.md "Usage"

        use crate::task::chat_host::{ChatEntry, ChatEvent};
        use crate::task::store::{self, ChatDir, TaskDir};
        use crate::task::view::project_tasks;
        use crate::task::{LogEvent, TurnUsage};
        use serde::{Deserialize, Serialize};
        use serde_json::Value;
        use std::collections::{BTreeSet, HashMap};
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};
        use std::time::{Instant, SystemTime};

        const DAY_MS: u64 = 24 * 3_600_000;

        /// What some turns cost: the sum of their `usage`.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        #[serde(default)]
        pub struct Usage {
            pub cost_micro_usd: u64,
            pub input_tokens: u64,
            pub cache_read_tokens: u64,
            pub cache_creation_tokens: u64,
            pub output_tokens: u64,
            pub turns: u64,
            /// Of `turns`, the keep-warm pings (docs/tasks.md "Context rotation").
            pub pings: u64,
        }

        impl Usage {
            fn add(&mut self, other: &Usage) {
                self.cost_micro_usd += other.cost_micro_usd;
                self.input_tokens += other.input_tokens;
                self.cache_read_tokens += other.cache_read_tokens;
                self.cache_creation_tokens += other.cache_creation_tokens;
                self.output_tokens += other.output_tokens;
                self.turns += other.turns;
                self.pings += other.pings;
            }

            /// "$3.42 · in 12k · cache 1.2M read / 80k write · out 9k · 14 turns".
            pub fn line(&self) -> String {
                format!(
                    "{} · in {} · cache {} read / {} write · out {} · {} turn{}",
                    usd(self.cost_micro_usd),
                    tokens(self.input_tokens),
                    tokens(self.cache_read_tokens),
                    tokens(self.cache_creation_tokens),
                    tokens(self.output_tokens),
                    self.turns,
                    if self.turns == 1 { "" } else { "s" }
                )
            }

            /// The turns of `turns` at or after `since` (unix ms).
            pub fn since(turns: &[Turn], since: u64) -> Usage {
                let mut sum = Usage::default();
                for turn in turns.iter().filter(|turn| turn.unix_ms >= since) {
                    sum.add(&turn.usage);
                }
                sum
            }
        }

        /// What a project's spend is split into per day: the usual workflow steps, any other worker
        /// turn, and the lead. The web client gives each one fixed color. ref: docs/tasks.md "Usage"
        const PARTS: [&str; 7] = [
            "build", "plan", "context", "review", "memo", "other", "manager",
        ];
        const PART_REVIEW: usize = 3;
        const PART_OTHER: usize = 5;
        const PART_MANAGER: usize = 6;

        /// One model turn: when, of which part, on which agent, and what it cost.
        #[derive(Debug, Clone)]
        pub struct Turn {
            pub unix_ms: u64,
            part: usize,
            /// `adapter/model`, or `unknown` for a turn whose adapter no record names.
            agent: Arc<str>,
            pub usage: Usage,
        }

        /// Who ran a turn: a task's worker or the project's lead.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Who {
            Workers,
            Manager,
        }

        /// The turns a spend's days and total count: since this machine's midnight, the 7 days, or
        /// since the start of Claude's current limit window of that kind (`limits`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Period {
            Today,
            Week,
            FiveHour,
            SevenDay,
        }

        /// Which turns a spend counts (docs/web-client-tasks.md "Usage"). The default counts all of
        /// the 7 days.
        #[derive(Debug, Clone, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct Filter {
            pub period: Option<Period>,
            pub who: Option<Who>,
            /// An adapter (`claude`) or one model of it (`claude/claude-opus-5-5`).
            pub agent: Option<String>,
        }

        impl Filter {
            /// A turn of this agent and of these hands; the period is `start`'s.
            fn takes(&self, turn: &Turn) -> bool {
                let who = match self.who {
                    Some(Who::Workers) => turn.part != PART_MANAGER,
                    Some(Who::Manager) => turn.part == PART_MANAGER,
                    None => true,
                };
                who && self.agent.as_deref().is_none_or(|agent| {
                    *turn.agent == *agent
                        || turn
                            .agent
                            .strip_prefix(agent)
                            .is_some_and(|model| model.starts_with('/'))
                })
            }
        }

        /// `adapter/model` of a turn: its own adapter, else `adapter` (its task's, from task.json).
        /// A turn with neither is `unknown`; one with no model is `<adapter>/unknown`.
        fn agent_of(usage: Option<&TurnUsage>, adapter: &str) -> Arc<str> {
            let own = usage.map_or("", |usage| usage.adapter.as_str());
            let adapter = if own.is_empty() { adapter } else { own };
            let model = usage.map_or("", |usage| usage.model.as_str());
            match (adapter, model) {
                ("", _) => "unknown".into(),
                (adapter, "") => format!("{adapter}/unknown").into(),
                (adapter, model) => format!("{adapter}/{model}").into(),
            }
        }

        /// "$3.42".
        pub fn usd(micro: u64) -> String {
            format!("${:.2}", micro as f64 / 1e6)
        }

        /// "950", "12k", "1.2M".
        pub fn tokens(count: u64) -> String {
            match count {
                0..1_000 => count.to_string(),
                1_000..1_000_000 => format!("{}k", count / 1_000),
                _ => format!("{:.1}M", count as f64 / 1e6),
            }
        }

        /// Each turn with its time. A line written before `session_cost_micro_usd` existed (commit
        /// 94f0b26) has it 0 and `cost_micro_usd` holding the session's running total, so its
        /// turn's part is the difference from the previous such line, as `scripts/usage-report.py`
        /// counts it.
        fn turns<'a>(
            lines: impl Iterator<Item = (u64, usize, Option<&'a TurnUsage>, bool)>,
            adapter: &str,
        ) -> Vec<Turn> {
            let mut running = 0;
            lines
                .map(|(unix_ms, part, usage, ping)| {
                    let agent = agent_of(usage, adapter);
                    let legacy = usage.is_some_and(|usage| usage.session_cost_micro_usd == 0);
                    let usage = usage.cloned().unwrap_or_default();
                    let mut cost = usage.cost_micro_usd;
                    if legacy {
                        cost = cost.checked_sub(running).unwrap_or(cost);
                        running = usage.cost_micro_usd;
                    }
                    Turn {
                        unix_ms,
                        part,
                        agent,
                        usage: Usage {
                            cost_micro_usd: cost,
                            input_tokens: usage.input_tokens,
                            cache_read_tokens: usage.cache_read_tokens,
                            cache_creation_tokens: usage.cache_creation_tokens,
                            output_tokens: usage.output_tokens,
                            turns: 1,
                            pings: u64::from(ping),
                        },
                    }
                })
                .collect()
        }

        type Stamp = Vec<Option<(u64, SystemTime)>>;
        type Turns = Arc<Vec<Turn>>;

        /// A cached log not asked for in this long is dropped at the next read of a log.
        const CACHE_IDLE: std::time::Duration = std::time::Duration::from_secs(600);

        struct Entry {
            stamp: Stamp,
            turns: Turns,
            used: Instant,
        }

        /// ^ Each log's turns, read again only when one of its files changed size or mtime: the web
        /// server and the TUI ask for them on every poll. A log that nobody asked for in
        /// `CACHE_IDLE` (a task or project that is gone, a project the view left) leaves it, so a
        /// long session over many projects does not keep every log it ever saw.
        static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

        /// The cache, also after a panic while it was held: an entry is whole or absent.
        fn cache() -> std::sync::MutexGuard<'static, Option<HashMap<PathBuf, Entry>>> {
            CACHE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        fn cached(files: &[PathBuf], read: impl FnOnce() -> Vec<Turn>) -> Turns {
            let stamp: Stamp = files
                .iter()
                .map(|path| {
                    let meta = std::fs::metadata(path).ok()?;
                    Some((meta.len(), meta.modified().ok()?))
                })
                .collect();
            let key = files[files.len() - 1].clone();
            if let Some(entry) = cache().get_or_insert_default().get_mut(&key) {
                if entry.stamp == stamp {
                    entry.used = Instant::now();
                    return entry.turns.clone();
                }
            }
            let turns = Arc::new(read());
            let mut cache = cache();
            let map = cache.get_or_insert_default();
            map.retain(|_, entry| entry.used.elapsed() < CACHE_IDLE);
            map.insert(
                key,
                Entry {
                    stamp,
                    turns: turns.clone(),
                    used: Instant::now(),
                },
            );
            turns
        }

        /// The worker turns of a task: its log's `result`, `ping` and `review` lines. A line from before
        /// `adapter` counts under the task's adapter. ref: docs/tasks.md "Usage"
        fn task_turns(dir: &TaskDir) -> Turns {
            cached(&[dir.file(store::LOG_FILE)], || {
                let log = dir.read_log().unwrap_or_default();
                let adapter = dir
                    .read_record()
                    .map(|record| record.adapter)
                    .unwrap_or_default();
                let lines = log.iter().filter_map(|entry| match &entry.event {
                    LogEvent::Result { usage, step, .. } => {
                        let part = step
                            .as_deref()
                            .and_then(|step| {
                                PARTS[..PART_OTHER].iter().position(|part| *part == step)
                            })
                            .unwrap_or(PART_OTHER);
                        Some((entry.unix_ms, part, usage.as_ref(), false))
                    }
                    // ^ A keep-warm ping is no step's work. ref: docs/tasks.md "Context rotation"
                    LogEvent::Ping { usage } => {
                        Some((entry.unix_ms, PART_OTHER, usage.as_ref(), true))
                    }
                    // ^ The review job's call. ref: docs/tasks.md "Review"
                    LogEvent::Review { usage, .. } => {
                        Some((entry.unix_ms, PART_REVIEW, usage.as_ref(), false))
                    }
                    _ => None,
                });
                turns(lines, &adapter)
            })
        }

        /// A task's whole usage.
        pub fn task(dir: &TaskDir) -> Usage {
            Usage::since(&task_turns(dir), 0)
        }

        /// The lead's turns: its replies and pings in both log files. A line from before `adapter`
        /// is `unknown`: no record tells which agent the lead ran then.
        fn chat_turns(dir: &ChatDir) -> Turns {
            cached(&dir.log_files(), || {
                chat_log_turns(&dir.read_log().unwrap_or_default())
            })
        }

        fn chat_log_turns(log: &[ChatEntry]) -> Vec<Turn> {
            let lines = log.iter().filter_map(|entry| match &entry.event {
                ChatEvent::Reply { usage, .. } => {
                    Some((entry.unix_ms, PART_MANAGER, usage.as_ref(), false))
                }
                ChatEvent::Ping { usage } => {
                    Some((entry.unix_ms, PART_MANAGER, usage.as_ref(), true))
                }
                _ => None,
            });
            turns(lines, "")
        }

        /// How many days the project's usage covers, today included.
        const DAYS: usize = 7;
        /// The earliest a period reaches back: a 7-day limit window can start before the 7 days'
        /// first midnight.
        const SINCE_MAX_MS: u64 = 8 * DAY_MS;

        /// The local midnight that starts the 7 days, today included.
        fn week_start(now_ms: u64) -> u64 {
            let mut week = local_midnight_ms(now_ms);
            for _ in 1..DAYS {
                week = local_midnight_ms(week.saturating_sub(1));
            }
            week
        }

        /// When `filter`'s period starts. A limit window not in `limits` has reset and its next one
        /// starts with Claude's next turn, so it holds none yet.
        fn start(filter: &Filter, now_ms: u64, limits: &[LimitState]) -> u64 {
            let window = |kind: &str| {
                limits
                    .iter()
                    .flat_map(|limit| &limit.windows)
                    .find(|window| window.kind == kind)
                    .and_then(|window| window.start_ms)
                    .unwrap_or(now_ms)
            };
            let since = match filter.period {
                None | Some(Period::Week) => week_start(now_ms),
                Some(Period::Today) => local_midnight_ms(now_ms),
                Some(Period::FiveHour) => window("five_hour"),
                Some(Period::SevenDay) => window("seven_day"),
            };
            since.max(now_ms.saturating_sub(SINCE_MAX_MS))
        }

        /// Workers and lead apart, over one window.
        #[derive(Debug, Clone, Copy, Default, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct Window {
            workers: Usage,
            manager: Usage,
        }

        /// One day: its cost per `PARTS` and its token use.
        #[derive(Debug, Clone, Copy, Default)]
        struct Day {
            day_ms: u64,
            costs: [u64; PARTS.len()],
            usage: Usage,
        }

        /// What `project` and `all` sum: the windows, the days from the filter's start (newest
        /// first), the filter's whole slice, and the agents of the 7 days.
        #[derive(Debug, Clone, Default)]
        struct Spend {
            today: Window,
            week: Window,
            days: Vec<Day>,
            total: Usage,
            agents: BTreeSet<String>,
        }

        impl Spend {
            fn add(&mut self, other: &Spend) {
                for (mine, theirs) in [
                    (&mut self.today, &other.today),
                    (&mut self.week, &other.week),
                ] {
                    mine.workers.add(&theirs.workers);
                    mine.manager.add(&theirs.manager);
                }
                self.days.resize(other.days.len(), Day::default());
                for (mine, theirs) in self.days.iter_mut().zip(&other.days) {
                    mine.day_ms = theirs.day_ms;
                    for (cost, other) in mine.costs.iter_mut().zip(theirs.costs) {
                        *cost += other;
                    }
                    mine.usage.add(&theirs.usage);
                }
                self.total.add(&other.total);
                self.agents.extend(other.agents.iter().cloned());
            }

            fn report(&self) -> SpendReport {
                SpendReport {
                    today: self.today,
                    week: self.week,
                    days: self
                        .days
                        .iter()
                        .map(|day| DayReport {
                            day_ms: day.day_ms,
                            parts: PARTS
                                .iter()
                                .zip(day.costs)
                                .filter(|(_, cost)| *cost > 0)
                                .map(|(part, cost)| (part.to_string(), cost))
                                .collect(),
                            usage: day.usage,
                        })
                        .collect(),
                }
            }
        }

        /// A spend: today's and the week's windows, and each day's.
        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct SpendReport {
            pub today: Window,
            pub week: Window,
            pub days: Vec<DayReport>,
        }

        /// One day: the cost of each part (workers, lead, ...) that spent, and the day's usage.
        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct DayReport {
            pub day_ms: u64,
            pub parts: std::collections::BTreeMap<String, u64>,
            pub usage: Usage,
        }

        /// The granted projects' spend of a filter (`all`).
        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct AllReport {
            #[serde(flatten)]
            pub spend: SpendReport,
            pub total: Usage,
            pub agents: BTreeSet<String>,
            pub projects: Vec<ProjectCost>,
            pub limits: Vec<LimitState>,
        }

        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct ProjectCost {
            pub name: String,
            pub cost_micro_usd: u64,
        }

        /// Claude's limit state (`limits`).
        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct LimitState {
            pub agent: &'static str,
            pub as_of_ms: Option<u64>,
            pub status: String,
            pub windows: Vec<LimitWindow>,
        }

        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct LimitWindow {
            pub kind: String,
            pub status: String,
            /// 0 to 1, when known.
            pub utilization: Option<f64>,
            pub resets_ms: u64,
            pub start_ms: Option<u64>,
        }

        /// The project's spend: see `Spend`. The windows follow the filter's agent and hands; the
        /// days and the total also `since`, the period's `start`. A task not updated since then had
        /// no turn in them and is not read.
        fn spend(project_id: &str, now_ms: u64, filter: &Filter, since: u64) -> Spend {
            let today = local_midnight_ms(now_ms);
            let week = week_start(now_ms);
            let mut starts = vec![today];
            while starts[starts.len() - 1] > since {
                starts.push(local_midnight_ms(
                    starts[starts.len() - 1].saturating_sub(1),
                ));
            }
            let mut sum = Spend {
                days: starts
                    .iter()
                    .map(|day_ms| Day {
                        day_ms: *day_ms,
                        ..Day::default()
                    })
                    .collect(),
                ..Spend::default()
            };
            let add = |sum: &mut Spend, turns: &[Turn]| {
                let (mut on_today, mut on_week) = (Usage::default(), Usage::default());
                for turn in turns {
                    if turn.unix_ms >= week && !sum.agents.contains(&*turn.agent) {
                        if let Some((adapter, _)) = turn.agent.split_once('/') {
                            sum.agents.insert(adapter.to_string());
                        }
                        sum.agents.insert(turn.agent.to_string());
                    }
                    if !filter.takes(turn) {
                        continue;
                    }
                    if turn.unix_ms >= today {
                        on_today.add(&turn.usage);
                    }
                    if turn.unix_ms >= week {
                        on_week.add(&turn.usage);
                    }
                    if turn.unix_ms >= since {
                        if let Some(day) = starts.iter().position(|start| turn.unix_ms >= *start) {
                            sum.days[day].costs[turn.part] += turn.usage.cost_micro_usd;
                            sum.days[day].usage.add(&turn.usage);
                        }
                        sum.total.add(&turn.usage);
                    }
                }
                (on_today, on_week)
            };
            for (dir, record) in project_tasks(project_id).unwrap_or_default() {
                if record.is_ok_and(|record| record.updated_unix_ms >= since.min(week)) {
                    let (today, week) = add(&mut sum, &task_turns(&dir));
                    sum.today.workers.add(&today);
                    sum.week.workers.add(&week);
                }
            }
            let manager = ChatDir::main(project_id)
                .ok()
                .flatten()
                .map(|dir| chat_turns(&dir))
                .unwrap_or_default();
            (sum.today.manager, sum.week.manager) = add(&mut sum, &manager);
            sum
        }

        /// The project's spend today (since local midnight) and in the last 7 days from a local
        /// midnight, workers and lead apart, and per day (newest first) by `PARTS`.
        pub fn project(project_id: &str, now_ms: u64) -> SpendReport {
            spend(project_id, now_ms, &Filter::default(), week_start(now_ms)).report()
        }

        /// `project`'s spend of `filter` summed over `projects` (name, task store id), plus `total`
        /// (the filter's slice), `agents` (each adapter and `adapter/model` of the 7 days, for the
        /// agent choice), `projects` (each one's cost in the slice, the dearest first; one that spent
        /// nothing has no row) and `limits` (see `limits`). ref: docs/web-client-tasks.md "Usage"
        pub fn all(projects: &[(String, String)], now_ms: u64, filter: &Filter) -> AllReport {
            let mut sum = Spend::default();
            let mut rows: Vec<(String, u64)> = Vec::new();
            let limits = limits(now_ms);
            let since = start(filter, now_ms, &limits);
            for (name, store) in projects {
                let each = spend(store, now_ms, filter, since);
                sum.add(&each);
                if each.total.cost_micro_usd > 0 {
                    rows.push((name.clone(), each.total.cost_micro_usd));
                }
            }
            rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            AllReport {
                spend: sum.report(),
                total: sum.total,
                agents: sum.agents,
                projects: rows
                    .into_iter()
                    .map(|(name, cost_micro_usd)| ProjectCost {
                        name,
                        cost_micro_usd,
                    })
                    .collect(),
                limits,
            }
        }

        /// How long each of Claude's limit windows lasts, by the kind `rate_limit_info` names.
        const WINDOWS: [(&str, u64); 2] = [("five_hour", 5 * 3_600_000), ("seven_day", 7 * DAY_MS)];

        /// Claude's newest limit state (`store::rate_limit` of the `claude` account; Pi reports none):
        /// `[{agent, as_of_ms, status, windows}]`, each window `{kind, status, utilization,
        /// resets_ms, start_ms}` that has not reset yet. `utilization` (0 to 1) and `start_ms`
        /// (`resets_ms` less the window's length) only when known. Empty with no record or none left.
        /// ref: docs/tasks.md "Usage"
        pub fn limits(now_ms: u64) -> Vec<LimitState> {
            let Some(record) = store::rate_limit("claude", now_ms) else {
                return Vec::new();
            };
            let info = &record["info"];
            let window = |kind: &str, each: &Value| {
                let resets_ms = each["resetsAt"].as_u64()?.checked_mul(1000)?;
                (resets_ms > now_ms).then(|| {
                    let length = WINDOWS.iter().find(|(name, _)| *name == kind);
                    LimitWindow {
                        kind: kind.to_string(),
                        status: each["status"].as_str().unwrap_or("").to_string(),
                        utilization: each["utilization"].as_f64(),
                        resets_ms,
                        start_ms: length.map(|(_, length)| resets_ms.saturating_sub(*length)),
                    }
                })
            };
            // ^ Claude Code 2.1.316 names each window in `unifiedWindows`; an older line names one.
            let windows: Vec<LimitWindow> = match info["unifiedWindows"].as_object() {
                Some(each) => each
                    .iter()
                    .filter_map(|(kind, each)| window(kind, each))
                    .collect(),
                None => info["rateLimitType"]
                    .as_str()
                    .and_then(|kind| window(kind, info))
                    .into_iter()
                    .collect(),
            };
            if windows.is_empty() {
                return Vec::new();
            }
            vec![LimitState {
                agent: "claude",
                as_of_ms: record["unix_ms"].as_u64(),
                status: info["status"].as_str().unwrap_or("").to_string(),
                windows,
            }]
        }

        /// The start of `now_ms`'s day in this machine's zone; 24 hours back when that cannot be told.
        pub fn local_midnight_ms(now_ms: u64) -> u64 {
            let fallback = now_ms.saturating_sub(DAY_MS);
            let Some(mut tm) = i64::try_from(now_ms / 1000)
                .ok()
                .and_then(crate::routine::local::local_tm)
            else {
                return fallback;
            };
            (tm.tm_hour, tm.tm_min, tm.tm_sec) = (0, 0, 0);
            tm.tm_isdst = -1;
            // SAFETY: tm is a valid, filled struct.
            let midnight = unsafe { libc::mktime(&mut tm) };
            u64::try_from(midnight).map_or(fallback, |secs| secs * 1000)
        }
    }
}

#[allow(dead_code)]
pub mod view {
    //! Read-side views of a project's tasks, shared by `wsx task` and the web client.
    //! ref: docs/tasks.md "Ledger", docs/web-client-tasks.md

    use super::chains::Chains;
    use super::store::{self, TaskDir, RESULT_FILE};
    use super::{DeployKind, TaskRecord, TaskState, WaitOn};
    use crate::model::workspace::TaskConfig;
    use anyhow::Result;
    use serde_json::Value;

    pub const MAX_RESULT_READ_BYTES: u64 = 1024 * 1024;
    /// Paths shown per overlapping task in `show`.
    const OVERLAP_PATHS_SHOWN: usize = 20;
    const TITLE_CHARS: usize = 120;
    /// A hold's reason in a row's few words.
    const FLOW_REASON_CHARS: usize = 40;

    /// `#4 Fix the login: <what>`, the title cut at 60 characters and the line at 160.
    fn task_line(task: u32, title: &str, what: &str) -> String {
        let title = clip(title.trim(), MAX_TITLE_CHARS);
        let line = if title.is_empty() {
            format!("#{task} {what}")
        } else {
            format!("#{task} {title}: {what}")
        };
        clip(&line, NOTICE_CHARS)
    }
    const NOTICE_CHARS: usize = 160;

    /// The states a task is reported in: the routine digest and the web's "Since you left" line
    /// list each task that entered one. `Landed` is the last.
    const REPORTED_STATES: [TaskState; 3] =
        [TaskState::Ready, TaskState::Failed, TaskState::Landed];

    /// Task states the lead hears about: the reported ones, a closed task and a task that waits
    /// for anyone but the owner's hand (not a task the owner works on by hand).
    pub fn is_event(record: &TaskRecord) -> bool {
        match record.state {
            TaskState::Waiting => !record.waits_on(WaitOn::Hand),
            TaskState::Closed => true,
            state => REPORTED_STATES.contains(&state),
        }
    }

    /// What a project's digest says since `after_ms`: each task that became ready, failed or
    /// landed, in its latest state (`failed` names the first check that did not pass), and the
    /// last deploy and release (docs/tasks.md "Routines").
    pub fn digest_lines(project_id: &str, after_ms: u64) -> Vec<String> {
        let mut lines = Vec::new();
        for (dir, record) in project_tasks(project_id).unwrap_or_default() {
            let Ok(record) = record else { continue };
            if record.updated_unix_ms <= after_ms || !REPORTED_STATES.contains(&record.state) {
                continue;
            }
            let what = match record.state {
                TaskState::Failed => read_result(&dir)
                    .and_then(|result| {
                        check_outcomes(&result)
                            .into_iter()
                            .find(|(_, outcome)| *outcome != "passed")
                            .map(|(command, outcome)| format!("failed: {command} {outcome}"))
                    })
                    .unwrap_or_else(|| "failed".into()),
                TaskState::Ready => "ready for review".into(),
                _ => "landed".into(),
            };
            let title = readable_title(&dir, &record).unwrap_or_default();
            lines.push(task_line(record.id, &title, &what));
        }
        let deploys = store::read_deploys(project_id).unwrap_or_default();
        for (kind, word) in [
            (DeployKind::Deploy, "deployed"),
            (DeployKind::Release, "released"),
        ] {
            if let Some(deploy) = deploys.iter().rev().find(|deploy| {
                deploy.kind == kind && deploy.exit == Some(0) && deploy.unix_ms > after_ms
            }) {
                lines.push(format!("{word} {}", short_commit(&deploy.commit)));
            }
        }
        lines
    }

    /// A commit's first 12 characters, as every answer and row names it.
    pub fn short_commit(commit: &str) -> &str {
        commit.get(..12).unwrap_or(commit)
    }

    /// The first line of `text`, at most `chars` characters in all: a longer line keeps
    /// `chars - 1` of them, without trailing space, and an ellipsis.
    pub fn clip(text: &str, chars: usize) -> String {
        let line = text.lines().next().unwrap_or_default();
        match line.chars().count() <= chars {
            true => line.to_string(),
            false if chars == 0 => String::new(),
            false => {
                let cut: String = line.chars().take(chars - 1).collect();
                format!("{}…", cut.trim_end())
            }
        }
    }

    /// A task's `result.json` as the file holds it: none when it is missing or unreadable.
    pub fn read_result_file(dir: &TaskDir) -> Option<super::ResultFile> {
        dir.read_file(RESULT_FILE, MAX_RESULT_READ_BYTES)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    /// A task's `result.json`, or none when it is missing or unreadable.
    pub fn read_result(dir: &TaskDir) -> Option<Value> {
        dir.read_file(RESULT_FILE, MAX_RESULT_READ_BYTES)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    /// What wsx ran on the task's latest revision, each check as `passed`, `failed` or
    /// `timed out`: the lead states these, not the worker's words (docs/tasks.md "Ledger").
    /// A task whose work resolves a landing conflict: its last conflict came after its last
    /// revision. ref: docs/tasks.md "Landing"
    pub fn resolving_conflict(dir: &TaskDir) -> bool {
        dir.last_event(|event| match event {
            super::LogEvent::Conflict { .. } => Some(true),
            super::LogEvent::Revision { .. } => Some(false),
            _ => None,
        })
        .ok()
        .flatten()
        .unwrap_or(false)
    }

    pub fn check_outcomes(result: &Value) -> Vec<(String, &'static str)> {
        result["checks"]
            .as_array()
            .map(|checks| {
                checks
                    .iter()
                    .map(|check| {
                        let outcome = if check["timed_out"].as_bool() == Some(true) {
                            "timed out"
                        } else if check["exit"].as_i64() == Some(0) {
                            "passed"
                        } else {
                            "failed"
                        };
                        (
                            clip(check["command"].as_str().unwrap_or_default(), 120),
                            outcome,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The longest `task new --title`. ref: docs/tasks.md "Store"
    pub const MAX_TITLE_CHARS: usize = 60;
    const MAX_MODEL_BYTES: usize = 256;

    /// A `--title` as given, trimmed; refused when empty, too long or with control characters.
    const MAX_HOLD_CHARS: usize = 240;

    /// Why a task is held: one line in plain words. ref: docs/tasks.md "Hold"
    pub fn checked_hold(reason: &str) -> Result<String> {
        let reason = reason.trim();
        if reason.is_empty()
            || reason.chars().count() > MAX_HOLD_CHARS
            || reason.chars().any(char::is_control)
        {
            anyhow::bail!("a hold reason is one line of 1 to {MAX_HOLD_CHARS} characters");
        }
        Ok(reason.to_string())
    }

    /// The thread a task belongs to (`task new --thread`): a topic's key, `reply-<id>` or `message-<id>`.
    pub fn checked_topic(key: &str) -> Result<super::chat_host::Thread> {
        key.parse::<super::chat_host::Thread>()
            .map_err(|_| anyhow::anyhow!("a thread is `reply-<id>` or `message-<id>`, not {key}"))
    }

    /// The thread whose root is, or holds, the message or reply `key` names in `dir`'s log: the lead
    /// names the reply it is at, which may be one inside a thread, and the task belongs to that thread.
    pub fn topic_root(dir: &store::ChatDir, key: &str) -> Result<super::chat_host::Thread> {
        let (super::chat_host::Thread::Message(id) | super::chat_host::Thread::Reply(id)) =
            checked_topic(key)?;
        topic_in(&dir.read_holding(store::FIRST_READ_BYTES, &[id])?, key)
    }

    fn topic_in(
        log: &[super::chat_host::ChatEntry],
        key: &str,
    ) -> Result<super::chat_host::Thread> {
        let root = checked_topic(key)?;
        let (super::chat_host::Thread::Message(id) | super::chat_host::Thread::Reply(id)) = root;
        let Some(entry) = log.iter().find(|entry| entry.id() == Some(id)) else {
            anyhow::bail!("{key} is not in this chat");
        };
        Ok(entry.thread().unwrap_or(root))
    }

    /// The thread a task made now belongs to without `--thread`, by the lead's running turn:
    /// - the owner's messages name it, when all are in one thread (the main chat's messages are each a
    ///   thread's root); messages in several threads are refused, since only the lead knows which one
    ///   the task is for;
    /// - else the one task the turn's events are all about names it: that task's topic;
    /// - else none: the lead's reply that announces the task roots its topic, and files it there when
    ///   it is written (`chat::file_tasks`).
    ///
    /// ref: docs/tasks.md "Chat host"
    pub fn default_topic(dir: &store::ChatDir) -> Result<Option<super::chat_host::Thread>> {
        let project = &dir.project_id;
        topic_of_turn(&dir.read_log()?, |task| {
            store::TaskDir::open(project, task)
                .ok()?
                .read_record()
                .ok()?
                .topic
        })
    }

    /// The topic of the turn that runs at the end of `log` (`default_topic`; the migration reads the
    /// log up to a task's creation). `topic_of`: the topic of a task by its number.
    pub fn topic_of_turn(
        log: &[super::chat_host::ChatEntry],
        topic_of: impl Fn(u32) -> Option<super::chat_host::Thread>,
    ) -> Result<Option<super::chat_host::Thread>> {
        let mut places: Vec<super::chat_host::Thread> = Vec::new();
        for place in turn_places(log) {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        match places.as_slice() {
        [] => Ok(match super::chat_host::event_tasks_of_turn(log).as_slice() {
            [task] => topic_of(*task),
            _ => None,
        }),
        [place] => Ok(Some(*place)),
        _ => anyhow::bail!(
            "this turn answers messages in {}: name the thread the task is for with `--thread <reply-id|message-id>`; no task was created",
            places.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
        ),
    }
    }

    /// The thread a task the owner makes by hand belongs to: where the owner wrote newest, in the
    /// main chat's log up to now (no lead's turn names one). None before the owner wrote anything.
    pub fn home_topic(log: &[super::chat_host::ChatEntry]) -> Option<super::chat_host::Thread> {
        use super::chat_host::{Author, ChatEvent};
        let newest = log.iter().rev().find_map(|entry| match &entry.event {
            ChatEvent::Message {
                id,
                from: Author::Owner,
                ..
            } => Some(*id),
            _ => None,
        })?;
        topic_in(log, &format!("message-{newest}")).ok()
    }

    /// The thread each owner message of the turn that runs at the end of `log` is in, oldest message
    /// first. The last is where the owner wrote newest (the migration's choice among several).
    pub fn turn_places(log: &[super::chat_host::ChatEntry]) -> Vec<super::chat_host::Thread> {
        super::chat_host::owner_messages_of_turn(log)
            .into_iter()
            .filter_map(|id| topic_in(log, &format!("message-{id}")).ok())
            .collect()
    }

    /// At most this many expected path globs per task, each at most this many bytes.
    pub const MAX_FILES: usize = 64;
    const MAX_FILE_BYTES: usize = 256;

    /// `globs` added to `kept`: each relative to the checkout, without `..`, a valid glob.
    /// ref: docs/tasks.md "Store"
    pub fn checked_files(kept: &[String], globs: &[String]) -> Result<Vec<String>> {
        let mut files = kept.to_vec();
        for glob in globs {
            let glob = glob.trim().trim_start_matches("./");
            if glob.is_empty() || glob.len() > MAX_FILE_BYTES {
                anyhow::bail!("--files '{glob}' is empty or longer than {MAX_FILE_BYTES} bytes");
            }
            if glob.starts_with('/') || glob.split('/').any(|part| part == "..") {
                anyhow::bail!("--files '{glob}' is not relative to the checkout or has '..'");
            }
            if glob.chars().any(char::is_control) {
                anyhow::bail!("--files '{glob}' has control characters");
            }
            glob::Pattern::new(glob)
                .map_err(|error| anyhow::anyhow!("--files '{glob}': {error}"))?;
            if !files.iter().any(|kept| kept == glob) {
                files.push(glob.to_string());
            }
        }
        if files.len() > MAX_FILES {
            anyhow::bail!("a task has at most {MAX_FILES} --files globs");
        }
        Ok(files)
    }

    pub fn checked_title(title: &str) -> Result<String> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("the title is empty");
        }
        if title.chars().count() > MAX_TITLE_CHARS {
            anyhow::bail!("the title is longer than {MAX_TITLE_CHARS} characters");
        }
        if title.chars().any(char::is_control) {
            anyhow::bail!("the title has control characters");
        }
        Ok(title.to_string())
    }

    /// The name the web shows: the `--title`, else the first sentence of the worker's latest
    /// summary, else `title` (docs/web-client-tasks.md). Events, the ledger and a pull request
    /// keep `title`, which a worker's words never change.
    pub fn readable_title(dir: &TaskDir, record: &TaskRecord) -> Option<String> {
        if record.title.is_some() {
            return title(dir, record);
        }
        summary_sentence(dir).or_else(|| title(dir, record))
    }

    /// The first sentence of the worker's latest summary, at most 120 characters.
    fn summary_sentence(dir: &TaskDir) -> Option<String> {
        let summary = read_result(dir)
            .and_then(|file| Some(file.get("result")?.get("summary")?.as_str()?.to_string()))?;
        Some(first_sentence(&summary))
            .filter(|sentence| !sentence.is_empty())
            .map(|sentence| clip(&sentence, TITLE_CHARS))
    }

    /// A worker model named by `task new --model`: one word of at most 256 bytes, as
    /// `tasks.agent.model` allows. ref: docs/tasks.md "Config"
    pub fn checked_model(model: &str) -> Result<String> {
        if model.is_empty() {
            anyhow::bail!("the model is empty");
        }
        if model.len() > MAX_MODEL_BYTES {
            anyhow::bail!("the model is longer than {MAX_MODEL_BYTES} bytes");
        }
        if model.chars().any(|c| c.is_whitespace() || c.is_control()) {
            anyhow::bail!("the model must be one word");
        }
        // ^ It becomes the value of claude's `--model`; a leading dash would read as an option.
        if model.starts_with('-') {
            anyhow::bail!("the model must not start with '-'");
        }
        Ok(model.to_string())
    }

    /// The task's title: its `--title`, else the first line of its prompt (at most 120 characters),
    /// shown without a leading `Owner <words>:`, which is how the lead's prompts open. Only the
    /// shown title changes; the record and the prompt keep what was written. ref: docs/tasks.md "Store"
    pub fn title(dir: &TaskDir, record: &TaskRecord) -> Option<String> {
        if let Some(title) = &record.title {
            return Some(match owner_lead(title) {
                Some((_, rest)) if !rest.is_empty() => rest.to_string(),
                _ => title.clone(),
            });
        }
        dir.prompt().ok().flatten().map(|prompt| {
            let mut lines = prompt
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty());
            let first = lines.next().unwrap_or_default();
            let line = match owner_lead(first) {
                Some((_, rest)) if !rest.is_empty() => rest,
                // ^ A bare `Owner report (what it is about):` names its subject in the brackets.
                Some((lead, _)) => bracketed(lead).or_else(|| lines.next()).unwrap_or(first),
                None => first,
            };
            line.chars().take(TITLE_CHARS).collect()
        })
    }

    /// The first sentence of the first line of `text`: up to a `.`, `!` or `?` followed by a
    /// space or the end ("Did x. Then y" → "Did x."): a title.
    fn first_sentence(text: &str) -> String {
        let line = text.trim().lines().next().unwrap_or_default().trim();
        let end = line.char_indices().find(|&(index, mark)| {
            matches!(mark, '.' | '!' | '?')
                && line[index + mark.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        });
        end.map_or(line, |(index, mark)| &line[..index + mark.len_utf8()])
            .to_string()
    }

    /// The longest lead-in before the colon, as in `Owner report (UX failures in how a task asks):`.
    const OWNER_LEAD_CHARS: usize = 80;

    /// A line opening `Owner <words>:` as its words and the text after the colon (maybe empty);
    /// `None` for anything else, such as `Owner: Alice's tool`. A colon inside brackets, or one
    /// without a space after it (`http://`), is part of the words.
    fn owner_lead(line: &str) -> Option<(&str, &str)> {
        let rest = line.strip_prefix("Owner ")?;
        let mut depth = 0i32;
        let colon = rest.char_indices().find_map(|(at, char)| {
            match char {
                '(' => depth += 1,
                ')' => depth -= 1,
                ':' if depth <= 0
                    && rest[at + 1..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace) =>
                {
                    return Some(at)
                }
                _ => {}
            }
            None
        })?;
        let lead = rest[..colon].trim();
        if !lead.starts_with(char::is_alphanumeric) || lead.chars().count() > OWNER_LEAD_CHARS {
            return None;
        }
        Some((lead, rest[colon + 1..].trim()))
    }

    /// `report (UX failures)` → `UX failures`.
    fn bracketed(lead: &str) -> Option<&str> {
        let inner = lead[lead.find('(')? + 1..].strip_suffix(')')?.trim();
        (!inner.is_empty()).then_some(inner)
    }

    /// The agent a task runs on now: its adapter and the model of its current step
    /// (`turn_model`). ref: docs/tasks.md "Agents"
    pub fn task_agent(record: &TaskRecord, settings: &TaskConfig) -> Agent {
        Agent {
            adapter: record.adapter.clone(),
            model: turn_model(record, settings).to_string(),
            effort: record.effort.clone(),
        }
    }

    /// An agent: the adapter, the model and the effort it runs on.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Agent {
        pub adapter: String,
        pub model: String,
        pub effort: String,
    }

    /// The agent the lead's turns run on: `chats::runs_on`. ref: docs/tasks.md "Agents"
    pub fn chat_agent(dir: &store::ChatDir, settings: &TaskConfig) -> Agent {
        let runs = super::chats::runs_on(dir, settings);
        Agent {
            adapter: runs.adapter,
            model: runs.model,
            effort: settings.chats_effort.clone(),
        }
    }

    /// The agent a project's chats run on unless they name their own: the lead's, as the
    /// New chat form's Default.
    pub fn default_agent(settings: &TaskConfig) -> Agent {
        Agent {
            adapter: settings.chats_adapter.clone(),
            model: settings.chats_model.clone(),
            effort: settings.chats_effort.clone(),
        }
    }

    /// An `agent` field in few words: `sonnet high`, `pi/qwen high`. The web client writes the
    /// same (`agentWords` in `web/task-words.js`).
    pub fn agent_label(agent: &Value) -> Option<String> {
        let model = agent["model"].as_str().filter(|model| !model.is_empty())?;
        let adapter = agent["adapter"].as_str().unwrap_or_default();
        let label = match adapter {
            "claude" => model.to_string(),
            _ => format!("{adapter}/{model}"),
        };
        Some(
            match agent["effort"].as_str().filter(|effort| !effort.is_empty()) {
                Some(effort) => format!("{label} {effort}"),
                None => label,
            },
        )
    }

    /// The owner's actions on a task that its state allows; the web's buttons and the TUI's keys
    /// read this and no client makes its own rule. The host still decides; this only picks what
    /// is offered. `status_kind` is the status's `kind`.
    /// - `land`: a ready task with no pending approval of its own.
    /// - `hand`, `handback`: take a build over in its working copy and give it back
    ///   (docs/tasks.md "By hand").
    /// - `answer`: the owner talks to the lead: a wait for the owner or a failure.
    ///
    /// Hold stays a command for the lead: the owner's message to the worker goes
    /// through the lead (docs/web-client-tasks.md "Task in its topic").
    pub fn owner_actions(
        state: TaskState,
        waiting: Option<WaitOn>,
        status_kind: Option<&str>,
    ) -> Vec<&'static str> {
        let mut actions = Vec::new();
        if (matches!(waiting, Some(WaitOn::Owner)) && status_kind != Some("after"))
            || state == TaskState::Failed
        {
            actions.push("answer");
        }
        match (state, waiting) {
            (TaskState::Waiting, Some(WaitOn::Hand)) => actions.push("handback"),
            (TaskState::Ready, _) => {
                // ^ A pending approval of this task is the owner's deed to decide: no second
                // button for the same land beside Approve.
                if status_kind != Some("approval") {
                    // ^ A ready task that changed nothing ends with a plain close.
                    actions.push(match status_kind {
                        Some("unchanged") => "close",
                        _ => "land",
                    });
                }
                actions.push("hand");
            }
            (TaskState::Working | TaskState::Waiting | TaskState::Failed, _) => {
                actions.push("hand")
            }
            (TaskState::Checking | TaskState::Landed | TaskState::Closed, _) => {}
        }
        actions
    }

    /// The `wsx task` argv that runs owner action `action` on task `task`, for the actions that run
    /// as a command (`hand`, `handback`); the web and the TUI both use it.
    pub fn action_argv(action: &str, task: u64) -> Vec<String> {
        let mut argv = vec!["task".to_string(), action.to_string(), task.to_string()];
        if action == "handback" {
            argv[1] = "hand".into();
            argv.push("--back".into());
        }
        argv
    }

    pub fn task_summary(dir: &TaskDir, record: &TaskRecord) -> TaskSummary {
        TaskSummary {
            id: record.id,
            state: record.state,
            title: title(dir, record),
            branch: record.branch.clone(),
            revision: record.revision,
            parent: record.parent,
            updated_unix_ms: record.updated_unix_ms,
        }
    }

    /// A task in few fields: what every list and a task's own page start from.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct TaskSummary {
        pub id: u32,
        pub state: TaskState,
        pub title: Option<String>,
        pub branch: String,
        pub revision: u32,
        pub parent: Option<u32>,
        pub updated_unix_ms: u64,
    }

    /// Every task of a project with its record, or the error that hid it. A task whose folder
    /// is removed while the list is read is left out.
    pub fn project_tasks(project_id: &str) -> Result<Vec<(TaskDir, Result<TaskRecord>)>> {
        let root = store::project_dir(project_id)?;
        let mut tasks = Vec::new();
        for id in store::task_numbers(project_id)? {
            let dir = match TaskDir::open(project_id, id) {
                Ok(dir) => dir,
                Err(_) if !root.join(id.to_string()).exists() => continue,
                Err(error) => return Err(error),
            };
            let record = dir.read_record();
            if record.is_err() && !dir.path.exists() {
                continue;
            }
            tasks.push((dir, record));
        }
        Ok(tasks)
    }

    /// The tasks that name `parent` with `task new --into`, in number order.
    /// ref: docs/tasks.md "Parent tasks"
    pub fn children(project_id: &str, parent: u32) -> Result<Vec<(TaskDir, TaskRecord)>> {
        Ok(project_tasks(project_id)?
            .into_iter()
            .filter_map(|(dir, record)| record.ok().map(|record| (dir, record)))
            .filter(|(_, record)| record.parent == Some(parent))
            .collect())
    }

    /// Where a task stands among the others and where it goes, the one read every view shows:
    /// `held` (the reason), `after` (`{task, because}`), `parent`, `into` (while open, the branch it
    /// lands into: the default branch or `#<parent>`), `step` (`{name, at, of}` while it works on a
    /// workflow step), `place` (`chains::Place`: root, under, depth, holds, band, sibling; the
    /// order of every list) and `phrase`, the row's few words that the status label (`status`) does
    /// not say already: "build 2/3 · frees #482", "after #453", "held: deploy freeze",
    /// "2/4 landed, 1 working", "queued 12 min". Empty for a finished task.
    /// `records` are the project's tasks. ref: docs/tasks.md "Where a task goes"
    pub fn flow(
        record: &TaskRecord,
        records: &[&TaskRecord],
        status: &super::status::Status,
        chains: &Chains,
    ) -> Flow {
        let place = chains.place(record.id);
        let open = record.state.is_open();
        let children: Vec<&TaskRecord> = records
            .iter()
            .copied()
            .filter(|other| other.parent == Some(record.id))
            .collect();
        let into = open.then(|| {
            record.parent.map_or_else(
                || record.default_branch.clone(),
                |parent| format!("#{parent}"),
            )
        });
        let hold = record.hold.as_deref().filter(|_| open);
        let after = record.after.as_ref().filter(|_| open);
        let step = record
            .steps
            .get(record.step as usize)
            .filter(|_| record.state == TaskState::Working);
        let mut phrase: Vec<String> = Vec::new();
        if let Some(hold) = hold {
            let reason = clip(hold.trim_end_matches('.'), FLOW_REASON_CHARS);
            // ^ The label "Held" says the word already.
            phrase.push(match status.kind {
                "held" => reason,
                _ => format!("held: {reason}"),
            });
        }
        if let Some(after) = after {
            // ^ The label "Waiting for #m to land" names the task; the reason is what the row adds.
            phrase.push(match status.kind {
                "after" => super::status::kind_words(after.because).to_string(),
                _ => format!("after #{}", after.task),
            });
        }
        // ^ How long its checks have waited in the queue (`Holder::Queue`); the label names the queue.
        if let Some(on) = status
            .waits_on
            .filter(|on| on.kind == super::status::Holder::Queue)
        {
            phrase.push(format!(
                "queued {}",
                super::status::span(super::now_unix_ms().saturating_sub(on.since_unix_ms))
            ));
        }
        // ^ A working task's label already names its step (`status::working`): said once.
        if let Some(step) = step.filter(|_| record.state != TaskState::Working) {
            phrase.push(format!(
                "{} {}/{}",
                step.name,
                record.step + 1,
                record.steps.len()
            ));
        }
        // ^ What lands when this does: the tasks that wait for it, and how many more behind them.
        if open && !status.waited_by.is_empty() {
            let direct = status.waited_by.len() as u32;
            let mut frees = match direct {
                1..=2 => format!(
                    "frees {}",
                    task_list_plain(status.waited_by.iter().map(|w| w.task))
                ),
                _ => format!("frees {direct} tasks"),
            };
            if let Some(later) = place
                .map(|place| place.holds)
                .filter(|holds| *holds > direct)
            {
                frees.push_str(&format!(" +{} later", later - direct));
            }
            phrase.push(frees);
        }
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for child in children
            .iter()
            .filter(|child| open && child.state.is_open())
        {
            let word = child.state.as_str();
            match counts.iter_mut().find(|(state, _)| *state == word) {
                Some((_, count)) => *count += 1,
                None => counts.push((word, 1)),
            }
        }
        if open && !children.is_empty() {
            let total = children
                .iter()
                .filter(|child| child.state != TaskState::Closed)
                .count();
            let landed = children
                .iter()
                .filter(|child| child.state == TaskState::Landed)
                .count();
            let mut words = vec![format!("{landed}/{total} landed")];
            words.extend(
                counts
                    .iter()
                    .map(|(state, count)| format!("{count} {state}")),
            );
            phrase.push(words.join(", "));
        }
        // ^ A child says which of its parent's parts it is; the parent's number is the branch it lands into.
        match (place.and_then(|place| place.sibling), into.as_ref()) {
            (Some(sibling), Some(into)) => {
                phrase.push(format!("step {}/{} of {into}", sibling.at, sibling.of))
            }
            (None, Some(into))
                if record.parent.is_some()
                    || matches!(record.state, TaskState::Working | TaskState::Checking) =>
            {
                phrase.push(format!("into {into}"))
            }
            _ => {}
        }
        Flow {
            held: hold.map(str::to_owned),
            after: after.map(|after| FlowAfter {
                task: after.task,
                because: super::status::kind_words(after.because),
            }),
            parent: record.parent,
            into,
            step: step.map(|step| FlowStep {
                name: step.name.clone(),
                at: record.step + 1,
                of: record.steps.len(),
            }),
            place: place.copied(),
            // ^ Who it waits on (`status::waits_on`): clients group and word by it, never derive it.
            waits_on: status.waits_on,
            phrase: phrase.join(" · "),
        }
    }

    /// Where a task stands among the others and where it goes (`flow`).
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Flow {
        pub held: Option<String>,
        pub after: Option<FlowAfter>,
        pub parent: Option<u32>,
        pub into: Option<String>,
        pub step: Option<FlowStep>,
        pub place: Option<super::chains::Place>,
        pub waits_on: Option<super::status::WaitsOn>,
        pub phrase: String,
    }

    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct FlowAfter {
        pub task: u32,
        pub because: &'static str,
    }

    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct FlowStep {
        pub name: String,
        pub at: u32,
        pub of: usize,
    }

    /// Refuse to `act` on a task while it has open children, naming them.
    pub fn refuse_open_children(project_id: &str, parent: u32, act: &str) -> Result<()> {
        let open: Vec<u32> = children(project_id, parent)?
            .into_iter()
            .filter(|(_, record)| record.state.is_open())
            .map(|(_, record)| record.id)
            .collect();
        if !open.is_empty() {
            anyhow::bail!(
                "task t{parent} has open child tasks {}; land or close them before you {act} it",
                task_list(open)
            );
        }
        Ok(())
    }

    /// `#a #b`: task numbers in a row's few words.
    fn task_list_plain(ids: impl IntoIterator<Item = u32>) -> String {
        ids.into_iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// `#a, #b` for an error or a chat line that names tasks. At most `TASK_LIST_SHOWN` numbers show:
    /// a longer list reads `#a, #b, #c … #y, #z (297 tasks)`, so a release that lands hundreds of
    /// tasks is one short line.
    pub fn task_list(ids: impl IntoIterator<Item = u32>) -> String {
        const TASK_LIST_SHOWN: usize = 6;
        let named: Vec<String> = ids.into_iter().map(|id| format!("#{id}")).collect();
        if named.len() <= TASK_LIST_SHOWN {
            return named.join(", ");
        }
        format!(
            "{} … {} ({} tasks)",
            named[..3].join(", "),
            named[named.len() - 2..].join(", "),
            named.len()
        )
    }

    /// The other open tasks whose paths meet this task's. A task's paths are the ones its
    /// revisions changed plus its declared `files` globs; `declared` marks a meeting found only
    /// through a glob. Changed paths are capped per record, so `complete` is false when either
    /// side kept fewer paths than it changed. ref: docs/tasks.md "Store"
    pub fn overlaps(record: &TaskRecord, others: &[&TaskRecord], with_paths: bool) -> Vec<Overlap> {
        let mine: std::collections::HashSet<&str> =
            record.paths.iter().map(String::as_str).collect();
        let rows: Vec<Overlap> = others
            .iter()
            // ^ A parent and its children always share paths: not an overlap.
            .filter(|other| {
                other.id != record.id
                    && other.state.is_open()
                    && record.parent != Some(other.id)
                    && other.parent != Some(record.id)
            })
            .filter_map(|other| {
                let mut common: Vec<&str> = other
                    .paths
                    .iter()
                    .map(String::as_str)
                    .filter(|path| mine.contains(path))
                    .collect();
                let declared = common.is_empty();
                if declared {
                    common = declared_meetings(&record.files, &record.paths, other);
                }
                if common.is_empty() {
                    return None;
                }
                let complete = record.paths.len() as u32 == record.paths_total
                    && other.paths.len() as u32 == other.paths_total;
                Some(Overlap {
                    id: other.id,
                    count: common.len(),
                    complete,
                    declared,
                    paths: with_paths.then(|| {
                        common
                            .iter()
                            .take(OVERLAP_PATHS_SHOWN)
                            .map(|path| path.to_string())
                            .collect()
                    }),
                })
            })
            .collect();
        rows
    }

    /// An open task that meets this one's paths (`overlaps`).
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Overlap {
        pub id: u32,
        pub count: usize,
        pub complete: bool,
        /// The meeting is by declared files, not by changed paths.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub declared: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub paths: Option<Vec<String>>,
    }

    /// The globs of `files`, a task not made yet, that meet `other`'s files or changed paths, by
    /// the rule of `overlaps`. ref: docs/tasks.md "Lead"
    pub fn meetings<'a>(files: &'a [String], other: &TaskRecord) -> Vec<&'a str> {
        declared_meetings(files, &[], other)
    }

    /// The globs `files` and paths `paths` of a task that meet one of `other`'s through a
    /// declared glob.
    fn declared_meetings<'a>(
        files: &'a [String],
        paths: &'a [String],
        other: &TaskRecord,
    ) -> Vec<&'a str> {
        fn entries<'b>(
            files: &'b [String],
            paths: &'b [String],
        ) -> impl Iterator<Item = (&'b str, bool)> {
            let globs = files.iter().map(|glob| (glob.as_str(), true));
            globs.chain(paths.iter().map(|path| (path.as_str(), false)))
        }
        entries(files, paths)
            .filter(|&(mine, my_glob)| {
                entries(&other.files, &other.paths)
                    .any(|(their, their_glob)| (my_glob || their_glob) && meet(mine, their))
            })
            .map(|(mine, _)| mine)
            .collect()
    }

    /// Whether two path globs can name a common path. A literal also covers what is under it
    /// (`docs` meets `docs/tasks.md`); two wildcard globs meet when their literal heads and
    /// tails agree, which can report a meeting that no real path makes.
    pub fn meet(a: &str, b: &str) -> bool {
        const WILD: [char; 3] = ['*', '?', '['];
        let under = |path: &str, dir: &str| {
            path == dir
                || path
                    .strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        let matches = |glob: &str, path: &str| {
            let options = glob::MatchOptions {
                require_literal_separator: true,
                ..Default::default()
            };
            let head = &glob[..glob.find(WILD).unwrap_or(glob.len())];
            glob::Pattern::new(glob).is_ok_and(|pattern| {
                std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir))
                    .any(|path| pattern.matches_with(path, options))
            }) || under(head.trim_end_matches('/'), path)
        };
        match (a.contains(WILD), b.contains(WILD)) {
            (false, false) => under(a, b) || under(b, a),
            (true, false) => matches(a, b),
            (false, true) => matches(b, a),
            (true, true) => {
                let (head_a, head_b) = (&a[..a.find(WILD).unwrap()], &b[..b.find(WILD).unwrap()]);
                let (tail_a, tail_b) = (
                    &a[a.rfind(WILD).unwrap() + 1..],
                    &b[b.rfind(WILD).unwrap() + 1..],
                );
                (head_a.starts_with(head_b) || head_b.starts_with(head_a))
                    && (tail_a.ends_with(tail_b) || tail_b.ends_with(tail_a))
            }
        }
    }

    /// The model a turn of `record` runs on. The plan turn (a task with no steps, or the step named
    /// `plan`) runs on the model the task was asked for (`record.model`). A later turn runs on
    /// `tasks.agent.model` when that model is one of `tasks.agent.planOnlyModels`; the setting
    /// belongs to its adapter, so another adapter's task keeps its own model.
    pub fn turn_model<'a>(record: &'a TaskRecord, settings: &'a TaskConfig) -> &'a str {
        let plan_turn = record
            .steps
            .get(record.step as usize)
            .is_none_or(|step| step.name == "plan");
        let moves = !plan_turn
            && record.adapter == settings.adapter
            && settings
                .plan_only_models
                .iter()
                .any(|name| is_model(&record.model, name));
        match moves {
            true => &settings.model,
            false => &record.model,
        }
    }

    /// Whether `model` is `name`, as an alias (`fable`) or an id (`claude-fable-5-2`, `fable-5`),
    /// whatever the case.
    pub fn is_model(model: &str, name: &str) -> bool {
        let model = model.to_ascii_lowercase();
        let model = model.strip_prefix("claude-").unwrap_or(&model);
        let name = name.to_ascii_lowercase();
        model
            .strip_prefix(&name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    }
}

#[allow(dead_code)]
pub mod chat_host {
    //! The project lead's conversation and state: `tasks/chats/<name>/`, the chat's own folder (the main chat's too).
    //! ref: docs/tasks.md "Chat host"
    //!
    //! The chat host is the only writer of these files; `wsx chat read` reads the log.

    use super::status::answered_after_stop;
    use super::store::TaskDir;
    use super::{TaskRecord, TaskState, TurnUsage};
    use crate::pictures::{self, Part};
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;

    /// How urgent a post of `wsx task post` is, besides the default info (no level).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ThreadLevel"))]
    #[serde(rename_all = "lowercase")]
    pub enum Level {
        Warn,
        Bad,
    }

    impl Level {
        /// The word the chat shows.
        pub fn word(self) -> &'static str {
            match self {
                Self::Warn => "warn",
                Self::Bad => "bad",
            }
        }
    }

    /// The other side of a peer message: a chat. Its key is `chat:<name>`, as `owed`, `sent{to}` and
    /// a row's peer carry it; a row of before chats shared a store carries a chat's project name
    /// instead, read as the name of that project's chat. ref: docs/tasks.md "Chats"
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub enum Party {
        Chat(String),
    }

    impl Party {
        pub fn key(&self) -> String {
            format!("chat:{}", self.name())
        }

        pub fn name(&self) -> &str {
            match self {
                Self::Chat(name) => name,
            }
        }

        pub fn from_key(key: &str) -> Self {
            Self::Chat(key.strip_prefix("chat:").unwrap_or(key).into())
        }

        /// The name that heads the party's author on the wire: `chat:<n>`; an answer to a message
        /// this side sent is `chat-reply:<n>`.
        pub fn label(&self, reply: bool) -> String {
            format!("chat{}:{}", if reply { "-reply" } else { "" }, self.name())
        }
    }

    /// Who wrote a message the lead receives: `owner`, `events`, a peer or `recap` (wsx's own request). A peer is a
    /// chat (`chat:<name>`; `manager:<project>` of before is read the same); `-reply` after the
    /// word marks the answer to a message this side sent.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(into = "String", try_from = "String")]
    pub enum Author {
        Owner,
        /// Written by wsx from task state changes and approval decisions.
        Events,
        /// wsx asks the lead something itself: the answer it only thought.
        Recap,
        Peer {
            from: Party,
            reply: bool,
        },
    }

    impl From<Author> for String {
        fn from(author: Author) -> Self {
            match author {
                Author::Owner => "owner".into(),
                Author::Events => "events".into(),
                Author::Recap => "recap".into(),
                Author::Peer { from, reply } => from.label(reply),
            }
        }
    }

    impl TryFrom<String> for Author {
        type Error = String;

        fn try_from(text: String) -> Result<Self, String> {
            match text.as_str() {
                "owner" => return Ok(Self::Owner),
                "events" => return Ok(Self::Events),
                "recap" => return Ok(Self::Recap),
                _ => {}
            }
            let peer = [
                ("manager:", false),
                ("manager-reply:", true),
                ("chat:", false),
                ("chat-reply:", true),
            ]
            .into_iter()
            .find_map(|(prefix, reply)| {
                let name = text.strip_prefix(prefix)?;
                Some((name.to_string(), reply))
            });
            match peer {
                Some((name, reply)) if !name.is_empty() => Ok(Self::Peer {
                    from: Party::Chat(name),
                    reply,
                }),
                Some(_) => Err(format!("{text} names no sender")),
                None => Err(format!("unknown author {text}")),
            }
        }
    }

    /// One line of a chat's `log.jsonl`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum ChatEvent {
        Message {
            id: u64,
            from: Author,
            text: String,
            /// An events message's lines as the chat shows them, one per event, written where each
            /// event is made; none for an owner's or a peer's message (docs/tasks.md "Chat host").
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            short: Vec<Short>,
            /// What the words answer: the owner's Reply or a task's ask row.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            quote: Option<Quote>,
            /// The owner messages another chat's answer comes back for (`asked_for_owner`): the
            /// reply that passes it on answers them. Written with the answer; empty on any other
            /// message.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            for_owner: Vec<u64>,
            /// The thread the owner wrote the message in; none for the main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            thread: Option<Thread>,
        },
        /// These messages went to the agent in one turn.
        Delivered { ids: Vec<u64> },
        /// One entry of a lead's turn: the words about one answered message, in that message's
        /// place (`compose::compose_reply`). A turn's entries are appended together.
        Reply {
            id: u64,
            /// The messages these words answer; each id of the turn is in one entry's.
            answers: Vec<u64>,
            text: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            usage: Option<TurnUsage>,
            /// Written quiet: a host post such as `Skipped: <check>`, drawn as a muted line, or a
            /// reply that says nothing, drawn not at all. Never decided by length.
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            quiet: bool,
            /// The reply asks the owner (`asks_owner`); such a reply is never quiet. The chat tags it
            /// until it is answered (`chat::open_asks`, docs/tasks.md "Chat host").
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            asks: bool,
            /// A stand-in (an organizer entry) wrote this while the lead's agent could not: the agent's name.
            /// The lead's agent still answers `to` itself and is told of this reply
            /// (docs/tasks.md "Agents").
            #[serde(default, skip_serializing_if = "Option::is_none")]
            provisional: Option<String>,
            /// A post of `wsx task post --level warn|bad`: the chat shows the level and the web
            /// pushes it at once. Info is none. ref: docs/tasks.md "Routines"
            #[serde(default, skip_serializing_if = "Option::is_none")]
            level: Option<Level>,
            /// wsx posted this with no agent turn (`wsx task post`, the digest, the session news):
            /// the chat sets it off in the secondary color (docs/tasks.md "Routines").
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            post: bool,
            /// What these words quote, when the chat shows it.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            quote: Option<Quote>,
            /// The thread these words are in; none for the main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            thread: Option<Thread>,
            /// No words of its own: its `answers` were answered in entry `see`, in another place.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            see: Option<u64>,
            /// The thread these words are about, said outside it (`LINK_REF`): the chat draws a
            /// card that opens it.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            about: Option<Thread>,
        },
        /// This lead's message to another project's lead (`say --from-chat`).
        Sent {
            to: String,
            text: String,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            reply: bool,
        },
        /// A command or other step of the agent, in short form; `said` when it is a line the agent
        /// wrote (a progress line or its last words), not a tool step. ref: docs/tasks.md "Chat host"
        Agent {
            text: String,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            said: bool,
        },
        /// A ping turn kept the prompt cache warm while a task works: no reply, not in the chat.
        /// ref: docs/tasks.md "Chat host"
        Ping {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            usage: Option<TurnUsage>,
        },
        /// The context passed `rotateTokens`, or the launch changed (`reason`): the next turn
        /// starts a fresh conversation.
        Rotated {
            tokens: u64,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<String>,
        },
        /// The usage limit paused the lead (`until`: the time it resumes, "00:10", and nothing else) or lifted.
        /// Written by wsx; the chat shows it as a status line. ref: docs/web-client-tasks.md
        Limit {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            until: Option<String>,
            /// The agent that is limited (or back), as its adapter names it: the chat says "Claude".
            #[serde(default, skip_serializing_if = "Option::is_none")]
            agent: Option<String>,
            /// A stand-in answers meanwhile (the limit line says so).
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            stand_in: bool,
            /// Why no stand-in answers, said once in the log's note; the headline and the line over the composer stay short.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            why: Option<String>,
        },
        /// The agent process ended outside a reply.
        Stopped { reason: String },
        /// The owner dismissed the question of reply `id` (`wsx chat dismiss`): it asks no more.
        /// No turn reads it. ref: docs/tasks.md "Chat host"
        Answered {
            id: u64,
            /// The owner dismissed it (`chat::dismiss`): its thread keeps a line.
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            dismissed: bool,
        },
        /// The owner read the thread whose root row has the key `key` (`wsx chat read-thread`). No turn
        /// reads it; it is no row (`thread::mark_unread`).
        ThreadRead { key: String },
        /// The lead moved the messages and replies `ids` to the place `to` (none: the main chat) on
        /// the owner's message `said` (`wsx chat move`). The log is never rewritten: every reader
        /// of the log has it applied (`apply_moves`). No turn reads it; it is no row.
        Moved {
            ids: Vec<u64>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            to: Option<Thread>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            said: Option<u64>,
        },
        /// This chat forked the owner's message `message` into the new chat `to` (the owner's
        /// `/new`): that chat starts on it. No turn reads it. ref: docs/tasks.md "Lead"
        Forked { to: String, message: u64 },
        /// This chat was forked from chat `from`: the owner's message `message` there is its first
        /// message. No turn reads it.
        ForkedFrom { from: String, message: u64 },
        /// The owner closed the chat `to`, forked from this one, before it owned a task: the fork is
        /// undone, and nothing was handed back. No turn reads it.
        ForkUndone { to: String },
        /// A private chat's copy of the project ended: its changed files went into the project, or
        /// the owner dropped them (`private_copy`).
        CopyEnded { applied: bool, files: u32 },
        /// A deploy or release of the project ended (`wsx project deploy`): `ok`, and the landed tasks
        /// it put live (`DeployRecord::live`). The chat shows one note. No turn reads it.
        DeployEnded {
            release: bool,
            ok: bool,
            #[serde(default)]
            commit: String,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            live: Vec<u32>,
            /// `DeployRecord::since`, the start of what the note opens onto.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            since: Option<String>,
            /// `DeployRecord::unix_ms`, which finds the record (its output when it failed).
            #[serde(default, skip_serializing_if = "is_zero")]
            at: u64,
        },
        /// The router could not fork the owner's message `message` into chat `to`; the owner says it
        /// again.
        MoveFailed {
            to: String,
            message: u64,
            reason: String,
        },
        /// Logged before the owner's message `message` that the router sends on to chat `to` (a
        /// fork's new name or an open chat): this chat takes no turn on it, also after a restart.
        Routed { message: u64, to: String },
    }

    /// One event as the chat shows it, written where the event is made: `#3 done`,
    /// `Approved land #5`. `task`: its leading task, which the web shows as a chip.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Short {
        pub text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub task: Option<u32>,
        /// Whether the event needs the lead's judgment now: false for a landing, a close, a wait
        /// that ends by itself, a stop someone asked for and an automatic deploy that worked. Those
        /// go along with the lead's next turn and cost none. ref: docs/tasks.md "Chat host"
        #[serde(default = "wakes_default", skip_serializing_if = "is_wakes")]
        pub wakes: bool,
        /// A task's new state in the words of `task::status` (`landed`, `ready`, `failed`): the
        /// chats draw it as a status chip. None for an event that is no state change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub state: Option<String>,
        /// The checks of a task event: how many passed, of how many (`3 of 4`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub checks: Option<[u32; 2]>,
        /// A look (`Look`): the names of the task's kept pictures (`pictures::save`). The line is the
        /// worker's own words. ref: docs/tasks.md "Looks"
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub pictures: Vec<String>,
        /// A look's words and pictures in the order the owner reads them, fixed when the look is
        /// written (`pictures::parts`). Empty for a look written before parts: its `text` then its
        /// `pictures`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub parts: Vec<Part>,
    }

    fn wakes_default() -> bool {
        true
    }

    fn is_wakes(wakes: &bool) -> bool {
        *wakes
    }

    impl Short {
        /// A line's first clause, before `; `: the short form of an event with no words of its own
        /// (a deploy, a routine, a session) and of a line logged before `short`.
        pub fn plain(line: &str) -> Self {
            Self {
                text: line.split("; ").next().unwrap_or(line).trim().to_string(),
                ..Self::event("", true)
            }
        }

        /// An event with words of its own and no task.
        pub fn event(text: impl Into<String>, wakes: bool) -> Self {
            Self {
                text: text.into(),
                task: None,
                wakes,
                state: None,
                checks: None,
                pictures: Vec::new(),
                parts: Vec::new(),
            }
        }

        /// A task's look: the worker's words and its kept pictures in order (`pictures::parts`),
        /// which wake no chat.
        pub fn look(task: u32, parts: Vec<Part>) -> Self {
            Self {
                task: Some(task),
                parts: parts.clone(),
                pictures: pictures::names(&parts),
                ..Self::event(pictures::words(&parts), false)
            }
        }

        /// The task's state after this event, and its checks when it ran any.
        pub fn with_state(mut self, state: &str, checks: Option<[u32; 2]>) -> Self {
            self.state = Some(state.to_string());
            self.checks = checks;
            self
        }

        /// The event starts no turn of its own.
        pub fn quiet(mut self) -> Self {
            self.wakes = false;
            self
        }

        /// Whether a message of events starts a turn: one of its lines does, or `short` says
        /// nothing (a message logged before `short`).
        pub fn any_wakes(short: &[Self]) -> bool {
            short.is_empty() || short.iter().any(|short| short.wakes)
        }

        /// A task's event: `#<task> <words>`. It wakes no chat: code acts on a task's own events
        /// (its host, its review job) and the owner hears of what needs them. The one exception is
        /// set by the caller: a worker that stopped on a need wakes the chat that owns the task
        /// (`status::wakes_its_chat`). ref: docs/tasks.md "Chat host"
        pub fn task(task: u32, words: &str) -> Self {
            Self {
                task: Some(task),
                ..Self::event(format!("#{task} {words}"), false)
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ChatEntry {
        pub unix_ms: u64,
        #[serde(flatten)]
        pub event: ChatEvent,
    }

    /// The longest line that is a progress line, as long as the web's first sentence
    /// (`firstSentence` in lib.js). A progress line is logged whole (`ChatEvent::Agent`).
    pub const LINE_CHARS: usize = 200;

    /// Whether a text block of a turn, with a tool call after it, is progress and no part of the
    /// reply: one line of at most 200 characters that holds no marker line. Anything longer or in
    /// several lines is an answer, even before a tool call. The block stays in the log as an `Agent`
    /// line. ref: docs/tasks.md "Reply text"
    pub fn progress_line(text: &str) -> bool {
        let text = text.trim();
        !text.contains('\n')
            && text.chars().count() <= LINE_CHARS
            && !text.contains(QUOTE_REF)
            && !text.contains(TASK_REF)
            && text != MAIN_REF
    }

    /// Whether a reply says nothing to the owner: `-` (nothing changed) or no text. Such a reply is
    /// written quiet and no chat shows it (docs/tasks.md "Chat host").
    pub fn says_nothing(text: &str) -> bool {
        matches!(text.trim(), "" | "-")
    }

    /// Whether a reply asks the owner: its last line ends with a question mark (a table row does
    /// not).
    pub fn asks_owner(text: &str) -> bool {
        let last = text.trim_end().lines().last().unwrap_or_default().trim();
        !last.starts_with('|')
            && last
                .trim_end_matches(['*', '_', '`', ')', '"', '\''])
                .ends_with(['?', '？'])
    }

    /// The longest line a quote draws, its ellipsis included.
    const QUOTE_CHARS: usize = 120;
    /// The lead's marker line ahead of its words about one message (`compose::compose_reply`).
    pub const QUOTE_REF: &str = "> message ";
    /// The lead's marker line ahead of its words about one task, in a turn of only events.
    pub const TASK_REF: &str = "> task ";
    /// The lead's marker line that ends a `> task <n>` or `> message <id>` part: the words after it
    /// are in the main chat.
    pub const MAIN_REF: &str = "> main";
    /// The lead's line under its words about a thread they are not in: `> link task <n>`, or
    /// `> link message <id>` of a message of that thread. The words stay where they are.
    pub const LINK_REF: &str = "> link ";

    /// The first line of an entry's words, cut to 120 characters: the line a quote of it draws, and
    /// the only cut of it (the web reads `quote` of a chat row).
    pub fn first_line(text: &str) -> String {
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        super::view::clip(line, QUOTE_CHARS)
    }

    /// Where an entry is: the root of its thread, stored as the root row's key (`message-5`,
    /// `reply-7`). None is the main chat. A task is never a thread: it is data inside the thread of
    /// its topic (`TaskRecord::topic`). This field is the one owner of thread
    /// membership; a root's own entry is not in its thread. ref: docs/design/chat-places.md
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(into = "String", try_from = "String")]
    pub enum Thread {
        Message(u64),
        Reply(u64),
    }

    impl std::fmt::Display for Thread {
        fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Message(id) => write!(out, "message-{id}"),
                Self::Reply(id) => write!(out, "reply-{id}"),
            }
        }
    }

    impl std::str::FromStr for Thread {
        type Err = String;

        fn from_str(key: &str) -> Result<Self, String> {
            let thread = match key.split_once('-') {
                Some(("message", id)) => id.parse().ok().map(Self::Message),
                Some(("reply", id)) => id.parse().ok().map(Self::Reply),
                _ => None,
            };
            thread.ok_or_else(|| format!("{key} is no thread"))
        }
    }

    impl From<Thread> for String {
        fn from(thread: Thread) -> Self {
            thread.to_string()
        }
    }

    impl TryFrom<String> for Thread {
        type Error = String;

        fn try_from(key: String) -> Result<Self, String> {
            key.parse()
        }
    }

    /// What an entry quotes: a reference, never words. The line a chat shows is drawn from the
    /// referent when it is read.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(untagged)]
    pub enum Quote {
        /// A message or reply of this chat, by its id.
        Entry(u64),
        /// A To check item, by its `c<n>`: only a log from before looks holds one; none is written.
        Check { check: String },
        /// A task's ask row, with the line it showed then: the row is no entry and its words change
        /// with the task. Nothing is matched against the line.
        Task { task: u32, line: String },
    }

    /// Put each message and reply a `Moved` of `log` names in its new place; the later move wins.
    /// Called once, where a log is read, so `ChatEntry::thread` stays the one owner of where an
    /// entry is. A move is written after the entries it names, so a window that ends the log holds
    /// both. ref: docs/design/chat-places.md
    pub fn apply_moves(log: &mut [ChatEntry]) {
        let moves: Vec<(Vec<u64>, Option<Thread>)> = log
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Moved { ids, to, .. } => Some((ids.clone(), *to)),
                _ => None,
            })
            .collect();
        if moves.is_empty() {
            return;
        }
        for entry in log.iter_mut() {
            let Some(id) = entry.id() else { continue };
            let Some((_, to)) = moves.iter().rev().find(|(ids, _)| ids.contains(&id)) else {
                continue;
            };
            if let ChatEvent::Message { thread, .. } | ChatEvent::Reply { thread, .. } =
                &mut entry.event
            {
                *thread = *to;
            }
        }
    }

    impl ChatEntry {
        /// An entry as read from the log.
        pub(super) fn read(line: &[u8]) -> Option<Self> {
            serde_json::from_slice(line).ok()
        }

        /// What this message or reply quotes.
        pub fn quote(&self) -> Option<&Quote> {
            match &self.event {
                ChatEvent::Message { quote, .. } | ChatEvent::Reply { quote, .. } => quote.as_ref(),
                _ => None,
            }
        }

        /// The thread this message or reply is in; none for the main chat.
        pub fn thread(&self) -> Option<Thread> {
            match &self.event {
                ChatEvent::Message { thread, .. } | ChatEvent::Reply { thread, .. } => *thread,
                _ => None,
            }
        }

        /// The words of a message or reply.
        pub fn text(&self) -> Option<&str> {
            match &self.event {
                ChatEvent::Message { text, .. } | ChatEvent::Reply { text, .. } => Some(text),
                _ => None,
            }
        }

        /// The id of a message or reply, which `chat --after` counts from.
        pub fn id(&self) -> Option<u64> {
            match &self.event {
                ChatEvent::Message { id, .. } | ChatEvent::Reply { id, .. } => Some(*id),
                _ => None,
            }
        }
    }

    fn steps(log: &[ChatEntry]) -> impl Iterator<Item = (&str, bool)> {
        log.iter()
            .rev()
            .take_while(|entry| !matches!(entry.event, ChatEvent::Reply { .. }))
            .filter_map(|entry| match &entry.event {
                ChatEvent::Agent { text, said } => Some((text.as_str(), *said)),
                _ => None,
            })
    }

    /// The last line the lead wrote since its last reply: what a chat shows while it works (the
    /// typing bubble); a tool step is no line to show. ref: docs/tasks.md "Chat host"
    pub fn last_line(log: &[ChatEntry]) -> Option<&str> {
        steps(log).find_map(|(text, said)| said.then_some(text))
    }

    /// What the lead does now, for a screen with one line: its last line, else its last step.
    pub fn activity(log: &[ChatEntry]) -> Option<&str> {
        last_line(log).or_else(|| steps(log).next().map(|(text, _)| text))
    }

    /// A task as the lead last reported it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Seen {
        pub state: TaskState,
        pub revision: u32,
        /// A stopped task whose check-run ended after the stop: a news the state does not show.
        #[serde(default)]
        pub answered: bool,
    }

    impl Seen {
        pub fn of(dir: &TaskDir, record: &TaskRecord) -> Self {
            Self {
                state: record.state,
                revision: record.revision,
                answered: answered_after_stop(dir, record),
            }
        }
    }

    /// A chat's `state.json`: what the chat host must remember across a restart.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ChatState {
        /// The conversation the next turn resumes; none after a rotation.
        pub agent_session: Option<String>,
        pub next_id: u64,
        /// The digest of the instructions the conversation in `agent_session` began with.
        /// Claude keeps a conversation's first system prompt also on resume, so other
        /// instructions start a new conversation; settings, tools and model apply at every start.
        pub instructions: Option<String>,
        /// The last main-conversation context size and when the agent last answered: an idle large
        /// conversation rotates, a warm small one takes changed instructions as a message.
        /// ref: docs/tasks.md "Chat host"
        pub context_tokens: u64,
        pub last_reply_ms: u64,
        /// A rotation happened: the next fresh conversation opens with the last exchanges.
        pub handover: bool,
        /// The tasks as the last turn's ledger summary showed them; none in a fresh conversation.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub turn_seen: Option<BTreeMap<u32, Seen>>,
        /// The conversation's last `session_cost_micro_usd`, which a resumed process counts on from.
        pub session_cost_micro_usd: u64,
        /// The agent's usage limit: the messages of the turn it ended, answered once it resumes.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub limit: Option<LimitHold>,
        /// The newest owner message a stand-in has answered.
        #[serde(skip_serializing_if = "is_zero")]
        pub provisional_to: u64,
        /// The entries of the lead's newest reply that say something, with their places: the turn
        /// text names them, since a reply quotes a message by id.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub last_replies: Vec<(u64, Option<Thread>)>,
        /// A provisional reply the lead's agent has not been told of yet.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub provisional: bool,
    }

    /// What the repo service has seen and still owes (`tasks/<repo-id>/repo.json`).
    /// ref: docs/tasks.md "Chats"
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct RepoState {
        /// Task states already turned into events. Absent until the service's first start.
        pub seen: Option<BTreeMap<u32, Seen>>,
        /// Approval decisions already turned into events.
        pub decisions_seen: u64,
        /// Ends of approved runs (`Ran` lines) already turned into events. Absent: none yet.
        pub runs_seen: Option<u64>,
        /// The `unix_ms` of the newest deploy record already turned into events.
        pub deploys_seen_ms: Option<u64>,
        /// The `finished_epoch` of the newest routine run already turned into events.
        pub routines_seen: Option<i64>,
        /// The attention state (`kind:since`) of each project agent session already posted, by
        /// session id. Absent until the first start. ref: docs/tasks.md "Session news"
        pub sessions_seen: Option<BTreeMap<u64, String>>,
        /// The stall of each open task already turned into an event, by its marker: the same
        /// stall is reported once. ref: docs/tasks.md "Chat host" (Stalls)
        pub stalls: BTreeMap<u32, String>,
        /// The one pending check-in of each chat, by chat name: the service sends `why` to that
        /// chat at `at_ms`, also late after a restart. ref: docs/tasks.md "Check-in"
        pub checkins: BTreeMap<String, Checkin>,
        /// When each idle chat was last suggested for closing, by name: once a week at most.
        pub suggested_close: BTreeMap<String, u64>,
        /// The `unix_ms` of the newest process-stop record (`LogEvent::ProcessesStopped`, `CopyHeld`) of each
        /// task already turned into an event. ref: docs/tasks.md "Close"
        pub stops_seen: BTreeMap<u32, u64>,
    }

    /// A time at which the lead hears `why` as an event.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Checkin {
        pub at_ms: u64,
        pub why: String,
    }

    pub(crate) fn is_zero(value: &u64) -> bool {
        *value == 0
    }

    /// A chat turn the usage limit ended. ref: docs/tasks.md "Chat host"
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LimitHold {
        pub until_ms: u64,
        /// Limits in a row, for the backoff when no reset time is known.
        pub attempt: u32,
        pub ids: Vec<u64>,
        /// Every held message came from events, so the reply after the reset may be quiet. A hold
        /// an older host wrote has no such mark: it counts as not events-only.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub events: bool,
        /// The held turn goes to a new conversation (errors in a row rotated it), with its messages
        /// in full. ref: docs/tasks.md "Agents"
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub switched: bool,
        /// The agent's sign-in failed: the turn goes to a new agent process once the account's record
        /// lets it (a refresh outside the boundary, or `store::sign_in_retry_ms`), until one gets
        /// through. ref: docs/tasks.md "Chat host"
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub auth: bool,
        /// The failed sign-in's reason, until the owner is told: only once the account's record
        /// asks (`store::sign_in_asks_owner`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub untold: Option<String>,
        /// The hold is the account's usage limit: it ends as soon as the account's record does,
        /// also before the provider's reset time. ref: docs/tasks.md "Agents"
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub account: bool,
    }

    /// A stable digest of an agent's instructions, to tell whether a conversation began with them.
    pub fn instructions_digest(instructions: &str) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(instructions.as_bytes())[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// What the lead asked the owner to approve.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum ApprovalAction {
        Land,
        Deploy,
        Release,
        /// `close --discard`. No command asks it any more: it stays so a request an earlier wsx
        /// left waiting can still be decided; it goes once no approvals log holds such a one.
        Discard,
        /// `push`: the default branch to origin, run by the host (docs/tasks.md "Push").
        Push,
        /// `project add`: clone and register a project (docs/tasks.md "Approvals").
        Project,
        /// `run`: one command outside the boundary, in a session pane the owner can watch and type
        /// into (docs/tasks.md "Approved runs").
        Run,
    }

    /// The command of a `Run` request: run as given, no shell.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct RunSpec {
        pub argv: Vec<String>,
        pub cwd: String,
        /// Why the agent asks, shown with the command.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub why: String,
    }

    /// One line of `approvals.jsonl`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum ApprovalLine {
        Request {
            id: String,
            action: ApprovalAction,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            task: Option<u32>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            revision: Option<u32>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            commit: Option<String>,
            /// A forced push: origin's tip the request saw, which the push leases (empty: origin
            /// had no such branch).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            lease: Option<String>,
            /// A push: the landed tasks whose commits it brings to origin, and how many commits
            /// it brings (docs/tasks.md "Push").
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            tasks: Vec<u32>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            commits: Option<u32>,
            /// A project add: the folder to register, and the git URL to clone into it.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            path: Option<String>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            url: Option<String>,
            /// The owner approved it in the chat (`said`, a message of the turn that asked) and it
            /// runs once task `after` has landed: no Yes/No card. ref: docs/tasks.md "Approvals"
            #[serde(default, skip_serializing_if = "Option::is_none")]
            after: Option<u32>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            said: Option<u64>,
            /// The chat whose agent asked; none for the first chat or the owner. Its view shows
            /// the request and its host hears the decision (`chats::owner`).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            chat: Option<String>,
            /// A `Run` request's command.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            run: Option<RunSpec>,
            unix_ms: u64,
        },
        /// An approved run ended: its exit code (none: a signal ended it) and its last lines.
        Ran {
            id: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            exit: Option<i32>,
            tail: String,
            unix_ms: u64,
        },
        Decision {
            id: String,
            approved: bool,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            note: Option<String>,
            #[serde(flatten)]
            result: DecisionResult,
            /// The owner message of the lead's turn that approved it: the owner asked for
            /// the action in the chat, so no button was needed. ref: docs/tasks.md "Approvals"
            #[serde(default, skip_serializing_if = "Option::is_none")]
            owner_said: Option<u64>,
            unix_ms: u64,
        },
    }

    /// Where a decided request stands. Readers decide by this, never by the words.
    // ^ A build drops a line whose state it does not know, and the request reads as pending
    // again: a new value needs a read that older builds survive.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum DecisionState {
        Done,
        /// Under way: a run in its session, whose end is a `Ran` line, or an action the lead
        /// runs itself after the owner's message.
        Running,
        Failed,
        /// Nothing ran: refused when it was to run, or denied (`approved` false).
        NotRun,
        /// wsx settled it itself because it no longer applies.
        Dropped,
    }

    /// A decision's state, and in words what the action said or why nothing ran.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(from = "StoredResult")]
    pub struct DecisionResult {
        pub state: DecisionState,
        pub outcome: String,
    }

    const DROPPED: &str = "dropped; ";

    impl DecisionResult {
        pub fn new(state: DecisionState, outcome: impl Into<String>) -> Self {
            Self {
                state,
                outcome: outcome.into(),
            }
        }

        pub fn dropped(why: &str) -> Self {
            Self::new(DecisionState::Dropped, format!("{DROPPED}{why}"))
        }

        /// A dropped request's reason, without the words' "dropped; " lead.
        pub fn why(&self) -> &str {
            self.outcome.strip_prefix(DROPPED).unwrap_or(&self.outcome)
        }
    }

    #[derive(Deserialize)]
    struct StoredResult {
        state: Option<DecisionState>,
        outcome: String,
    }

    impl From<StoredResult> for DecisionResult {
        fn from(stored: StoredResult) -> Self {
            let StoredResult { state, outcome } = stored;
            // ^ A line written before the state was: its words say it. Read so here only.
            let state = state.unwrap_or_else(|| {
                let starts = |lead: &str| outcome.starts_with(lead);
                if starts("done") {
                    DecisionState::Done
                } else if starts("failed") {
                    DecisionState::Failed
                } else if starts("running in session ") || starts("approved by owner message ") {
                    DecisionState::Running
                } else if starts(DROPPED) {
                    DecisionState::Dropped
                } else {
                    DecisionState::NotRun
                }
            });
            Self { state, outcome }
        }
    }

    impl ApprovalLine {
        /// The chat whose agent asked: none for the first chat.
        pub fn chat(&self) -> Option<&str> {
            match self {
                Self::Request { chat, .. } => chat.as_deref(),
                Self::Decision { .. } | Self::Ran { .. } => None,
            }
        }

        pub fn id(&self) -> &str {
            match self {
                Self::Request { id, .. } | Self::Decision { id, .. } | Self::Ran { id, .. } => id,
            }
        }
    }

    /// Requests with no decision yet, oldest first. A decision settles the requests of its id
    /// before it: an id reused by an older wsx (which miscounted lines it could not read) is a
    /// new request.
    pub fn open_requests(lines: &[ApprovalLine]) -> Vec<&ApprovalLine> {
        lines
            .iter()
            .enumerate()
            .filter(|(at, line)| {
                matches!(line, ApprovalLine::Request { .. })
                    && !lines[at + 1..].iter().any(|later| {
                        matches!(later, ApprovalLine::Decision { .. }) && later.id() == line.id()
                    })
            })
            .map(|(_, line)| line)
            .collect()
    }

    fn waits(line: &ApprovalLine) -> bool {
        matches!(line, ApprovalLine::Request { after: Some(_), .. })
    }

    /// The open requests the owner decides: a Yes/No card each.
    pub fn pending_approvals(lines: &[ApprovalLine]) -> Vec<&ApprovalLine> {
        let mut open = open_requests(lines);
        open.retain(|line| !waits(line));
        open
    }

    /// The open requests the owner already approved in the chat, which run when their `after` task
    /// lands.
    pub fn waiting_approvals(lines: &[ApprovalLine]) -> Vec<&ApprovalLine> {
        let mut open = open_requests(lines);
        open.retain(|line| waits(line));
        open
    }

    /// The request a decision at `at` settles: the last one of its id before it.
    pub fn decided_request(lines: &[ApprovalLine], at: usize) -> Option<&ApprovalLine> {
        let id = lines.get(at)?.id();
        lines[..at]
            .iter()
            .rev()
            .find(|line| matches!(line, ApprovalLine::Request { .. }) && line.id() == id)
    }

    /// Whether the owner's message `id` is in the lead's running turn: a delivery since the
    /// lead's last reply holds that message from the owner. A message that arrives during the
    /// turn is delivered on its own, so every delivery since the reply counts, not only the
    /// last. ref: docs/tasks.md "Approvals"
    pub fn owner_said_in_turn(log: &[ChatEntry], id: u64) -> Result<(), String> {
        let ids = turn_ids(log).ok_or("no chat turn runs")?;
        if !ids.contains(&id) {
            return Err(format!("message {id} is not in the running turn"));
        }
        let from = log.iter().find_map(|entry| match &entry.event {
            ChatEvent::Message { id: said, from, .. } if *said == id => Some(from),
            _ => None,
        });
        match from {
            Some(Author::Owner) => Ok(()),
            Some(_) => Err(format!("message {id} is not from the owner")),
            None => Err(format!("there is no message {id}")),
        }
    }

    /// What was delivered to the lead since its last reply: none when no turn runs.
    fn turn_ids(log: &[ChatEntry]) -> Option<Vec<u64>> {
        let since_reply = log.iter().rev().take_while(|entry| match &entry.event {
            ChatEvent::Reply { .. } => false,
            ChatEvent::Stopped { reason } => reason != STOPPED_BY_OWNER,
            _ => true,
        });
        let mut delivered = since_reply
            .filter_map(|entry| match &entry.event {
                ChatEvent::Delivered { ids } => Some(ids),
                _ => None,
            })
            .peekable();
        delivered.peek()?;
        Some(delivered.flatten().copied().collect())
    }

    /// The owner's messages of the lead's running turn, oldest first: the ones it answers, which
    /// is what `task new` files a task under (`view::default_topic`). Empty when no turn runs.
    pub fn owner_messages_of_turn(log: &[ChatEntry]) -> Vec<u64> {
        let mut ids: Vec<u64> = turn_ids(log)
        .unwrap_or_default()
        .into_iter()
        .filter(|id| {
            log.iter().any(|entry| {
                matches!(&entry.event, ChatEvent::Message { id: said, from: Author::Owner, .. } if said == id)
            })
        })
        .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// The tasks the events messages of the lead's running turn name, each once: the turn answers
    /// events of these tasks, and a task it makes with no owner message is filed in their topic when
    /// they are all one task (`view::default_topic`).
    pub fn event_tasks_of_turn(log: &[ChatEntry]) -> Vec<u32> {
        let ids = turn_ids(log).unwrap_or_default();
        let mut tasks: Vec<u32> = Vec::new();
        for entry in log {
            if let ChatEvent::Message {
                id,
                from: Author::Events,
                short,
                ..
            } = &entry.event
            {
                for task in short.iter().filter_map(|line| line.task) {
                    if ids.contains(id) && !tasks.contains(&task) {
                        tasks.push(task);
                    }
                }
            }
        }
        tasks
    }

    /// The reason of the `stopped` entry that `wsx project stop` logs: it drops the running turn.
    pub const STOPPED_BY_OWNER: &str = "the owner stopped the project";

    /// The owner messages an answer of `peer` comes back for: those of the turn that sent `peer`
    /// the newest question in `log`, and those that turn's own answers from chats came back for,
    /// so a follow-up question keeps them. None for a question of a turn with only events or other
    /// chats' words. A failed turn goes on in its retry; a post is no turn. Not
    /// `owner_said_in_turn`, which grants authority from the deliveries since the last reply.
    /// ref: docs/tasks.md "Chat host"
    pub fn asked_for_owner(log: &[ChatEntry], peer: &Party) -> Vec<u64> {
        let key = peer.key();
        let Some(sent) = log.iter().rposition(
            |entry| matches!(&entry.event, ChatEvent::Sent { to, reply: false, .. } if *to == key),
        ) else {
            return Vec::new();
        };
        let (mut turn, mut posted) = (Vec::new(), Vec::new());
        for entry in log[..sent].iter().rev() {
            match &entry.event {
                ChatEvent::Delivered { ids } => {
                    turn.extend(ids.iter().filter(|id| !posted.contains(*id)))
                }
                ChatEvent::Reply {
                    post: true,
                    answers,
                    ..
                } => posted.extend(answers),
                // ^ A stand-in's reply ends no turn: the held one is still the chat's.
                ChatEvent::Reply {
                    provisional: None, ..
                } => break,
                ChatEvent::Stopped { reason } if reason == STOPPED_BY_OWNER => break,
                _ => {}
            }
        }
        let mut owners: Vec<u64> = log[..sent]
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message {
                    id,
                    from,
                    for_owner,
                    ..
                } if turn.contains(&id) => Some(match from {
                    Author::Owner => vec![*id],
                    _ => for_owner.clone(),
                }),
                _ => None,
            })
            .flatten()
            .collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    }

    /// One request on the chat host's control socket.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "action", rename_all = "snake_case")]
    pub enum ChatRequest {
        Status,
        Say {
            text: String,
            /// Another project's lead; none is the owner.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            from: Option<Author>,
            /// The chat's short form of an events message (`ChatEvent::Message::short`).
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            short: Vec<Short>,
            /// What the owner's words answer (a Reply, a task's ask row).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            quote: Option<Quote>,
            /// The thread the owner wrote them in; none for the main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            thread: Option<Thread>,
        },
        /// wsx writes to the owner with no lead turn: `event` as a delivered events message and
        /// `text` as the reply to it, with no usage. Refused while a turn runs: a reply after that
        /// turn's delivery would read as its end. ref: docs/tasks.md "Routines"
        Post {
            event: String,
            text: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            level: Option<Level>,
        },
        /// The owner stopped the project (`wsx project stop`): the running turn ends and the queued
        /// events and chats' messages are dropped; queued owner messages stay. ref: docs/tasks.md "Stop all"
        Stop,
        /// Set the one pending check-in, replacing the last; accepted also while a turn runs.
        Checkin {
            at_ms: u64,
            why: String,
            /// The chat that set it, which hears it; none is the repo's main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            chat: Option<String>,
        },
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ChatResponse {
        pub ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub id: Option<u64>,
        pub busy: bool,
        pub message: String,
        /// The wsx file the host runs, in a status answer; a host older than this field sends none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub binary: Option<super::replace::Binary>,
    }

    #[cfg(test)]
    mod owner_said_tests {
        use super::*;

        fn log(lines: &[&str]) -> Vec<ChatEntry> {
            lines
                .iter()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }

        /// A message that arrives while the lead's turn runs is delivered on its own; the
        /// message that started the turn still counts until the lead replies (wsx 7590, 7591).
        #[test]
        fn every_delivery_since_the_reply_is_the_running_turn() {
            let mut entries = log(&[
                r#"{"unix_ms":1,"kind":"message","id":10,"from":"owner","text":"pass it"}"#,
                r#"{"unix_ms":2,"kind":"delivered","ids":[10]}"#,
                r#"{"unix_ms":3,"kind":"message","id":11,"from":"owner","text":"and this?"}"#,
                r#"{"unix_ms":4,"kind":"delivered","ids":[11]}"#,
            ]);
            assert_eq!(owner_said_in_turn(&entries, 10), Ok(()));
            assert_eq!(owner_said_in_turn(&entries, 11), Ok(()));
            entries.extend(log(&[
                r#"{"unix_ms":5,"kind":"reply","id":12,"answers":[10,11],"text":"done"}"#,
            ]));
            assert!(owner_said_in_turn(&entries, 10).is_err());
            entries.extend(log(&[
                r#"{"unix_ms":6,"kind":"message","id":13,"from":"owner","text":"next"}"#,
                r#"{"unix_ms":7,"kind":"delivered","ids":[13]}"#,
                r#"{"unix_ms":8,"kind":"stopped","reason":"the owner stopped the project"}"#,
            ]));
            assert!(owner_said_in_turn(&entries, 13).is_err());
        }
    }
}

#[allow(dead_code)]
pub mod chat {
    //! The chat as rows: the log classified once, for the web's bubbles and the TUI's
    //! chat, which only render them. ref: docs/tasks.md "Chat host", docs/web-client-tasks.md
    //! "Project screen"

    use super::chat_host::{
        first_line, says_nothing, ApprovalAction, ApprovalLine, Author, ChatEntry, ChatEvent,
        Level, Party, Quote, Short, Thread, STOPPED_BY_OWNER,
    };
    use super::store::{self, contains_bytes, ChatDir, FIRST_READ_BYTES};
    use crate::pictures::Part;
    use crate::routine::RunRecord;
    use anyhow::{bail, Result};
    use serde::Serialize;
    use std::collections::{HashMap, HashSet};

    /// A thread place in words: `in thread reply-7` or `in the main chat`.
    fn place_words(thread: Option<Thread>) -> String {
        match thread {
            Some(thread) => format!("in thread {thread}"),
            None => "in the main chat".into(),
        }
    }

    /// Most entries the chat shows at once.
    const CHAT_ENTRIES: usize = 200;
    /// A window around a message shows this many chat entries before it, unless the asker says.
    const AROUND_BEFORE: usize = 40;
    /// A question older than this asks no more (docs/tasks.md "Chat host").
    const ASKS_WITHIN_MS: u64 = 7 * 24 * 3600 * 1000;

    /// The path a `files/<path>` link address names, `%XX` decoded (`link_path` in task/lead.rs
    /// writes each byte outside a safe set so). The chats, the web's media grant and the TUI read
    /// the address through it.
    pub fn file_href(href: &str) -> Option<String> {
        decoded(href.strip_prefix("files/")?)
    }

    /// The task and the path a `task/<n>/<path>` link address names: a file of open task `n`'s
    /// working copy, `%XX` decoded as `file_href`. The `task/` prefix is not `files/`, so the form
    /// cannot be read as a path of the main checkout. ref: docs/web-client.md "Files a message shows"
    pub fn task_file_href(href: &str) -> Option<(u32, String)> {
        let (number, path) = href.strip_prefix("task/")?.split_once('/')?;
        let number = number.parse().ok().filter(|_| !number.starts_with('0'))?;
        Some((number, decoded(path)?))
    }

    fn decoded(path: &str) -> Option<String> {
        if path.is_empty() || path.contains(char::is_whitespace) {
            return None;
        }
        let (mut bytes, mut at) = (Vec::new(), path.bytes());
        while let Some(byte) = at.next() {
            if byte != b'%' {
                bytes.push(byte);
                continue;
            }
            let hex = [at.next()?, at.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        }
        String::from_utf8(bytes).ok()
    }

    /// What `read` finds of every link or image address in a message, in order, once each.
    fn linked<T: PartialEq>(text: &str, read: impl Fn(&str) -> Option<T>) -> Vec<T> {
        let mut found: Vec<T> = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find("](") {
            rest = &rest[open + 2..];
            let Some(end) = rest.find(')') else { break };
            if let Some(item) = read(&rest[..end]) {
                if !found.contains(&item) {
                    found.push(item);
                }
            }
            rest = &rest[end + 1..];
        }
        found
    }

    /// Every `files/<path>` a message links or shows as an image (`[x](files/p)`, `![x](files/p)`),
    /// decoded, in order, once each. ref: docs/web-client-chat.md "Markdown"
    pub fn linked_files(text: &str) -> Vec<String> {
        linked(text, file_href)
    }

    /// The same for `task/<n>/<path>`: (task, path), in order, once each.
    pub fn linked_task_files(text: &str) -> Vec<(u32, String)> {
        linked(text, task_file_href)
    }

    /// Which part of the log a chat shows (docs/tasks.md "Log window").
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Window<'a> {
        /// The newest `CHAT_ENTRIES`.
        Tail,
        /// The newest `CHAT_ENTRIES` after message `id`; all of them when `id` is unknown.
        After(u64),
        /// From the oldest entry whose row shows these words (case-insensitive) to the end, so a
        /// find in the chat reaches every match; the tail when none does.
        Find(&'a str),
        /// `CHAT_ENTRIES` from `before` chat entries before message `id` (more when needed to reach
        /// `id`, and back to a message or reply), at any age the log keeps (every rolled file is
        /// read); the tail when `id` is not in the log. `Around(id, before)`.
        Around(u64, usize),
        /// The tail and, from the older log, what the Threads list needs: each thread's entries and
        /// root, and the messages `roots` name (`chat_older::threads`). `read_for` names the roots of
        /// the tasks that belong to a thread.
        Threads(&'a [u64]),
    }

    impl<'a> Window<'a> {
        /// The window of a chat request: a find when it has words, else around `around`, else after
        /// `after`, else the tail. The web, the TUI and `wsx chat read` ask with these.
        pub fn new(find: Option<&'a str>, after: Option<u64>, around: Option<u64>) -> Self {
            match (find.filter(|words| !words.trim().is_empty()), around, after) {
                (Some(words), ..) => Self::Find(words),
                (None, Some(around), _) => Self::Around(around, AROUND_BEFORE),
                (None, None, Some(after)) => Self::After(after),
                (None, None, None) => Self::Tail,
            }
        }
    }

    /// The entries a chat needs from the log's end: its window and the lead's last step
    /// (`activity`). The open questions are `asking`'s.
    pub fn read_chat(dir: &ChatDir, window: &Window) -> Result<Vec<ChatEntry>> {
        if let Window::Around(id, before) = window {
            // ^ Enough entries before `id`, or the oldest file's start, end the read. Ids do not rise
            // along a migrated log, so only that start tells that `id` is not in it.
            return dir.read_around(FIRST_READ_BYTES, |log| {
                match log.iter().position(|entry| entry.id() == Some(*id)) {
                    Some(at) => (log[..at].iter().filter(|e| in_chat(e)).rev())
                        .skip(before.saturating_sub(1))
                        .any(|e| e.id().is_some()),
                    None => false,
                }
            });
        }
        dir.read_back(FIRST_READ_BYTES, |log| {
            let shown = match window {
                Window::Tail | Window::Threads(_) => {
                    log.iter().filter(|entry| in_chat(entry)).count() > CHAT_ENTRIES
                }
                Window::After(id) => log.iter().any(|entry| entry.id() == Some(*id)),
                Window::Find(_) | Window::Around(..) => false,
            };
            shown
                && log.iter().any(|entry| {
                    matches!(
                        entry.event,
                        ChatEvent::Reply { .. } | ChatEvent::Agent { .. }
                    )
                })
        })
    }

    /// The id of the events message that told of each routine run's end, for the chat to open at:
    /// the first Events message at or after the run's end that has the run's result line
    /// (`RunRecord::result_line`) as a line of its `short`. None for a run still going, one that
    /// printed nothing (it makes no event), or one older than the log kept. No agent reads this.
    /// ref: docs/tasks.md "Routines"
    pub fn run_messages(dir: &ChatDir, runs: &[&RunRecord]) -> Vec<Option<u64>> {
        let ends: Vec<u64> = runs
            .iter()
            .filter_map(|run| run.finished_epoch)
            .map(|end| end.max(0) as u64 * 1000)
            .collect();
        let Some(oldest) = ends.iter().min().copied() else {
            return vec![None; runs.len()];
        };
        let log = dir
            .read_back(FIRST_READ_BYTES, |log| {
                log.first().is_some_and(|entry| entry.unix_ms <= oldest)
            })
            .unwrap_or_default();
        runs.iter()
            .map(|run| {
                let end = run.finished_epoch?.max(0) as u64 * 1000;
                let line = Short::plain(&run.result_line()).text;
                log.iter().find_map(|entry| match &entry.event {
                    ChatEvent::Message {
                        id,
                        from: Author::Events,
                        short,
                        ..
                    } if entry.unix_ms >= end && short.iter().any(|each| each.text == line) => {
                        Some(*id)
                    }
                    _ => None,
                })
            })
            .collect()
    }

    /// `Delivered`, `Routed`, `Agent`, `Ping` and `Answered` entries are not conversation: they use
    /// no room.
    fn in_chat(entry: &ChatEntry) -> bool {
        !matches!(
            entry.event,
            ChatEvent::Delivered { .. }
                | ChatEvent::Routed { .. }
                | ChatEvent::Agent { .. }
                | ChatEvent::Ping { .. }
                | ChatEvent::Answered { .. }
                | ChatEvent::ThreadRead { .. }
                | ChatEvent::Moved { .. }
        )
    }

    /// The message a reply in `place` quotes among the ones it `answers`, or None. `log` holds the
    /// entries up to now, the reply not yet. The one place that chooses which message a reply relates
    /// to and whether the quote helps (docs/tasks.md "A quote"). A quote means "this answers that
    /// message", so only an owner or chat message can be quoted. A quote helps when the reply will not
    /// sit directly under what it answers: the newest such message, quoted when the reply answers more
    /// than one or any chat item of the same place was logged after it.
    pub fn quoted_message(
        log: &[ChatEntry],
        answers: &[u64],
        place: Option<Thread>,
    ) -> Option<u64> {
        let said: Vec<usize> = (0..log.len())
            .filter(|&at| {
                log[at].id().is_some_and(|id| answers.contains(&id))
                    && matches!(
                        &log[at].event,
                        ChatEvent::Message {
                            from: Author::Owner | Author::Peer { .. },
                            ..
                        }
                    )
            })
            .collect();
        let &newest = said.last()?;
        let apart = said.len() > 1
            || log[newest + 1..]
                .iter()
                .any(|entry| in_chat(entry) && entry.thread() == place);
        log[newest].id().filter(|_| apart)
    }

    /// The entries of `window` in `log` (`read_chat`), and how many older ones were left out.
    /// `names`: what the rows show, which a find matches.
    fn chat_window<'a>(
        log: &'a [ChatEntry],
        window: &Window,
        names: &Names,
    ) -> (Vec<&'a ChatEntry>, usize) {
        if let Window::Around(id, before) = window {
            if let Some(at) = log.iter().position(|entry| entry.id() == Some(*id)) {
                let entries: Vec<&ChatEntry> = log.iter().filter(|e| in_chat(e)).collect();
                let at = log[..at].iter().filter(|e| in_chat(e)).count();
                let mut skipped = at.saturating_sub(*before);
                // ^ From a message or reply: the next older page is read around the oldest id shown.
                while skipped > 0 && entries[skipped].id().is_none() {
                    skipped -= 1;
                }
                let shown = CHAT_ENTRIES.max(at - skipped + 1);
                let entries = entries.into_iter().skip(skipped).take(shown).collect();
                return (entries, skipped);
            }
        }
        let (start, limit) = match window {
            Window::Tail | Window::Threads(_) => (0, CHAT_ENTRIES),
            Window::After(after) => (
                log.iter()
                    .position(|entry| entry.id() == Some(*after))
                    .map_or(0, |index| index + 1),
                CHAT_ENTRIES,
            ),
            Window::Find(words) => match find_from(log, words, names) {
                Some(start) => (start, usize::MAX),
                None => (0, CHAT_ENTRIES),
            },
            Window::Around(..) => (0, CHAT_ENTRIES),
        };
        let mut entries: Vec<&ChatEntry> = log[start..].iter().filter(|e| in_chat(e)).collect();
        let skipped = entries.len().saturating_sub(limit);
        entries.drain(..skipped);
        (entries, skipped)
    }

    /// The oldest entry of `log` whose row shows `words`, case-insensitive: its author's name, its
    /// tag, its quote or its text, as `chat_rows` makes them.
    fn find_from(log: &[ChatEntry], words: &str, names: &Names) -> Option<usize> {
        let words = words.to_lowercase();
        if words.is_empty() {
            return None;
        }
        let shows = |text: &Option<String>| {
            text.as_ref()
                .is_some_and(|text| text.to_lowercase().contains(&words))
        };
        log.iter().position(|entry| {
            in_chat(entry)
                && chat_rows(&[entry], &[], &[], &[], names).iter().any(|row| {
                    row.text.to_lowercase().contains(&words)
                        || shows(&row.name)
                        || shows(&row.tag)
                        || shows(&row.quoted)
                })
        })
    }

    /// A reply that asks the owner and is not answered yet.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct OpenAsk {
        pub id: u64,
        pub unix_ms: u64,
        /// The line a quote of it draws (`first_line`).
        pub quote: String,
        /// The thread the reply is in; none for the main chat.
        pub thread: Option<Thread>,
        /// The reply as written.
        #[serde(skip)]
        pub text: String,
    }

    /// The replies that ask the owner (`asks`) and are not answered, oldest first. An owner
    /// message that quotes one answers it, as one that quotes a task's ask row answers the newest
    /// open one of that task, in its topic thread; one with no quote answers the newest open one in its own
    /// place; one that quotes anything else answers none. A dismiss (`Answered`) answers its reply.
    /// A question older than `ASKS_WITHIN_MS` before `now` asks no more (docs/tasks.md "Chat host").
    /// A reply whose turn made an approval request with a card (`asked_in_turn`) is no question: the
    /// card is the one item, and the decision settles it (docs/tasks.md "Approvals").
    pub fn open_asks(
        log: &[ChatEntry],
        approvals: &[ApprovalLine],
        chat: &str,
        now: u64,
    ) -> Vec<OpenAsk> {
        let (mut open, _) = walk_asks(log, approvals, chat);
        open.retain(|ask| now.saturating_sub(ask.unix_ms) < ASKS_WITHIN_MS);
        open
    }

    /// A question of a chat and the owner's message that answered it (`open_asks`'s rule).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AnsweredAsk {
        pub ask: OpenAsk,
        /// The reply's last line, the one that asks (`asks_owner`'s rule).
        pub question: String,
        pub answer_id: u64,
        /// The answer.
        pub answer: String,
    }

    /// The questions of `chat`'s log the owner answered, oldest first: what a fresh conversation of
    /// the chat must still know when the exchanges that held them are gone (docs/tasks.md "Chat host").
    /// A dismissed question has no answer and is not one.
    pub fn answered_asks(
        log: &[ChatEntry],
        approvals: &[ApprovalLine],
        chat: &str,
    ) -> Vec<AnsweredAsk> {
        walk_asks(log, approvals, chat).1
    }

    /// One walk of the log for `open_asks` and `answered_asks`: the questions still open, and those an
    /// owner message answered.
    fn walk_asks(
        log: &[ChatEntry],
        approvals: &[ApprovalLine],
        chat: &str,
    ) -> (Vec<OpenAsk>, Vec<AnsweredAsk>) {
        let mut open: Vec<OpenAsk> = Vec::new();
        let mut answered: Vec<AnsweredAsk> = Vec::new();
        // ^ The asking line of each open question, by reply id: what an answer answered.
        let mut questions: Vec<(u64, String)> = Vec::new();
        // ^ The turn began at its first delivery; its reply or the owner's stop ends it. A steer and
        // a retry after a limit log `delivered` again. The entries of one reply, written together at
        // one time, share the beginning.
        let mut turn_from: Option<u64> = None;
        let mut replied: Option<(u64, Option<u64>)> = None;
        for entry in log {
            match &entry.event {
                ChatEvent::Delivered { .. } => {
                    turn_from.get_or_insert(entry.unix_ms);
                }
                ChatEvent::Stopped { reason } if reason == STOPPED_BY_OWNER => turn_from = None,
                ChatEvent::Reply { id, text, asks, .. } => {
                    let together = replied.filter(|(at, _)| *at == entry.unix_ms);
                    let from = turn_from.take().or(together.and_then(|(_, from)| from));
                    replied = Some((entry.unix_ms, from));
                    if *asks && !asked_in_turn(approvals, chat, from, entry.unix_ms) {
                        let line = text.trim_end().lines().last().unwrap_or_default().trim();
                        questions.push((*id, line.to_string()));
                        open.push(OpenAsk {
                            id: *id,
                            unix_ms: entry.unix_ms,
                            quote: first_line(text),
                            thread: entry.thread(),
                            text: text.clone(),
                        });
                    }
                }
                ChatEvent::Message {
                    id,
                    from: Author::Owner,
                    text,
                    quote,
                    thread,
                    ..
                } => {
                    let at = match quote {
                        Some(Quote::Entry(of)) => open.iter().rposition(|ask| ask.id == *of),
                        Some(Quote::Check { .. }) => None,
                        // ^ Its own place, or the thread the question itself roots. A task's row is in
                        // its topic, where the owner answers it.
                        None | Some(Quote::Task { .. }) => open.iter().rposition(|ask| {
                            ask.thread == *thread || *thread == Some(Thread::Reply(ask.id))
                        }),
                    };
                    if let Some(at) = at {
                        let ask = open.remove(at);
                        let question = questions
                            .iter()
                            .find(|(id, _)| *id == ask.id)
                            .map(|(_, line)| line.clone())
                            .unwrap_or_default();
                        answered.push(AnsweredAsk {
                            ask,
                            question,
                            answer_id: *id,
                            answer: text.clone(),
                        });
                    }
                }
                ChatEvent::Answered { id, .. } => open.retain(|ask| ask.id != *id),
                _ => {}
            }
        }
        (open, answered)
    }

    /// Whether chat `chat`'s agent made a request with a Yes/No card (`said` none) between `from`, the
    /// delivery of its turn, and `to`, the turn's reply. A request is stamped with the chat of the
    /// agent that ran the command (`Actor`) and the time it ran; one turn runs at a time in a chat,
    /// so a request in its bounds is the turn's own. No delivery in the log: no link.
    fn asked_in_turn(approvals: &[ApprovalLine], chat: &str, from: Option<u64>, to: u64) -> bool {
        from.is_some_and(|from| {
            approvals.iter().any(|line| match line {
                ApprovalLine::Request {
                    said: None,
                    chat: Some(by),
                    unix_ms,
                    ..
                } => by == chat && (from..=to).contains(unix_ms),
                _ => false,
            })
        })
    }

    /// The open questions of `dir`'s chat: the chats mark them, the Home row and the Workspace
    /// row show them in the accent, the TUI's items and the web's reservoir list them.
    pub fn asking(dir: &ChatDir, now: u64) -> Result<Vec<OpenAsk>> {
        let mut asks = asking_since(dir, now.saturating_sub(ASKS_WITHIN_MS))?;
        asks.retain(|ask| now.saturating_sub(ask.unix_ms) < ASKS_WITHIN_MS);
        Ok(asks)
    }

    /// The questions nobody answered, from the log read back to `since`: also older than
    /// `ASKS_WITHIN_MS`, for a task that stays stopped (`status::lead_ask`). Only the lines the walk
    /// reads are parsed: on the wsx log, 7 days are 1 MB of it.
    fn asking_since(dir: &ChatDir, since: u64) -> Result<Vec<OpenAsk>> {
        // ^ Where serde writes them: `unix_ms`, `kind` and a message's `from` first, a reply's
        // `asks` after its text, near the end (`ChatEvent`). A quote in a text is escaped, so a
        // text never holds these quoted words. The marks leave out the colon: a line written with
        // a space after it (a hand-written fixture) passes too; what passes needlessly is parsed.
        let keep = |line: &[u8]| {
            let head = &line[..line.len().min(128)];
            let tail = &line[line.len().saturating_sub(256)..];
            contains_bytes(head, b"\"answered\"")
                || contains_bytes(head, b"\"moved\"")
                || contains_bytes(head, b"\"delivered\"")
                || (contains_bytes(head, b"\"message\"") && contains_bytes(head, b"\"owner\""))
                || (contains_bytes(head, b"\"reply\"")
                    && contains_bytes(tail, b"\"asks\"")
                    && contains_bytes(tail, b"true"))
        };
        let log = dir.read_back_where(FIRST_READ_BYTES, keep, |log| reaches(log, since))?;
        let approvals = store::read_approvals(&dir.project_id).unwrap_or_default();
        Ok(walk_asks(&log, &approvals, &dir.chat).0)
    }

    /// The lead's replies (id and words) to an event of task `task` since `since`, oldest first.
    fn replies_to_events(dir: &ChatDir, task: u32, since: u64) -> Result<Vec<(u64, String)>> {
        let topic = task_topic(dir, task);
        let keep = |line: &[u8]| {
            let head = &line[..line.len().min(128)];
            contains_bytes(head, b"\"reply\"")
                || contains_bytes(head, b"\"moved\"")
                || (contains_bytes(head, b"\"message\"")
                    && (contains_bytes(head, b"\"events\"") || contains_bytes(head, b"\"owner\"")))
        };
        let log = dir.read_back_where(FIRST_READ_BYTES, keep, |log| reaches(log, since))?;
        let mut events = Vec::new();
        let mut replies = Vec::new();
        for entry in log.iter().filter(|entry| entry.unix_ms >= since) {
            match &entry.event {
                ChatEvent::Message { id, short, .. }
                    if short.iter().any(|short| short.task == Some(task)) =>
                {
                    events.push(*id);
                }
                ChatEvent::Reply {
                    id, answers, text, ..
                } if answers.iter().any(|id| events.contains(id)) => {
                    replies.push((*id, text.clone()));
                }
                // ^ The owner's answer to the task's row hands the stop back to the lead: what it
                // said before is not a try at the answer.
                ChatEvent::Message {
                    from: Author::Owner,
                    quote,
                    thread,
                    ..
                } if (topic.is_some() && *thread == topic)
                    || matches!(quote, Some(Quote::Task { task: of, .. }) if *of == task) =>
                {
                    replies.clear();
                }
                _ => {}
            }
        }
        Ok(replies)
    }

    /// The topic thread of task `task` of `dir`'s project; none while the task is not filed in one.
    pub fn task_topic(dir: &ChatDir, task: u32) -> Option<Thread> {
        store::TaskDir::open(&dir.project_id, task)
            .ok()?
            .read_record()
            .ok()?
            .topic
    }

    /// Whether `dir`'s chat owns `record`: made by it or moved to it, or made by a chat that is gone
    /// or by the owner, when it is the project's main chat (`main`).
    fn owns(dir: &ChatDir, main: Option<&str>, record: &super::TaskRecord) -> bool {
        let made_by = record
            .owner_chat()
            .filter(|chat| ChatDir::existing(chat).ok().flatten().is_some());
        match made_by {
            Some(chat) => chat == dir.chat,
            None => main == Some(dir.chat.as_str()),
        }
    }

    /// The tasks `dir`'s chat owns in the projects it works in (`owns`). `named`: of a task made
    /// before `since`, only those numbers are read: a task made in the newest turns is read newest
    /// first, and the reading stops at the first one made before `since` (numbers grow with time).
    fn owned_tasks_from(
        dir: &ChatDir,
        since: u64,
        named: &HashSet<u32>,
    ) -> Vec<(store::TaskDir, super::TaskRecord)> {
        let mut owned = Vec::new();
        for project in super::chats::repos(dir) {
            let main = store::main_chat(&project);
            let mut numbers = store::task_numbers(&project).unwrap_or_default();
            numbers.sort_unstable_by(|a, b| b.cmp(a));
            let mut recent = true;
            for number in numbers {
                if !recent && !named.contains(&number) {
                    continue;
                }
                let Ok(task) = store::TaskDir::open(&project, number) else {
                    continue;
                };
                let Ok(record) = task.read_record() else {
                    continue;
                };
                recent &= record.created_unix_ms >= since;
                if owns(dir, main.as_deref(), &record) {
                    owned.push((task, record));
                }
            }
        }
        owned
    }

    /// Whether `text` names task `task` as `#<n>`.
    fn mentions(text: &str, task: u32) -> bool {
        let tag = format!("#{task}");
        text.match_indices(&tag).any(|(at, _)| {
            !text[at + tag.len()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_digit())
        })
    }

    /// The topic of task `task`: the thread of the lead's reply that announces it, which roots it. Of
    /// `replies` (oldest first, written after the task was made), the first that names it as `#<n>`,
    /// else the first that answers an event of it (`event_of`), else, when `any`, the first that says
    /// something. A reply inside a thread announces in that thread.
    pub fn announcing(
        task: u32,
        replies: &[&ChatEvent],
        event_of: impl Fn(u64) -> bool,
        any: bool,
    ) -> Option<Thread> {
        let said = |event: &&&ChatEvent| matches!(event, ChatEvent::Reply { quiet: false, post: false, see: None, text, .. } if !says_nothing(text));
        let said: Vec<&&ChatEvent> = replies.iter().filter(said).collect();
        let chosen = said
        .iter()
        .find(|event| matches!(event, ChatEvent::Reply { text, .. } if mentions(text, task)))
        .or_else(|| {
            said.iter().find(|event| {
                matches!(event, ChatEvent::Reply { answers, .. } if answers.iter().any(|id| event_of(*id)))
            })
        })
        .or_else(|| said.first().filter(|_| any));
        match ***chosen? {
            ChatEvent::Reply { id, thread, .. } => Some(thread.unwrap_or(Thread::Reply(id))),
            _ => None,
        }
    }

    /// When the turn that answers the messages `to` began: the time they were delivered to the lead,
    /// else written. `u64::MAX` when `log` holds none of them: nothing is then made in this turn.
    fn turn_start(log: &[ChatEntry], to: &[u64]) -> u64 {
        let at = |delivered: bool| {
            log.iter()
                .filter(|entry| match &entry.event {
                    ChatEvent::Delivered { ids } => {
                        delivered && ids.iter().any(|id| to.contains(id))
                    }
                    _ => !delivered && entry.id().is_some_and(|id| to.contains(&id)),
                })
                .map(|entry| entry.unix_ms)
                .min()
        };
        at(true).or_else(|| at(false)).unwrap_or(u64::MAX)
    }

    /// The numbers `#<n>` of `text`.
    fn mentioned(text: &str) -> impl Iterator<Item = u32> + '_ {
        text.split('#').skip(1).filter_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
    }

    /// The lead's `written` replies of the turn that answered the messages `to` (in `log`) file the
    /// tasks of its chat that are in no topic yet: each in the thread of the reply that announces it
    /// (`announcing`). A task made in this turn (after `to` was delivered) goes under the first reply
    /// when none names it; an older one only when a reply names it or answers its event. Returns the
    /// tasks filed. ref: docs/tasks.md "Chat host"
    pub fn file_tasks(
        dir: &ChatDir,
        log: &[ChatEntry],
        to: &[u64],
        written: &[ChatEvent],
    ) -> Vec<(u32, Thread)> {
        let replies: Vec<&ChatEvent> = written.iter().collect();
        let since = turn_start(log, to);
        // ^ The tasks a reply names or an answered event is about, and the newest ones (made in this
        // turn): no other task record is read.
        let mut named: HashSet<u32> = replies
            .iter()
            .filter_map(|event| match event {
                ChatEvent::Reply { text, .. } => Some(mentioned(text)),
                _ => None,
            })
            .flatten()
            .collect();
        for entry in log {
            if let ChatEvent::Message {
                id,
                from: Author::Events,
                short,
                ..
            } = &entry.event
            {
                if to.contains(id) {
                    named.extend(short.iter().filter_map(|line| line.task));
                }
            }
        }
        let mut filed = Vec::new();
        for (task, record) in owned_tasks_from(dir, since, &named)
            .into_iter()
            .filter(|(_, record)| record.topic.is_none())
        {
            let event_of = |id: u64| {
                log.iter().any(|entry| match &entry.event {
                    ChatEvent::Message {
                        id: of,
                        from: Author::Events,
                        short,
                        ..
                    } if *of == id => short.iter().any(|line| line.task == Some(record.id)),
                    _ => false,
                })
            };
            let Some(topic) = announcing(
                record.id,
                &replies,
                event_of,
                record.created_unix_ms >= since,
            ) else {
                continue;
            };
            // ^ Only `topic` is set, on a fresh read: a host that wrote the record since keeps its
            // state, revision and wait.
            if let Ok(mut fresh) = task.read_record() {
                if fresh.topic.is_none() {
                    fresh.topic = Some(topic);
                    if task.write_record(&fresh).is_ok() {
                        filed.push((record.id, topic));
                    }
                }
            }
        }
        filed
    }

    /// The lead's last reply to an event of task `task` since `since`; none while it gave none.
    pub fn lead_replied(dir: &ChatDir, task: u32, since: u64) -> Result<Option<String>> {
        Ok(replies_to_events(dir, task, since)?
            .pop()
            .map(|(_, text)| text))
    }

    /// The open question of the lead that answers an event of task `task` and is in that task's
    /// topic (or roots it), the newest. A lead's answer to the owner there is not the task's ask.
    pub fn lead_asked(dir: &ChatDir, task: u32, since: u64) -> Result<Option<OpenAsk>> {
        let answers = replies_to_events(dir, task, since)?;
        let topic = task_topic(dir, task);
        Ok(asking_since(dir, since)?.into_iter().rfind(|ask| {
            ask.unix_ms >= since
                && (ask.thread == topic || topic == Some(Thread::Reply(ask.id)))
                && answers.iter().any(|(id, _)| *id == ask.id)
        }))
    }

    /// Whether the log read so far goes back past `since`.
    fn reaches(log: &[ChatEntry], since: u64) -> bool {
        log.first().is_some_and(|entry| entry.unix_ms <= since)
    }

    /// The owner dismisses the question of reply `id`: it asks no more, and no turn reads it.
    /// Refused for a reply that is not an open question.
    pub fn dismiss(dir: &ChatDir, id: u64, now: u64) -> Result<()> {
        if !asking(dir, now)?.iter().any(|ask| ask.id == id) {
            bail!("reply {id} is not an open question");
        }
        dir.append(ChatEvent::Answered {
            id,
            dismissed: true,
        })
    }

    /// The owner read the thread whose root row has the key `key` (`wsx chat read-thread`).
    pub fn mark_read(dir: &ChatDir, key: &str) -> Result<()> {
        dir.append(ChatEvent::ThreadRead { key: key.into() })
    }

    /// The lead moves the messages and replies `ids` to `to` (a thread's root key, or `main`) on the
    /// owner's word (`wsx chat move`): one stored `Moved`, the log is not rewritten. Refused for an
    /// id that is no message or reply of the chat, a root that is not there or is in a thread, an
    /// entry moved under itself and one already in the place. Returns the place in words.
    pub fn move_entries(dir: &ChatDir, ids: &[u64], to: &str, said: Option<u64>) -> Result<String> {
        let place = match to {
            "main" => None,
            key => Some(
                key.parse::<Thread>()
                    .map_err(|error| anyhow::anyhow!(error))?,
            ),
        };
        let mut wanted = ids.to_vec();
        if let Some(Thread::Message(root) | Thread::Reply(root)) = place {
            wanted.push(root);
        }
        let log = dir.read_holding(FIRST_READ_BYTES, &wanted)?;
        for id in ids {
            let Some(entry) = log.iter().find(|entry| entry.id() == Some(*id)) else {
                bail!("no message or reply {id} in this chat");
            };
            if entry.thread() == place {
                bail!("{id} is already {}", place_words(place));
            }
            if matches!(place, Some(Thread::Message(root) | Thread::Reply(root)) if root == *id) {
                bail!("{id} cannot be moved into its own thread");
            }
        }
        if let Some(Thread::Message(root) | Thread::Reply(root)) = place {
            // ^ A thread's key is its root's: a root inside a thread holds none, and what moved
            // under it would show in no view.
            match log.iter().find(|entry| entry.id() == Some(root)) {
                None => bail!("no message or reply {root} to be the thread's root"),
                Some(entry) if entry.thread().is_some() => {
                    bail!("{root} is in a thread, so it is no thread's root")
                }
                Some(_) => {}
            }
        }
        dir.append(ChatEvent::Moved {
            ids: ids.to_vec(),
            to: place,
            said,
        })?;
        Ok(place_words(place))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(rename_all = "snake_case")]
    pub enum RowKind {
        /// A message with its author: the owner's, a reply of the lead, what it sent another
        /// lead, or a message of another lead or a chat.
        Message,
        /// A task's card, or the root of a thread the chat draws as a line.
        Line,
        /// A new conversation, or the lead stopped.
        Note,
        /// What the lead and another chat said to each other, folded into one line that opens to the
        /// words: `with <name>`, every message in order, each saying who wrote it (`Said::peer`).
        Talk,
        /// A task's root that waits on the owner, drawn as a card with its need (`thread::open_now`).
        Need,
        /// An ask drawn in its thread, with its buttons (`thread::open_now`).
        Ask,
    }

    /// Who wrote a row: `owner`, `manager` (the chat's other side) or `peer:<key>` on the wire.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
    #[serde(into = "String")]
    pub enum Speaker {
        Owner,
        Agent,
        /// Another project's lead, or a chat of this project.
        Peer(Party),
    }

    impl From<Speaker> for String {
        fn from(speaker: Speaker) -> Self {
            match speaker {
                Speaker::Owner => "owner".into(),
                Speaker::Agent => "manager".into(),
                Speaker::Peer(party) => format!("peer:{}", party.key()),
            }
        }
    }

    /// The names the rows show.
    pub struct Names<'a> {
        /// The chat's agent, its other side: `chats::lead_name`. Not the chat's name.
        pub own: &'a str,
    }

    /// One message of a `Talk` row.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Said {
        /// Who wrote it: the other chat's agent's name, or the chat's own lead's.
        pub name: String,
        /// The other chat's key (`Party::key`) when it wrote it; none for the chat's own lead, so
        /// a client reads a bare `#n` as the right project's task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub peer: Option<String>,
        /// When it was written: a message's way is its `peer` (set: the chat wrote, none: the lead).
        pub unix_ms: u64,
        pub text: String,
    }

    /// A task of a thread (`TaskRecord::topic`), drawn as a chip on the thread's row and a row of the
    /// thread's own task list.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct TaskChip {
        pub id: u32,
        pub title: String,
        pub word: super::needs::Word,
    }

    /// One row of the chat.
    /// The card of a thread a row is about.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct About {
        /// The thread's key.
        pub thread: String,
        /// The first line of its root, of a message's or a reply's thread the log holds
        /// (`fill_quotes`), or its task's title (`title_cards`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub words: Option<String>,
    }

    impl About {
        /// The entry the thread is rooted at, while its words are not read.
        fn unread_root(&self) -> Option<u64> {
            match self.thread.parse() {
                Ok(Thread::Message(id) | Thread::Reply(id)) if self.words.is_none() => Some(id),
                _ => None,
            }
        }
    }

    /// What a deploy's end note opens onto, stored when the deploy ended (`ChatEvent::DeployEnded`):
    /// the tasks it put live and the commits it shipped, `since..commit`. A note from before the
    /// range was stored has no `since`; it shows its tasks.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct DeployEnd {
        pub release: bool,
        pub ok: bool,
        pub commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub since: Option<String>,
        pub live: Vec<u32>,
        /// The deploy record's `unix_ms`; 0 in a note from before it was stored.
        pub at: u64,
    }

    /// A thread's newest row after its root, as the Threads list says it under the thread's title.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Last {
        /// None for a line of wsx (`Landed #1`), which no one says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub who: Option<String>,
        pub line: String,
        pub unix_ms: u64,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct ChatRow {
        pub kind: RowKind,
        /// Stable while rows come and go: `<entry kind>-<id>`, `-<n>` for an event line.
        pub key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub id: Option<u64>,
        pub unix_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub author: Option<Speaker>,
        /// The author's shown name: "You", the lead's, a peer's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        /// "Recap", "Reply", "To <name>", "Reply to <name>".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub tag: Option<String>,
        /// The line of what the message quotes, drawn from the referent (`fill_quotes`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quoted: Option<String>,
        pub text: String,
        /// The line a quote of this message draws (`first_line`); of a task's root line, the task's
        /// name `#<n> <title>`, which the lists draw as the thread's title (`thread::name_tasks`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quote: Option<String>,
        /// The id of the entry the message quotes: a tap goes to it at any age.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quoted_id: Option<u64>,
        /// The thread of the quoted entry, where a tap opens it; none for the main chat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quoted_thread: Option<String>,
        /// A pointer (`ChatEvent::Reply::see`): no words, and its quote line says where the answer is.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub pointer: bool,
        /// The thread these words are about and are not in (`ChatEvent::Reply::about`): the card
        /// under them opens it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub about: Option<About>,
        /// What the row asks the owner (`thread::mark_asks`): of a task's root, its thread's row; of
        /// a row in a thread, that ask.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub turn: Option<Box<super::needs::Ask>>,
        /// On the row of a task that waits for the owner (`thread::mark_asks`): what lands and its
        /// title, under the `text` that says what to do and the `note` that says what to check.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub need: Option<String>,
        /// On a `need` row: what to check.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        /// An event line's leading task.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub task: Option<u32>,
        /// A look's pictures: the names of the task's kept pictures (`pictures::save`), drawn inline.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub pictures: Vec<String>,
        /// A look's words and pictures in the order they are read (`Short::parts`); empty for a look
        /// stored before parts, drawn as `text` then `pictures`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub parts: Vec<Part>,
        /// A `Talk` row's messages, oldest first; its `text` is empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub said: Vec<Said>,
        /// A thread's tasks (`TaskRecord::topic`), the owner's turn first, then working, then the
        /// rest newest first (`thread::topics`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub tasks: Vec<TaskChip>,
        /// A reply that asks the owner, with no owner message after it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub asks: bool,
        /// A reply wsx posted with no agent turn.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub post: bool,
        /// A post's level (`wsx task post --level warn|bad`): the chats show its word and color.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub level: Option<Level>,
        /// The approvals this reply carries, decided ones too: each goes to the reply of the turn that asked, else the newest reply before it (`carrier`; a post carries none).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub approvals: Vec<String>,
        /// A stand-in agent wrote this reply: its name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub provisional: Option<String>,
        /// On a stand-in's reply the lead has answered since: the id of the lead's reply. The chats
        /// fold it to one line under that answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub superseded_by: Option<u64>,
        /// The lead stopped.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub danger: bool,
        /// An owner message the held lead has not taken into a turn (`waiting_ids`): the chats
        /// show it as waiting, after the other rows.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub queued: bool,
        /// On an owner message: where it stands (`thread::message_states`). The web reads it from
        /// the chat's `states`, whole in every read.
        #[serde(skip)]
        pub message_state: Option<super::thread::MessageState>,
        /// The key of the row this one is a reply in (`thread::place`): the thread shows it, the
        /// main chat does not, except an open ask (docs/design/task-threads.md "Threads").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub thread: Option<String>,
        /// On a thread's root: where the thread stands (`thread::set_states`); the main chat shows it
        /// in the root's bar.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub thread_state: Option<super::thread::ThreadState>,
        /// On a thread's root: a lead reply the owner has not read (`thread::mark_unread`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub unread: bool,
        /// On a thread's root: where it is in its life (`thread::set_life`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub life: Option<super::thread::ThreadLife>,
        /// On a thread's root: where the thread opens (`thread::Opens`, set by `thread::set_life`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opens: Option<super::thread::Opens>,
        /// On a task's card: the task's word, shown as the card's state.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub word: Option<super::needs::Word>,
        /// On a task's root that no log entry wrote: the words that follow the task's number and
        /// title (`thread::follow_tasks`).
        #[serde(skip)]
        pub(super) unnamed: Option<String>,
        /// On a deploy's end note: what a tap opens (`DeployEnd`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deploy: Option<DeployEnd>,
        /// The state of each of `approvals` (`thread::arrange`); the web reads it from the chat's
        /// `asked`, whole in every read.
        #[serde(skip)]
        pub asked: Vec<super::owner::Asked>,
        /// Of a thread's root: what happened last in it (`thread::set_life`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub last: Option<Last>,
    }

    impl ChatRow {
        fn new(kind: RowKind, key: String, entry: &ChatEntry, text: String) -> Self {
            Self::blank(kind, key, entry.id(), entry.unix_ms, text)
        }

        /// A muted line of wsx that no log entry says: a task's card (`thread::task_cards`).
        pub fn line(key: String, unix_ms: u64, text: String) -> Self {
            Self::blank(RowKind::Line, key, None, unix_ms, text)
        }

        fn blank(kind: RowKind, key: String, id: Option<u64>, unix_ms: u64, text: String) -> Self {
            Self {
                kind,
                key,
                id,
                unix_ms,
                author: None,
                name: None,
                tag: None,
                quoted: None,
                text,
                quote: None,
                quoted_id: None,
                quoted_thread: None,
                pointer: false,
                about: None,
                need: None,
                note: None,
                task: None,
                said: Vec::new(),
                tasks: Vec::new(),
                asks: false,
                post: false,
                level: None,
                approvals: Vec::new(),
                turn: None,
                pictures: Vec::new(),
                parts: Vec::new(),
                provisional: None,
                superseded_by: None,
                danger: false,
                queued: false,
                message_state: None,
                thread: None,
                thread_state: None,
                last: None,
                unread: false,
                life: None,
                opens: None,
                word: None,
                unnamed: None,
                deploy: None,
                asked: Vec::new(),
            }
        }

        /// A message of `author`, its leading quote apart.
        fn said(key: String, entry: &ChatEntry, author: Speaker, name: String, text: &str) -> Self {
            let (quoted, quoted_id) = match entry.quote() {
                Some(Quote::Entry(id)) => (None, Some(*id)),
                // ^ A quote of a log from before looks.
                Some(Quote::Check { check }) => (Some(format!("To check {check}")), None),
                Some(Quote::Task { line, .. }) => (Some(line.clone()), None),
                None => (None, None),
            };
            Self {
                author: Some(author),
                name: Some(name),
                quoted,
                quote: Some(first_line(text)).filter(|quote| !quote.is_empty()),
                quoted_id,
                thread: entry.thread().map(|thread| thread.to_string()),
                ..Self::new(RowKind::Message, key, entry, text.trim().to_string())
            }
        }
    }

    /// A chat read for a viewer: the page and the approvals that go with it.
    pub struct Reading {
        pub page: Page,
        /// The approvals this chat shows: its own requests (`chats::owner`) and their decisions.
        pub approvals: Vec<ApprovalLine>,
        /// What this chat asks the owner (`needs::Attention::of`).
        pub asks: Vec<super::needs::Ask>,
        /// This chat's tasks (`needs::Attention`): each has a thread.
        pub tasks: Vec<super::needs::TopicTask>,
    }

    /// The one read of a chat for the web, the TUI and `wsx chat read`: the names the viewer sees
    /// (the lead's shown name and the chat's own), the approvals of
    /// the chat that owns them, and the page at `window`. No folder yet is an empty chat. `edit` is
    /// `page`'s.
    pub fn read_for(
        dir: Option<&ChatDir>,
        (project, store_id): (&str, &str),
        settings: &crate::model::workspace::TaskConfig,
        window: &Window,
        edit: impl FnMut(&mut ChatEntry),
    ) -> Result<Reading> {
        let own = dir.map_or_else(
            || settings.lead_shown_name(project).to_string(),
            |dir| super::chats::lead_name(dir, settings.lead_name.as_deref()),
        );
        let names = Names { own: &own };
        let viewer = super::chats::Viewer::new(store_id, dir.map(|dir| dir.chat.as_str()));
        let approvals =
            super::chats::approvals_of(super::store::read_approvals(store_id)?, &viewer);
        let mut attention =
            dir.map(|_| super::needs::Attention::read(store_id, settings.land_auto));
        let tasks = match (&mut attention, dir) {
            (Some(attention), Some(dir)) => attention.tasks.remove(&dir.chat).unwrap_or_default(),
            _ => Vec::new(),
        };
        // ^ The Threads list holds a thread that a task belongs to, whatever its age.
        let roots: Vec<u64> = tasks
            .iter()
            .map(|task| match task.topic {
                super::chat_host::Thread::Message(id) | super::chat_host::Thread::Reply(id) => id,
            })
            .collect();
        let window = match window {
            Window::Threads(_) => &Window::Threads(&roots),
            window => window,
        };
        let mut page = match dir {
            Some(dir) => page(
                dir,
                window,
                &names,
                &approvals.iter().collect::<Vec<_>>(),
                super::now_unix_ms(),
                edit,
            )?,
            None => Page::default(),
        };
        let asks = attention.map_or_else(Default::default, |attention| {
            let dir = dir.map(|dir| dir.chat.as_str()).unwrap_or_default();
            super::thread::follow_tasks(&mut page.rows, &attention.words, &tasks);
            attention.of(dir)
        });
        super::thread::place_tasks(&mut page.rows, &tasks);
        Ok(Reading {
            page,
            approvals,
            asks,
            tasks,
        })
    }

    /// A chat window read once: what the web, the TUI and `wsx chat read` all need.
    #[derive(Default)]
    pub struct Page {
        /// The log as `read_chat` returned it; `activity` reads its end.
        pub log: Vec<ChatEntry>,
        /// The entries of the window, after the caller's `edit`.
        pub entries: Vec<ChatEntry>,
        /// How many older entries the window left out.
        pub skipped: usize,
        pub asks: Vec<OpenAsk>,
        pub rows: Vec<ChatRow>,
    }

    /// Read `dir`'s chat at `window` and classify it: the log, the window's entries, the open
    /// questions and the rows. `edit` changes each entry of the window before its row is made (the
    /// web turns an owner message's file paths into attachments). `approvals`: see `chat_rows`.
    pub fn page(
        dir: &ChatDir,
        window: &Window,
        names: &Names,
        approvals: &[&ApprovalLine],
        now: u64,
        mut edit: impl FnMut(&mut ChatEntry),
    ) -> Result<Page> {
        let mut log = read_chat(dir, window)?;
        // ^ A read after an id also reads the chat's newest part, where its rows are placed.
        if let Window::After(id) = window {
            let newest = read_chat(dir, &Window::Tail)?;
            if newest.iter().any(|entry| entry.id() == Some(*id)) {
                log = newest;
            }
        }
        let asks = asking(dir, now)?;
        let (entries, skipped) = chat_window(&log, window, names);
        let older = match window {
            Window::Threads(roots) => chat_older::threads(dir, &entries, roots),
            _ => Vec::new(),
        };
        let entries: Vec<&ChatEntry> = (older.iter().filter(|entry| in_chat(entry)))
            .chain(entries)
            .collect();
        // ^ An approval shows on a row of the window only when its carrier (`carrier`) is in it: a
        // read after an id (`Window::After`) would else hang it on the window's first reply. A log
        // read that starts after the request cannot name the carrier, so none carries it; Needs you
        // still shows the approval.
        let shown: HashSet<u64> = entries.iter().filter_map(|entry| entry.id()).collect();
        let approvals: Vec<&ApprovalLine> = approvals
            .iter()
            .copied()
            .filter(|line| match line {
                ApprovalLine::Request { unix_ms: at, .. } => {
                    log.first().is_some_and(|first| first.unix_ms <= *at)
                        && carrier(&log, *at)
                            .and_then(|index| log[index].id())
                            .is_none_or(|id| shown.contains(&id))
                }
                _ => true,
            })
            .collect();
        let waiting = waiting_ids(&log);
        // ^ From the whole log: the window's entries hold no delivery.
        let states = super::thread::message_states(&log);
        let mut classify = |entries: Vec<&ChatEntry>| {
            let mut entries: Vec<ChatEntry> = entries.into_iter().cloned().collect();
            entries.iter_mut().for_each(&mut edit);
            let refs: Vec<&ChatEntry> = entries.iter().collect();
            let mut rows = chat_rows(&refs, &approvals, &asks, &waiting, names);
            super::thread::set_message_states(&mut rows, &states);
            (entries, rows)
        };
        // ^ A read after an id answers what is new alone: an unchanged chat answers no rows.
        let after = matches!(window, Window::After(_));
        let (entries, mut rows) = classify(entries);
        if after && !rows.is_empty() {
            let tail = chat_window(&log, &Window::Tail, names).0;
            rows = placed(rows, classify(tail).1);
        }
        // ^ What a row quotes may be older than the window: read back to it.
        fill_quotes(&mut rows, log.iter().chain(&older));
        let roots = rows
            .iter()
            .filter_map(|row| row.about.as_ref()?.unread_root());
        let missing: Vec<u64> = rows
            .iter()
            .filter(|row| row.quoted.is_none() || row.kind == RowKind::Line)
            .filter_map(|row| row.quoted_id)
            .chain(roots)
            .collect();
        if !missing.is_empty() {
            let mut older = match window {
                Window::Threads(_) => chat_older::holding(dir, &missing),
                _ => dir.read_holding(FIRST_READ_BYTES, &missing)?,
            };
            older.retain(|entry| entry.id().is_some_and(|id| missing.contains(&id)));
            older.iter_mut().for_each(&mut edit);
            fill_quotes(&mut rows, older.iter());
        }
        // ^ The reads of threads older than the log read, which `mark_unread` and `dismissed_rows` use.
        log.splice(
            0..0,
            (older.into_iter()).filter(|entry| matches!(entry.event, ChatEvent::ThreadRead { .. })),
        );
        super::thread::mark_unread(&mut rows, &log);
        super::thread::dismissed_rows(&mut rows, &log);
        Ok(Page {
            log,
            entries,
            skipped,
            asks,
            rows,
        })
    }

    /// The rows of a read after an id as the chat's newest part places them, with the root of each
    /// thread they are in: placed among themselves alone, a message that quotes an older row had no
    /// thread and showed in the main chat, and a message that joins an exchange of the rows before it
    /// was a card of its own.
    fn placed(new: Vec<ChatRow>, newest: Vec<ChatRow>) -> Vec<ChatRow> {
        let same = |one: &ChatRow, other: &ChatRow| {
            let line = |row: &ChatRow| row.task.filter(|_| row.kind == RowKind::Line);
            // ^ An exchange is one row (`push_row`) keyed by its first message: a row of a later
            // message of it alone is the same row, and the newest part's whole one replaces it.
            let joined = |one: &ChatRow, other: &ChatRow| {
                one.kind == RowKind::Talk
                    && other.kind == RowKind::Talk
                    && other
                        .said
                        .first()
                        .is_some_and(|first| one.said.contains(first))
            };
            one.key == other.key
                || (one.id.is_some() && one.id == other.id)
                || (line(one).is_some() && line(one) == line(other))
                || joined(one, other)
                || joined(other, one)
        };
        let said: Vec<bool> = newest
            .iter()
            .map(|row| new.iter().any(|new| same(row, new)))
            .collect();
        let roots: HashSet<&str> = newest
            .iter()
            .zip(&said)
            .filter_map(|(row, said)| row.thread.as_deref().filter(|_| *said))
            .collect();
        let mut rows: Vec<ChatRow> = newest
            .iter()
            .zip(&said)
            .filter(|(row, said)| **said || roots.contains(row.key.as_str()))
            .map(|(row, _)| row.clone())
            .collect();
        // ^ A row the newest part holds inside another (a run of talk or stops) stays as read.
        let rest = new
            .into_iter()
            .filter(|new| !newest.iter().any(|row| same(row, new)));
        rows.extend(rest);
        rows.sort_by_key(|row| (row.queued, row.unix_ms));
        rows
    }

    /// The owner messages in `log` the lead has not taken into a turn while it is held (an agent
    /// error or a failed start: the newest `stopped` entry that no resume or reply followed). Else none: a message waits only moments for a free lead.
    /// ref: docs/tasks.md "Chat host"
    pub fn waiting_ids(log: &[ChatEntry]) -> Vec<u64> {
        let held = log.iter().rev().find_map(|entry| match &entry.event {
            // ^ A usage limit holds the message where it was written (`MessageState::Held`).
            ChatEvent::Limit { .. } => Some(false),
            ChatEvent::Stopped { .. } => Some(true),
            // ^ A stand-in's reply and a post are written during a hold: they end none.
            ChatEvent::Reply {
                provisional: None,
                post: false,
                ..
            } => Some(false),
            _ => None,
        });
        if held != Some(true) {
            return Vec::new();
        }
        let taken: HashSet<u64> = log
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Delivered { ids } => Some(ids),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        log.iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message {
                    id,
                    from: Author::Owner,
                    ..
                } if !taken.contains(id) => Some(*id),
                _ => None,
            })
            .collect()
    }

    /// The index in `entries` of the reply that carries an approval requested at `at`: the reply of
    /// the turn that asked, the first agent reply at or after it that answers no message logged after
    /// it. A request with no such reply (a turn still running, or Claude's own turn after a
    /// background job, which may end with no reply) goes to the newest agent reply before it, so the
    /// owner sees it at once. A post (`wsx task post`, the digest, the session news) is wsx's own
    /// line, written with no turn, and asks for nothing. ref: docs/tasks.md "Approvals"
    fn carrier<'a>(entries: impl IntoIterator<Item = &'a ChatEntry>, at: u64) -> Option<usize> {
        let entries: Vec<&ChatEntry> = entries.into_iter().collect();
        let reply = |entry: &ChatEntry| matches!(entry.event, ChatEvent::Reply { post: false, .. });
        let later: HashSet<u64> = entries
            .iter()
            .filter(|entry| entry.unix_ms > at)
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        entries
            .iter()
            .position(|entry| reply(entry) && entry.unix_ms >= at)
            .filter(|&index| match &entries[index].event {
                ChatEvent::Reply { answers, .. } => !answers.iter().any(|id| later.contains(id)),
                _ => false,
            })
            .or_else(|| {
                entries
                    .iter()
                    .rposition(|entry| reply(entry) && entry.unix_ms < at)
            })
    }

    /// The id of the reply that asked a request made at `at` (`carrier`).
    pub(super) fn asked_by(log: &[ChatEntry], at: u64) -> Option<u64> {
        carrier(log, at).and_then(|index| log[index].id())
    }

    /// The chat window's entries (`chat_window`) as rows. `approvals`: the approval lines, whose
    /// requests their replies carry, decided or not (`owner::asked`); a quiet post that carries one
    /// is a message. `asks`: the open
    /// questions (`open_asks`), whose rows ask. `waiting`: the owner messages not taken into a
    /// turn (`waiting_ids`), whose rows come last, queued.
    pub fn chat_rows(
        entries: &[&ChatEntry],
        approvals: &[&ApprovalLine],
        asks: &[OpenAsk],
        waiting: &[u64],
        names: &Names,
    ) -> Vec<ChatRow> {
        let entries = without_ask_lines(entries);
        let entries = entries.as_slice();
        // ^ wsx's recap request is not shown; the answer to it is tagged.
        let recaps: HashSet<u64> = entries
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message {
                    id,
                    from: Author::Recap,
                    ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        // ^ What each message is, so a reply knows what it answers (`bubble`).
        let said: HashMap<u64, &ChatEvent> = entries
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message { id, .. } => Some((*id, &entry.event)),
                _ => None,
            })
            .collect();
        let mut carried: Vec<Vec<String>> = vec![Vec::new(); entries.len()];
        for line in approvals {
            let ApprovalLine::Request {
                id,
                unix_ms: at,
                action,
                task,
                ..
            } = line
            else {
                continue;
            };
            // ^ A worker's run (`wsx task run` in its copy) was asked by no turn of the lead: it is
            // asked in its task's topic alone.
            if *action == ApprovalAction::Run && task.is_some() {
                continue;
            }
            if let Some(index) = carrier(entries.iter().copied(), *at) {
                carried[index].push(id.to_string());
            }
        }
        let mut rows: Vec<ChatRow> = Vec::new();
        let mut queued: Vec<ChatRow> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if held_kind(entry) {
                // ^ A run of holds is folded where it starts (`hold_rows`).
                if index == 0 || !held_kind(entries[index - 1]) {
                    let run = entries[index..].iter().take_while(|entry| held_kind(entry));
                    hold_rows(&mut rows, &run.copied().collect::<Vec<_>>(), names);
                }
                continue;
            }
            match &entry.event {
                // ^ wsx's own lines (events) are the lead's: the log keeps them, no row shows them,
                // but a look, which is the task's message to the owner.
                ChatEvent::Message {
                    from: Author::Events,
                    short,
                    ..
                } => {
                    if let Some(row) = look_row(entry, short) {
                        push_row(&mut rows, row);
                    }
                }
                ChatEvent::Message { from, text, .. } => {
                    let row = message_row(entry, from, text);
                    match row {
                        Some(row) if row.id.is_some_and(|id| waiting.contains(&id)) => {
                            queued.push(ChatRow {
                                queued: true,
                                ..row
                            })
                        }
                        Some(row) => push_row(&mut rows, row),
                        None => {}
                    }
                }
                ChatEvent::Reply { .. } => rows.extend(reply_row(
                    entry,
                    std::mem::take(&mut carried[index]),
                    &recaps,
                    asks,
                    names,
                    &said,
                )),
                _ => {
                    if let Some(row) = note_row(entry, names) {
                        push_row(&mut rows, row);
                    }
                }
            }
        }
        // ^ `entries` as given; `page` reads the states again from the whole log.
        let states = super::thread::message_states(entries.iter().copied());
        super::thread::set_message_states(&mut rows, &states);
        super::thread::set_message_states(&mut queued, &states);
        fill_quotes(&mut rows, entries.iter().copied());
        fill_quotes(&mut queued, entries.iter().copied());
        super::thread::place(&mut rows);
        stand_ins(&mut rows, entries);
        rows.extend(queued);
        rows
    }

    /// The name of each stand-in reply of `entries`: "Stand-in · <model>", the model of its stored
    /// usage, which only the last entry of a run carries (an agent's name when none does).
    fn stand_in_names(entries: &[&ChatEntry]) -> HashMap<u64, String> {
        let (mut model, mut names) = (String::new(), HashMap::new());
        for entry in entries.iter().rev() {
            if let ChatEvent::Reply {
                id,
                provisional: Some(agent),
                usage,
                ..
            } = &entry.event
            {
                if let Some(usage) = usage.as_ref().filter(|usage| !usage.model.is_empty()) {
                    model.clone_from(&usage.model);
                }
                let named = if model.is_empty() { agent } else { &model };
                names.insert(*id, format!("Stand-in \u{b7} {named}"));
            }
        }
        names
    }

    /// The name of the stand-in reply `id` of `log` (`stand_in_names`): the web's push title.
    pub fn stand_in_name(log: &[ChatEntry], id: u64) -> Option<String> {
        let entries: Vec<&ChatEntry> = log.iter().collect();
        stand_in_names(&entries).remove(&id)
    }

    /// A stand-in's reply is named by `stand_in_names` and is superseded once a reply of the lead
    /// answers a message it answered.
    fn stand_ins(rows: &mut [ChatRow], entries: &[&ChatEntry]) {
        let mut names = stand_in_names(entries);
        for (at, entry) in entries.iter().enumerate() {
            let ChatEvent::Reply {
                id,
                answers,
                provisional: Some(_),
                ..
            } = &entry.event
            else {
                continue;
            };
            let by = entries[at + 1..]
                .iter()
                .find_map(|later| match &later.event {
                    ChatEvent::Reply {
                        id,
                        answers: lead,
                        provisional: None,
                        post: false,
                        ..
                    } if lead.iter().any(|answered| answers.contains(answered)) => Some(*id),
                    _ => None,
                });
            for row in rows.iter_mut().filter(|row| row.id == Some(*id)) {
                row.name = names.remove(id);
                row.superseded_by = by;
            }
        }
    }

    /// A look as the task's message: spoken by `#<n>`, with its pictures inline. It is in the task's
    /// topic once the chat is arranged (`thread::arrange`).
    fn look_row(entry: &ChatEntry, short: &[Short]) -> Option<ChatRow> {
        let look = short.iter().find(|short| !short.pictures.is_empty())?;
        let task = look.task?;
        Some(ChatRow {
            task: Some(task),
            pictures: look.pictures.clone(),
            parts: look.parts.clone(),
            ..ChatRow::said(
                row_key(entry, "look"),
                entry,
                Speaker::Agent,
                format!("#{task}"),
                &look.text,
            )
        })
    }

    /// Draw each row's quote line from the entry it quotes, and its thread card's words from the
    /// thread's root, where `log` holds them.
    fn fill_quotes<'a>(rows: &mut [ChatRow], log: impl Iterator<Item = &'a ChatEntry> + Clone) {
        let words_of = |id| {
            let entry = log.clone().find(|entry| entry.id() == Some(id))?;
            Some(first_line(entry.text().unwrap_or_default())).filter(|line| !line.is_empty())
        };
        for about in rows.iter_mut().filter_map(|row| row.about.as_mut()) {
            if let Some(id) = about.unread_root() {
                about.words = words_of(id);
            }
        }
        for row in rows
            .iter_mut()
            .filter(|row| row.quoted.is_none() || row.kind == RowKind::Line)
        {
            let Some(id) = row.quoted_id else { continue };
            let Some(entry) = log.clone().find(|entry| entry.id() == Some(id)) else {
                continue;
            };
            let mut line = first_line(entry.text().unwrap_or_default());
            if line.is_empty() {
                line = format!("message {id}");
            }
            // ^ A root line for a thread older than the rows read says its root's words.
            if row.kind == RowKind::Line {
                row.text = line;
                row.quoted_id = None;
                continue;
            }
            let thread = entry.thread();
            if row.pointer {
                let place = match thread {
                    None => "in the main chat".to_string(),
                    // ^ A thread is named by what it is about: its root's first words.
                    Some(Thread::Message(root) | Thread::Reply(root)) => log
                        .clone()
                        .find(|entry| entry.id() == Some(root))
                        .map(|root| super::thread::first_words(root.text().unwrap_or_default(), 40))
                        .filter(|words| !words.is_empty())
                        .map_or_else(
                            || "in a thread".into(),
                            |words| format!("in {}", words.replace(':', "")),
                        ),
                };
                line = format!("Answered {place}: {line}");
            }
            row.quoted = Some(line);
            row.quoted_thread = thread.map(|thread| thread.to_string());
        }
    }

    /// What a host before the tag wrote after a turn that asked the owner: an events message
    /// "asked the owner: Approve push (a3)" and a post reply to it, "Asked you: ...". An approval shows
    /// once, as the tag of the lead's reply (`chat_rows`), so such a pair has no row; the old logs keep it.
    const OLD_ASK_LINE: &str = "asked the owner: ";

    fn without_ask_lines<'a>(entries: &[&'a ChatEntry]) -> Vec<&'a ChatEntry> {
        let old: HashSet<u64> = entries
            .iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message {
                    from: Author::Events,
                    id,
                    text,
                    ..
                } if text.starts_with(OLD_ASK_LINE) => Some(*id),
                _ => None,
            })
            .collect();
        entries
            .iter()
            .copied()
            .filter(|entry| match &entry.event {
                ChatEvent::Message { id, .. } => !old.contains(id),
                ChatEvent::Reply {
                    answers,
                    post: true,
                    ..
                } => answers.is_empty() || !answers.iter().all(|id| old.contains(id)),
                _ => true,
            })
            .collect()
    }

    /// The key of an entry's row: its kind and id, else its time.
    fn row_key(entry: &ChatEntry, kind: &str) -> String {
        match entry.id() {
            Some(id) => format!("{kind}-{id}"),
            None => format!("{kind}-{}", entry.unix_ms),
        }
    }

    /// A peer chat's directory, when it has one.
    fn peer_dir(party: &Party) -> Option<ChatDir> {
        ChatDir::existing(party.name()).ok().flatten()
    }

    /// A peer's name as a chat: its title, else its id.
    pub(super) fn peer_name(party: &Party) -> String {
        peer_dir(party)
            .map(|dir| super::chats::title(&dir))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| party.name().to_string())
    }

    /// What a peer's words are under: its agent's name.
    fn peer_lead(party: &Party) -> String {
        peer_dir(party).map_or_else(
            || party.name().to_string(),
            |dir| super::chats::lead_name_in(&dir),
        )
    }

    /// The row of a message from the owner, a chat or a chat. Events have `event_rows`; a recap
    /// request shows nothing.
    fn message_row(entry: &ChatEntry, from: &Author, text: &str) -> Option<ChatRow> {
        let key = row_key(entry, "message");
        let peer = match from {
            Author::Owner => {
                return Some(ChatRow::said(
                    key,
                    entry,
                    Speaker::Owner,
                    "You".into(),
                    text,
                ))
            }
            Author::Peer { from, .. } => from,
            Author::Events | Author::Recap => return None,
        };
        talk(key, entry, peer, Some(peer), "", text)
    }

    /// The row of what another chat and the lead said to each other, the line `with <name>` that opens
    /// to the words (`from` is the writer when the other chat wrote, none when the lead did; `push_row`
    /// joins a run with one chat, both ways). Empty words (`-`) show nothing. ref: docs/tasks.md "Chat host"
    fn talk(
        key: String,
        entry: &ChatEntry,
        with: &Party,
        from: Option<&Party>,
        own: &str,
        text: &str,
    ) -> Option<ChatRow> {
        let text = text.trim();
        if says_nothing(text) {
            return None;
        }
        let name = peer_name(with);
        Some(ChatRow {
            author: Some(Speaker::Peer(with.clone())),
            tag: Some(format!("with {name}")),
            said: vec![Said {
                name: from.map_or_else(|| own.to_string(), peer_lead),
                peer: from.map(Party::key),
                unix_ms: entry.unix_ms,
                text: text.to_string(),
            }],
            name: Some(name),
            ..ChatRow::new(RowKind::Talk, key, entry, String::new())
        })
    }

    /// `row` after the rows shown, a `Talk` joined to the `Talk` with the same chat before it: one line
    /// for an exchange, whichever way each message went, which keeps its first key and takes the last
    /// time. Any other row, or another chat's talk, starts a new line.
    fn push_row(rows: &mut Vec<ChatRow>, row: ChatRow) {
        match rows.last_mut() {
            Some(last)
                if row.kind == RowKind::Talk
                    && last.kind == RowKind::Talk
                    && last.author == row.author =>
            {
                last.said.extend(row.said);
                last.unix_ms = row.unix_ms;
            }
            _ => rows.push(row),
        }
    }

    /// The row of a chat reply. `approvals`: the ids of the approvals it carries. `said`:
    /// the messages of the window, which tell what the reply answers.
    ///
    /// Every reply that says something is a bubble. A host's quiet post is a muted line, a pointer
    /// is a bubble of its quote line alone, and a reply that says nothing (`-`) has no row unless it
    /// carries an approval. ref: docs/tasks.md "Chat host"
    fn reply_row(
        entry: &ChatEntry,
        approvals: Vec<String>,
        recaps: &HashSet<u64>,
        asks: &[OpenAsk],
        names: &Names,
        said: &HashMap<u64, &ChatEvent>,
    ) -> Option<ChatRow> {
        let ChatEvent::Reply {
            answers,
            text,
            quiet,
            id,
            provisional,
            post,
            level,
            see,
            about,
            ..
        } = &entry.event
        else {
            return None;
        };
        // ^ The phone reminder is a post only for the push watch (`waiting_task`): the owner's chat has
        // the task's card.
        if *post && waiting_task(text).is_some() {
            return None;
        }
        let mine = ChatRow::said(
            row_key(entry, "reply"),
            entry,
            Speaker::Agent,
            names.own.to_string(),
            text,
        );
        if let Some(see) = see {
            return Some(ChatRow {
                quoted_id: Some(*see),
                quote: None,
                pointer: true,
                ..mine
            });
        }
        if approvals.is_empty() {
            if says_nothing(text) {
                return None;
            }
            if *quiet {
                return Some(ChatRow {
                    kind: RowKind::Line,
                    author: None,
                    name: None,
                    quote: None,
                    ..mine
                });
            }
        }
        // ^ A pushed need is about the task whose event it answers: its row is that task's again.
        let task = post
            .then(|| {
                answers
                    .iter()
                    .rev()
                    .find_map(|id| match said.get(id) {
                        Some(ChatEvent::Message { short, .. }) => {
                            short.iter().rev().find_map(|short| short.task)
                        }
                        _ => None,
                    })
                    .or_else(|| waiting_task(text))
            })
            .flatten();
        Some(ChatRow {
            tag: answers
                .iter()
                .any(|id| recaps.contains(id))
                .then(|| "Recap".into()),
            task,
            asks: asks.iter().any(|ask| ask.id == *id),
            post: *post,
            level: *level,
            approvals,
            provisional: provisional.clone(),
            about: about.map(|thread| About {
                thread: thread.to_string(),
                words: None,
            }),
            ..mine
        })
    }

    /// The one task `text` is about: every `#<n>` in it names the same one. Quoted lines are not
    /// read.
    pub(super) fn named_task(text: &str) -> Option<u32> {
        let mut named = None;
        for line in text.lines().filter(|line| !line.starts_with('>')) {
            for part in line.split('#').skip(1) {
                let digits =
                    part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let Ok(task) = part[..digits].parse::<u32>() else {
                    continue;
                };
                if named.replace(task).is_some_and(|other| other != task) {
                    return None;
                }
            }
        }
        named
    }

    /// The task a reminder post names: "<project> #598 waits on you for 4 h 0 min: ..." (`stall::owner_wait`).
    pub fn waiting_task(text: &str) -> Option<u32> {
        let event = format!(" {}", super::stall::REMINDER_EVENT);
        named_task(text.split_once(&event)?.0)
    }

    /// The row of what the lead itself did: a message it sent, a pause, a new conversation or a
    /// stop. The other entries have none.
    fn note_row(entry: &ChatEntry, names: &Names) -> Option<ChatRow> {
        match &entry.event {
            // ^ An empty `sent` (older hosts logged one without --json) shows nothing.
            ChatEvent::Sent { text, .. } if text.trim().is_empty() => None,
            ChatEvent::Sent { to, text, .. } => talk(
                row_key(entry, "sent"),
                entry,
                &Party::from_key(to),
                None,
                names.own,
                text,
            ),
            ChatEvent::Limit { .. } => Some(ChatRow::new(
                RowKind::Note,
                row_key(entry, "limit"),
                entry,
                limit_words(&entry.event, names.own, true)?,
            )),
            ChatEvent::Stopped { reason } => Some(ChatRow {
                danger: true,
                ..ChatRow::new(
                    RowKind::Note,
                    row_key(entry, "stopped"),
                    entry,
                    format!("{} stopped: {reason}", names.own),
                )
            }),
            // ^ A fork as one note in each chat; closing the new chat before it owns a task undoes
            // it (docs/tasks.md "Lead").
            ChatEvent::Forked { to, .. } => Some(ChatRow::new(
                RowKind::Note,
                row_key(entry, &format!("forked-{to}")),
                entry,
                format!("\u{2442} Forked to {to}"),
            )),
            ChatEvent::ForkedFrom { from, .. } => Some(ChatRow::new(
                RowKind::Note,
                row_key(entry, &format!("forked-from-{from}")),
                entry,
                format!("\u{2442} Forked from {from}"),
            )),
            ChatEvent::ForkUndone { to } => Some(ChatRow::new(
                RowKind::Note,
                row_key(entry, &format!("fork-undone-{to}")),
                entry,
                format!("\u{2442} Fork to {to} undone"),
            )),
            ChatEvent::CopyEnded { applied, files } => {
                let files = crate::private_copy::files(*files as usize);
                Some(ChatRow::new(
                    RowKind::Note,
                    row_key(entry, "copy"),
                    entry,
                    match applied {
                        true => format!("Applied {files} to the project, not committed"),
                        false => format!("Dropped the changes to {files}"),
                    },
                ))
            }
            ChatEvent::DeployEnded {
                release,
                ok,
                commit,
                live,
                since,
                at,
            } => {
                let mut row = ChatRow::new(
                    RowKind::Note,
                    row_key(entry, DEPLOY_NOTE),
                    entry,
                    deploy_end_words(*release, *ok, commit, live),
                );
                row.deploy = Some(DeployEnd {
                    release: *release,
                    ok: *ok,
                    commit: commit.clone(),
                    since: since.clone(),
                    live: live.clone(),
                    at: *at,
                });
                Some(row)
            }
            ChatEvent::MoveFailed { to, reason, .. } => Some(ChatRow::new(
                RowKind::Note,
                row_key(entry, &format!("move-failed-{to}")),
                entry,
                format!("\u{2442} Not forked to {to}: {reason}; say it again"),
            )),
            _ => None,
        }
    }

    /// The note a deploy's end leaves, led by its mark (`DEPLOY_NOTE`: a renderer colors it): the
    /// tasks it put live (`✓ #640 live`), else the commit (`✓ deployed 7f1d963c`) or `✗ deploy failed`.
    fn deploy_end_words(release: bool, ok: bool, commit: &str, live: &[u32]) -> String {
        let (kind, done) = match release {
            true => ("release", "released"),
            false => ("deploy", "deployed"),
        };
        match (ok, live.is_empty()) {
            (false, _) => format!("\u{2717} {kind} failed"),
            (true, true) => format!("\u{2713} {done} {}", commit.get(..8).unwrap_or(commit)),
            (true, false) => {
                let tasks: Vec<String> = live.iter().map(|id| format!("#{id}")).collect();
                format!("\u{2713} {} live", tasks.join(" "))
            }
        }
    }

    /// The key prefix of a deploy's end row: its mark is colored and the time follows (web `Note`,
    /// TUI `deploy_end_line`).
    pub const DEPLOY_NOTE: &str = "deployed";

    /// Whether an entry is a hold: the lead stopped, paused or resumed, or began a new
    /// conversation.
    fn held_kind(entry: &ChatEntry) -> bool {
        matches!(
            entry.event,
            ChatEvent::Stopped { .. } | ChatEvent::Limit { .. } | ChatEvent::Rotated { .. }
        )
    }

    /// The rows of a run of hold entries with nothing shown between them. Those of one reason (a
    /// stop's, or the reason of the new conversation it brought) fold into one row when they hold
    /// twice or more: `wsx stopped 3 times: <reason>; next try 10:11`. A run of usage limits with
    /// no stop folds the same way. Else each entry has its own row (`note_row`).
    fn hold_rows(rows: &mut Vec<ChatRow>, run: &[&ChatEntry], names: &Names) {
        let mut segment: Vec<&ChatEntry> = Vec::new();
        let mut reason: Option<&str> = None;
        for entry in run {
            let own = match &entry.event {
                ChatEvent::Stopped { reason } => Some(reason.as_str()),
                ChatEvent::Rotated {
                    reason: Some(reason),
                    ..
                } => Some(reason.as_str()),
                _ => None,
            };
            if matches!(entry.event, ChatEvent::Rotated { reason: None, .. })
                || own.is_some_and(|own| !segment.is_empty() && reason != Some(own))
            {
                fold_segment(rows, &segment, reason, names);
                segment.clear();
                reason = None;
            }
            reason = own.or(reason);
            segment.push(entry);
        }
        fold_segment(rows, &segment, reason, names);
    }

    /// One segment of `hold_rows`: `reason` is the stop's, none for a run of limits alone, whose
    /// notes say the pause and its end.
    fn fold_segment(
        rows: &mut Vec<ChatRow>,
        segment: &[&ChatEntry],
        reason: Option<&str>,
        names: &Names,
    ) {
        let stops = segment
            .iter()
            .filter(|entry| matches!(entry.event, ChatEvent::Stopped { .. }))
            .count();
        let (Some(first), Some(last)) = (segment.first(), segment.last()) else {
            return;
        };
        let Some(reason) = reason.filter(|_| stops >= 2) else {
            rows.extend(segment.iter().filter_map(|entry| note_row(entry, names)));
            return;
        };
        // ^ How the run ended: paused until a time, or neither (a stop with no pause).
        let until = segment.iter().rev().find_map(|entry| match &entry.event {
            ChatEvent::Limit { until, .. } => {
                Some(until.as_deref().map(|until| limit_time(until).0))
            }
            ChatEvent::Stopped { .. } => Some(None),
            _ => None,
        });
        let own = names.own;
        let text = match until {
            Some(Some(until)) => format!("{own} stopped {stops} times: {reason}; next try {until}"),
            _ => format!("{own} stopped {stops} times: {reason}"),
        };
        // ^ The first entry keys the row, the last gives its time: a run that grows keeps its row.
        rows.push(ChatRow {
            danger: true,
            unix_ms: last.unix_ms,
            ..ChatRow::new(RowKind::Note, row_key(first, "held"), first, text)
        });
    }

    /// When the lead's usage limit lifts, while it lasts: the newest limit entry says a time.
    pub fn paused_until(log: &[ChatEntry]) -> Option<String> {
        log.iter().rev().find_map(|entry| match &entry.event {
            ChatEvent::Limit { until, .. } => Some(
                until
                    .as_deref()
                    .map(|until| limit_time(until).0.to_string()),
            ),
            _ => None,
        })?
    }

    /// A limit's `until` as its time and the cause it may carry. Entries written before `why` kept the
    /// cause in `until`, "01:30 (no stand-in answers; the local model does not answer at ...)": the time
    /// is what comes before the bracket, the cause what follows the semicolon. A new entry is its time.
    pub fn limit_time(until: &str) -> (&str, Option<&str>) {
        let Some((time, rest)) = until.split_once(" (no stand-in answers") else {
            return (until, None);
        };
        let cause = rest
            .strip_suffix(')')
            .map(|rest| rest.strip_prefix(';').unwrap_or(rest).trim())
            .filter(|cause| !cause.is_empty());
        (time, cause)
    }

    /// What the log's note and the line over the composer say of a limit: "Claude is limited until 14:00 · a local
    /// stand-in answers meanwhile", "... · no stand-in answers" (the note adds the cause after a colon, `why`), or
    /// "Claude is back".
    fn limit_words(event: &ChatEvent, own: &str, why: bool) -> Option<String> {
        let ChatEvent::Limit {
            until,
            agent,
            stand_in,
            why: cause,
        } = event
        else {
            return None;
        };
        let mut who = agent.clone().unwrap_or_else(|| own.to_string());
        if let Some(first) = who.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        let Some(until) = until else {
            return Some(format!("{who} is back"));
        };
        let (until, old_cause) = limit_time(until);
        let meanwhile = match cause.as_deref().or(old_cause).filter(|_| why) {
            _ if *stand_in => "a local stand-in answers meanwhile".to_string(),
            Some(cause) => format!("no stand-in answers: {cause}"),
            None => "no stand-in answers".to_string(),
        };
        Some(format!("{who} is limited until {until} \u{b7} {meanwhile}"))
    }

    /// The one line over the composer while the lead is at its usage limit (`paused_until`).
    pub fn limit_line(log: &[ChatEntry], own: &str) -> Option<String> {
        paused_until(log)?;
        log.iter()
            .rev()
            .find_map(|entry| limit_words(&entry.event, own, false))
    }

    mod chat_older {
        //! The part of a chat's log older than its window that the Threads list needs (`Window::Threads`):
        //! every entry that has a place, each thread's root, the thread reads and the moves. The list is
        //! made from the whole log: a thread whose entries are all older than the newest `CHAT_ENTRIES`
        //! is still listed. A full parse of a log of up to 16 MiB for each read took about 0.5 s (release,
        //! 6 MB), the newest window 16 ms, so each file is read once and later reads take only what was
        //! appended. docs/tasks.md "Log window"

        use std::collections::{HashMap, HashSet};
        use std::io::{Read, Seek, SeekFrom};
        use std::path::{Path, PathBuf};
        use std::sync::Mutex;

        use crate::task::chat_host::{apply_moves, ChatEntry, ChatEvent, Thread};
        use crate::task::store::{contains_bytes, ChatDir};

        /// What one log file holds, as far as it has been read.
        #[derive(Default)]
        struct Seen {
            /// The file's length read, and its first bytes: a file that shrank or begins otherwise is
            /// another one (a rolled log's name is reused).
            len: u64,
            head: Vec<u8>,
            /// Where each message and reply is: `id` to the line's offset and length.
            lines: HashMap<u64, (u64, usize)>,
            /// The entries that place something: with a thread, a thread read, a move.
            marks: Vec<ChatEntry>,
        }

        #[derive(serde::Deserialize)]
        struct Probe {
            id: Option<u64>,
        }

        static SEEN: Mutex<Vec<(PathBuf, Seen)>> = Mutex::new(Vec::new());
        const HEAD_BYTES: usize = 64;

        /// Read `file` on from where `seen` stopped.
        fn catch_up(file: &Path, seen: &mut Seen) {
            let Ok(mut open) = std::fs::File::open(file) else {
                return *seen = Seen::default();
            };
            let len = open.metadata().map_or(0, |meta| meta.len());
            let mut head = vec![0; HEAD_BYTES.min(len as usize)];
            let same = open.read_exact(&mut head).is_ok()
                && len >= seen.len
                && head.starts_with(&seen.head[..seen.head.len().min(head.len())]);
            if !same {
                *seen = Seen::default();
            }
            if seen.head.len() < head.len() {
                seen.head = head;
            }
            let mut bytes = Vec::new();
            if open.seek(SeekFrom::Start(seen.len)).is_err()
                || open.read_to_end(&mut bytes).is_err()
            {
                return;
            }
            // ^ Whole lines only: the one being written is read with the next.
            let end = bytes
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |at| at + 1);
            let mut at = 0;
            for line in bytes[..end].split(|byte| *byte == b'\n') {
                let start = seen.len + at as u64;
                at += line.len() + 1;
                // ^ Only a line that places something is parsed whole; any other gives its id alone.
                if !(contains_bytes(line, b"thread") || contains_bytes(line, b"moved")) {
                    if let Ok(Probe { id: Some(id) }) = serde_json::from_slice(line) {
                        seen.lines.insert(id, (start, line.len()));
                    }
                    continue;
                }
                let Some(entry) = ChatEntry::read(line) else {
                    continue;
                };
                if let Some(id) = entry.id() {
                    seen.lines.insert(id, (start, line.len()));
                }
                let mark = matches!(
                    entry.event,
                    ChatEvent::Moved { .. } | ChatEvent::ThreadRead { .. }
                );
                if mark || entry.thread().is_some() {
                    seen.marks.push(entry);
                }
            }
            seen.len += end as u64;
        }

        /// Run `body` on what each log file of `dir` holds, each read on to its end first.
        fn with_files<T>(dir: &ChatDir, body: impl FnOnce(&[(PathBuf, Seen)]) -> T) -> T {
            let files = dir.all_log_files();
            let mut taken: Vec<(PathBuf, Seen)> = {
                let mut all = SEEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut *all)
                    .into_iter()
                    .partition(|(path, _)| path.parent() == Some(dir.path.as_path()));
                *all = rest;
                mine
            };
            // ^ Taken out while read, so another chat's read does not wait for this one's.
            taken.retain(|(path, _)| files.contains(path));
            for file in &files {
                if !taken.iter().any(|(path, _)| path == file) {
                    taken.push((file.clone(), Seen::default()));
                }
            }
            taken.sort_by_key(|(path, _)| files.iter().position(|each| each == path));
            for (path, seen) in &mut taken {
                catch_up(path, seen);
            }
            let out = body(&taken);
            SEEN.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(taken);
            out
        }

        /// The entries `ids` name, from whichever file holds them.
        fn fetch(taken: &[(PathBuf, Seen)], ids: &HashSet<u64>) -> Vec<ChatEntry> {
            let mut found = Vec::new();
            for (path, seen) in taken {
                let wanted: Vec<(u64, usize)> = ids
                    .iter()
                    .filter_map(|id| seen.lines.get(id).copied())
                    .collect();
                let Some(mut open) = (!wanted.is_empty())
                    .then(|| std::fs::File::open(path).ok())
                    .flatten()
                else {
                    continue;
                };
                for (start, len) in wanted {
                    let mut line = vec![0; len];
                    if open.seek(SeekFrom::Start(start)).is_ok()
                        && open.read_exact(&mut line).is_ok()
                    {
                        found.extend(ChatEntry::read(&line));
                    }
                }
            }
            found
        }

        /// The entries of `dir`'s log that its Threads list needs and `window` (the entries the chat
        /// shows) does not hold: those with a place, the entries a move names, each
        /// thread's root, and `roots` (the messages and replies the tasks of a thread name). In time
        /// order, with the moves applied.
        pub fn threads(dir: &ChatDir, window: &[&ChatEntry], roots: &[u64]) -> Vec<ChatEntry> {
            let held: HashSet<u64> = window.iter().filter_map(|entry| entry.id()).collect();
            let from = window.first().map_or(u64::MAX, |entry| entry.unix_ms);
            with_files(dir, |taken| {
                let marks: Vec<&ChatEntry> =
                    taken.iter().flat_map(|(_, seen)| &seen.marks).collect();
                let mut wanted: HashSet<u64> = roots.iter().copied().collect();
                for entry in &marks {
                    match (&entry.event, entry.thread()) {
                        (ChatEvent::Moved { ids, .. }, _) => wanted.extend(ids),
                        (_, Some(Thread::Message(id) | Thread::Reply(id))) => {
                            wanted.insert(id);
                        }
                        _ => {}
                    }
                }
                wanted.retain(|id| !held.contains(id));
                let mut older: Vec<ChatEntry> = marks
                    .into_iter()
                    .filter(|entry| match entry.id() {
                        Some(id) => !held.contains(&id),
                        None => entry.unix_ms < from,
                    })
                    .cloned()
                    .collect();
                let have: HashSet<u64> = older.iter().filter_map(ChatEntry::id).collect();
                wanted.retain(|id| !have.contains(id));
                older.extend(fetch(taken, &wanted));
                older.sort_by_key(|entry| entry.unix_ms);
                apply_moves(&mut older);
                older
            })
        }

        /// The entries `ids` name, of any age: what a row of the Threads list quotes.
        pub fn holding(dir: &ChatDir, ids: &[u64]) -> Vec<ChatEntry> {
            with_files(dir, |taken| fetch(taken, &ids.iter().copied().collect()))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// An older page starts at a message or reply, so the next page has an older id to read
        /// around, and a page past `CHAT_ENTRIES` still reaches the message it is read around.
        #[test]
        fn a_page_around_a_message_starts_at_an_id_and_reaches_it() {
            let entry = |mut value: serde_json::Value| {
                value["unix_ms"] = 1.into();
                serde_json::from_value::<ChatEntry>(value).unwrap()
            };
            let message = |id: u64| {
                entry(
                    serde_json::json!({"kind": "message", "id": id, "from": "owner", "text": "m"}),
                )
            };
            let event = || entry(serde_json::json!({"kind": "rotated", "tokens": 1}));
            let log = [message(1), event(), event(), message(2)];
            let (page, skipped) = chat_window(&log, &Window::Around(2, 1), &Names { own: "p" });
            assert_eq!((page[0].id(), page.len(), skipped), (Some(1), 4, 0));

            let log: Vec<ChatEntry> = (1..=300).map(message).collect();
            let (page, skipped) = chat_window(&log, &Window::Around(300, 250), &Names { own: "p" });
            assert_eq!((page.len(), skipped), (251, 49));
            assert_eq!(page.last().and_then(|entry| entry.id()), Some(300));
        }

        /// A deploy's end is one note: the tasks it put live, else its kind done or failed.
        #[test]
        fn a_deploys_end_is_one_note_with_the_tasks_it_put_live() {
            let say = |event: serde_json::Value| {
                let mut value = serde_json::json!({"unix_ms": 1, "kind": "deploy_ended"});
                value
                    .as_object_mut()
                    .unwrap()
                    .extend(event.as_object().unwrap().clone());
                let entry = serde_json::from_value::<ChatEntry>(value).unwrap();
                let rows = chat_rows(&[&entry], &[], &[], &[], &Names { own: "p" });
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].kind, RowKind::Note);
                rows[0].text.clone()
            };
            let end = |release: bool, ok: bool, live: &[u32]| serde_json::json!({"release": release, "ok": ok, "commit": "7f1d963c0000", "live": live});
            assert_eq!(say(end(false, true, &[640])), "\u{2713} #640 live");
            assert_eq!(
                say(end(false, true, &[640, 641])),
                "\u{2713} #640 #641 live"
            );
            assert_eq!(say(end(true, true, &[])), "\u{2713} released 7f1d963c");
            assert_eq!(say(end(false, false, &[])), "\u{2717} deploy failed");
        }

        /// What the note opens onto is data of the row, from the event: its tasks and its range. An
        /// event from before the range was stored has its tasks and no range.
        #[test]
        fn a_deploy_note_carries_its_tasks_and_range() {
            let deploy = |event: serde_json::Value| {
                let mut value = serde_json::json!({"unix_ms": 1, "kind": "deploy_ended"});
                value
                    .as_object_mut()
                    .unwrap()
                    .extend(event.as_object().unwrap().clone());
                let entry = serde_json::from_value::<ChatEntry>(value).unwrap();
                let rows = chat_rows(&[&entry], &[], &[], &[], &Names { own: "p" });
                rows[0].deploy.clone().expect("a deploy note has its data")
            };
            let new = deploy(
                serde_json::json!({"release": false, "ok": true, "commit": "7f1d963c0000",
            "live": [640, 641], "since": "3a91c0de1111", "at": 5000}),
            );
            assert_eq!(
                (new.live, new.since.as_deref(), new.at, new.commit.as_str()),
                (vec![640, 641], Some("3a91c0de1111"), 5000, "7f1d963c0000")
            );
            let old = deploy(
                serde_json::json!({"release": true, "ok": false, "commit": "7f1d963c0000", "live": [640]}),
            );
            assert_eq!(
                (old.live, old.since, old.at, old.ok, old.release),
                (vec![640], None, 0, false, true)
            );
        }
    }
}

#[allow(dead_code)]
pub mod chats {
    //! Chats: a chat with a name and a goal. Each is `tasks/chats/<name>/` (the name is its id,
    //! unique on the machine) with its own log, `notes/`, an optional `goal.md` and `chat.json
    //! {agent?, repos}`. A repo's `home.json` names its main chat, the owner's choice (`set_main`),
    //! which hears what no open chat owns. The repo (files, tasks, rules, memory) is shared; a chat reaches another's context by
    //! search or by `say`. ref: docs/tasks.md "Chats"

    use super::chat_host::ApprovalLine;
    use super::store::{self, ChatDir};
    use anyhow::{bail, Context, Result};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use std::collections::HashSet;

    /// The chat's goal: one line of what it is about now, in its agent's instructions. The first owner
    /// message seeds it, the chat's own agent rewrites it (`wsx chat goal`); a changed goal reaches the
    /// agent at its next turn.
    const GOAL_FILE: &str = "goal.md";
    /// Written by `chat close`; its host leaves. The notes and the log stay.
    pub const CLOSED_FILE: &str = "closed";
    /// `{agent?}`: the name of the `[[agents]]` entry the chat runs on; none runs the lead's.
    pub const CHAT_FILE: &str = "chat.json";
    pub const MAX_GOAL_BYTES: usize = 8 * 1024;
    pub const MAX_NAME_CHARS: usize = 24;
    /// A chat's shown title (`rename`), in characters.
    pub const MAX_TITLE_CHARS: usize = 40;

    /// A chat's name: a lowercase letter, then lowercase letters, digits and `-`, as the end of its
    /// session label `task-<name>`; never `manager`.
    pub fn checked_name(name: &str) -> Result<&str> {
        let mut chars = name.chars();
        let valid = chars.next().is_some_and(|first| first.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && name.len() <= MAX_NAME_CHARS;
        if !valid {
            bail!("a chat's name is a lowercase letter, then letters, digits or -, at most {MAX_NAME_CHARS}: {name:?}");
        }
        if name == "manager" {
            bail!("`manager` is the project's first chat, not a name to create");
        }
        if name.starts_with(REPO_PREFIX) {
            bail!("a chat's name does not start with {REPO_PREFIX}, which names a repo's service: {name:?}");
        }
        Ok(name)
    }

    /// A repo service's session is `task-repo-<repo-id>`: no chat's `task-<name>` may equal it.
    const REPO_PREFIX: &str = "repo-";

    /// Why `name` cannot be the name of a new chat, in a phrase, or none: the New chat forms of the
    /// web and the TUI say it before they ask, with `open` the project's open chats. An empty name
    /// has no problem yet.
    pub fn name_problem(name: &str, open: &[String]) -> Option<String> {
        if name.is_empty() {
            None
        } else if name == "manager" {
            Some("manager: the project's first chat".into())
        } else if checked_name(name).is_err() {
            Some(format!(
                "{name}: a-z, 0-9 and -, up to {MAX_NAME_CHARS}, from a letter"
            ))
        } else {
            open.iter()
                .any(|each| each == name)
                .then(|| format!("{name}: already open"))
        }
    }

    /// Every chat folder of the machine, open or closed, by name.
    pub(super) fn machine_chats() -> Vec<ChatDir> {
        let Ok(entries) = std::fs::read_dir(store::chats_root()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| checked_name(name).is_ok())
            .collect();
        names.sort();
        names
            .iter()
            .filter_map(|name| ChatDir::existing(name).ok()?)
            .collect()
    }

    /// The chats that run in the repo `project_id`, open or closed, by name.
    pub fn all(project_id: &str) -> Vec<ChatDir> {
        machine_chats()
            .into_iter()
            .filter(|dir| repos(dir).iter().any(|repo| repo == project_id))
            .collect()
    }

    pub fn is_open(dir: &ChatDir) -> bool {
        !dir.path.join(CLOSED_FILE).exists()
    }

    /// The open chats of the repo, by name.
    pub fn open_chats(project_id: &str) -> Vec<ChatDir> {
        all(project_id).into_iter().filter(is_open).collect()
    }

    /// Where the router sends an owner message (docs/tasks.md "Router"): `/new <name>` forks the
    /// words after it into the new chat `name`. Anything else stays in the chat it was written in.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Route {
        New { name: String, text: String },
    }

    /// The router's rule: the owner's message `text`. `None` keeps it in the chat it was written in.
    /// An error is a `/new` with no words after it.
    pub fn route_rule(text: &str) -> Result<Option<Route>> {
        let text = text.trim_start();
        let split = |rest: &str| -> (String, String) {
            let rest = rest.trim_start();
            let (head, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            (head.to_string(), tail.trim().to_string())
        };
        if let Some(rest) = text
            .strip_prefix("/new")
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            let (name, words) = split(rest);
            checked_name(&name)?;
            if words.is_empty() {
                bail!("write the message after `/new {name}`: it is the new chat's first message");
            }
            return Ok(Some(Route::New { name, text: words }));
        }
        Ok(None)
    }

    /// The open chat of that name, or an error that says why there is none.
    pub fn open_chat(name: &str) -> Result<ChatDir> {
        match ChatDir::existing(name)? {
            Some(dir) if is_open(&dir) => Ok(dir),
            _ => bail!(no_open_chat(name)),
        }
    }

    /// `open_chat` for a caller whose reach is one project: the chat must run in it (`repos`, its own
    /// or one it joined). Another project's chat is answered as no chat is.
    pub fn open_chat_in(project_id: &str, name: &str) -> Result<ChatDir> {
        let dir = open_chat(name)?;
        if !repos(&dir).iter().any(|repo| repo == project_id) {
            bail!(no_open_chat(name));
        }
        Ok(dir)
    }

    fn no_open_chat(name: &str) -> String {
        format!("there is no open chat {name}; `wsx chat list` names them")
    }

    /// The names of the open chats of the machine: a task made in one repo by a chat of another
    /// belongs to that chat (`owner`).
    pub fn open_names() -> Vec<String> {
        machine_chats()
            .iter()
            .filter(|dir| is_open(dir))
            .map(|dir| dir.name().to_string())
            .collect()
    }

    /// The repo's name, from its store id, in a chat's name form.
    pub(super) fn repo_base(project_id: &str) -> String {
        let slug = project_id
            .rsplit_once('-')
            .filter(|(_, hash)| hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .map_or(project_id, |(slug, _)| slug);
        slug_name(slug)
    }

    /// `name` as a chat's name: lowercase letters, digits and `-`, from a letter, at most
    /// `MAX_NAME_CHARS`.
    pub(super) fn slug_name(name: &str) -> String {
        let mut slug: String = name
            .chars()
            .map(|c| match c.to_ascii_lowercase() {
                c if c.is_ascii_lowercase() || c.is_ascii_digit() => c,
                _ => '-',
            })
            .collect();
        slug = slug.trim_matches('-').to_string();
        if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
            slug.insert(0, 'r');
        }
        slug.truncate(MAX_NAME_CHARS - 3);
        let slug = slug.trim_end_matches('-');
        if slug == "manager" {
            "manager-repo".into()
        } else if let Some(rest) = slug.strip_prefix(REPO_PREFIX) {
            format!("rp-{rest}")
        } else {
            slug.to_string()
        }
    }

    /// The one ownership rule: a task (`TaskRecord::owner_chat`: the chat it moved to, else its
    /// maker) or an approval request (`chat`) of an open chat belongs to that chat; every other one,
    /// also one of a closed chat, belongs to the repo's main chat (`main`) when that is open, else to
    /// no chat. The chat hears the task's events and the request's decision, and its view shows the
    /// request and the task's looks.
    pub fn owner<'a>(
        made_by: Option<&'a str>,
        open: &[String],
        main: Option<&'a str>,
    ) -> Option<&'a str> {
        let is_open = |name: &&str| open.iter().any(|open| open == name);
        made_by.filter(is_open).or(main.filter(is_open))
    }

    /// The chat that looks at a list and the open chats and main chat it is told apart from:
    /// `owns` is `owner` for that chat, the one rule every list a chat shows reads (tasks,
    /// approvals, the web overview, the ledger).
    #[derive(Debug, Clone)]
    pub struct Viewer {
        name: String,
        open: Vec<String>,
        main: Option<String>,
    }

    impl Viewer {
        /// Chat `chat` of the repo, or its main chat for `None` (with none, a viewer with no name
        /// that owns nothing).
        pub fn new(project_id: &str, chat: Option<&str>) -> Self {
            let main = store::main_chat(project_id);
            Self::named(
                chat.or(main.as_deref()).unwrap_or_default(),
                open_names(),
                main.as_deref(),
            )
        }

        pub fn named(name: &str, open: Vec<String>, main: Option<&str>) -> Self {
            Self {
                name: name.to_string(),
                open,
                main: main.map(str::to_string),
            }
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        pub fn main(&self) -> Option<&str> {
            self.main.as_deref()
        }

        pub fn open(&self) -> &[String] {
            &self.open
        }

        /// Whether what `made_by` made belongs to this chat.
        pub fn owns(&self, made_by: Option<&str>) -> bool {
            owner(made_by, &self.open, self.main.as_deref()) == Some(self.name.as_str())
        }
    }

    /// The lines of `approvals.jsonl` that `viewer` shows: its own requests and their decisions.
    pub fn approvals_of(lines: Vec<ApprovalLine>, viewer: &Viewer) -> Vec<ApprovalLine> {
        let mine = |line: &ApprovalLine| match line {
            ApprovalLine::Request { chat, .. } => viewer.owns(chat.as_deref()),
            ApprovalLine::Decision { .. } | ApprovalLine::Ran { .. } => false,
        };
        let ids: HashSet<String> = lines
            .iter()
            .filter(|line| mine(line))
            .map(|line| line.id().to_string())
            .collect();
        lines
            .into_iter()
            .filter(|line| ids.contains(line.id()))
            .collect()
    }

    pub fn goal(dir: &ChatDir) -> String {
        store::read_bounded_if_exists(&dir.path.join(GOAL_FILE), MAX_GOAL_BYTES as u64)
            .ok()
            .flatten()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    }

    /// A goal as given: UTF-8 text, at most 8 KiB; an empty goal is no purpose.
    pub fn checked_goal(goal: &str) -> Result<&str> {
        if goal.len() > MAX_GOAL_BYTES {
            bail!("the chat's goal is larger than {MAX_GOAL_BYTES} bytes");
        }
        Ok(goal)
    }

    /// `chat.json`: the chat's own agent, the repos it runs in (the first is its own, where its
    /// host runs).
    #[derive(Debug, Default, Serialize, Deserialize)]
    pub(super) struct ChatFile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(super) agent: Option<String>,
        #[serde(default)]
        pub(super) repos: Vec<String>,
        /// The name the owner reads in place of the chat's id (`shown_name`); none shows the id.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub(super) title: String,
        /// The name of the chat's agent, picked once (`lead_name`); it is not the chat's name.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub(super) lead: String,
        /// The name the owner gave the agent (`rename`), read in place of `lead`; it may be one that
        /// another chat has.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub(super) owner_lead: String,
        /// A private chat: it runs on a local agent and its text never reaches a remote one. Set
        /// at creation, never off. ref: docs/tasks.md "Private chats"
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub(super) private: bool,
    }

    fn chat_file(dir: &ChatDir) -> ChatFile {
        store::read_bounded_if_exists(&dir.path.join(CHAT_FILE), 4096)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn write_chat_file(dir: &ChatDir, file: &ChatFile) -> Result<()> {
        crate::workspace::replace_private_file(
            &dir.path.join(CHAT_FILE),
            &serde_json::to_vec(file)?,
        )
    }

    /// Whether the chat is private: the one rule every path that could carry its text asks.
    pub fn is_private(dir: &ChatDir) -> bool {
        chat_file(dir).private
    }

    /// The name of the chat's own `[[agents]]` entry.
    pub fn entry_name(dir: &ChatDir) -> Option<String> {
        chat_file(dir).agent
    }

    /// The folders of every private chat of this Mac, open or closed.
    pub fn private_dirs() -> Vec<std::path::PathBuf> {
        machine_chats()
            .into_iter()
            .filter(is_private)
            .map(|dir| dir.path)
            .collect()
    }

    /// A chat as another chat's agent reads it: a private chat is its name and a mark, no words
    /// (the goal, its title, its last reply) of the owner's. The `row` fields kept are the ones a
    /// name needs. ref: docs/tasks.md "Private chats"
    pub fn hide_private(rows: &mut [Value]) {
        for row in rows.iter_mut().filter(|row| row["private"] == true) {
            let keep = ["name", "state", "private", "main"];
            row.as_object_mut()
                .expect("a row is an object")
                .retain(|key, _| keep.contains(&key.as_str()));
        }
    }

    /// The repos the chat runs in; the first is its own.
    pub fn repos(dir: &ChatDir) -> Vec<String> {
        chat_file(dir).repos
    }

    /// A chat that starts work in another project works in it from then on: the project joins its
    /// `repos` after its own, so the project's lists show the chat and its records reach it. True
    /// when it joined now. ref: docs/tasks.md "Chats"
    pub fn join(dir: &ChatDir, project_id: &str) -> Result<bool> {
        let repos = repos(dir);
        if repos.is_empty() || repos.iter().any(|id| id == project_id) {
            return Ok(false);
        }
        change_file(dir, |file| {
            // ^ Again under the lock: another writer may have added it since the read above.
            if !file.repos.iter().any(|id| id == project_id) {
                file.repos.push(project_id.to_string());
            }
        })?;
        Ok(true)
    }

    /// A chat's title as `rename` keeps it: trimmed, one line, at most `MAX_TITLE_CHARS`; empty
    /// clears it. The reason a title is refused is in the error.
    pub fn checked_title(title: &str) -> Result<&str> {
        one_line(title, "a chat's title", MAX_TITLE_CHARS)
    }

    /// The agent's name as the owner gives it (`rename`): as a title, at most `MAX_NAME_CHARS`.
    pub fn checked_lead(name: &str) -> Result<&str> {
        one_line(name, "a lead's name", MAX_NAME_CHARS)
    }

    fn one_line<'a>(text: &'a str, what: &str, most: usize) -> Result<&'a str> {
        let text = text.trim();
        if text.chars().any(char::is_control) {
            bail!("{what} is one line");
        }
        let chars = text.chars().count();
        if chars > most {
            bail!("{what} is at most {most} characters, this is {chars}");
        }
        Ok(text)
    }

    /// The name the owner reads for a chat, the one rule of every surface: its title, else for the
    /// repo's main chat `home` (the project's shown name), else the chat's id.
    pub fn shown_name(dir: &ChatDir, home: &str) -> String {
        shown_of(
            &chat_file(dir).title,
            dir.is_main().then_some(home),
            dir.name(),
        )
    }

    fn shown_of(title: &str, home: Option<&str>, id: &str) -> String {
        [title, home.unwrap_or_default(), id]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or(id)
            .to_string()
    }

    /// What the owner calls an open chat (`title`) and its agent (`lead`); the id, its folder and
    /// every reference stay. None leaves a name as it is; empty clears it, back to the id and to the
    /// word the agent was given. Returns the title kept and the agent's name. The repo's main chat
    /// with no title is named by its project.
    pub fn rename(name: &str, title: Option<&str>, lead: Option<&str>) -> Result<(String, String)> {
        let title = title.map(checked_title).transpose()?;
        let lead = lead.map(checked_lead).transpose()?;
        let dir = open_chat(name)?;
        let file = change_file(&dir, |file| {
            if let Some(title) = title {
                file.title = title.to_string();
            }
            if let Some(lead) = lead {
                file.owner_lead = lead.to_string();
            }
        })?;
        Ok((file.title, lead_name_in(&dir)))
    }

    /// The chat's title, empty when it has none.
    pub fn title(dir: &ChatDir) -> String {
        chat_file(dir).title
    }

    /// The names the open chats of the machine hold: each one's picked word, id and title, and apart
    /// from those the names the owner gave their agents. `except` is left out: a chat is not taken by
    /// itself.
    fn held_names(except: &ChatDir) -> (HashSet<String>, HashSet<String>) {
        let (mut held, mut given) = (HashSet::new(), HashSet::new());
        for dir in machine_chats()
            .into_iter()
            .filter(|dir| is_open(dir) && dir.name() != except.name())
        {
            let file = chat_file(&dir);
            held.extend([file.lead, file.title, dir.name().to_string()]);
            given.insert(file.owner_lead);
        }
        (held, given)
    }

    /// A word of `WORDS` at random that `held` has not, else one with a number (`Otter 2`).
    fn free_name(held: &HashSet<String>) -> String {
        use std::hash::{BuildHasher, Hasher};
        let words = &LEAD_NAMES;
        let start = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish() as usize
            % words.len();
        let free = (0..words.len())
            .map(|offset| words[(start + offset) % words.len()])
            .find(|word| !held.contains(*word));
        free.map_or_else(
            || {
                let word = words[start];
                (2..)
                    .map(|n| format!("{word} {n}"))
                    .find(|name| !held.contains(name))
                    .expect("a number is free")
            },
            str::to_string,
        )
    }

    /// Change a chat's `chat.json` under the lock its names are written under, so no writer loses
    /// another's change.
    fn change_file(dir: &ChatDir, change: impl FnOnce(&mut ChatFile)) -> Result<ChatFile> {
        // ^ A writer that may not write beside the chat's folder changes it unlocked.
        let _lock = names_lock().ok();
        let mut file = chat_file(dir);
        change(&mut file);
        write_named(dir, &file)?;
        Ok(file)
    }

    fn names_lock() -> Result<std::fs::File> {
        store::open_locked(
            &store::chats_root().join("names.lock"),
            std::fs::OpenOptions::new().write(true).create(true),
        )
    }

    /// `chat.json` of `dir` with its lead's name set: one word at random that no open chat of the
    /// machine holds, taken and written under one lock so two readers cannot take the same word.
    /// An unwritable folder (a sandboxed reader) is an error. A chat whose name is kept and not held
    /// by another keeps it.
    fn named_file(dir: &ChatDir, set: impl FnOnce(&mut ChatFile)) -> Result<ChatFile> {
        let _lock = names_lock()?;
        // ^ Read under the lock: another writer may have named the chat since it was last read.
        let mut file = chat_file(dir);
        set(&mut file);
        let (mut held, given) = held_names(dir);
        // ^ A name the owner gave may repeat: it takes no chat's word from it, only from a new pick.
        if file.lead.is_empty() || held.contains(&file.lead) {
            held.extend(given);
            file.lead = free_name(&held);
        }
        write_named(dir, &file)?;
        Ok(file)
    }

    /// `lead_name` of `dir` as a surface without the project's settings reads it: the main chat's
    /// `tasks.lead.name` is looked up in the config, so every surface shows the name the chat does.
    pub fn lead_name_in(dir: &ChatDir) -> String {
        let configured = dir
            .is_main()
            .then(|| Registered::load().lead_config(&dir.project_id))
            .flatten();
        lead_name(dir, configured.as_deref())
    }

    /// The name of the chat's agent, the speaker the owner reads (`Juniper (lead)`): the one the
    /// owner gave it, else a word picked once (never the chat's own name) and kept across restarts,
    /// rotations and renames. A chat from before gets its first here. `configured`
    /// (`tasks.lead.name`) is the main chat's: it is kept in place of the picked word. A folder that
    /// cannot be written shows the chat's id.
    pub fn lead_name(dir: &ChatDir, configured: Option<&str>) -> String {
        let file = chat_file(dir);
        if !file.owner_lead.is_empty() {
            return file.owner_lead;
        }
        if let Some(name) = configured.filter(|name| dir.is_main() && !name.is_empty()) {
            if file.lead != name {
                let _ = change_file(dir, |file| file.lead = name.to_string());
            }
            return name.to_string();
        }
        match file.lead.is_empty() {
            false => file.lead,
            true => {
                named_file(dir, |_| ()).map_or_else(|_| dir.name().to_string(), |file| file.lead)
            }
        }
    }

    /// `write_chat_file` for a chat that has its file: a chat folder with none is not given one.
    fn write_named(dir: &ChatDir, file: &ChatFile) -> Result<()> {
        if !dir.path.join(CHAT_FILE).exists() {
            bail!("{} has no chat.json", dir.name());
        }
        write_chat_file(dir, file)
    }

    /// The names of the projects the chat runs in, its own first (`repos`, by the registered
    /// project's name; one the config does not know shows its id without the hash).
    pub fn project_names(dir: &ChatDir) -> Vec<String> {
        let registered = Registered::load();
        repos(dir).iter().map(|id| registered.name(id)).collect()
    }

    /// Every registered project's store id, name and path.
    pub struct Registered(Vec<(String, String, std::path::PathBuf)>);

    impl Registered {
        pub fn load() -> Self {
            Self(
                crate::config::global::GlobalConfig::load()
                    .map(|(config, _)| {
                        config
                            .projects
                            .into_iter()
                            .map(|project| {
                                (
                                    store::project_id(&project.name, &project.path),
                                    project.name,
                                    project.path,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            )
        }

        fn name(&self, id: &str) -> String {
            self.0
                .iter()
                .find(|(each, ..)| each == id)
                .map_or_else(|| repo_base(id), |(_, name, _)| name.clone())
        }

        /// `tasks.lead.name` of project `id`, when it sets one: the name of its main chat's agent.
        fn lead_config(&self, id: &str) -> Option<String> {
            let (_, _, path) = self.0.iter().find(|(each, ..)| each == id)?;
            crate::config::project::load_task_config(path)
                .ok()?
                .lead_name
        }
    }

    /// The fields that name a chat in a row, one owner for the chats' rows of the ledger and of the
    /// web overview: `shown` (`shown_name`, the project `project_id`'s name for its main chat),
    /// `projects` (where it runs, its own first, by name), `lead` (its agent's name, `lead_name`) and
    /// `title` when it has one.
    pub fn naming(
        dir: &ChatDir,
        project_id: &str,
        is_main: bool,
        registered: &Registered,
    ) -> Naming {
        let file = chat_file(dir);
        let own = registered.name(project_id);
        let configured = is_main
            .then(|| registered.lead_config(project_id))
            .flatten();
        Naming {
            shown: shown_of(&file.title, is_main.then_some(own.as_str()), dir.name()),
            projects: file.repos.iter().map(|id| registered.name(id)).collect(),
            title: Some(file.title).filter(|title| !title.is_empty()),
            lead: lead_name(dir, configured.as_deref()),
        }
    }

    /// How a chat is named (`naming`): the fields of a row (`ChatRow`).
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Naming {
        pub shown: String,
        pub projects: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub title: Option<String>,
        pub lead: String,
    }

    /// A new chat folder gets its `chat.json` with its repo.
    pub(super) fn ensure_file(dir: &ChatDir) -> Result<()> {
        if dir.path.join(CHAT_FILE).exists() {
            return Ok(());
        }
        let file = ChatFile {
            repos: vec![dir.project_id.clone()],
            ..ChatFile::default()
        };
        write_chat_file(dir, &file)
    }

    /// A chat's own agent: a registry agent's adapter and model.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ChatAgent {
        pub adapter: String,
        pub model: String,
    }

    fn entry_agent(entry: &str) -> Option<ChatAgent> {
        agent_entries()
            .into_iter()
            .find_map(|(name, agent)| (name == entry).then_some(agent))
    }

    /// `agent`: a name in `[[agents]]` that has a headless adapter and a model, as a task's
    /// `--model` is checked before it is kept.
    fn checked_agent(entry: &str) -> Result<&str> {
        if entry_agent(entry).is_none() {
            bail!("--agent {entry}: no agent of that name has an adapter and a model (an [[agents]] entry or `local-model`)");
        }
        Ok(entry)
    }

    /// The agents a chat may run on: the registry's (`local::registry`: `[[agents]]` and the
    /// floor) with an adapter and a model, as `(name, agent)`.
    pub fn agent_entries() -> Vec<(String, ChatAgent)> {
        crate::local::registry()
            .into_iter()
            .filter_map(|entry| {
                Some((
                    entry.name,
                    ChatAgent {
                        adapter: entry.adapter?,
                        model: entry.model?,
                    },
                ))
            })
            .collect()
    }

    /// The chat's own agent; none runs the lead's (also when its entry is gone from the config).
    pub fn agent(dir: &ChatDir) -> Option<ChatAgent> {
        entry_agent(&chat_file(dir).agent?)
    }

    /// What a chat's turns run on.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Runs {
        pub adapter: String,
        pub model: String,
        /// `tasks.chats.eventModel`; none for a chat with its own agent.
        pub event_model: Option<String>,
        /// The owner's limit: `leadRotateTokens` for the lead, else `rotateTokens`; unset, the
        /// adapter's (`chats_rotate_limit`).
        pub rotate_tokens: Option<u64>,
    }

    /// Whether the chat is its project's lead: the main chat, whatever its goal. ref: docs/tasks.md "Lead"
    fn is_lead(dir: &ChatDir) -> bool {
        dir.is_main()
    }

    /// Whether the chat runs as its project's lead: the lead with no agent of its own. Its host
    /// launches it as `policy::Role::Lead` (docs/tasks.md "Lead", "Permissions").
    pub fn runs_as_lead(dir: &ChatDir) -> bool {
        is_lead(dir) && agent(dir).is_none()
    }

    /// The chat's own agent; else, for the lead, `tasks.lead.model` and `rotateTokens` when the
    /// owner set them; else `tasks.chats`'s. ref: docs/tasks.md "Lead"
    pub fn runs_on(dir: &ChatDir, settings: &crate::model::workspace::TaskConfig) -> Runs {
        if let Some(own) = agent(dir) {
            return Runs {
                adapter: own.adapter,
                model: own.model,
                event_model: None,
                rotate_tokens: settings.chats_rotate_tokens,
            };
        }
        let lead = is_lead(dir);
        Runs {
            adapter: settings.chats_adapter.clone(),
            model: if lead {
                settings.lead_model()
            } else {
                &settings.chats_model
            }
            .to_string(),
            event_model: settings.chats_event_model.clone(),
            rotate_tokens: if lead {
                settings.lead_rotate_tokens
            } else {
                settings.chats_rotate_tokens
            },
        }
    }

    /// Open the chat in the repo `project_id`: a new folder, or a closed one again with its notes.
    /// A new `goal` replaces the old (`set_goal`);
    /// `private`: the chat runs on a local agent only (`local::is_local`) and is never the main
    /// chat; a chat once private stays so when opened again.
    pub fn create(
        project_id: &str,
        name: &str,
        goal: Option<&str>,
        agent: Option<&str>,
        private: bool,
    ) -> Result<ChatDir> {
        let name = checked_name(name)?;
        let agent = agent.map(checked_agent).transpose()?;
        let private = private || ChatDir::existing(name)?.is_some_and(|dir| is_private(&dir));
        if private {
            let own = agent.and_then(entry_agent);
            if !own.is_some_and(|own| crate::local::is_local(&own.adapter, &own.model)) {
                bail!("a private chat runs on a local agent: its --agent must name an agent whose model runs on this Mac");
            }
            // ^ A project's first chat is its main chat, which a private chat is never: the lead
            // stays on Claude, and what no chat owns is not told to a local model.
            if store::main_chat(project_id).is_none() {
                bail!("a private chat is never the main chat, and the project has none yet: open its main chat first");
            }
        }
        if let Some(goal) = goal {
            checked_goal(goal)?;
        }
        if let Some(dir) = ChatDir::existing(name)? {
            if is_open(&dir) {
                bail!("chat {name} is already open");
            }
            if repos(&dir).first().map(String::as_str) != Some(project_id) {
                bail!("chat {name} is a closed chat of another repo; choose another name");
            }
        }
        let dir = ChatDir::open_as(project_id, name)?;
        if let Some(goal) = goal {
            write_goal(&dir, goal)?;
        }
        named_file(&dir, |file| {
            file.agent = agent.map(str::to_string);
            file.private = private;
        })?;
        match std::fs::remove_file(dir.path.join(CLOSED_FILE)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).context("cannot open the closed chat again")
            }
            _ => {}
        }
        chats_home::clear(&dir)?;
        // ^ A project's first chat is its main chat.
        if store::main_chat(project_id).is_none() {
            store::set_main_chat(project_id, name)?;
        }
        Ok(dir)
    }

    /// Set an open chat's goal; an empty goal clears it. The chat's agent
    /// reads it at its next turn (`ChatRunner::send_turn`).
    pub fn set_goal(name: &str, goal: &str) -> Result<()> {
        checked_goal(goal)?;
        write_goal(&open_chat(name)?, goal)
    }

    fn write_goal(dir: &ChatDir, goal: &str) -> Result<()> {
        let path = dir.path.join(GOAL_FILE);
        if !goal.trim().is_empty() {
            return store::write_atomic(&path, goal.as_bytes());
        }
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).context("cannot clear the chat's goal")
            }
            _ => Ok(()),
        }
    }

    /// Close an open chat (`wsx chat close`, the web's and the TUI's Close chat): its host sees
    /// the file and leaves. The notes and the log stay; `create` of the same name opens it again.
    /// An unknown or a closed name is refused. Returns the repo's main chat that is left, which gets
    /// the hand-back (`hand_back`, the caller says it there); closing the main chat clears the
    /// pointer, so the repo has none and the text is not handed to anyone. A private chat whose copy
    /// holds changes the owner has not applied or dropped is refused (`private_copy`).
    pub fn close(name: &str) -> Result<Option<String>> {
        let dir = open_chat(name)?;
        crate::private_copy::close(&dir)?;
        store::write_atomic(&dir.path.join(CLOSED_FILE), b"closed by the owner")?;
        let main = store::main_chat(&dir.project_id);
        if main.as_deref() == Some(name) {
            store::clear_main_chat(&dir.project_id)?;
            return Ok(None);
        }
        Ok(main)
    }

    /// The repo's main chat, which must be open: the one that hears what no chat owns and that
    /// another project's `say` reaches. An error names `chat main` when there is none.
    pub fn open_main(project_id: &str) -> Result<ChatDir> {
        let name = store::main_chat(project_id).context(
        "the project has no main chat; `wsx chat main <chat>` makes one of its chats the main chat",
    )?;
        open_chat(&name).with_context(|| {
            format!("its main chat {name} is closed; `wsx chat main` sets another")
        })
    }

    /// Make the open chat `name` the main chat of `project_id`, which it must name in its `repos`.
    pub fn set_main(name: &str, project_id: &str) -> Result<()> {
        let dir = open_chat(name)?;
        if !repos(&dir).iter().any(|id| id == project_id) {
            bail!("chat {name} does not name this project; it cannot be its main chat");
        }
        if is_private(&dir) {
            bail!("chat {name} is private; a private chat is never the main chat");
        }
        store::set_main_chat(project_id, name)
    }

    /// The chat that `dir` was forked from (`ForkedFrom`), while `dir` has never owned a task (open
    /// or ended) and its fork was not undone before (a fork reopened by name and closed again is
    /// only closed): closing it then undoes the fork. ref: docs/tasks.md "Lead"
    pub fn unstarted_fork(dir: &ChatDir) -> Result<Option<String>> {
        use super::chat_host::ChatEvent;
        let mut from = None;
        for entry in dir.read_log()? {
            match entry.event {
                ChatEvent::ForkedFrom { from: chat, .. } => from = Some(chat),
                ChatEvent::ForkUndone { .. } => return Ok(None),
                _ => {}
            }
        }
        let Some(from) = from else {
            return Ok(None);
        };
        // ^ A chat's tasks can be in any repo it names; a record that cannot be read counts as
        // owned, so a doubt keeps the hand-back.
        for project_id in repos(dir) {
            for id in store::task_numbers(&project_id)? {
                let owned = store::TaskDir::open(&project_id, id)
                    .and_then(|task| task.read_record())
                    .map_or(true, |record| record.owner_chat() == Some(dir.name()));
                if owned {
                    return Ok(None);
                }
            }
        }
        Ok(Some(from))
    }

    /// How many of the closed chat's last decisions lines the hand-back carries.
    const HAND_BACK_DECISIONS: usize = 5;

    /// What a closing chat hands to the main chat: its goal, its open tasks, its last decisions.
    /// The open tasks belong to the main chat from then on (`owner`).
    pub fn hand_back(dir: &ChatDir) -> String {
        if is_private(dir) {
            // ^ The main chat is a Claude agent: it hears no word of a private chat.
            return format!("Chat {} is private and closed.", dir.name());
        }
        let goal = goal(dir);
        let goal = goal.lines().map(str::trim).find(|line| !line.is_empty());
        let tasks: Vec<String> = store::task_numbers(&dir.project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| {
                store::TaskDir::open(&dir.project_id, id)
                    .ok()?
                    .read_record()
                    .ok()
            })
            .filter(|record| record.owner_chat() == Some(dir.name()) && record.state.is_open())
            .map(|record| {
                format!(
                    "#{} {} ({})",
                    record.id,
                    record.title.as_deref().unwrap_or_default(),
                    record.state.as_str()
                )
            })
            .collect();
        // ^ The rules decided since the chat began: they are the project's records, and the notes
        // views are written to the main chat only.
        let since_ms = dir
            .read_log()
            .ok()
            .and_then(|log| log.first().map(|entry| entry.unix_ms))
            .unwrap_or(u64::MAX);
        let decisions: Vec<String> = crate::memory::Store::project(
            &dir.project_id,
            &dir.project_id,
            std::path::Path::new("/"),
        )
        .and_then(|store| crate::memory::manage::rules_since(&store, since_ms))
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take(HAND_BACK_DECISIONS)
        .rev()
        .collect();
        let list = |items: &[String]| match items.is_empty() {
            true => "none".to_string(),
            false => format!(
                "\n{}",
                items
                    .iter()
                    .map(|item| format!("- {item}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        };
        format!(
        "Chat {name} is closed; its open tasks are yours now. Its notes stay readable in its folder.\nGoal: {goal}\nOpen tasks: {tasks}\nLast decisions: {decisions}",
        name = dir.name(),
        goal = goal.unwrap_or("none"),
        tasks = list(&tasks),
        decisions = list(&decisions),
    )
    }

    /// The chats as rows for the ledger, `chat list` and the views, by name: `{name, shown, projects,
    /// state, goal, last_unix_ms, listed, main, title?, agent?, adapter?, model?}`. `shown` is the
    /// name the owner reads (`shown_name`, the project's name for the main chat), `title` the chat's
    /// own, `projects` the names of the projects it runs in, its own first; `goal` is the goal's
    /// first line; `agent` is the entry's name, `adapter` and `model` its own, left out for a chat on
    /// the lead's.
    pub fn rows(project_id: &str) -> Vec<ChatRow> {
        let (main, registered) = (store::main_chat(project_id), Registered::load());
        all(project_id)
            .iter()
            .map(|dir| row(dir, project_id, main.as_deref(), &registered))
            .collect()
    }

    /// The open chats with their row (`rows`) and pill counts (`Attention::counts`): the ledger and
    /// the web's Home rows read the same row. A closed chat is history.
    pub fn open_rows(
        project_id: &str,
        attention: &super::needs::Attention,
    ) -> Vec<(ChatDir, ChatRow)> {
        let counts = &attention.counts;
        let (main, registered) = (store::main_chat(project_id), Registered::load());
        open_chats(project_id)
            .into_iter()
            .map(|dir| {
                let mut row = row(&dir, project_id, main.as_deref(), &registered);
                row.counts = Some(counts.get(dir.name()).copied().unwrap_or_default());
                let tail = dir.read_tail(REPLY_TAIL_BYTES).unwrap_or_default();
                row.message = chats_home::row_message(&tail);
                (dir, row)
            })
            .collect()
    }

    /// How much of a chat's last reply a row shows, and how much of the log's end it reads for it.
    pub const LAST_REPLY_CHARS: usize = 120;
    const REPLY_TAIL_BYTES: u64 = 64 * 1024;

    fn row(
        dir: &ChatDir,
        project_id: &str,
        main: Option<&str>,
        registered: &Registered,
    ) -> ChatRow {
        let last = chats_home::last_message_ms(dir);
        let is_main = main == Some(dir.name());
        let (agent, adapter, model) = match (chat_file(dir).agent, agent(dir)) {
            (Some(entry), Some(own)) => (Some(entry), Some(own.adapter), Some(own.model)),
            _ => (None, None, None),
        };
        ChatRow {
            name: dir.name().to_string(),
            state: if is_open(dir) { "open" } else { "closed" },
            goal: goal(dir)
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or_default()
                .to_string(),
            last_unix_ms: last,
            listed: chats_home::listed_at(dir, || last),
            folder: chats_home::folder(dir),
            main: is_main,
            naming: naming(dir, project_id, is_main, registered),
            private: is_private(dir),
            // ^ Counted for any chat with a copy, whatever its `chat.json`, which its agent can write.
            unapplied: match crate::private_copy::pending(dir) {
                Ok(count @ 1..) => Some(count),
                _ => None,
            },
            agent,
            adapter,
            model,
            counts: None,
            message: None,
        }
    }

    /// A chat as a row: the ledger's, `chat list`'s and the web's Home row's. `agent`, `adapter` and
    /// `model` are left out for a chat on the lead's; `counts` and `message` come
    /// with `open_rows`.
    #[derive(Debug, Clone, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct ChatRow {
        pub name: String,
        pub state: &'static str,
        pub goal: String,
        pub last_unix_ms: u64,
        pub listed: bool,
        pub folder: Option<String>,
        pub main: bool,
        #[serde(flatten)]
        pub naming: Naming,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub private: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unapplied: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub agent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub adapter: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub counts: Option<super::needs::ChatCounts>,
        /// The chat's newest message as its row says it and opens it (`chats_home::row_message`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub message: Option<chats_home::RowMessage>,
    }

    const LEAD_NAMES: [&str; 128] = [
        "Alder", "Aspen", "Birch", "Cedar", "Clover", "Fennel", "Fern", "Hazel", "Holly", "Iris",
        "Ivy", "Juniper", "Larch", "Laurel", "Linden", "Maple", "Moss", "Myrtle", "Nettle",
        "Olive", "Poppy", "Reed", "Rowan", "Sage", "Sorrel", "Tansy", "Thistle", "Thyme", "Willow",
        "Yarrow", "Bramble", "Cypress", "Badger", "Beaver", "Bison", "Crane", "Curlew", "Dingo",
        "Egret", "Falcon", "Ferret", "Finch", "Gecko", "Heron", "Ibis", "Jackal", "Kestrel",
        "Koala", "Lemur", "Lynx", "Magpie", "Marten", "Newt", "Ocelot", "Orca", "Otter", "Panda",
        "Puffin", "Raven", "Robin", "Swift", "Tapir", "Walrus", "Wren", "Agate", "Amber", "Basalt",
        "Beryl", "Cobalt", "Copper", "Coral", "Flint", "Garnet", "Granite", "Jade", "Jasper",
        "Marble", "Mica", "Nickel", "Onyx", "Opal", "Pearl", "Pumice", "Quartz", "Ruby", "Shale",
        "Slate", "Topaz", "Zircon", "Ochre", "Cinder", "Pebble", "Chalk", "Silver", "Indigo",
        "Umber", "Aurora", "Bay", "Breeze", "Brook", "Canyon", "Cloud", "Comet", "Cove", "Dawn",
        "Delta", "Dune", "Ember", "Fjord", "Frost", "Glade", "Harbor", "Island", "Lagoon",
        "Meadow", "Mesa", "Mist", "Nova", "Orbit", "Prairie", "Rain", "Ridge", "River", "Summit",
        "Tide", "Tundra", "Vale", "Zephyr",
    ];

    #[allow(dead_code)]
    pub(super) mod chats_home {
        //! Which open chats Home lists (the web's Home, the TUI's chat section). The owner dismisses a
        //! chat's row with `dismissed` in its directory, the time of the dismissal in ms; the chat, its
        //! repo and its tasks go on. The row is listed again when a message the owner would read comes
        //! after that time, or when the chat is opened again (`clear`). The owner also puts a chat in one
        //! folder of Home with `folder` beside it (`set_folder`, `sections`). ref: docs/tasks.md "Chats"

        use crate::task::chat_host::{Author, ChatEntry, ChatEvent, Short};
        use crate::task::chats::{self, CHAT_FILE};
        use crate::task::store::{self, ChatDir};
        use crate::task::{chat, thread, view};
        use anyhow::{bail, Result};
        use std::io::ErrorKind;

        pub const DISMISSED_FILE: &str = "dismissed";
        pub const FOLDER_FILE: &str = "folder";
        const MAX_FOLDER_CHARS: usize = 24;
        const TAIL_BYTES: u64 = 64 * 1024;

        /// Whether the owner would read this entry as a message: their own, a reply that is not quiet, a
        /// `say` of another chat, or events that wake the chat. A rotation, a hold, a ping, a recap and
        /// the events that start no turn (`Short::wakes` false) are not.
        fn is_message(entry: &ChatEntry) -> bool {
            match &entry.event {
                ChatEvent::Message { from, short, .. } => match from {
                    Author::Owner | Author::Peer { .. } => true,
                    Author::Events => Short::any_wakes(short),
                    Author::Recap => false,
                },
                ChatEvent::Reply { quiet, .. } => !quiet,
                _ => false,
            }
        }

        /// The newest message of `tail` (`is_message`): the one entry Home's row is about.
        fn newest_message(tail: &[ChatEntry]) -> Option<&ChatEntry> {
            tail.iter().rev().find(|entry| is_message(entry))
        }

        /// What a Home row says of its chat's newest message, and where a tap opens it. One entry gives
        /// both, so the words and the place cannot name different messages.
        #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct RowMessage {
            /// Its first words, headed by who wrote it when that is not the lead (`You: `, a chat's
            /// name), and by `in thread: <root> · ` when it is in a thread (`thread::preview`).
            pub text: String,
            /// The key of its thread: what the row opens; none when it is in the main chat.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub thread: Option<String>,
        }

        /// The newest message of `tail` as Home's row shows and opens it: none when the log has none.
        /// `last_message_ms` stamps the same entry.
        pub fn row_message(tail: &[ChatEntry]) -> Option<RowMessage> {
            let entry = newest_message(tail)?;
            let (words, thread) = thread::preview(tail, entry, chats::LAST_REPLY_CHARS);
            let who = match &entry.event {
                ChatEvent::Message {
                    from: Author::Owner,
                    ..
                } => Some("You".to_string()),
                ChatEvent::Message {
                    from: Author::Peer { from, .. },
                    ..
                } => Some(chat::peer_name(from)),
                _ => None,
            };
            let text = match who {
                Some(who) => view::clip(&format!("{who}: {words}"), chats::LAST_REPLY_CHARS),
                None => words,
            };
            Some(RowMessage { text, thread })
        }

        /// When the chat last had a message (`is_message`), else when it was opened. The one time Home
        /// sorts and shows, and dismisses by.
        pub fn last_message_ms(dir: &ChatDir) -> u64 {
            dir.read_tail(TAIL_BYTES)
                .ok()
                .and_then(|entries| newest_message(&entries).map(|entry| entry.unix_ms))
                .unwrap_or_else(|| {
                    std::fs::metadata(dir.path.join(CHAT_FILE))
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(crate::fs_util::unix_ms)
                        .unwrap_or(0)
                })
        }

        /// Whether the chat's row is on Home: not dismissed, or a message after the dismissal.
        pub fn listed(dir: &ChatDir) -> bool {
            listed_at(dir, || last_message_ms(dir))
        }

        /// `listed` for a caller that has `last_message_ms` already, or reads it only when a mark exists.
        pub fn listed_at(dir: &ChatDir, last: impl FnOnce() -> u64) -> bool {
            let at = std::fs::read_to_string(dir.path.join(DISMISSED_FILE))
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok());
            at.is_none_or(|at| last() > at)
        }

        /// The owner dismisses an open chat's row at `now` (ms). An unknown or a closed name is refused.
        pub fn dismiss(name: &str, now: u64) -> Result<()> {
            let dir = chats::open_chat(name)?;
            store::write_atomic(&dir.path.join(DISMISSED_FILE), now.to_string().as_bytes())
        }

        /// The Home folder the owner put the chat in, if any. A folder exists only while a chat is in it.
        pub fn folder(dir: &ChatDir) -> Option<String> {
            let text = std::fs::read_to_string(dir.path.join(FOLDER_FILE)).ok()?;
            Some(text.trim().to_string()).filter(|name| !name.is_empty())
        }

        /// A folder's name: one line of 1 to `MAX_FOLDER_CHARS` characters, trimmed.
        fn checked_folder(name: &str) -> Result<&str> {
            let name = name.trim();
            let chars = name.chars().count();
            if chars == 0 || chars > MAX_FOLDER_CHARS || name.chars().any(char::is_control) {
                bail!(
                    "a folder's name is one line of 1 to {MAX_FOLDER_CHARS} characters: {name:?}"
                );
            }
            Ok(name)
        }

        /// The owner puts an open chat in a folder, or in none (`None`: "No folder"). An unknown or a
        /// closed name is refused. No registry: a folder is its chats' `folder` files, so it is gone with
        /// its last chat.
        pub fn set_folder(name: &str, folder: Option<&str>) -> Result<()> {
            let dir = chats::open_chat(name)?;
            let path = dir.path.join(FOLDER_FILE);
            match folder {
                Some(folder) => store::write_atomic(&path, checked_folder(folder)?.as_bytes()),
                None => match std::fs::remove_file(path) {
                    Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
                    _ => Ok(()),
                },
            }
        }

        /// One section of Home: the chats of a folder, or those of none (`name` None).
        pub struct Section<T> {
            pub name: Option<String>,
            pub items: Vec<T>,
        }

        /// Home's sections of the chats `ordered` as Home lists them: a folder where its first chat is,
        /// so folders go by their newest chat, each keeps its chats in that order; the chats of no folder
        /// come last. Nothing here sorts.
        pub fn sections<T>(
            ordered: Vec<T>,
            folder_of: impl Fn(&T) -> Option<String>,
        ) -> Vec<Section<T>> {
            let mut out: Vec<Section<T>> = Vec::new();
            let mut none = Vec::new();
            for item in ordered {
                let Some(name) = folder_of(&item) else {
                    none.push(item);
                    continue;
                };
                match out
                    .iter_mut()
                    .find(|found| found.name.as_deref() == Some(&name))
                {
                    Some(found) => found.items.push(item),
                    None => out.push(Section {
                        name: Some(name),
                        items: vec![item],
                    }),
                }
            }
            if !none.is_empty() {
                out.push(Section {
                    name: None,
                    items: none,
                });
            }
            out
        }

        /// The chat is opened again: its row is listed from now on.
        pub fn clear(dir: &ChatDir) -> Result<()> {
            match std::fs::remove_file(dir.path.join(DISMISSED_FILE)) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn an_agent_reads_a_private_chat_as_its_name_and_a_mark() {
            let mut rows = vec![
                serde_json::json!({"name": "diary", "private": true, "goal": "tax words", "shown": "Taxes", "state": "open"}),
                serde_json::json!({"name": "plain", "goal": "ship", "state": "open"}),
            ];
            hide_private(&mut rows);
            assert_eq!(
                rows[0],
                serde_json::json!({"name": "diary", "private": true, "state": "open"})
            );
            assert_eq!(rows[1]["goal"], "ship");
        }

        #[test]
        fn the_shown_name_is_the_title_then_the_main_name_then_the_id() {
            assert_eq!(shown_of("Fee table", None, "fees"), "Fee table");
            assert_eq!(shown_of("Fee table", Some("wsx"), "fees"), "Fee table");
            assert_eq!(shown_of("", Some("wsx"), "manager-chat"), "wsx");
            assert_eq!(shown_of("", None, "fees"), "fees");
        }

        #[test]
        fn a_title_is_trimmed_one_line_and_at_most_forty_characters() {
            assert_eq!(checked_title("  Fee table \n").unwrap(), "Fee table");
            assert_eq!(checked_title("   ").unwrap(), "");
            assert!(checked_title(&"x".repeat(40)).is_ok());
            let long = checked_title(&"é".repeat(41)).unwrap_err().to_string();
            assert!(long.contains("at most 40") && long.contains("41"), "{long}");
            let lines = checked_title("two\nlines").unwrap_err().to_string();
            assert!(lines.contains("one line"), "{lines}");
        }

        #[test]
        fn a_lead_name_is_a_free_word_and_a_number_when_every_word_is_taken() {
            let words = super::LEAD_NAMES;
            assert_eq!(words.len(), 128);
            assert_eq!(
                words.iter().collect::<HashSet<_>>().len(),
                128,
                "a word repeats in the list"
            );
            let mut held: HashSet<String> = words.iter().map(|word| word.to_string()).collect();
            // ^ One word free: it is the pick, whatever the random start.
            held.remove("Otter");
            for _ in 0..20 {
                assert_eq!(free_name(&held), "Otter");
            }
            held.insert("Otter".into());
            let numbered = free_name(&held);
            let (word, n) = numbered.split_once(' ').expect("a word and a number");
            assert!(words.contains(&word) && n == "2", "{numbered}");
        }
    }
}

#[allow(dead_code)]
pub mod owner {
    //! What the owner does through a project's lead: start it, talk to it, and decide
    //! its approval requests. Shared by `wsx task` and the web client.
    //! ref: docs/tasks.md "Chat host", "Approvals"

    use super::chat_host::{
        pending_approvals, waiting_approvals, ApprovalAction, ApprovalLine, ChatRequest,
        ChatResponse, DecisionResult, DecisionState,
    };
    use super::store::{self, ChatDir, TaskDir};
    use super::{call_socket, now_unix_ms, MAX_MESSAGE_BYTES};
    use anyhow::{bail, Context, Result};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// Set to `chat:<name>` (`Actor`) for a chat's agent; its commands then ask instead of acting.
    pub const ACTOR_ENV: &str = "WSX_TASK_ACTOR";

    /// Whether a chat's agent runs this command: any value of `ACTOR_ENV`, also one this wsx does
    /// not read as a chat. The one question every command guard asks.
    /// ^ A guard against the agents' mistakes, not a security boundary: anything that runs commands
    /// as the owner can unset it (docs/tasks.md "Approvals").
    pub fn acting_as_chat() -> bool {
        std::env::var_os(ACTOR_ENV).is_some_and(|actor| !actor.is_empty())
    }
    pub const HOST_TIMEOUT: Duration = Duration::from_secs(15);
    /// A landing rebases the branch onto the default branch before the host answers.
    pub const LAND_TIMEOUT: Duration = Duration::from_secs(300);
    const MANAGER_START_WAIT: Duration = Duration::from_secs(10);
    /// Most characters of an action's answer kept in its decision.
    const MAX_OUTCOME_CHARS: usize = 1000;

    /// Start the open chat's host (the repo's main chat when `chat` is none), and the repo's
    /// service when that is not running either, unless they answer. True when the chat's host was
    /// started. `launch` creates the hidden session (its label, `task-<chat>` or
    /// `task-repo-<repo-id>`) in the main checkout with the given argv; the CLI may start wsxd for
    /// it, the web client never does.
    pub fn ensure_lead(
        name: &str,
        main: &Path,
        wsx: &Path,
        chat: Option<&str>,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
    ) -> Result<(bool, ChatDir)> {
        let project_id = store::project_id(name, main);
        let dir = match chat {
            None => super::chats::open_main(&project_id)?,
            Some(chat) => super::chats::open_chat(chat)?,
        };
        let status = || {
            call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Status, HOST_TIMEOUT)
        };
        // ^ The service of a chat's own repo; another repo's runs on its own.
        if dir.project_id == project_id {
            ensure_repo(name, main, wsx, &launch)?;
        }
        // ^ A host hung in a turn under an older wsx is closed and started again here.
        if let Ok(answer) = status() {
            if !super::replace::close_hung_chat(&dir, main, &answer)? {
                return Ok((false, dir));
            }
        }
        let _start = store::lock_start(&dir.socket_path())?;
        if status().is_ok() {
            return Ok((false, dir));
        }
        let mut argv = vec![wsx.to_string_lossy().into_owned()];
        argv.extend(dir.host_args());
        let label = format!("task-{}", dir.name());
        super::wait_for_left_host(&label, main);
        launch(label.clone(), argv)
            .context("the chat did not start; no session was left running")?;
        let deadline = Instant::now() + MANAGER_START_WAIT;
        while Instant::now() < deadline {
            if status().is_ok() {
                return Ok((true, dir));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!(
            "the session started but its host does not answer; look at session {label} in {}",
            main.display()
        )
    }

    /// The session label of a repo's service.
    fn repo_label(project_id: &str) -> String {
        format!("task-repo-{project_id}")
    }

    /// Start the repo's service, `wsx task repo-host <repo-id>`, unless it answers. One that is
    /// running but answers nothing is closed and started again when `replace_hung` is set (the
    /// sweep after a deploy); `ensure_lead` leaves it to that sweep. True when it started one.
    pub fn ensure_repo(
        name: &str,
        main: &Path,
        wsx: &Path,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
    ) -> Result<bool> {
        ensure_repo_with(name, main, wsx, launch, false)
    }

    pub fn ensure_repo_with(
        name: &str,
        main: &Path,
        wsx: &Path,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
        replace_hung: bool,
    ) -> Result<bool> {
        let project_id = store::project_id(name, main);
        let socket = store::repo_socket(&project_id)?;
        let status =
            || call_socket::<_, ChatResponse>(&socket, &ChatRequest::Status, HOST_TIMEOUT).is_ok();
        if status() {
            return Ok(false);
        }
        // ^ Another start may have won the lock: its host answers now.
        let _start = store::lock_start(&socket)?;
        if status() {
            return Ok(false);
        }
        let args = ["task", "repo-host", project_id.as_str()];
        let label = repo_label(&project_id);
        if let Some(pid) = super::replace::host_pid(&args) {
            // ^ The service's own sweep never closes the service it runs in.
            if !replace_hung || pid as u32 == std::process::id() {
                return Ok(false);
            }
            let _ = super::close_session(&label, main);
            super::replace::stop_tree(Some(pid));
            // SAFETY: a signal to a process of this user; the host ends on it.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let mut argv = vec![wsx.to_string_lossy().into_owned()];
        argv.extend(args.map(String::from));
        super::wait_for_left_host(&label, main);
        launch(label.clone(), argv)
            .context("the repo service did not start; no session was left running")?;
        let deadline = Instant::now() + MANAGER_START_WAIT;
        while Instant::now() < deadline {
            if status() {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!(
        "the session started but the repo service does not answer; look at session {label} in {}",
        main.display()
    )
    }

    /// Give the lead, or the open chat `chat`, a message, starting it first when needed.
    /// `from` is another lead or chat; none is the owner. `short`: an events message's lines
    /// as the chat shows them.
    #[allow(clippy::too_many_arguments)]
    pub fn say(
        name: &str,
        main: &Path,
        wsx: &Path,
        chat: Option<&str>,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
        text: String,
        from: Option<super::chat_host::Author>,
        short: Vec<super::chat_host::Short>,
        quote: Option<super::chat_host::Quote>,
        thread: Option<super::chat_host::Thread>,
    ) -> Result<ChatResponse> {
        send_starting(
            || Ok(ensure_lead(name, main, wsx, chat, &launch)?.1.socket_path()),
            &ChatRequest::Say {
                text,
                from,
                short,
                quote,
                thread,
            },
        )
    }

    /// Send `request` to the chat host `start` answers with. A host that answered the start check
    /// may leave (idle past its linger) before the request reaches it: on an error that says it did
    /// not take the request (`not_taken`), `start` starts it again. A host counts what it takes as
    /// activity, so it does not leave idle before it answers; one that dies or execs a new binary
    /// between logging a message and answering would get it twice.
    fn send_starting(
        mut start: impl FnMut() -> Result<PathBuf>,
        request: &ChatRequest,
    ) -> Result<ChatResponse> {
        let mut tries = 0;
        loop {
            match call_socket(&start()?, request, HOST_TIMEOUT) {
                Err(error) if tries < 2 && super::not_taken(&error) => tries += 1,
                answer => return answer,
            }
        }
    }

    /// How a chat closed: its hand-back reached the main chat, there is no main chat to take its
    /// open tasks, or it was a fork that owned no task and the fork is undone.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Closed {
        Handed,
        NoMain,
        ForkUndone,
    }

    /// Apply what a private chat's copy changed to the project (`private_copy::apply`): the web,
    /// the TUI and `wsx chat close --apply` call this. A conflict is also told to the chat, whose
    /// agent can bring its copy up to date. Returns how many files were written.
    pub fn apply_copy(
        project: (&str, &Path),
        wsx: &Path,
        name: &str,
        seen: Option<&str>,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
    ) -> Result<usize> {
        let dir = super::chats::open_chat(name)?;
        // ^ What its agent writes after Apply has read the copy would go with the copy.
        let status =
            call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Status, HOST_TIMEOUT);
        if status.is_ok_and(|status| status.busy) {
            bail!("not applied: chat {name} is at work; apply when its turn ends");
        }
        match crate::private_copy::apply(&dir, seen) {
            Ok(files) => {
                // ^ The files are written: a note that cannot be appended does not undo them.
                let _ = copy_ended(&dir, true, files);
                Ok(files)
            }
            Err(error) => {
                if let Some(conflict) = error.downcast_ref::<crate::private_copy::Conflict>() {
                    let text = format!(
                    "Apply was refused: the project changed {} since your copy was made. Bring \
                     your copy up to date (`git pull` in it), keeping your change. A change the \
                     owner has not committed is not pulled: say so to the owner.",
                    conflict.0.join(", ")
                );
                    let short = super::chat_host::Short::event("Apply was refused", true);
                    // ^ The refusal stands whether the chat hears it or not.
                    let _ = say(
                        project.0,
                        project.1,
                        wsx,
                        Some(name),
                        launch,
                        text,
                        Some(super::chat_host::Author::Events),
                        vec![short],
                        None,
                        None,
                    );
                }
                Err(error)
            }
        }
    }

    /// Drop a private chat's copy and its changes. Returns how many files it had changed.
    pub fn drop_copy(name: &str) -> Result<usize> {
        let dir = super::chats::open_chat(name)?;
        let files = crate::private_copy::discard(&dir)?;
        copy_ended(&dir, false, files)?;
        Ok(files)
    }

    fn copy_ended(dir: &ChatDir, applied: bool, files: usize) -> Result<()> {
        if files > 0 {
            dir.append(super::chat_host::ChatEvent::CopyEnded {
                applied,
                files: files as u32,
            })?;
        }
        Ok(())
    }

    /// Close the open chat `name` of the repo (`wsx chat close`, the web's and the TUI's Close
    /// chat) and hand it back: its goal, open tasks and last decisions go to the repo's main chat
    /// as one message of wsx, which the main chat reads with no turn. The open tasks are the main
    /// chat's from then on (`chats::owner`). Closing the main chat leaves the repo with none, and
    /// its open tasks have no chat (`NoMain`). A fork that owned no task is undone instead
    /// (`ForkUndone`). ref: docs/tasks.md "Chats", "Lead"
    pub fn close_chat(
        project: (&str, &Path),
        wsx: &Path,
        name: &str,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
    ) -> Result<Closed> {
        // ^ A fork closed before it owned a task is undone: the chat it came from is told in a note
        // that no turn reads, and nothing is handed back (its goal would be forked again).
        let dir = super::chats::open_chat(name)?;
        let fork = super::chats::unstarted_fork(&dir)?;
        let text = fork.is_none().then(|| super::chats::hand_back(&dir));
        let main = super::chats::close(name)?;
        if let Some(from) = fork {
            // ^ Both logs note it: the fork's own, so a reopen of the name closes as any chat.
            let undone = super::chat_host::ChatEvent::ForkUndone {
                to: name.to_string(),
            };
            dir.append(undone.clone())?;
            if let Some(origin) = ChatDir::existing(&from)? {
                origin.append(undone)?;
            }
            return Ok(Closed::ForkUndone);
        }
        let (Some(main), Some(text)) = (main, text) else {
            return Ok(Closed::NoMain);
        };
        let short = super::chat_host::Short::event(
            format!("Chat {name} closed; its open tasks are yours"),
            false,
        );
        say(
            project.0,
            project.1,
            wsx,
            Some(&main),
            launch,
            text,
            Some(super::chat_host::Author::Events),
            vec![short],
            None,
            None,
        )
        .map(|_| Closed::Handed)
        .context("the chat is closed, but its hand-back did not reach the main chat")
    }

    /// The goal of a chat forked from the owner's message `text`: its first line, at most 200
    /// characters, so the new chat's goal is the owner's own words.
    pub fn fork_goal(text: &str) -> String {
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect()
    }

    /// Fork the owner's message `message` of chat `origin` (its `text`, from that chat's log) into
    /// the new chat `name` of the project: the new chat's goal is `fork_goal`, and it starts on the
    /// message as the owner's own words. The name is taken by making its folder, so a used name is
    /// refused and two forks at once cannot share one; `origin` notes the fork before the message
    /// goes. When the message does not reach the new chat, its host stops, it closes and both logs
    /// say the fork is undone. Returns the new chat's goal and the message's id there.
    /// The one fork: the owner's `/new` through the router. ref: docs/tasks.md "Lead"
    #[allow(clippy::too_many_arguments)]
    pub fn fork(
        project: (&str, &Path),
        wsx: &Path,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
        origin: &ChatDir,
        message: u64,
        text: String,
        name: &str,
        agent: Option<&str>,
    ) -> Result<(String, Option<u64>)> {
        use super::chat_host::{Author, ChatEvent};
        let name = super::chats::checked_name(name)?;
        let goal = fork_goal(&text);
        if goal.is_empty() {
            bail!("the message has no words to fork; nothing was done");
        }
        // ^ Private as every chat folder (`store::create_private_dir`).
        let made = {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(store::chats_root().join(name))
        };
        if let Err(error) = made {
            match error.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    bail!(
                        "chat {name} was opened before: a fork needs a new name; nothing was done"
                    )
                }
                _ => bail!("cannot make the folder of chat {name}: {error}; nothing was done"),
            }
        }
        origin.append(ChatEvent::Forked {
            to: name.to_string(),
            message,
        })?;
        let project_id = store::project_id(project.0, project.1);
        // ^ A fork of a private chat is private, on its agent: its first words stay on this Mac.
        let private = super::chats::is_private(origin);
        let own_agent = private.then(|| super::chats::entry_name(origin)).flatten();
        let agent = agent.or(own_agent.as_deref());
        let dir = super::chats::create(&project_id, name, Some(&goal), agent, private)?;
        let sent = dir
            .append(ChatEvent::ForkedFrom {
                from: origin.name().to_string(),
                message,
            })
            .and_then(|()| {
                say(
                    project.0,
                    project.1,
                    wsx,
                    Some(name),
                    launch,
                    text,
                    // ^ The owner's words, already routed: `Owner`, so no router moves them again.
                    Some(super::chat_host::Author::Owner),
                    Vec::new(),
                    None,
                    None,
                )
            });
        // ^ The fork stands once the message is in the new chat's log, also when the answer did not
        // come back in time (a host that took it, then was slow).
        let arrived = || {
            dir.read_log().ok().and_then(|log| {
                log.into_iter().find_map(|entry| match entry.event {
                    ChatEvent::Message {
                        id,
                        from: Author::Owner,
                        ..
                    } => Some(id),
                    _ => None,
                })
            })
        };
        let id = match sent {
            Ok(response) if response.ok => response.id,
            failed => {
                let Some(id) = arrived() else {
                    let why = match failed {
                        Ok(response) => response.message,
                        Err(error) => format!("{error:#}"),
                    };
                    // ^ No half fork runs: its host stops, the chat closes (its name stays used) and
                    // both logs say the fork is undone.
                    let _ = super::replace::stop_host(&dir, project.1);
                    let _ = super::chats::close(name);
                    let undone = ChatEvent::ForkUndone {
                        to: name.to_string(),
                    };
                    let _ = dir.append(undone.clone());
                    let _ = origin.append(undone);
                    bail!("the fork to {name} did not start: {why}; chat {name} is closed");
                };
                Some(id)
            }
        };
        Ok((goal, id))
    }

    /// Ask the repo's main chat to write to the owner with no turn, starting its host first. An
    /// error when its host does not start, `ok: false` with `busy` while a turn runs.
    #[allow(clippy::too_many_arguments)]
    pub fn post(
        name: &str,
        main: &Path,
        wsx: &Path,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
        event: String,
        text: String,
        level: Option<super::chat_host::Level>,
    ) -> Result<ChatResponse> {
        send_starting(
            || Ok(ensure_lead(name, main, wsx, None, &launch)?.1.socket_path()),
            &ChatRequest::Post { event, text, level },
        )
    }

    /// Ask the repo's service to send `why` as an event to `chat` (the main chat when none) at
    /// `at_ms`, in place of that chat's last check-in. It starts the service when needed.
    pub fn checkin(
        name: &str,
        main: &Path,
        wsx: &Path,
        launch: impl Fn(String, Vec<String>) -> Result<()>,
        chat: Option<String>,
        at_ms: u64,
        why: String,
    ) -> Result<ChatResponse> {
        ensure_repo(name, main, wsx, launch)?;
        call_socket(
            &store::repo_socket(&store::project_id(name, main))?,
            &ChatRequest::Checkin { at_ms, why, chat },
            HOST_TIMEOUT,
        )
    }

    pub fn action_name(action: ApprovalAction) -> &'static str {
        match action {
            ApprovalAction::Land => "land",
            ApprovalAction::Deploy => "deploy",
            ApprovalAction::Release => "release",
            ApprovalAction::Discard => "close --discard",
            ApprovalAction::Push => "push",
            ApprovalAction::Project => "project add",
            ApprovalAction::Run => "run",
        }
    }

    /// A character that could make a shown command read as another: a control, a format (zero
    /// width, bidi) or a line break. `wsx project run` refuses words with one.
    pub fn misleading_char(c: char) -> bool {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{2028}' | '\u{2029}')
    }

    /// A word with each misleading character written as its escape, so the card shows what runs.
    pub fn shown_word(word: &str) -> String {
        word.chars()
            .map(|c| match misleading_char(c) {
                true => c.escape_unicode().to_string(),
                false => c.to_string(),
            })
            .collect()
    }

    /// A run's command as one line the owner reads: each word as given, quoted when it holds a
    /// space, a quote or nothing.
    pub fn command_line(argv: &[String]) -> String {
        argv.iter()
            .map(|word| shown_word(word))
            .map(|word| {
                if !word.is_empty()
                    && !word
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\' | '$' | '`'))
                {
                    word.clone()
                } else {
                    format!("'{}'", word.replace('\'', "'\\''"))
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// An approval request as the action it asks for, never its id: "Approve land #3",
    /// "Approve release", "Approve deploy". A push names what it carries: "Approve push #319
    /// #320 (9 commits)", else the commit. ref: docs/web-client-tasks.md
    pub fn approval_label(request: &ApprovalLine) -> String {
        let ApprovalLine::Request {
            action,
            task,
            commit,
            lease,
            tasks,
            commits,
            path,
            run,
            ..
        } = request
        else {
            return String::new();
        };
        // ^ A run names its command; why it asks is the card's second line.
        if let Some(run) = run {
            return format!("Approve run: {}", command_line(&run.argv));
        }
        let verb = match action {
            ApprovalAction::Discard => "discard",
            ApprovalAction::Push if lease.is_some() => "force push",
            other => action_name(*other),
        };
        let mut label = match (task, action, commit) {
            (Some(task), ..) => format!("Approve {verb} #{task}"),
            // ^ A project add names the folder; the URL is the card's second line.
            _ if path.is_some() => {
                format!("Approve {verb} {}", path.as_deref().unwrap_or_default())
            }
            // ^ A push with no landed task names the commit: "Approve force push 1a2b3c4d5e6f".
            (None, ApprovalAction::Push, Some(commit)) if tasks.is_empty() => {
                format!("Approve {verb} {}", super::view::short_commit(commit))
            }
            _ => format!("Approve {verb}"),
        };
        for task in tasks.iter().take(MAX_LABEL_TASKS) {
            label += &format!(" #{task}");
        }
        if tasks.len() > MAX_LABEL_TASKS {
            label += &format!(" +{} more", tasks.len() - MAX_LABEL_TASKS);
        }
        match commits {
            Some(1) => label += " (1 commit)",
            Some(count) => label += &format!(" ({count} commits)"),
            None => {}
        }
        label
    }

    /// A request the owner approved in the chat that waits for task `after` to land, in words:
    /// "release after #382, approved by the owner". ref: docs/tasks.md "Approvals"
    pub fn waiting_label(request: &ApprovalLine) -> String {
        let after = match request {
            ApprovalLine::Request {
                after: Some(after), ..
            } => *after,
            _ => return String::new(),
        };
        let label = approval_label(request);
        format!(
            "{} after #{after}, approved by the owner",
            label.strip_prefix("Approve ").unwrap_or(&label)
        )
    }

    /// Most task numbers a push label lists before "+n more".
    const MAX_LABEL_TASKS: usize = 8;

    /// What a push of `to` brings to origin, whose tip is `from` (none: a branch origin lacks):
    /// the landed tasks (by number) whose landed commit lies in `from..to`, and the commits.
    /// Commits carry no task ids, so a task is matched by the `Landed` entry of its log.
    pub fn carried(
        project_id: &str,
        main: &Path,
        from: Option<&str>,
        to: &str,
    ) -> Result<(Vec<u32>, u32)> {
        let commits = super::copy::commits_after(main, from, to)?;
        let on =
            |commit: &str, tip: &str| super::copy::is_ancestor(main, commit, tip).unwrap_or(false);
        let mut tasks = Vec::new();
        for id in store::task_numbers(project_id)? {
            let Ok(dir) = TaskDir::open(project_id, id) else {
                continue;
            };
            if dir
                .read_record()
                .map_or(true, |record| record.state != super::TaskState::Landed)
            {
                continue;
            }
            let landed = dir.last_entry(|entry| match &entry.event {
                super::LogEvent::Landed { commit } => Some(commit.clone()),
                _ => None,
            });
            if let Ok(Some(commit)) = landed {
                if on(&commit, to) && !from.is_some_and(|from| on(&commit, from)) {
                    tasks.push(id);
                }
            }
        }
        Ok((tasks, commits))
    }

    /// A decided request in words, from its label: "Approved land #3", "Denied land #4",
    /// "Dropped land #4: #4 is closed".
    fn decision_words(label: &str, approved: bool, result: &DecisionResult) -> String {
        match (approved, result.state) {
            (true, _) => label.replacen("Approve", "Approved", 1),
            (false, DecisionState::Dropped) => {
                let dropped = label.replacen("Approve", "Dropped", 1);
                format!("{dropped}: {}", result.why())
            }
            (false, _) => label.replacen("Approve", "Denied", 1),
        }
    }

    /// An approval as its bubble draws it: Deny and Approve while it waits, then one line of what
    /// came of it, in every place that shows the bubble. ref: docs/tasks.md "Approvals"
    #[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Asked {
        pub approval: String,
        pub label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub task: Option<u32>,
        /// The line in the buttons' place: what came of it, or what it waits for; none while the
        /// owner decides.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub done: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub failed: bool,
        /// When it came to its outcome, else when it was asked.
        pub unix_ms: u64,
        #[serde(skip)]
        pub asked_unix_ms: u64,
    }

    /// Every request of `lines` with its state, the oldest first.
    pub fn asked(lines: &[ApprovalLine]) -> Vec<Asked> {
        let requests = lines.iter().filter_map(|line| match line {
            ApprovalLine::Request {
                id,
                task,
                after,
                unix_ms,
                ..
            } => Some((line, id, *task, *after, *unix_ms)),
            _ => None,
        });
        // ^ The newest `Ran` and decision of each request, in one pass: the log keeps them all.
        let (mut ran_of, mut decided_of) = (HashMap::new(), HashMap::new());
        for line in lines {
            match line {
                ApprovalLine::Ran {
                    id, exit, unix_ms, ..
                } => {
                    ran_of.insert(id, (*exit, *unix_ms));
                }
                ApprovalLine::Decision {
                    id,
                    approved,
                    result,
                    unix_ms,
                    ..
                } => {
                    decided_of.insert(id, (*approved, result, *unix_ms));
                }
                ApprovalLine::Request { .. } => {}
            }
        }
        requests
            .map(|(request, id, task, after, asked_at)| {
                let label = approval_label(request);
                let ran = ran_of.get(id).copied();
                let decided = decided_of.get(id).copied();
                let (done, failed, at) = match decided {
                    Some((approved, result, at)) => {
                        let (words, failed) =
                            outcome_words(&label, approved, result, ran.map(|r| r.0));
                        (Some(words), failed, ran.map_or(at, |ran| ran.1))
                    }
                    None => (
                        after.map(|task| format!("{label} · runs when #{task} lands")),
                        false,
                        asked_at,
                    ),
                };
                Asked {
                    approval: id.clone(),
                    label,
                    task,
                    done,
                    failed,
                    unix_ms: at,
                    asked_unix_ms: asked_at,
                }
            })
            .collect()
    }

    /// The words a decided approval leaves, and whether it failed. `ran`: an approved run's exit.
    fn outcome_words(
        label: &str,
        approved: bool,
        result: &DecisionResult,
        ran: Option<Option<i32>>,
    ) -> (String, bool) {
        let words = decision_words(label, approved, result);
        match (approved, ran, result.state) {
            (true, Some(Some(0)), _) => (words, false),
            (true, Some(exit), _) => {
                let end = exit.map_or_else(|| "a signal".into(), |code| format!("exit {code}"));
                (format!("{words} · failed ({end})"), true)
            }
            (true, None, DecisionState::Failed) => (format!("{words} · {}", result.outcome), true),
            // ^ An approved run under way: its `Ran` line says how it ends.
            (true, None, DecisionState::Running) if result.outcome.starts_with("running in ") => {
                (format!("{words} · running"), false)
            }
            (true, None, DecisionState::NotRun) => {
                (format!("{label} did not run: {}", result.outcome), true)
            }
            _ => (words, false),
        }
    }

    /// Why a pending request no longer applies: its task left or moved past the revision it
    /// names. ref: docs/tasks.md "Approvals"
    pub fn stale_reason(request: &ApprovalLine, record: &super::TaskRecord) -> Option<String> {
        let ApprovalLine::Request { task, revision, .. } = request else {
            return None;
        };
        let task = (*task)?;
        if !record.state.is_open() {
            return Some(format!("#{task} is {}", record.state.as_str()));
        }
        revision
            .filter(|revision| *revision != record.revision)
            .map(|revision| format!("#{task} moved from r{revision} to r{}", record.revision))
    }

    /// What the newest decision on request `id` says, if it was decided.
    pub fn decided_outcome<'a>(lines: &'a [ApprovalLine], id: &str) -> Option<&'a str> {
        lines.iter().rev().find_map(|line| match line {
            ApprovalLine::Decision {
                id: decided,
                result,
                ..
            } if decided == id => Some(result.outcome.as_str()),
            _ => None,
        })
    }

    /// The pending request `id`. A request that was decided answers with its outcome ("dropped;
    /// replaced by a170"), and nothing runs.
    pub fn find_request<'a>(lines: &'a [ApprovalLine], id: &str) -> Result<&'a ApprovalLine> {
        pending_approvals(lines)
            .into_iter()
            .find(|line| matches!(line, ApprovalLine::Request { id: pending, .. } if pending == id))
            .with_context(|| {
                let decided = decided_outcome(lines, id);
                let waiting = waiting_approvals(lines)
                    .into_iter()
                    .find_map(|line| match line {
                        ApprovalLine::Request {
                            id: waiting,
                            after: Some(after),
                            ..
                        } if waiting == id => Some(*after),
                        _ => None,
                    });
                match (decided, waiting) {
                    (_, Some(after)) => format!(
                    "approval {id} was approved by the owner's message; it runs when #{after} lands"
                ),
                    (Some(outcome), _) => {
                        format!("approval {id} was decided: {outcome}; nothing ran")
                    }
                    (None, _) => {
                        format!(
                            "no pending approval {id}; `wsx chat ledger` lists the pending ones"
                        )
                    }
                }
            })
    }

    /// What an approved action did.
    pub struct Approved {
        pub decided: DecisionResult,
        /// The action's own `--json` answer, or null.
        pub result: serde_json::Value,
    }

    impl Approved {
        /// It ran, or is under way.
        pub fn ok(&self) -> bool {
            matches!(
                self.decided.state,
                DecisionState::Done | DecisionState::Running
            )
        }
    }

    /// Run an approved request's action as its own `wsx task` command, without the actor
    /// mark, and record the decision. A task that moved past the requested revision is
    /// recorded as not run and is an error.
    pub fn approve(name: &str, main: &Path, id: &str, wsx: &Path) -> Result<Approved> {
        let project_id = store::project_id(name, main);
        let lines = store::read_approvals(&project_id)?;
        run_request(
            name,
            main,
            &project_id,
            find_request(&lines, id)?.clone(),
            wsx,
        )
    }

    /// Run a request that waited for its `after` task, once that task has landed: the same run
    /// as `approve`, its decision naming the owner's message. Refused while the task is open.
    /// ref: docs/tasks.md "Approvals"
    pub fn approve_waiting(name: &str, main: &Path, id: &str, wsx: &Path) -> Result<Approved> {
        let project_id = store::project_id(name, main);
        let lines = store::read_approvals(&project_id)?;
        let request = waiting_approvals(&lines)
            .into_iter()
            .find(|line| line.id() == id)
            .with_context(|| format!("no waiting approval {id}"))?
            .clone();
        if let ApprovalLine::Request {
            after: Some(after), ..
        } = &request
        {
            let state = TaskDir::open(&project_id, *after)?.read_record()?.state;
            if state != super::TaskState::Landed {
                bail!("#{after} is {}, not landed; {id} waits", state.as_str());
            }
        }
        run_request(name, main, &project_id, request, wsx)
    }

    fn run_request(
        name: &str,
        main: &Path,
        project_id: &str,
        request: ApprovalLine,
        wsx: &Path,
    ) -> Result<Approved> {
        let ApprovalLine::Request {
            id,
            action,
            task,
            revision,
            commit,
            lease,
            path,
            url,
            said: owner_said,
            run,
            ..
        } = request
        else {
            unreachable!("only requests run");
        };
        let id = id.as_str();
        if action == ApprovalAction::Run {
            return start_run(name, main, project_id, id, run.as_ref(), wsx, owner_said);
        }
        // ^ The owner approves one revision: a task that moved on needs a new request.
        if let (Some(task), Some(revision)) = (task, revision) {
            let now = TaskDir::open(project_id, task)?.read_record()?.revision;
            if now != revision {
                let outcome =
                    format!("not run: #{task} moved from r{revision} to r{now}; ask again");
                let result = DecisionResult::new(DecisionState::NotRun, outcome.as_str());
                decide(project_id, id, true, None, result, owner_said)?;
                bail!("{outcome}");
            }
        }
        // ^ Land and discard are `wsx task` commands; the rest are `wsx project`'s.
        let group = match action {
            ApprovalAction::Land | ApprovalAction::Discard => "task",
            _ => "project",
        };
        let mut argv: Vec<String> = vec![group.into()];
        match action {
            ApprovalAction::Land => {
                argv.extend(["land".into(), task.unwrap_or_default().to_string()]);
            }
            ApprovalAction::Discard => argv.extend([
                "close".into(),
                task.unwrap_or_default().to_string(),
                "--discard".into(),
            ]),
            ApprovalAction::Project => {
                argv.extend(["add".into(), path.unwrap_or_default()]);
                if let Some(url) = url {
                    argv.extend(["--clone".into(), url]);
                }
            }
            ApprovalAction::Run => unreachable!("a run starts in a session (start_run)"),
            ApprovalAction::Push => {
                argv.push("push".into());
                // ^ No commit: the default branch tip at run time (a push that waited for a land).
                if let Some(commit) = commit {
                    argv.extend(["--commit".into(), commit]);
                }
                // ^ The owner approved a rewrite over the origin tip the request saw, no other.
                if let Some(lease) = lease {
                    argv.extend(["--force".into(), format!("--lease={lease}")]);
                }
            }
            ApprovalAction::Deploy | ApprovalAction::Release => {
                // ^ An approved run waits for a running deploy or release, as a land's deploy does.
                argv.extend([action_name(action).into(), "--approved".into()]);
                if let Some(commit) = commit {
                    argv.extend(["--commit".into(), commit]);
                }
            }
        }
        argv.extend(["-p".into(), name.into(), "--json".into()]);
        let output = std::process::Command::new(wsx)
            .args(&argv)
            .env_remove(ACTOR_ENV)
            .stdin(std::process::Stdio::null())
            .output()
            .context("cannot run the approved action")?;
        let result: serde_json::Value =
            serde_json::from_slice(&output.stdout).unwrap_or(serde_json::Value::Null);
        let said = result["message"]
            .as_str()
            .map(str::to_string)
            .or_else(|| {
                result["state"]
                    .as_str()
                    .map(|state| format!("state {state}"))
            })
            .unwrap_or_else(|| String::from_utf8_lossy(&output.stderr).trim().to_string());
        let (state, word) = if output.status.success() {
            (DecisionState::Done, "done")
        } else {
            (DecisionState::Failed, "failed")
        };
        let decided = DecisionResult::new(state, format!("{word}: {said}"));
        decide(project_id, id, true, None, decided.clone(), owner_said)?;
        Ok(Approved { decided, result })
    }

    /// The session an approved run's command runs in.
    pub fn run_session(id: &str) -> String {
        format!("run-{id}")
    }

    /// The decision of a run that starts: where it runs, and its command.
    fn running_in_session(id: &str, argv: &[String]) -> DecisionResult {
        DecisionResult::new(
            DecisionState::Running,
            format!(
                "running in session {}: {}",
                run_session(id),
                command_line(argv)
            ),
        )
    }

    /// Start an approved run in a session of the project's main checkout: the pane runs
    /// `wsx task ran <id>`, which runs the request's own command on the pane's terminal, so the
    /// owner watches it and answers a prompt (`sudo`) there. The decision says where it runs;
    /// its end is a `Ran` line. ref: docs/tasks.md "Approved runs"
    fn start_run(
        name: &str,
        main: &Path,
        project_id: &str,
        id: &str,
        run: Option<&super::chat_host::RunSpec>,
        wsx: &Path,
        owner_said: Option<u64>,
    ) -> Result<Approved> {
        let Some(run) = run else {
            let outcome = "not run: the request names no command";
            let result = DecisionResult::new(DecisionState::NotRun, outcome);
            decide(project_id, id, true, None, result, owner_said)?;
            bail!("{outcome}");
        };
        let (config, _) = crate::config::global::GlobalConfig::load()?;
        let argv = vec![
            wsx.display().to_string(),
            "task".into(),
            "ran".into(),
            id.into(),
            "-p".into(),
            name.into(),
        ];
        // ^ The decision comes first: the pane's `ran` refuses a request that is not approved.
        let decided = running_in_session(id, &run.argv);
        decide(project_id, id, true, None, decided.clone(), owner_said)?;
        let started = crate::ops::create_session_launch(
            &crate::runtime::Client::local(),
            &config,
            main,
            run_session(id),
            argv,
            None,
        );
        match started {
            Ok(_) => Ok(Approved {
                decided,
                result: serde_json::Value::Null,
            }),
            // ^ No pane, no run: its end says so, and the asker hears it as it hears any end.
            Err(error) => {
                let said = format!("not run: no session started ({error:#})");
                store::append_approval(
                    project_id,
                    ApprovalLine::Ran {
                        id: id.into(),
                        exit: None,
                        tail: said.clone(),
                        unix_ms: now_unix_ms(),
                    },
                )?;
                Ok(Approved {
                    decided: DecisionResult::new(DecisionState::NotRun, said),
                    result: serde_json::Value::Null,
                })
            }
        }
    }

    /// Run `wsx <argv> -p <project> --json` as the owner (no task actor) and return its JSON
    /// answer, or what it said when it failed. The web and the TUI both run an owner's task
    /// action this way, the CLI's own path.
    pub fn run_as_owner(
        wsx: &Path,
        project: &str,
        mut argv: Vec<String>,
    ) -> Result<serde_json::Value, String> {
        argv.extend(["-p".into(), project.into(), "--json".into()]);
        let output = std::process::Command::new(wsx)
            .args(&argv)
            .env_remove(ACTOR_ENV)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            return Err(said.trim().trim_start_matches("Error: ").to_string());
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|_| format!("wsx {} did not print JSON", argv[1]))
    }

    /// Record that the owner denied a pending request.
    pub fn deny(name: &str, main: &Path, id: &str, note: Option<String>) -> Result<()> {
        let project_id = store::project_id(name, main);
        find_request(&store::read_approvals(&project_id)?, id)?;
        let note = note.filter(|note| !note.trim().is_empty());
        if note
            .as_ref()
            .is_some_and(|note| note.len() > MAX_MESSAGE_BYTES)
        {
            bail!("the note is larger than the limit of {MAX_MESSAGE_BYTES} bytes");
        }
        let result = DecisionResult::new(DecisionState::NotRun, "denied");
        decide(&project_id, id, false, note, result, None)
    }

    /// Settle a pending request that no longer applies, with why; the chat host tells the
    /// lead and the owner in the chat.
    pub fn drop_request(project_id: &str, id: &str, why: &str) -> Result<()> {
        let result = DecisionResult::dropped(why);
        decide(project_id, id, false, None, result, None)
    }

    /// Record a request the owner approved by asking for it in the chat: the lead names the
    /// owner's message `said` of its running turn, and the action runs without a button.
    /// The id of the recorded request is returned. ref: docs/tasks.md "Approvals"
    pub fn approve_by_message(
        project_id: &str,
        request: ApprovalLine,
        said: u64,
    ) -> Result<String> {
        check_owner_said(project_id, request.chat(), said)?;
        let line = store::append_approval(project_id, request)?;
        let id = line.id().to_string();
        store::append_approval(
            project_id,
            ApprovalLine::Decision {
                id: id.clone(),
                approved: true,
                note: None,
                result: DecisionResult::new(
                    DecisionState::Running,
                    format!("approved by owner message {said}"),
                ),
                owner_said: Some(said),
                unix_ms: now_unix_ms(),
            },
        )?;
        Ok(id)
    }

    /// Record a request the owner approved in the chat that can run only once task `after` has
    /// landed: `said` is checked now, in the owner's turn, and kept on the request; the lead
    /// host runs it when `after` lands (`approve_waiting`). Nothing is recorded when a check fails.
    /// ref: docs/tasks.md "Approvals"
    pub fn approve_after(project_id: &str, mut request: ApprovalLine, said: u64) -> Result<String> {
        check_owner_said(project_id, request.chat(), said)?;
        let ApprovalLine::Request {
            after: Some(after),
            task,
            said: kept,
            ..
        } = &mut request
        else {
            bail!("only a request that waits is recorded");
        };
        if *task == Some(*after) {
            bail!("--after {after}: a task cannot wait for itself; nothing was recorded");
        }
        let state = TaskDir::open(project_id, *after)
            .and_then(|dir| dir.read_record())
            .with_context(|| format!("--after {after}: no such task; nothing was recorded"))?
            .state;
        if !state.is_open() {
            bail!(
                "--after {after}: #{after} is {}, not open; nothing was recorded",
                state.as_str()
            );
        }
        *kept = Some(said);
        Ok(store::append_approval(project_id, request)?
            .id()
            .to_string())
    }

    /// Refuse unless `said` is an owner message of the lead's running turn.
    pub fn check_owner_said(project_id: &str, chat: Option<&str>, said: u64) -> Result<()> {
        let manager = ChatDir::existing_in(project_id, chat)?
            .context("the chat has no log, so no owner message")?;
        super::chat_host::owner_said_in_turn(&manager.read_log()?, said)
            .map_err(|why| anyhow::anyhow!("--owner-said {said}: {why}; nothing was run"))
    }

    fn decide(
        project_id: &str,
        id: &str,
        approved: bool,
        note: Option<String>,
        mut result: DecisionResult,
        owner_said: Option<u64>,
    ) -> Result<()> {
        result.outcome = result.outcome.chars().take(MAX_OUTCOME_CHARS).collect();
        store::append_approval(
            project_id,
            ApprovalLine::Decision {
                id: id.into(),
                approved,
                note,
                result,
                owner_said,
                unix_ms: now_unix_ms(),
            },
        )
        .map(drop)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;

        #[test]
        fn a_request_a_leaving_host_did_not_take_goes_to_the_host_started_again() {
            let dir = std::env::current_dir().unwrap().join(".work/s");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("say-{}", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            // ^ The first connection is closed unanswered, as by a host that exits; the next is answered.
            let host = std::thread::spawn(move || {
                for answer in ["", r#"{"ok":true,"busy":false,"message":"taken"}"#] {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream.read_to_end(&mut Vec::new()).unwrap();
                    stream.write_all(answer.as_bytes()).unwrap();
                }
            });
            let mut starts = 0;
            // ^ The first start's host has left already: no socket.
            let answer = send_starting(
                || {
                    starts += 1;
                    Ok(match starts {
                        1 => dir.join("gone"),
                        _ => path.clone(),
                    })
                },
                &ChatRequest::Status,
            )
            .unwrap();
            host.join().unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!((answer.message.as_str(), starts), ("taken", 3));
        }

        #[test]
        fn a_decision_is_read_by_its_state_and_an_older_line_by_its_words() {
            let read = |fields: serde_json::Value| {
                let mut line = serde_json::json!({"kind": "decision", "id": "a2", "approved": true, "unix_ms": 1});
                line.as_object_mut()
                    .unwrap()
                    .extend(fields.as_object().unwrap().clone());
                match serde_json::from_value(line).unwrap() {
                    ApprovalLine::Decision { result, .. } => result,
                    other => panic!("not a decision: {other:?}"),
                }
            };
            // ^ What `start_run` records, written and read again.
            let started = running_in_session("a2", &["sleep".into(), "1".into()]);
            assert_eq!(started.state, DecisionState::Running);
            assert_eq!(read(serde_json::to_value(&started).unwrap()), started);
            for (words, state) in [
                ("done", DecisionState::Done),
                ("done: landed", DecisionState::Done),
                ("failed: no remote", DecisionState::Failed),
                ("running in session run-a2: make", DecisionState::Running),
                ("approved by owner message 7", DecisionState::Running),
                ("not run: #3 moved from r1 to r2", DecisionState::NotRun),
                ("denied", DecisionState::NotRun),
                ("dropped; #3 is closed", DecisionState::Dropped),
            ] {
                let old = read(serde_json::json!({ "outcome": words }));
                assert_eq!((old.state, old.outcome.as_str()), (state, words));
            }
            let dropped = read(serde_json::json!({ "outcome": "dropped; #3 is closed" }));
            assert_eq!(
                decision_words("Approve land #3", false, &dropped),
                "Dropped land #3: #3 is closed"
            );
        }
    }
}

#[allow(dead_code)]
pub mod store {
    //! Project runtime records under `$XDG_STATE_HOME/wsx/workstreams/runtime/<project-id>/`.
    //! ref: docs/tasks.md "Store"

    use super::{now_unix_ms, LogEntry, LogEvent, MessageKind, TaskRecord, TaskState, WaitOn};
    use crate::config::global::is_agent_name;
    use crate::model::workspace::OwnerReminderConfig;
    use crate::text;
    use anyhow::{anyhow, bail, Context, Result};
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};
    use std::fs::{self, DirBuilder, File, OpenOptions};
    use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    use std::os::unix::io::AsRawFd;
    use std::path::{Path, PathBuf};

    const MAX_RECORD_BYTES: u64 = 64 * 1024;
    const MAX_LOG_LINE_BYTES: usize = 160 * 1024;
    /// Past this size only non-progress events are appended.
    const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
    /// Hard stop, so a stream of steers cannot fill the disk either.
    const MAX_LOG_HARD_BYTES: u64 = 16 * 1024 * 1024;
    /// `TaskDir::last_event` looks at this much of the log's end before it reads all of it.
    const LOG_TAIL_SCAN_BYTES: u64 = 512 * 1024;
    const MAX_PROJECT_ID_BYTES: usize = 64;
    pub const RECORD_FILE: &str = "task.json";
    pub const LOG_FILE: &str = "log.jsonl";
    pub const RESULT_FILE: &str = "result.json";
    pub const REPORT_FILE: &str = "report.md";
    /// The newest look of the round the host has not posted yet (`pictures::Held`).
    pub const HELD_LOOK_FILE: &str = "held-look.json";
    /// The logical name of a task host's socket; the socket itself is in `socket_dir()`.
    const SOCKET_FILE: &str = "host.sock";
    const COUNTER_FILE: &str = "next";

    pub use crate::runtime::state_dir;

    pub(crate) fn tasks_root() -> PathBuf {
        crate::workspace::project_runtime_root()
    }

    /// The owner-only folder of host sockets: `<TMPDIR>/wsx-<uid>`, or `/tmp/wsx-<uid>` when
    /// `TMPDIR` is too long for a socket name. A host and its callers must share `TMPDIR`.
    /// ^ `sun_path` holds 104 bytes on macOS, and a socket in the store passed that with a
    /// long `XDG_STATE_HOME` or project name. ref: docs/tasks.md "Store"
    pub fn socket_dir() -> PathBuf {
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let name = format!("wsx-{uid}");
        let base = std::env::temp_dir();
        // ^ Room for "/wsx-<uid>/t-<16 hex>.sock" within 103 bytes.
        if base.is_absolute() && base.as_os_str().len() <= 64 {
            base.join(name)
        } else {
            PathBuf::from("/tmp").join(name)
        }
    }

    /// A host's socket: `<socket_dir>/<kind>-<16 hex of sha256(logical path)>.sock`. Every
    /// process that names the same store path names the same socket, and the path is at most
    /// about 90 bytes.
    fn socket_for(kind: char, logical: &Path) -> PathBuf {
        let digest = Sha256::digest(logical.as_os_str().as_encoded_bytes());
        let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        socket_dir().join(format!("{kind}-{hash}.sock"))
    }

    /// Create the socket folder owner-only, or check one that exists: a real folder of this
    /// user that no one else can enter. A host calls it before it binds.
    pub fn prepare_socket_dir(socket: &Path) -> Result<()> {
        let dir = socket
            .parent()
            .ok_or_else(|| anyhow!("socket {} has no folder", socket.display()))?;
        create_private_dir(dir)?;
        let metadata = fs::symlink_metadata(dir)?;
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
            bail!(
                "{} must belong to this user and be closed to others (chmod 700)",
                dir.display()
            );
        }
        Ok(())
    }

    /// `<name-slug>-<8 hex of sha256(path)>`: readable, and unique per project path.
    pub fn project_id(name: &str, path: &Path) -> String {
        let slug = id_slug(name);
        let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
        let hash: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
        if slug.is_empty() {
            hash
        } else {
            format!("{slug}-{hash}")
        }
    }

    /// The name part of a project id: lowercase letters and digits, `-` between, at most 40.
    fn id_slug(name: &str) -> String {
        let mut slug: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        slug.truncate(40);
        slug.trim_matches('-').to_string()
    }

    pub(super) fn validate_project_id(value: &str) -> Result<()> {
        let valid = !value.is_empty()
            && value.len() <= MAX_PROJECT_ID_BYTES
            && !value.starts_with('-')
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(())
        } else {
            bail!("invalid task project ID {value:?}: use 1..{MAX_PROJECT_ID_BYTES} of a-z, 0-9 and -")
        }
    }

    /// A task number as typed: decimal, 1 or more, at most u32.
    pub fn parse_task_number(value: &str) -> Result<u32> {
        let value = value.strip_prefix('t').unwrap_or(value);
        match value.parse::<u32>() {
            Ok(n) if n > 0 && value.bytes().all(|b| b.is_ascii_digit()) => Ok(n),
            _ => bail!("invalid task number {value:?}: use a number such as 3 or t3"),
        }
    }

    pub(crate) fn create_private_dir(path: &Path) -> Result<()> {
        match DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                require_real_dir(path)
            }
            Err(error) => Err(error).with_context(|| format!("cannot create {}", path.display())),
        }
    }

    fn require_real_dir(path: &Path) -> Result<()> {
        let metadata = fs::symlink_metadata(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        if !metadata.file_type().is_dir() {
            bail!("{} is not a directory (a link is refused)", path.display());
        }
        Ok(())
    }

    pub(crate) fn project_dir(project_id: &str) -> Result<PathBuf> {
        validate_project_id(project_id)?;
        let dir = tasks_root().join(project_id);
        Ok(dir)
    }

    /// Create `tasks/<project-id>/` and its parents, each owner-only.
    pub(super) fn ensure_project_dir(project_id: &str) -> Result<PathBuf> {
        let root = tasks_root();
        if let Some(wsx) = root.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(wsx)
                .with_context(|| format!("cannot create {}", wsx.display()))?;
        }
        create_private_dir(&root)?;
        let dir = project_dir(project_id)?;
        create_private_dir(&dir)?;
        Ok(dir)
    }

    pub(crate) fn open_nofollow(path: &Path, options: &mut OpenOptions) -> Result<File> {
        options
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("cannot open {}", path.display()))
    }

    /// `open_nofollow`, then an exclusive lock that holds until the file closes.
    pub(crate) fn open_locked(path: &Path, options: &mut OpenOptions) -> Result<File> {
        let file = open_nofollow(path, options)?;
        crate::fs_util::flock(file.as_raw_fd(), false)
            .with_context(|| format!("cannot lock {}", path.display()))?;
        Ok(file)
    }

    /// `open_nofollow` for reading; `None` when `path` does not exist (a dangling link counts as
    /// missing). Any other failure is an error.
    pub(super) fn open_if_exists(path: &Path) -> Result<Option<File>> {
        match open_nofollow(path, OpenOptions::new().read(true)) {
            Ok(file) => Ok(Some(file)),
            Err(error) => {
                // ^ Decide from the open's own error: a second look at the path can see a file
                // that a rename created after the open failed.
                let missing = match error.downcast_ref::<std::io::Error>() {
                    Some(io) if io.kind() == std::io::ErrorKind::NotFound => true,
                    // O_NOFOLLOW on a link gives ELOOP: only a dangling link counts as missing.
                    Some(io) if io.raw_os_error() == Some(libc::ELOOP) => {
                        path.symlink_metadata().is_ok_and(|m| m.is_symlink()) && !path.exists()
                    }
                    _ => false,
                };
                if missing {
                    Ok(None)
                } else {
                    Err(error)
                }
            }
        }
    }

    pub(crate) fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
        read_open_bounded(
            open_nofollow(path, OpenOptions::new().read(true))?,
            path,
            limit,
        )
    }

    /// `read_bounded`, or `None` when `path` does not exist.
    pub(crate) fn read_bounded_if_exists(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
        open_if_exists(path)?
            .map(|file| read_open_bounded(file, path, limit))
            .transpose()
    }

    fn read_open_bounded(file: File, path: &Path, limit: u64) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("cannot read {}", path.display()))?;
        if bytes.len() as u64 > limit {
            bail!("{} is larger than {limit} bytes", path.display());
        }
        Ok(bytes)
    }

    /// With `WSX_TRACE_READ_LOG` set, one stderr line per whole-log read: a scenario counts them
    /// to prove a reader does not parse a whole log it does not need.
    fn trace_read_log(path: &Path) {
        if std::env::var_os("WSX_TRACE_READ_LOG").is_some() {
            eprintln!("wsx-trace read_log {}", path.display());
        }
    }

    /// The last `limit` bytes of `file`, and how many bytes came before them. When that count
    /// is not 0 the first line of the bytes may be cut (see `after_cut_line`).
    pub fn read_tail_bytes(file: &mut File, limit: u64) -> std::io::Result<(Vec<u8>, u64)> {
        let start = file.metadata()?.len().saturating_sub(limit);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        Read::take(&mut *file, limit).read_to_end(&mut bytes)?;
        Ok((bytes, start))
    }

    /// The bytes of `read_tail_bytes` without the first line when the read started inside the
    /// file, since that line may be cut.
    fn after_cut_line(bytes: &[u8], skipped: u64) -> &[u8] {
        if skipped == 0 {
            return bytes;
        }
        match bytes.iter().position(|byte| *byte == b'\n') {
            Some(end) => &bytes[end + 1..],
            None => &[],
        }
    }

    /// The lines of `paths` (oldest file first) from their end, as `parse` reads them, in reading
    /// order: the last `first` bytes, then four times as many until `enough` holds for them, the
    /// files are read whole or `limit` bytes are read. Each step reads and parses only the bytes
    /// before the last step's. Lines `parse` refuses are skipped. The one backward read of the
    /// task logs: a view needs a log's end, not all of it (docs/tasks.md "Log window").
    fn read_back<T>(
        paths: &[PathBuf],
        first: u64,
        limit: u64,
        parse: impl Fn(&[u8]) -> Option<T>,
        enough: impl Fn(&[T]) -> bool,
    ) -> Result<Vec<T>> {
        // ^ Newest file first: its handle, where its read part starts, and the start of the line
        // cut there, which the next step completes.
        let mut files: Vec<(&PathBuf, File, u64, Vec<u8>)> = Vec::new();
        for path in paths.iter().rev() {
            if let Some(file) = open_if_exists(path)? {
                let len = file
                    .metadata()
                    .with_context(|| format!("cannot read {}", path.display()))?
                    .len();
                files.push((path, file, len, Vec::new()));
            }
        }
        let (mut entries, mut read, mut want) = (Vec::new(), 0u64, first.min(limit));
        for (path, file, start, cut) in &mut files {
            while *start > 0 {
                if read >= want {
                    if read >= limit || enough(&entries) {
                        return Ok(entries);
                    }
                    want = want.saturating_mul(4).min(limit);
                }
                let from = start.saturating_sub(want - read);
                file.seek(SeekFrom::Start(from))
                    .with_context(|| format!("cannot read {}", path.display()))?;
                let mut bytes = Vec::new();
                Read::take(&mut *file, *start - from)
                    .read_to_end(&mut bytes)
                    .with_context(|| format!("cannot read {}", path.display()))?;
                read += *start - from;
                *start = from;
                bytes.append(cut);
                let whole = match from {
                    0 => &bytes[..],
                    _ => match bytes.iter().position(|byte| *byte == b'\n') {
                        Some(end) => {
                            *cut = bytes[..end].to_vec();
                            &bytes[end + 1..]
                        }
                        None => {
                            *cut = bytes;
                            continue;
                        }
                    },
                };
                let mut older: Vec<T> = whole
                    .split(|byte| *byte == b'\n')
                    .filter_map(&parse)
                    .collect();
                older.append(&mut entries);
                entries = older;
            }
        }
        Ok(entries)
    }

    pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
        crate::fs_util::write_atomic(
            path,
            bytes,
            crate::fs_util::AtomicWrite::replace().mode(0o600),
        )
        .with_context(|| format!("cannot write {}", path.display()))
    }

    /// How long a posted key stays on file: the longest window of any caller, an owner reminder's
    /// `tasks.ownerReminder.everyHours`.
    const POST_KEY_KEEP_SECS: u64 = OwnerReminderConfig::MAX_HOURS * 3600;

    /// Run `post` unless a post with the same `key` was kept in the last `window_secs` of this
    /// project: false then, and nothing runs. The time of a kept post is saved in
    /// `post-keys.json` of the project's folder after `post` succeeded, so a dropped post never
    /// renews the window; keys past `POST_KEY_KEEP_SECS` are dropped from the file. A file that cannot be
    /// read counts as empty. ref: docs/tasks.md "Routines"
    pub fn post_once(
        project_id: &str,
        key: &str,
        now_secs: u64,
        window_secs: u64,
        post: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        let path = ensure_project_dir(project_id)?.join("post-keys.json");
        let mut keys: std::collections::BTreeMap<String, u64> = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if keys
            .get(key)
            .is_some_and(|last| now_secs.saturating_sub(*last) < window_secs)
        {
            return Ok(false);
        }
        post()?;
        keys.retain(|_, last| now_secs.saturating_sub(*last) < POST_KEY_KEEP_SECS);
        keys.insert(key.to_string(), now_secs);
        write_atomic(&path, &serde_json::to_vec(&keys)?)?;
        Ok(true)
    }

    /// Replace a note of the lead's notes folder.
    pub fn write_note(path: &Path, text: &str) -> Result<()> {
        write_atomic(path, text.as_bytes())
    }

    /// `tasks/agents/<account><suffix>`, one account's file (`claude`, `pi-anthropic`), shared by
    /// every host on this machine. ref: docs/tasks.md "Agents"
    fn account_file(account: &str, suffix: &str) -> Result<PathBuf> {
        if !is_agent_name(account) {
            bail!("no account {account}");
        }
        Ok(tasks_root()
            .join("agents")
            .join(format!("{account}{suffix}")))
    }

    /// Add a turn's cost to `account`'s spend of the day that starts at `day_ms`, and return that
    /// day's total. One file per account holds only the current day. Two hosts writing at once can
    /// lose one turn's cost, which a daily budget can bear. ref: docs/tasks.md "Agents"
    pub fn add_spend(account: &str, day_ms: u64, micro_usd: u64) -> Result<u64> {
        let path = account_file(account, ".spend.json")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let spent = read_bounded_if_exists(&path, 4096)?
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .filter(|record| record["day_ms"].as_u64() == Some(day_ms))
            .and_then(|record| record["micro_usd"].as_u64())
            .unwrap_or(0)
            .saturating_add(micro_usd);
        write_atomic(
            &path,
            serde_json::json!({ "day_ms": day_ms, "micro_usd": spent })
                .to_string()
                .as_bytes(),
        )?;
        Ok(spent)
    }

    /// The largest `rate_limit_info` kept; a bigger one is not Claude's and is not written.
    const RATE_LIMIT_BYTES: u64 = 16 * 1024;
    /// A rate limit record this old is stale past every window Claude reports, and is removed.
    const RATE_LIMIT_KEEP_MS: u64 = 8 * 24 * 3_600_000;

    /// Keep `account`'s newest `rate_limit_info` as the agent sent it, with when it came: one file
    /// per account, rewritten. ref: docs/tasks.md "Usage"
    pub fn note_rate_limit(account: &str, info: &serde_json::Value, now_ms: u64) -> Result<()> {
        let path = account_file(account, ".rate.json")?;
        let bytes = serde_json::json!({ "unix_ms": now_ms, "info": info }).to_string();
        if !info.is_object() || bytes.len() as u64 > RATE_LIMIT_BYTES {
            bail!("no rate limit info");
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        write_atomic(&path, bytes.as_bytes())
    }

    /// `account`'s newest rate limit record (`{unix_ms, info}`). One older than 8 days is removed.
    pub fn rate_limit(account: &str, now_ms: u64) -> Option<serde_json::Value> {
        let path = account_file(account, ".rate.json").ok()?;
        let bytes = read_bounded_if_exists(&path, RATE_LIMIT_BYTES + 64).ok()??;
        let record = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
        if record["unix_ms"].as_u64()? + RATE_LIMIT_KEEP_MS < now_ms {
            let _ = fs::remove_file(&path);
            return None;
        }
        Some(record)
    }

    /// A backoff that starts within this time after the last limit ended continues its row: a
    /// limit with no reset time that keeps coming back becomes one long limit.
    /// ref: docs/tasks.md "Agents"
    const LIMIT_ROW_GAP_MS: u64 = 15 * 60_000;

    /// An account's limit on record: refused since `since_ms`, until `until_ms` (unix ms). A limit
    /// the provider reported also names the `window` it came from (Claude's `rateLimitType`, as
    /// `five_hour`) and the `model` of the turn it refused, which a probe asks with.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AccountLimit {
        pub since_ms: u64,
        pub until_ms: u64,
        pub window: Option<String>,
        pub model: Option<String>,
    }

    /// Where a provider reported a limit: its window and the model of the refused turn.
    #[derive(Debug, Clone, Copy)]
    pub struct LimitSource<'a> {
        pub window: &'a str,
        pub model: &'a str,
    }

    fn read_limit(account: &str) -> Option<AccountLimit> {
        let bytes = read_bounded_if_exists(&account_file(account, ".json").ok()?, 4096).ok()??;
        let record = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
        let until_ms = record["until_ms"].as_u64()?;
        let text = |name: &str| record[name].as_str().map(str::to_string);
        Some(AccountLimit {
            since_ms: record["since_ms"].as_u64().unwrap_or(until_ms),
            until_ms,
            window: text("window"),
            model: text("model"),
        })
    }

    /// Record that `account` refuses turns until `until_ms`, as of `now_ms`, with where the provider
    /// reported it (None for a limit wsx made: a budget, a backoff, a stand-in's retry). A limit that
    /// `continues` the last one (a backoff with no reset time, or the same wait again) keeps its
    /// start when it follows within the row gap.
    pub fn mark_limited(
        account: &str,
        until_ms: u64,
        now_ms: u64,
        continues: bool,
        source: Option<LimitSource>,
    ) -> Result<()> {
        let path = account_file(account, ".json")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let since_ms = continues
            .then(|| read_limit(account))
            .flatten()
            .filter(|last| last.until_ms.saturating_add(LIMIT_ROW_GAP_MS) >= now_ms)
            .map_or(now_ms, |last| last.since_ms.min(now_ms));
        let mut record = serde_json::json!({ "since_ms": since_ms, "until_ms": until_ms });
        if let Some(source) = source {
            record["window"] = source.window.into();
            record["model"] = source.model.into();
        }
        write_atomic(&path, record.to_string().as_bytes())
    }

    /// `account`'s recorded limit, if it still holds at `now_ms`. An unreadable record counts as
    /// none: the agent's own answer decides then.
    pub fn account_limit(account: &str, now_ms: u64) -> Option<AccountLimit> {
        read_limit(account).filter(|limit| limit.until_ms > now_ms)
    }

    /// `account` takes turns again before its recorded reset (the owner used a reset, or the
    /// provider lifted it): the record goes, so every waiting host resumes at its next look.
    /// ref: docs/tasks.md "Agents"
    pub fn clear_limit(account: &str) {
        if let Ok(path) = account_file(account, ".json") {
            let _ = fs::remove_file(path);
        }
    }

    /// Claim `account`'s next probe at `now_ms`: false while another host probed within
    /// `every_ms`, so one host on the machine asks the provider, not each one.
    pub fn claim_probe(account: &str, now_ms: u64, every_ms: u64) -> bool {
        let Ok(path) = account_file(account, ".probe.json") else {
            return false;
        };
        let last = read_bounded_if_exists(&path, 4096)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|record| record["unix_ms"].as_u64());
        if last.is_some_and(|last| last.saturating_add(every_ms) > now_ms) {
            return false;
        }
        if let Some(dir) = path.parent() {
            if fs::create_dir_all(dir).is_err() {
                return false;
            }
        }
        write_atomic(
            &path,
            serde_json::json!({ "unix_ms": now_ms })
                .to_string()
                .as_bytes(),
        )
        .is_ok()
    }

    /// When `account`'s recorded limit ends, if it is still ahead of `now_ms`.
    pub fn limited_until(account: &str, now_ms: u64) -> Option<u64> {
        account_limit(account, now_ms).map(|limit| limit.until_ms)
    }

    /// How long a failed sign-in on record keeps other hosts from trying the account: the owner's
    /// new sign-in is checked again after it. ref: docs/tasks.md "Agents"
    const SIGN_IN_RETRY_MS: u64 = 5 * 60_000;

    /// When a failed sign-in is tried again, for every host (the task hosts and the lead
    /// host): `SIGN_IN_RETRY_MS`, or the seconds in `WSX_TEST_SIGN_IN_RETRY_SECS`: for the task scenario
    /// only, which would otherwise wait 5 minutes to see the return home.
    pub fn sign_in_retry_ms() -> u64 {
        std::env::var("WSX_TEST_SIGN_IN_RETRY_SECS")
            .ok()
            .and_then(|secs| secs.parse::<u64>().ok())
            .map_or(SIGN_IN_RETRY_MS, |secs| secs * 1000)
    }

    /// A failed sign-in on record (`<account>.auth.json`): one failure, from the first turn it
    /// refused to the first that succeeds. ref: docs/tasks.md "Agents"
    #[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct SignIn {
        since_ms: u64,
        /// When the hosts try the account again.
        until_ms: u64,
        /// The sign-in is the owner's to fix: no refresh got a turn through.
        refused: bool,
        /// When a refresh outside the boundary last went through.
        refreshed_ms: Option<u64>,
    }

    impl SignIn {
        /// The refresh that went through within the retry period: another one now would not help.
        fn recent_refresh(&self, now_ms: u64) -> Option<u64> {
            self.refreshed_ms
                .filter(|at| at.saturating_add(sign_in_retry_ms()) > now_ms)
        }
    }

    fn read_sign_in(account: &str) -> Option<SignIn> {
        let bytes =
            read_bounded_if_exists(&account_file(account, ".auth.json").ok()?, 4096).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    fn write_sign_in(account: &str, record: SignIn) -> Result<()> {
        let path = account_file(account, ".auth.json")?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        write_atomic(&path, &serde_json::to_vec(&record)?)
    }

    /// Record that `account`'s sign-in failed at `now_ms`: every host on this machine skips the
    /// account until `sign_in_retry_ms` has passed, with no call to learn it. A failed retry keeps
    /// the first failure's `since_ms`. A turn that fails after its wait ended, by a refresh or by
    /// the retry time, makes the sign-in the owner's to fix.
    pub fn mark_sign_in_failed(account: &str, now_ms: u64) -> Result<()> {
        let old = read_sign_in(account);
        let refreshed_ms = old.and_then(|old| old.recent_refresh(now_ms));
        let retry_failed = old.is_some_and(|old| old.refused || old.until_ms <= now_ms);
        write_sign_in(
            account,
            SignIn {
                since_ms: old.map_or(now_ms, |old| old.since_ms.min(now_ms)),
                until_ms: now_ms + sign_in_retry_ms(),
                refused: refreshed_ms.is_some() || retry_failed,
                refreshed_ms,
            },
        )
    }

    /// Whether a refresh outside the boundary may help `account`'s failed sign-in now: one is on
    /// record, and none went through within the retry period.
    pub fn sign_in_refresh_due(account: &str, now_ms: u64) -> bool {
        read_sign_in(account).is_some_and(|record| record.recent_refresh(now_ms).is_none())
    }

    /// A refresh outside the boundary answered. One that went through ends the wait, and the record
    /// stays until a turn succeeds; a failed one leaves the sign-in to the owner. Right after one
    /// that went through, no answer changes the record.
    pub fn note_sign_in_refresh(account: &str, went_through: bool, now_ms: u64) -> Result<()> {
        let Some(mut record) = read_sign_in(account) else {
            return Ok(());
        };
        if record.recent_refresh(now_ms).is_some() || (!went_through && record.refused) {
            return Ok(());
        }
        if went_through {
            record.refused = false;
            record.until_ms = now_ms;
            record.refreshed_ms = Some(now_ms);
        } else {
            record.refused = true;
            record.until_ms = now_ms + sign_in_retry_ms();
        }
        write_sign_in(account, record)
    }

    /// When `account`'s failed sign-in began, once it is the owner's to fix: at once, but for
    /// Claude's, which a host first tries to refresh itself.
    pub fn sign_in_asks_owner(account: &str) -> Option<u64> {
        read_sign_in(account)
            .filter(|record| account != "claude" || record.refused)
            .map(|record| record.since_ms)
    }

    /// Whose limit and credit a turn runs on: Claude's account, or a Pi provider's
    /// (`anthropic/claude-opus-5-5` is `pi-anthropic`). Agents on one account share a limit; a local
    /// model through Pi does not share one with a paid provider. ref: docs/tasks.md "Agents"
    pub fn account(adapter: &str, model: &str) -> String {
        crate::provider::account(adapter, model)
    }

    /// When `account` may be tried again, while its failed sign-in is on record.
    pub fn sign_in_failed_until(account: &str, now_ms: u64) -> Option<u64> {
        let until_ms = read_sign_in(account)?.until_ms;
        (until_ms > now_ms).then_some(until_ms)
    }

    /// A turn on `account` went through: its failed sign-in on record, if any, is over.
    pub fn clear_sign_in_failed(account: &str) {
        if let Ok(path) = account_file(account, ".auth.json") {
            let _ = fs::remove_file(path);
        }
    }

    /// One task's folder. Every path inside it is fixed; no caller-given name reaches the disk.
    #[derive(Debug, Clone)]
    pub struct TaskDir {
        pub project_id: String,
        pub id: u32,
        pub path: PathBuf,
    }

    impl TaskDir {
        pub fn open(project_id: &str, id: u32) -> Result<Self> {
            let path = project_dir(project_id)?.join(id.to_string());
            require_real_dir(&path)
                .map_err(|_| anyhow!("task t{id} does not exist in {project_id}"))?;
            Ok(Self {
                project_id: project_id.into(),
                id,
                path,
            })
        }

        /// Take the next number for the project. A number is never reused, also
        /// when the task that took it failed to start and was removed.
        pub fn allocate(project_id: &str) -> Result<Self> {
            let dir = ensure_project_dir(project_id)?;
            let counter_path = dir.join(COUNTER_FILE);
            let mut counter = open_locked(
                &counter_path,
                OpenOptions::new().read(true).write(true).create(true),
            )?;
            let mut text = String::new();
            (&counter).take(32).read_to_string(&mut text)?;
            let mut next = match text.trim() {
                "" => 1,
                value => value
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .with_context(|| format!("{} is not a task number", counter_path.display()))?,
            };
            // ^ A folder left by an older counter still wins: mkdir must create a new one.
            loop {
                let path = dir.join(next.to_string());
                match DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => {
                        let following = next.checked_add(1).context("task numbers are used up")?;
                        counter.set_len(0)?;
                        std::io::Seek::rewind(&mut counter)?;
                        counter.write_all(following.to_string().as_bytes())?;
                        counter.sync_all()?;
                        return Ok(Self {
                            project_id: project_id.into(),
                            id: next,
                            path,
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        next = next.checked_add(1).context("task numbers are used up")?;
                    }
                    Err(error) => {
                        return Err(error)
                            .with_context(|| format!("cannot create {}", path.display()))
                    }
                }
            }
        }

        pub fn file(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }

        pub fn read_record(&self) -> Result<TaskRecord> {
            let bytes = read_bounded(&self.file(RECORD_FILE), MAX_RECORD_BYTES)?;
            let record: TaskRecord = crate::saved::tolerant(
                &bytes,
                &self.file(RECORD_FILE),
                &["id", "project_id", "state", "revision"],
            )?;
            if record.id != self.id || record.project_id != self.project_id {
                bail!("{} names another task", self.file(RECORD_FILE).display());
            }
            Ok(record)
        }

        /// A wait on the owner that an older host recorded as the first line of the
        /// worker's summary gets the whole summary again, taken from the newest `result` event. A
        /// reason that is not that first line (a stop, a disk wait) or already whole stays.
        /// Returns whether `record` changed.
        pub fn restore_question(&self, record: &mut TaskRecord) -> bool {
            let Some(waiting) = record.waiting.as_mut().filter(|waiting| {
                waiting.on == WaitOn::Owner && record.state == TaskState::Waiting
            }) else {
                return false;
            };
            let newest = self.last_event(|event| match event {
                LogEvent::Result { summary, .. } => Some(summary.clone()),
                _ => None,
            });
            let Ok(Some(summary)) = newest else {
                return false;
            };
            let whole = text::question(&summary);
            if whole == waiting.reason || waiting.reason != text::first_line(&summary) {
                return false;
            }
            waiting.reason = whole;
            true
        }

        pub fn write_record(&self, record: &TaskRecord) -> Result<()> {
            let bytes = serde_json::to_vec_pretty(record)?;
            if bytes.len() as u64 > MAX_RECORD_BYTES {
                bail!("task record is larger than {MAX_RECORD_BYTES} bytes");
            }
            crate::workspace::replace_private_file(&self.file(RECORD_FILE), &bytes)
        }

        /// Append one event. Returns false when a progress event was dropped
        /// because the log is full.
        pub fn append(&self, event: LogEvent) -> Result<bool> {
            let path = self.file(LOG_FILE);
            let mut file = open_nofollow(&path, OpenOptions::new().append(true).create(true))?;
            let size = file.metadata()?.len();
            if size >= MAX_LOG_HARD_BYTES || (event.is_progress() && size >= MAX_LOG_BYTES) {
                if event.is_progress() {
                    return Ok(false);
                }
                bail!("{} is full ({MAX_LOG_HARD_BYTES} bytes)", path.display());
            }
            let mut line = serde_json::to_vec(&LogEntry {
                unix_ms: now_unix_ms(),
                event,
            })?;
            if line.len() > MAX_LOG_LINE_BYTES {
                bail!("log event is larger than {MAX_LOG_LINE_BYTES} bytes");
            }
            line.push(b'\n');
            file.write_all(&line)
                .with_context(|| format!("cannot append to {}", path.display()))?;
            Ok(true)
        }

        pub fn read_log(&self) -> Result<Vec<LogEntry>> {
            let path = self.file(LOG_FILE);
            trace_read_log(&path);
            let Some(file) = open_if_exists(&path)? else {
                return Ok(Vec::new());
            };
            let mut entries = Vec::new();
            for (index, line) in BufReader::new(file.take(MAX_LOG_HARD_BYTES + 1))
                .split(b'\n')
                .enumerate()
            {
                let line = line.with_context(|| format!("cannot read {}", path.display()))?;
                if line.len() > MAX_LOG_LINE_BYTES {
                    bail!("{} line {} is too long", path.display(), index + 1);
                }
                if line.is_empty() {
                    continue;
                }
                // ^ A line cut by a crash mid-write is the last one; skip it rather than fail.
                match serde_json::from_slice(&line) {
                    Ok(entry) => entries.push(entry),
                    Err(_) => continue,
                }
            }
            Ok(entries)
        }

        /// The entries in the last `bytes` of the log (`read_back`); a line cut at the start is
        /// skipped.
        pub fn read_log_tail(&self, bytes: u64) -> Result<Vec<LogEntry>> {
            read_back(
                &[self.file(LOG_FILE)],
                bytes,
                bytes,
                |line| serde_json::from_slice(line).ok(),
                |_| true,
            )
        }

        /// The events of the lines `wanted` accepts from byte `from` on, each with the offset after
        /// its line. A last line without `\n` is still being written: it is left for the next read.
        /// ref: docs/tasks.md "Search"
        pub fn read_log_since(
            &self,
            from: u64,
            wanted: impl Fn(&[u8]) -> bool,
        ) -> Result<Vec<(u64, LogEntry)>> {
            let path = self.file(LOG_FILE);
            let Some(mut file) = open_if_exists(&path)? else {
                return Ok(Vec::new());
            };
            if file.metadata()?.len() <= from {
                return Ok(Vec::new());
            }
            file.seek(SeekFrom::Start(from))?;
            let mut reader = BufReader::new(file.take(MAX_LOG_HARD_BYTES));
            let (mut at, mut line, mut found) = (from, Vec::new(), Vec::new());
            loop {
                line.clear();
                let read = reader
                    .read_until(b'\n', &mut line)
                    .with_context(|| format!("cannot read {}", path.display()))?;
                if read == 0 || line.last() != Some(&b'\n') {
                    return Ok(found);
                }
                at += read as u64;
                if line.len() <= MAX_LOG_LINE_BYTES && wanted(&line) {
                    if let Ok(entry) = serde_json::from_slice(&line) {
                        found.push((at, entry));
                    }
                }
            }
        }

        /// What `pick` makes of the newest event it accepts, scanning the log from its end: the
        /// last `LOG_TAIL_SCAN_BYTES` first, more only when they hold no hit (`read_back`). Gives
        /// the answer of `read_log().iter().rev().find_map(..)` without a full parse per call.
        pub fn last_event<T>(&self, pick: impl Fn(&LogEvent) -> Option<T>) -> Result<Option<T>> {
            self.last_entry(|entry| pick(&entry.event))
        }

        /// `last_event` with the whole entry, for its time.
        pub fn last_entry<T>(&self, pick: impl Fn(&LogEntry) -> Option<T>) -> Result<Option<T>> {
            let newest = |entries: &[LogEntry]| entries.iter().rev().find_map(&pick);
            let entries = read_back(
                &[self.file(LOG_FILE)],
                LOG_TAIL_SCAN_BYTES,
                MAX_LOG_HARD_BYTES + 1,
                |line| serde_json::from_slice(line).ok(),
                |entries| newest(entries).is_some(),
            )?;
            Ok(newest(&entries))
        }

        /// The original prompt, read from the start of the log only.
        pub fn prompt(&self) -> Result<Option<String>> {
            let file = open_nofollow(&self.file(LOG_FILE), OpenOptions::new().read(true))?;
            let reader = BufReader::new(file.take(2 * MAX_LOG_LINE_BYTES as u64));
            for line in reader.split(b'\n').take(2) {
                let entry: LogEntry = match serde_json::from_slice(&line?) {
                    Ok(entry) => entry,
                    Err(_) => continue,
                };
                if let LogEvent::Message { text, .. } = entry.event {
                    return Ok(Some(text));
                }
            }
            Ok(None)
        }

        /// The texts of every `add` in the log, oldest first: what a task that has not started
        /// carries into its first turn, after the prompt.
        pub fn adds(&self) -> Result<Vec<String>> {
            Ok(self
                .read_log()?
                .into_iter()
                .filter_map(|entry| match entry.event {
                    LogEvent::Message {
                        mode: MessageKind::Add,
                        text,
                    } => Some(text),
                    _ => None,
                })
                .collect())
        }

        /// A small file of the task's folder that is not a saved format of its own (a report, a note).
        pub fn write_file(&self, name: &str, bytes: &[u8]) -> Result<()> {
            write_atomic(&self.file(name), bytes)
        }

        /// `result.json`, through its row.
        pub fn write_result(&self, bytes: &[u8]) -> Result<()> {
            crate::workspace::replace_private_file(&self.file(RESULT_FILE), bytes)
        }

        /// `held-look.json`, through its row.
        pub fn write_held_look(&self, bytes: &[u8]) -> Result<()> {
            crate::workspace::replace_private_file(&self.file(HELD_LOOK_FILE), bytes)
        }

        pub fn read_file(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
            read_bounded_if_exists(&self.file(name), limit)
        }

        pub fn socket_path(&self) -> PathBuf {
            socket_for('t', &self.file(SOCKET_FILE))
        }

        /// The socket on which the task host runs the worker's `wsx task check-run`.
        pub fn broker_path(&self) -> PathBuf {
            socket_for('w', &self.file("broker.sock"))
        }

        /// The lock of the task's end (`stale::end_task`): one end at a time. With `wait` false,
        /// none when another end holds it.
        pub fn lock_end(&self, wait: bool) -> Result<Option<File>> {
            let path = self.file("end.lock");
            let file = open_nofollow(&path, OpenOptions::new().write(true).create(true))?;
            let locked = crate::fs_util::flock(file.as_raw_fd(), !wait)
                .with_context(|| format!("cannot lock {}", path.display()))?;
            Ok(locked.then_some(file))
        }

        /// Remove the folder of a task that never started.
        pub fn remove(self) -> Result<()> {
            fs::remove_dir_all(&self.path)
                .with_context(|| format!("cannot remove {}", self.path.display()))
        }
    }

    const DEPLOYS_FILE: &str = "deploys.jsonl";
    const DEPLOYS_OLD_FILE: &str = "deploys.1.jsonl";
    /// Deploy records are read from the end of the file only.
    const MAX_DEPLOYS_READ_BYTES: u64 = 1024 * 1024;
    /// The deploy file rolls over to `deploys.1.jsonl` past this size; one old file is kept,
    /// and `read_deploys` reads across both.
    const MAX_DEPLOYS_BYTES: u64 = 4 * 1024 * 1024;

    const DEPLOY_LOCK_FILE: &str = "deploy.lock";
    const RUNNING_DEPLOY_FILE: &str = "deploying.json";
    const FOLLOW_UP_LOG_FILE: &str = "follow-up.log";
    const MAX_FOLLOW_UP_LOG_BYTES: u64 = 4 * 1024 * 1024;

    /// The output of what a land starts by itself (a deploy, the close of the task), appended;
    /// emptied first once it passes 4 MiB. ref: docs/tasks.md "Deploy and release"
    pub fn follow_up_log(project_id: &str) -> Result<File> {
        let path = follow_up_log_path(project_id)?;
        let file = open_nofollow(&path, OpenOptions::new().append(true).create(true))?;
        if file.metadata()?.len() > MAX_FOLLOW_UP_LOG_BYTES {
            file.set_len(0)?;
        }
        Ok(file)
    }

    pub fn follow_up_log_path(project_id: &str) -> Result<PathBuf> {
        Ok(ensure_project_dir(project_id)?.join(FOLLOW_UP_LOG_FILE))
    }

    /// Held while a deploy or release of the project runs, so they run one at a time.
    pub fn lock_deploys(project_id: &str) -> Result<File> {
        let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
        open_locked(&path, OpenOptions::new().write(true).create(true))
    }

    /// Held by a start of the host on `socket` until that host answers, so starts that come at once
    /// run one at a time and the later ones find it answering. It lies beside the socket: a caller
    /// takes it only when the host does not answer. ref: docs/tasks.md "Chat host"
    pub fn lock_start(socket: &Path) -> Result<File> {
        prepare_socket_dir(socket)?;
        open_locked(
            &socket.with_extension("lock"),
            OpenOptions::new().write(true).create(true),
        )
    }

    /// The project's push lock, waited for: approved pushes of one project run one at a time and
    /// each reads origin's tip under it. ref: docs/tasks.md "Push"
    pub fn lock_pushes(project_id: &str) -> Result<File> {
        let path = ensure_project_dir(project_id)?.join("push.lock");
        open_locked(&path, OpenOptions::new().write(true).create(true))
    }

    /// `lock_deploys` without waiting: `None` while another deploy or release runs.
    pub fn try_lock_deploys(project_id: &str) -> Result<Option<File>> {
        let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
        let file = open_nofollow(&path, OpenOptions::new().write(true).create(true))?;
        let locked = crate::fs_util::flock(file.as_raw_fd(), true)
            .with_context(|| format!("cannot lock {}", path.display()))?;
        Ok(locked.then_some(file))
    }

    /// The deploy lock a detached run was started with, as descriptor `fd`: refused unless `fd`
    /// is the project's `deploy.lock` and holds its lock. ref: docs/tasks.md "Deploy and release"
    pub fn adopt_deploy_lock(project_id: &str, fd: i32) -> Result<File> {
        let path = project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
        let expected = fs::symlink_metadata(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        // SAFETY: fstat only writes the zeroed struct it is given.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut stat) } != 0
            || stat.st_dev as u64 != expected.dev()
            || stat.st_ino as u64 != expected.ino()
        {
            bail!("descriptor {fd} is not {}", path.display());
        }
        // ^ The descriptor that holds the lock locks again at once; another one would wait.
        if !crate::fs_util::flock(fd, true)
            .with_context(|| format!("cannot lock {}", path.display()))?
        {
            bail!(
                "descriptor {fd} does not hold the lock of {}",
                path.display()
            );
        }
        // ^ Not handed on again: a wsxd this run starts would hold the lock after the run ends.
        // SAFETY: fcntl only sets a flag of the open descriptor fstat checked above.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            bail!("cannot keep descriptor {fd} to this process");
        }
        // SAFETY: `fd` is open (fstat passed) and this process owns it from here on.
        Ok(unsafe { <File as std::os::unix::io::FromRawFd>::from_raw_fd(fd) })
    }

    /// Record that this process runs a deploy or release of `commit` now, until `end_deploy`.
    pub fn begin_deploy(project_id: &str, kind: super::DeployKind, commit: &str) -> Result<()> {
        let pid = std::process::id();
        let running = super::RunningDeploy {
            kind,
            commit: commit.to_string(),
            pid,
            process_started_ms: process_started_ms(pid)
                .context("cannot read this process's start")?,
            since_unix_ms: super::now_unix_ms(),
        };
        let path = ensure_project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
        write_atomic(&path, &serde_json::to_vec(&running)?)
    }

    fn process_started_ms(pid: u32) -> Option<u64> {
        let (_, started) = crate::runtime::process_identity(i32::try_from(pid).ok()?).ok()?;
        u64::try_from(started).ok()
    }

    pub fn end_deploy(project_id: &str) -> Result<()> {
        let path = project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
        fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))
    }

    /// The deploy or release that runs now. A record whose process is gone is no run: one that
    /// was killed leaves its file behind.
    pub fn running_deploy(project_id: &str) -> Option<super::RunningDeploy> {
        let path = project_dir(project_id).ok()?.join(RUNNING_DEPLOY_FILE);
        let bytes = read_bounded_if_exists(&path, 4096).ok()??;
        let running: super::RunningDeploy = serde_json::from_slice(&bytes).ok()?;
        (process_started_ms(running.pid)? == running.process_started_ms).then_some(running)
    }

    /// Append one deploy or release record to `tasks/<project-id>/deploys.jsonl`.
    pub fn append_deploy(project_id: &str, record: &super::DeployRecord) -> Result<()> {
        let dir = ensure_project_dir(project_id)?;
        let path = dir.join(DEPLOYS_FILE);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.len() > MAX_DEPLOYS_BYTES) {
            fs::rename(&path, dir.join(DEPLOYS_OLD_FILE))
                .with_context(|| format!("cannot roll over {}", path.display()))?;
        }
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        open_nofollow(&path, OpenOptions::new().append(true).create(true))?
            .write_all(&line)
            .with_context(|| format!("cannot append to {}", path.display()))
    }

    /// The project's deploy and release records, oldest first, from the last MiB of the
    /// records: the end of the current file, and when that is shorter, the end of the old one.
    pub fn read_deploys(project_id: &str) -> Result<Vec<super::DeployRecord>> {
        let dir = project_dir(project_id)?;
        let mut records = Vec::new();
        let mut room = MAX_DEPLOYS_READ_BYTES;
        for name in [DEPLOYS_FILE, DEPLOYS_OLD_FILE] {
            let Some(mut file) = open_if_exists(&dir.join(name))? else {
                continue;
            };
            let (bytes, skipped) = read_tail_bytes(&mut file, room)?;
            let found: Vec<super::DeployRecord> = after_cut_line(&bytes, skipped)
                .split(|byte| *byte == b'\n')
                .filter_map(|line| serde_json::from_slice(line).ok())
                .collect();
            records.splice(0..0, found);
            // ^ The old file only fills what the current one left of the MiB.
            room = room.saturating_sub(bytes.len() as u64);
            if skipped > 0 || room == 0 {
                break;
            }
        }
        Ok(records)
    }

    /// All task numbers of a project, ascending.
    pub fn task_numbers(project_id: &str) -> Result<Vec<u32>> {
        let dir = project_dir(project_id)?;
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot list {}", dir.display()))
            }
        };
        let mut numbers: Vec<u32> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter(|n| *n > 0)
            .collect();
        numbers.sort_unstable();
        Ok(numbers)
    }

    pub(super) const MANAGER_LOG: &str = "log.jsonl";
    pub(super) const MANAGER_STATE: &str = "state.json";
    const MANAGER_SOCKET: &str = "manager.sock";
    /// The lead log rolls over to `log.<n>.jsonl` past this size (n counts up from 1, the oldest);
    /// every old file is kept, so a quote reaches a message of any age. ref: docs/tasks.md "Log window"
    const MAX_MANAGER_LOG_BYTES: u64 = 8 * 1024 * 1024;
    const MAX_MANAGER_STATE_BYTES: u64 = 256 * 1024;

    /// What a file of a chat's folder holds (`ChatDir::files`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum ChatFileKind {
        /// `log.jsonl` and its rolled files: `ChatEntry` lines.
        Log,
        /// `state.json`: `ChatState`.
        State,
        /// `chat.json`: the chat's agent, repos and title.
        Config,
        /// `turn.json`: the agent turn's record.
        Turn,
    }

    /// A chat's folder, `tasks/chats/<name>/` (docs/tasks.md "Chats"). `project_id` is the repo the
    /// chat runs in, the first of its `chat.json` `repos`.
    #[derive(Debug, Clone)]
    pub struct ChatDir {
        pub project_id: String,
        pub path: PathBuf,
        /// The chat's name, its id.
        pub chat: String,
    }

    pub(super) const CHATS_DIR: &str = "chats";

    /// The host's socket and its agent's broker socket of a chat folder.
    pub(super) fn sockets_of(folder: &Path) -> (PathBuf, PathBuf) {
        (
            socket_for('m', &folder.join(MANAGER_SOCKET)),
            socket_for('b', &folder.join("broker.sock")),
        )
    }
    const MAIN_FILE: &str = "home.json";
    const REPO_STATE: &str = "repo.json";
    const REPO_SOCKET: &str = "repo.sock";

    /// `tasks/chats/`, which holds one folder per chat of the machine, open or closed.
    pub fn chats_root() -> PathBuf {
        tasks_root().join(CHATS_DIR)
    }

    /// The name of the repo's main chat, from `tasks/<project-id>/home.json` (the file keeps its old
    /// name): the owner's choice (`chats::set_main`), which hears what no open chat owns and what
    /// another project's chats and routines address to the repo. ref: docs/tasks.md "Chats"
    pub fn main_chat(project_id: &str) -> Option<String> {
        let bytes = read_bounded_if_exists(&project_dir(project_id).ok()?.join(MAIN_FILE), 4096)
            .ok()
            .flatten()?;
        serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()?
            .get("chat")?
            .as_str()
            .map(str::to_string)
    }

    /// The socket of the repo's service, `repo-host`.
    pub fn repo_socket(project_id: &str) -> Result<PathBuf> {
        Ok(socket_for('r', &project_dir(project_id)?.join(REPO_SOCKET)))
    }

    /// What the repo service saved, or none before its first start. ref: docs/tasks.md "Chats"
    pub fn read_repo_state(project_id: &str) -> Result<Option<super::chat_host::RepoState>> {
        let path = project_dir(project_id)?.join(REPO_STATE);
        match read_bounded_if_exists(&path, MAX_MANAGER_STATE_BYTES)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .with_context(|| format!("cannot parse {}", path.display())),
            None => Ok(None),
        }
    }

    /// When `repo.json` was last written (unix ms), or 0 before the first start.
    pub fn repo_state_saved_ms(project_id: &str) -> u64 {
        project_dir(project_id)
            .ok()
            .and_then(|dir| fs::metadata(dir.join(REPO_STATE)).ok()?.modified().ok())
            .and_then(crate::fs_util::unix_ms)
            .unwrap_or(0)
    }

    pub fn write_repo_state(project_id: &str, state: &super::chat_host::RepoState) -> Result<()> {
        write_atomic(
            &ensure_project_dir(project_id)?.join(REPO_STATE),
            &serde_json::to_vec_pretty(state)?,
        )
    }

    pub fn set_main_chat(project_id: &str, chat: &str) -> Result<()> {
        write_atomic(
            &ensure_project_dir(project_id)?.join(MAIN_FILE),
            &serde_json::to_vec(&serde_json::json!({ "chat": chat }))?,
        )
    }

    const STOPPED_FILE: &str = "stopped.json";

    /// The owner stopped the project (`wsx project stop`): while `stopped.json` is there, a chat of it
    /// takes a turn only for an owner message, and no agent opens, adds to or lands a task. The
    /// owner's next message in any of its chats, or `stop --off`, ends it. ref: docs/tasks.md "Stop all"
    pub fn project_stopped(project_id: &str) -> bool {
        project_dir(project_id).is_ok_and(|dir| dir.join(STOPPED_FILE).exists())
    }

    pub fn set_project_stopped(project_id: &str, stopped: bool) -> Result<()> {
        if stopped {
            let since = serde_json::json!({ "since_ms": super::now_unix_ms() });
            return write_atomic(
                &ensure_project_dir(project_id)?.join(STOPPED_FILE),
                &serde_json::to_vec(&since)?,
            );
        }
        match fs::remove_file(project_dir(project_id)?.join(STOPPED_FILE)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).context("cannot end the project's stop")
            }
            _ => Ok(()),
        }
    }

    /// The repo has no main chat after this.
    pub fn clear_main_chat(project_id: &str) -> Result<()> {
        match fs::remove_file(project_dir(project_id)?.join(MAIN_FILE)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).context("cannot clear the main chat")
            }
            _ => Ok(()),
        }
    }

    impl ChatDir {
        /// Open the chat's folder in `project_id`, creating it owner-only when it is missing. A new
        /// folder gets its `chat.json` with that repo.
        pub fn open_as(project_id: &str, chat: &str) -> Result<Self> {
            ensure_project_dir(project_id)?;
            create_private_dir(&chats_root())?;
            let path = chats_root().join(super::chats::checked_name(chat)?);
            create_private_dir(&path)?;
            let dir = Self {
                project_id: project_id.into(),
                path,
                chat: chat.into(),
            };
            super::chats::ensure_file(&dir)?;
            Ok(dir)
        }

        /// The repo's main chat when its folder exists; a reader never creates it.
        pub fn main(project_id: &str) -> Result<Option<Self>> {
            match main_chat(project_id) {
                Some(chat) => Self::existing(&chat),
                None => Ok(None),
            }
        }

        /// The chat's folder when it exists; a reader never creates it. Its repo is the first of
        /// its `chat.json` `repos`.
        pub fn existing(chat: &str) -> Result<Option<Self>> {
            let path = chats_root().join(super::chats::checked_name(chat)?);
            if require_real_dir(&path).is_err() {
                return Ok(None);
            }
            let dir = Self {
                project_id: String::new(),
                path,
                chat: chat.into(),
            };
            Ok(super::chats::repos(&dir)
                .into_iter()
                .next()
                .map(|project_id| Self { project_id, ..dir }))
        }

        /// The chat `chat` of the repo, or its main chat when none is named.
        pub fn existing_in(project_id: &str, chat: Option<&str>) -> Result<Option<Self>> {
            match chat {
                None => Self::main(project_id),
                Some(chat) => Self::existing(chat),
            }
        }

        /// The name the owner reads and the session label's end.
        pub fn name(&self) -> &str {
            &self.chat
        }

        /// Whether this is its repo's main chat.
        pub fn is_main(&self) -> bool {
            main_chat(&self.project_id).as_deref() == Some(self.chat.as_str())
        }

        /// The arguments after the program of this chat's host.
        pub fn host_args(&self) -> Vec<String> {
            ["task", "chat-host", self.chat.as_str()]
                .map(String::from)
                .into()
        }

        /// The chat's name, unless it is the repo's main chat: that is the repo's lead, and
        /// the views name it so.
        pub fn named(&self) -> Option<&str> {
            (!self.is_main()).then_some(self.chat.as_str())
        }

        pub fn socket_path(&self) -> PathBuf {
            sockets_of(&self.path).0
        }

        /// The socket on which the chat host runs the lead agent's `wsx task` commands.
        /// ref: docs/tasks.md "Permissions"
        pub fn broker_path(&self) -> PathBuf {
            sockets_of(&self.path).1
        }

        /// `notes/` of the chat's folder, the chat's notes and decisions; created owner-only.
        pub fn notes(&self) -> Result<PathBuf> {
            let path = self.path.join("notes");
            create_private_dir(&path)?;
            Ok(path)
        }

        pub fn append(&self, event: super::chat_host::ChatEvent) -> Result<()> {
            self.append_all(vec![event])
        }

        /// Held while the log is appended to or rewritten (`chat_migrate`).
        pub(super) fn lock_log(&self) -> Result<File> {
            open_locked(
                &self.path.join("log.lock"),
                OpenOptions::new().write(true).create(true),
            )
        }

        /// Append `events` in one write: the entries of one reply are there together or not at all.
        pub fn append_all(&self, events: Vec<super::chat_host::ChatEvent>) -> Result<()> {
            let _lock = self.lock_log()?;
            let path = self.path.join(MANAGER_LOG);
            if fs::symlink_metadata(&path).is_ok_and(|meta| meta.len() > MAX_MANAGER_LOG_BYTES) {
                let next = self.old_logs().last().map_or(1, |(n, _)| n + 1);
                fs::rename(&path, self.path.join(format!("log.{next}.jsonl")))
                    .with_context(|| format!("cannot roll over {}", path.display()))?;
            }
            let unix_ms = now_unix_ms();
            let mut lines = Vec::new();
            for event in events {
                let line = serde_json::to_vec(&super::chat_host::ChatEntry { unix_ms, event })?;
                if line.len() > MAX_LOG_LINE_BYTES {
                    bail!("manager log entry is larger than {MAX_LOG_LINE_BYTES} bytes");
                }
                lines.extend(line);
                lines.push(b'\n');
            }
            open_nofollow(&path, OpenOptions::new().append(true).create(true))?
                .write_all(&lines)
                .with_context(|| format!("cannot append to {}", path.display()))
        }

        /// The rolled files `log.<n>.jsonl`, oldest first.
        fn old_logs(&self) -> Vec<(u32, PathBuf)> {
            let mut files: Vec<(u32, PathBuf)> = fs::read_dir(&self.path)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name();
                    let n = name
                        .to_str()?
                        .strip_prefix("log.")?
                        .strip_suffix(".jsonl")?;
                    Some((n.parse().ok()?, entry.path()))
                })
                .collect();
            files.sort();
            files
        }

        /// The one list of the files of this chat's folder that a reader or a migration may find,
        /// each with what it holds. A migration walks it with a `match` on the kind and no wildcard,
        /// so a new kind of file is a compile error until each migration has said what it does with
        /// it. The logs are in reading order. A file may be missing.
        pub(super) fn files(&self) -> Vec<(PathBuf, ChatFileKind)> {
            let mut files: Vec<_> = self
                .old_logs()
                .into_iter()
                .map(|(_, path)| (path, ChatFileKind::Log))
                .collect();
            files.push((self.path.join(MANAGER_LOG), ChatFileKind::Log));
            files.push((self.state_file(), ChatFileKind::State));
            files.push((
                self.path.join(super::chats::CHAT_FILE),
                ChatFileKind::Config,
            ));
            files.push((self.path.join(super::stall::TURN_FILE), ChatFileKind::Turn));
            files
        }

        /// Every log file, in reading order.
        pub(super) fn all_log_files(&self) -> Vec<PathBuf> {
            self.files()
                .into_iter()
                .filter_map(|(path, kind)| (kind == ChatFileKind::Log).then_some(path))
                .collect()
        }

        /// The newest rolled file and the current one, in reading order: what the whole-log readers
        /// (`read_log`, the usage totals) see. Older files are for `read_around`.
        pub fn log_files(&self) -> [PathBuf; 2] {
            let old = self.old_logs().pop().map(|(_, path)| path);
            [
                old.unwrap_or_else(|| self.path.join("log.1.jsonl")),
                self.path.join(MANAGER_LOG),
            ]
        }

        /// The old log, then the current one; unreadable lines are skipped.
        pub fn read_log(&self) -> Result<Vec<super::chat_host::ChatEntry>> {
            trace_read_log(&self.path);
            let mut entries = Vec::new();
            for path in self.log_files() {
                let Some(bytes) = read_bounded_if_exists(
                    &path,
                    MAX_MANAGER_LOG_BYTES + MAX_LOG_LINE_BYTES as u64,
                )?
                else {
                    continue;
                };
                entries.extend(
                    bytes
                        .split(|byte| *byte == b'\n')
                        .filter_map(super::chat_host::ChatEntry::read),
                );
            }
            super::chat_host::apply_moves(&mut entries);
            Ok(entries)
        }

        /// The newest entries of the old log and the current one, in reading order: the last
        /// `first` bytes, more until `enough` holds for them (`read_back`). A chat needs the end of
        /// a log of up to 16 MiB, not all of it (docs/tasks.md "Log window").
        pub fn read_back(
            &self,
            first: u64,
            enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
        ) -> Result<Vec<super::chat_host::ChatEntry>> {
            self.read_back_where(first, |_| true, enough)
        }

        /// `read_back` over every rolled file and the current one, not only the newest two: for a
        /// reader that needs one message of any age and stops once `enough` holds.
        pub fn read_around(
            &self,
            first: u64,
            enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
        ) -> Result<Vec<super::chat_host::ChatEntry>> {
            self.read_all_where(first, |_| true, enough)
        }

        /// The log back to every message and reply of `ids`; all of it when one is not there.
        pub fn read_holding(
            &self,
            first: u64,
            ids: &[u64],
        ) -> Result<Vec<super::chat_host::ChatEntry>> {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            self.read_around(first, |log| {
                let held = |id: &u64| log.iter().any(|entry| entry.id() == Some(*id));
                ids.iter().all(held)
            })
        }

        /// `read_around` of only the lines `keep` accepts as bytes (the media list parses the
        /// few lines that name a file).
        pub fn read_all_where(
            &self,
            first: u64,
            keep: impl Fn(&[u8]) -> bool,
            enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
        ) -> Result<Vec<super::chat_host::ChatEntry>> {
            let files = self.all_log_files();
            let mut entries = read_back(
                &files,
                first,
                u64::MAX,
                |line| match keep(line) {
                    true => super::chat_host::ChatEntry::read(line),
                    false => None,
                },
                enough,
            )?;
            super::chat_host::apply_moves(&mut entries);
            Ok(entries)
        }

        /// `read_back` of only the lines `keep` accepts as bytes: a reader that needs few kinds
        /// of entries parses only those.
        pub(crate) fn read_back_where(
            &self,
            first: u64,
            keep: impl Fn(&[u8]) -> bool,
            enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
        ) -> Result<Vec<super::chat_host::ChatEntry>> {
            let mut entries = read_back(
                &self.log_files(),
                first,
                2 * (MAX_MANAGER_LOG_BYTES + MAX_LOG_LINE_BYTES as u64),
                |line| match keep(line) {
                    true => super::chat_host::ChatEntry::read(line),
                    false => None,
                },
                enough,
            )?;
            super::chat_host::apply_moves(&mut entries);
            Ok(entries)
        }

        /// The entries in the last `bytes` of the log, for a quick look at the latest ones.
        pub fn read_tail(&self, bytes: u64) -> Result<Vec<super::chat_host::ChatEntry>> {
            self.read_back(bytes, |_| true)
        }

        pub fn read_state(&self) -> Result<super::chat_host::ChatState> {
            let Some(bytes) = self.read_state_bytes()? else {
                return Ok(Default::default());
            };
            // ^ Its `next_id` stays strict: a lost one would give an id twice.
            crate::saved::tolerant(&bytes, &self.state_file(), &["next_id"])
        }

        /// `state.json` as written, none before a host's first write; the topics move reads it raw.
        pub(crate) fn read_state_bytes(&self) -> Result<Option<Vec<u8>>> {
            read_bounded_if_exists(&self.state_file(), MAX_MANAGER_STATE_BYTES)
        }

        pub(crate) fn state_file(&self) -> PathBuf {
            self.path.join(MANAGER_STATE)
        }

        pub fn write_state(&self, state: &super::chat_host::ChatState) -> Result<()> {
            crate::workspace::replace_private_file(
                &self.state_file(),
                &serde_json::to_vec_pretty(state)?,
            )
        }
    }

    /// The chat whose folder holds `path`; none for any other file of the store.
    pub fn chat_of(path: &Path) -> Option<&str> {
        let dir = path.parent()?;
        let name = dir.file_name()?;
        dir.parent()?
            .file_name()
            .is_some_and(|parent| parent == CHATS_DIR)
            .then(|| name.to_str())
            .flatten()
    }

    /// A reader of the lead's log (the chat, the search catch-up) reads this much of its end
    /// first, more only when its window needs it (`read_back_where`, docs/tasks.md "Log window").
    pub(crate) const FIRST_READ_BYTES: u64 = 256 * 1024;
    /// Whether `needle` is in `haystack`: the test of a `read_back_where` filter.
    pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|at| at == needle)
    }

    pub(super) const APPROVALS_FILE: &str = "approvals.jsonl";

    /// The files a reader follows to see every change to a project's tasks, its chats'
    /// conversations and its approvals. Missing ones are left out.
    fn watched_files(project_id: &str) -> Result<Vec<PathBuf>> {
        let dir = project_dir(project_id)?;
        let mut files = vec![
            dir.join(APPROVALS_FILE),
            dir.join(MAIN_FILE),
            dir.join(DEPLOYS_FILE),
            dir.join(RUNNING_DEPLOY_FILE),
        ];
        for chat in super::chats::all(project_id) {
            files.extend([
                chat.path.join(MANAGER_LOG),
                chat.path.join(super::chats::CLOSED_FILE),
                chat.path.join(super::chats::CHAT_FILE),
                // ^ A dismissed row changes what Home lists (`chats_home::listed`), a folder where.
                chat.path.join(super::chats::chats_home::DISMISSED_FILE),
                chat.path.join(super::chats::chats_home::FOLDER_FILE),
            ]);
        }
        for id in task_numbers(project_id)? {
            let task = dir.join(id.to_string());
            // ^ The host writes the report after the log line that caused it.
            for name in [RECORD_FILE, LOG_FILE, RESULT_FILE, REPORT_FILE] {
                files.push(task.join(name));
            }
        }
        Ok(files)
    }

    /// Size and modification time of each file `watched_files` names that exists.
    pub type Stamp = std::collections::HashMap<PathBuf, (u64, i64, i64)>;

    /// The project's `Stamp`: a change in it means the ledger and the task views may differ.
    pub fn stamp(project_id: &str) -> Stamp {
        watched_files(project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| {
                let metadata = fs::metadata(&path).ok()?;
                Some((
                    path,
                    (metadata.len(), metadata.mtime(), metadata.mtime_nsec()),
                ))
            })
            .collect()
    }

    const MAX_APPROVALS_BYTES: u64 = 4 * 1024 * 1024;

    /// Append an approval line under a lock on the file. A `Request` with an empty id gets
    /// the next `a<n>`; the line as written is returned.
    pub fn append_approval(
        project_id: &str,
        mut line: super::chat_host::ApprovalLine,
    ) -> Result<super::chat_host::ApprovalLine> {
        use super::chat_host::ApprovalLine;
        let path = ensure_project_dir(project_id)?.join(APPROVALS_FILE);
        let mut file = open_locked(
            &path,
            OpenOptions::new().read(true).append(true).create(true),
        )?;
        let size = file.metadata()?.len();
        if size > MAX_APPROVALS_BYTES {
            bail!("{} is full ({MAX_APPROVALS_BYTES} bytes)", path.display());
        }
        if let ApprovalLine::Request { id, .. } = &mut line {
            if id.is_empty() {
                let mut text = String::new();
                (&file).read_to_string(&mut text)?;
                // ^ After the highest id of any line, also one this wsx cannot parse (an action
                // it no longer has): counting parsed requests reused a decided id, which hid
                // the new request.
                let highest = text
                    .lines()
                    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                    .filter_map(|line| line["id"].as_str()?.strip_prefix('a')?.parse::<u64>().ok())
                    .max()
                    .unwrap_or(0);
                *id = format!("a{}", highest + 1);
            }
        }
        let mut bytes = serde_json::to_vec(&line)?;
        bytes.push(b'\n');
        file.write_all(&bytes)
            .with_context(|| format!("cannot append to {}", path.display()))?;
        Ok(line)
    }

    /// Where an approved run keeps what it printed: `runs/<id>.log` beside `approvals.jsonl`.
    /// ref: docs/tasks.md "Approved runs"
    pub fn run_log(project_id: &str, id: &str) -> Result<PathBuf> {
        let dir = ensure_project_dir(project_id)?.join("runs");
        fs::create_dir_all(&dir)?;
        Ok(dir.join(format!("{id}.log")))
    }

    pub fn read_approvals(project_id: &str) -> Result<Vec<super::chat_host::ApprovalLine>> {
        let path = project_dir(project_id)?.join(APPROVALS_FILE);
        let Some(bytes) =
            read_bounded_if_exists(&path, MAX_APPROVALS_BYTES + MAX_LOG_LINE_BYTES as u64)?
        else {
            return Ok(Vec::new());
        };
        Ok(bytes
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }

    /// Free space for unprivileged writes on the volume of `path`, in MiB.
    /// `WSX_TEST_FREE_MB_FILE` is a test's: the MiB in that file, when it exists, stand for it.
    pub fn free_mb(path: &Path) -> Option<u64> {
        let faked = std::env::var_os("WSX_TEST_FREE_MB_FILE")
            .and_then(|file| fs::read_to_string(file).ok())
            .and_then(|mb| mb.trim().parse().ok());
        if faked.is_some() {
            return faked;
        }
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `path` is a valid C string and `stats` is written before it is read.
        if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: statvfs returned 0, so it filled `stats`.
        let stats = unsafe { stats.assume_init() };
        // ^ `into`: the field types differ between platforms.
        #[allow(clippy::useless_conversion)]
        let (blocks, size): (u64, u64) = (stats.f_bavail.into(), stats.f_frsize.into());
        Some(blocks.saturating_mul(size) / (1024 * 1024))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::symlink;

        /// A test cannot hit the rename window itself: it sits between two syscalls in one
        /// thread. The decision now reads only the open's own error, so these cases cover it.
        #[test]
        fn open_if_exists_decides_from_the_open_error() {
            let _tmp_dir = tempfile::tempdir().unwrap();
            let dir = _tmp_dir.path().to_path_buf();
            let real = dir.join("real");
            fs::write(&real, "x").unwrap();
            symlink(dir.join("gone"), dir.join("dangling")).unwrap();
            symlink(&real, dir.join("live")).unwrap();

            assert!(open_if_exists(&dir.join("missing")).unwrap().is_none());
            assert!(open_if_exists(&dir.join("dangling")).unwrap().is_none());
            assert!(open_if_exists(&dir.join("live")).is_err());
            assert!(open_if_exists(&real).unwrap().is_some());
            assert!(open_if_exists(&real.join("below")).is_err());
        }
    }
}

#[cfg(test)]
mod left_host_tests {
    use super::kept_exited_sessions;
    use crate::runtime::{SessionId, Snapshot};
    use std::path::Path;

    /// `task-alpha` in `/work`: session 1 exited, session 2 live, session 3 another label.
    fn snapshot(launch_session_ends: bool) -> Snapshot {
        let session = |id: u64, label: &str, pane: u64| {
            serde_json::json!({
                "id": id, "worktree_id": 1, "label": label, "primary_pane": pane,
                "focused_pane": pane, "panes": [pane], "layout": {"kind": "leaf", "pane_id": pane},
                "revision": 1,
            })
        };
        let pane = |id: u64, session: u64, exited: bool| {
            serde_json::json!({
                "id": id, "terminal_id": id, "session_id": session, "label": "p",
                "agent": null, "exited": exited, "revision": 1,
            })
        };
        serde_json::from_value(serde_json::json!({
            "protocol": 1, "epoch": 1, "revision": 1, "projects": [],
            "worktrees": [{"id": 1, "project_id": 1, "path": "/work", "branch": "main", "revision": 1}],
            "sessions": [session(1, "task-alpha", 1), session(2, "task-alpha", 2), session(3, "task-beta", 3)],
            "panes": [pane(1, 1, true), pane(2, 2, false), pane(3, 3, true)],
            "capabilities": {"launch_session_ends": launch_session_ends},
        }))
        .unwrap()
    }

    #[test]
    fn an_older_wsxd_keeps_the_exited_session_so_this_wsx_closes_it() {
        let snapshot = snapshot(false);
        assert_eq!(
            kept_exited_sessions(&snapshot, "task-alpha", Path::new("/work")),
            vec![SessionId(1)],
            "only the exited session of that label, never the live one or another label"
        );
    }

    #[test]
    fn a_wsxd_that_ends_launched_sessions_leaves_nothing_to_close() {
        let snapshot = snapshot(true);
        assert!(kept_exited_sessions(&snapshot, "task-alpha", Path::new("/work")).is_empty());
    }
}
