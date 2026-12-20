//! Task records for lead mode: one worker, its working copy and its log.
//! ref: docs/tasks.md
//!
//! `store` owns the files under `$XDG_STATE_HOME/wsx/tasks/`. While a task's
//! host runs it is the only writer; the CLI writes only before the host starts
//! and after it has exited.

pub mod build;
pub mod chat;
pub mod chats;
pub mod copy;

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
pub mod chat_host;
pub mod ledger;
pub use ledger::usage;
pub mod needs;
pub mod owner;
pub mod replace;
pub mod stall;
pub mod status;
pub mod store;
pub mod thread;
pub mod view;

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
