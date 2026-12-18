//! `wsx task host`: the pane process that owns one task while it runs.
//! ref: docs/tasks.md "Host"
//!
//! One main loop owns the task files. The socket thread and the agent reader
//! send to it over one channel; it answers each request after acting on it.

use super::agent::{
    self, new_session_id, Agent, AgentLine, Ask, Launch, Next, TurnResult, KEEP_WARM_PINGS,
    KEEP_WARM_TEXT, PROMPT_CACHE_MS,
};
use super::broker;
use super::hosting;
use super::limit;
use super::slot::{self, Lane, Priority, Want};
use super::RECORDED_BY_HOST;
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use wsx_core::config::project::{load_project_config, load_task_config};
use wsx_core::git::{git_cmd, output_with_timeout_tail};
use wsx_core::memory::start::{self as memory_start, Start};
use wsx_core::memory::{manage as memory_manage, Store};
use wsx_core::model::workspace::{TurnGate, WorkflowStep};
use wsx_core::runtime;
use wsx_core::skill::{SkillStore, Use};
use wsx_core::task::phase::{self, AnswerTo, SettleTo};
use wsx_core::task::profile;
use wsx_core::task::replace::{Binary, HANDOFF_FILE};
use wsx_core::task::schedule;
use wsx_core::task::skills;
use wsx_core::task::status::{self, STOPPED_BY_REQUEST};
use wsx_core::task::text::question;
use wsx_core::task::turn_model::turn_model;
use wsx_core::task::view::{checked_files, checked_title, short_commit};
use wsx_core::task::{
    build, call_host,
    chat_host::{Author, Level, Short},
    copy::{self, Rebase},
    failure::{self, NO_SPACE},
    now_unix_ms, owner,
    owner::HOST_TIMEOUT,
    pictures, report, stall,
    store::{self, TaskDir, RECORD_FILE, REPORT_FILE, RESULT_FILE},
    view, Actor, After, AfterKind, CheckResult, Evidence, HostRequest, HostResponse, LogEvent,
    MessageKind, PullRequest, TaskRecord, TaskState, TurnTrigger, WaitOn, Waiting, WorkerResult,
    MAX_MESSAGE_BYTES,
};
use wsx_core::task::{ReviewVerdict, TurnUsage};

/// A shared failure is posted once in this long.
const SHARED_WINDOW_SECS: u64 = 24 * 60 * 60;
const MAX_REQUEST_BYTES: u64 = 2 * MAX_MESSAGE_BYTES as u64;
pub(super) const CHECK_OUTPUT_BYTES: usize = 8 * 1024;
const MAX_RESULT_BYTES: usize = 256 * 1024;
/// The turn a host hands to its replacement: queued messages joined, so a few messages.
/// The end of a `--plan` task's first prompt. ref: docs/tasks.md "Workflow"
const PLAN_REQUEST: &str = "First write a short plan and stop: edit no file and commit nothing \
in this turn. Put the plan in your result's summary with status done: the goal in one line, the \
files you expect to change, the approach, and how you will prove the result. The manager reads \
it and answers with go or what to change.";
/// The first line of a handoff names the trigger of the turn it carries.
const HANDOFF_TRIGGER: &str = "trigger: ";
const MAX_HANDOFF_BYTES: u64 = 4 * 1024 * 1024;
/// Turns a failed check starts by itself before the task fails; an owner's message resets it.
const MAX_CHECK_RETRIES: u32 = 2;
/// The end of each failed check's output that goes back to the worker.
const CHECK_TAIL_BYTES: usize = 3 * 1024;
/// EX_TEMPFAIL: a check that fails for a reason outside the tree exits with it. Its result is never kept, so the next check-run runs it again.
/// ref: docs/tasks.md "Check-run"
const TEMPFAIL: i32 = 75;

enum Event {
    Request(HostRequest, Sender<HostResponse>),
    /// `None` when the agent process of that generation ended.
    Agent(u64, Option<AgentLine>),
    /// The results of the checks started under that `checks_epoch`.
    ChecksDone(u64, Vec<CheckResult>),
    /// The worker's `wsx task check-run` through the broker, and its results to log; the
    /// last part is what to store when the tree stayed clean and unchanged during the run.
    CheckRun(Vec<String>, Sender<broker::Response>),
    /// The worker's `wsx task result -`: its turn's result, for an adapter without
    /// structured output.
    Reported(Option<String>, Sender<broker::Response>),
    CheckRunDone(Vec<CheckResult>, broker::Response, Option<StoredChecks>),
    /// Checks wait for the machine's check slot, for this reason; true for a `check-run`'s.
    CheckQueued(String, bool),
    /// Checks took the slot, or run without it after this error; true for a `check-run`'s.
    CheckSlot(Option<String>, bool),
    /// A line of the review job of that generation; `None` when its process ended.
    Review(u64, Option<AgentLine>),
}

/// The review job of a ready revision: one fresh agent call that lands it or sends findings
/// back (`start_review`). ref: docs/tasks.md "Review"
struct ReviewJob {
    generation: u64,
    agent: Agent,
    revision: u32,
    round: u32,
    /// `adapter/model`, logged with the verdict.
    label: String,
    started: Instant,
}

/// The most rounds of changes a review sends back before the owner decides.
const MAX_REVIEW_ROUNDS: u32 = 2;
/// The longest a review job runs before it ends without a verdict.
const REVIEW_LIMIT: Duration = Duration::from_secs(20 * 60);

/// What waits for free disk, resumed once `tasks.minFreeGb` is free again; a turn held for the
/// Mac (`wait_for_load`) rides the same wait.
enum DiskWait {
    Turn(String),
    Checks,
}

/// A turn the own agent's usage limit or failed sign-in holds: the text that continues it,
/// and when it may. The account's record ends the wait (`resume_after_limit`).
struct LimitWait {
    text: String,
    until_ms: u64,
    /// When the host looks next: `until_ms`, later while another task holds the limit slot.
    next_ms: u64,
}

/// Why the conversation ends after its handoff notes. ref: docs/tasks.md "Context rotation"
enum Handoff {
    /// The context reached `tasks.agent.rotateTokens`: a fresh conversation follows.
    Size,
    /// Idle past `tasks.agent.rotateIdleSeconds` (the words): the prompt cache is gone.
    Idle(String),
}

/// A turn without a result that ended while background jobs ran: Claude starts its own turn
/// when each ends. The wait ends at `deadline`, counted from the first such turn.
struct BackgroundWait {
    deadline: Instant,
    /// The turn that waits, taken when the deadline passes.
    turn: Option<TurnResult>,
}

/// Whether `state` ends a round of work: the task is ready, over, or waits on a person (an answer,
/// a plan's reading, the owner's own hands, a stopped land), not on a turn, a check or the machine.
/// The look of the round posts then, once. ref: docs/tasks.md "Looks"
fn round_ends(state: TaskState, waiting: Option<&Waiting>) -> bool {
    match state {
        TaskState::Ready | TaskState::Failed | TaskState::Landed | TaskState::Closed => true,
        TaskState::Waiting => waiting.is_some_and(|waiting| {
            matches!(
                waiting.on,
                WaitOn::Owner | WaitOn::Plan | WaitOn::Hand | WaitOn::LandStopped
            )
        }),
        _ => false,
    }
}

/// The turn that continues after a usage limit.
const LIMIT_CONTINUE: &str = "The usage limit has reset. Continue the task where it stopped.";
/// How often a resumable task behind another in the limit queue looks again.
const LIMIT_POLL_MS: u64 = 2_000;
/// How often a limit wait looks for the account's record ending.
const HOME_POLL_MS: u64 = 10_000;
/// How often a task that waits for disk looks again (30 s).
fn disk_poll() -> Duration {
    test_secs("WSX_TEST_DISK_POLL_SECS").unwrap_or(Duration::from_secs(30))
}
/// How long a task resumed from a disk wait holds the disk slot, so the next one sees the
/// space its turn takes before it resumes (60 s).
fn disk_settle() -> Duration {
    test_secs("WSX_TEST_DISK_SETTLE_SECS").unwrap_or(Duration::from_secs(60))
}
/// The seconds in `var`: for the task scenario only, which would wait out the real timers.
fn test_secs(var: &str) -> Option<Duration> {
    std::env::var(var)
        .ok()?
        .parse()
        .ok()
        .map(Duration::from_secs)
}
/// What a check prints when the disk is full: the check then waits instead of failing.
/// The handoff notes a worker writes before its conversation rotates, in its task folder.
const ROTATE_NOTES: &str = "rotate-notes.md";
/// At most this much of the notes goes into the fresh conversation's first turn.
const MAX_ROTATE_NOTES_BYTES: u64 = 16 * 1024;
/// The one turn a worker gets when its turn ended without a result.
/// Why a worker's result cannot stand, if it cannot: a `waits_on` waits on nothing when no
/// check-run is out (a background job of its own wakes the worker by itself). The one rule
/// for a reported result and a turn's own. ref: docs/tasks.md "Check-run"
fn result_refused(result: &WorkerResult, run_out: bool, copy: &Path) -> Option<String> {
    if result.status == "waits_on" && !run_out {
        return Some(
            "status waits_on needs a check-run out, and none is: return done, blocked or failed"
                .into(),
        );
    }
    // ^ A pull request names the commit its own work starts from, and that commit is in the
    // branch: `base..HEAD` is then the pull request's work.
    let pr = &result.pull_request;
    match (pr.url.trim().is_empty(), pr.base.trim().is_empty()) {
        (true, true) => None,
        (false, false) if !pr.url.trim().starts_with("https://") => {
            Some("pull_request.url is the pull request's https address".into())
        }
        (false, false) => match copy::is_ancestor(copy, pr.base.trim(), "HEAD") {
            Ok(true) => None,
            _ => Some(format!(
                "pull_request.base {} is not a commit of this branch: name the commit of the remote's default branch the branch starts from, or leave pull_request empty",
                pr.base.trim()
            )),
        },
        _ => Some("pull_request needs both its url and its base, or neither".into()),
    }
}

const RESULT_RETRY: &str = "Your turn ended without a result. Return your result now: \
StructuredOutput is the last call of a turn, and nothing runs after it.";

/// A worker's `check-run`: its check indexes and every call that waits for its answer. A
/// repeat call (a client that timed out and asks again) joins it.
struct CheckRun {
    indexes: Vec<usize>,
    replies: Vec<Sender<broker::Response>>,
    /// The worker's result settled without the answer (a run never holds a task). Where the
    /// answer goes is `phase::answer_to`. ref: docs/tasks.md "Check-run"
    settled: bool,
    /// The run queued for the check slot, so its calls got `queued` at once: no call waits.
    queued: bool,
    /// The answer of a run that ended during a turn, held for that turn's result.
    answer: Option<CheckAnswer>,
    /// The checks it runs, for the evidence name: scenario names and check numbers.
    label: String,
    /// The longest it may run: each check's timeout.
    limit: Duration,
    /// When the run must have ended (unix ms): its start, or its slot's, plus `limit`. `None`
    /// while it waits for the check slot.
    deadline_ms: Option<u64>,
    /// The working copy's HEAD when it started: a call on another commit never joins it.
    commit: String,
}

/// `check-run.json`: the run a host owes an answer for, written when it starts and removed
/// when its answer is handled. A host that restarts reads it and runs the same checks again
/// (`resume_check_run`).
#[derive(serde::Serialize, serde::Deserialize)]
struct CheckRunMark {
    picked: Vec<(usize, String)>,
    label: String,
    commit: String,
}

const CHECK_RUN_FILE: &str = "check-run.json";

/// A check-run's answer to the worker, the proof the host keeps when the run passed on
/// an unchanged tree, and whether it failed in a way that is the task's own (not a known
/// failure): only that reopens a settled task.
struct CheckAnswer {
    text: String,
    proof: Option<Evidence>,
    fails: bool,
}

/// What a `check-run` that queues for the check slot answers at once: a
/// background job of the agent dies long before a 20-90 min queue ends. ref: docs/tasks.md "Check-run"
const CHECK_RUN_QUEUED: &str = "its answer comes after your result. Do not wait or poll for it: \
finish this step and return its result now. A pass is recorded; a failure comes back to you \
as a turn. When you need its answer to go on, return status waits_on: its answer, pass or \
failure, is then your next turn.\n";

struct Host {
    dir: TaskDir,
    record: TaskRecord,
    /// The policy of the agent that runs now, which the broker checks commands against.
    policy: broker::SharedPolicy,
    events: Sender<Event>,
    agent: Option<Agent>,
    generation: u64,
    /// The running turn's record (`stall::Turn`, `turn.json`); none between turns.
    turn: Option<stall::Turn>,
    /// Adds sent during a turn or a check, delivered when it ends.
    pending: VecDeque<String>,
    /// Land notices: they join a turn that starts anyway and never start one.
    notices: Vec<String>,
    /// The running turn came through a deploy re-exec: its `result` logs it.
    carried: bool,
    stop_requested: bool,
    /// The model the running agent was started on (`model`); a later step on another one starts
    /// it again.
    agent_model: String,
    /// `wsx task stop` ran and no add or steer came since: nothing else starts a turn.
    /// ref: docs/tasks.md "Host" (Stop)
    stopped: bool,
    /// Counts check runs and stops: the results of an older run (one a stop left running) are
    /// logged and nothing more.
    checks_epoch: u64,
    /// The result of the latest turn, until its checks end.
    last_result: Option<WorkerResult>,
    /// Tool calls denied in that turn.
    last_denials: Vec<String>,
    /// Turns started for failed checks since the last message from a person.
    check_retries: u32,
    /// The worker was asked once this turn for the result its last turn left out.
    result_asked: bool,
    /// The file this host runs from, and whether it must exec its replacement.
    binary: Option<Binary>,
    reexec: bool,
    /// A `land` waits for the checks of its rebased revision.
    after_rebase: Option<AfterRebase>,
    disk_wait: Option<DiskWait>,
    /// The place of a disk wait in the machine's disk queue, and the disk slot it took to
    /// resume, with when it took it: held for `disk_settle()` or until its turn or checks end.
    disk_queue: Option<slot::Ticket>,
    disk_slot: Option<(slot::Slot, Instant)>,
    /// The place of a turn in the machine's turn queue is `disk_queue`; this is the slot it holds
    /// for the life of the turn (dropped when no turn runs), and when it began to wait.
    turn_slot: Option<slot::Slot>,
    load_since: Option<Instant>,
    /// How often the turn in the queue looks again (`tasks.turns.pollSeconds`).
    load_poll: Duration,
    limit_wait: Option<LimitWait>,
    /// Usage limits in a row, for the backoff when no reset time is known.
    limit_attempt: u32,
    /// The place of a limit wait in the machine's limit queue, and the limit slot it took
    /// to resume: held until the agent answers again, so one task at a time tries.
    limit_queue: Option<slot::Ticket>,
    limit_slot: Option<slot::Slot>,
    background_wait: Option<BackgroundWait>,
    /// The worker's queued or running `check-run`.
    check_run: Option<CheckRun>,
    /// The HEAD the scenarios a change touches last started for: once per commit.
    touched_for: Option<String>,
    /// A `check-run` on a newer commit than the pending one's (its call got `queued`): it
    /// starts when that run ends.
    check_run_next: Option<Vec<String>>,
    /// The result the worker reported with `wsx task result -` in the running turn.
    reported: Option<serde_json::Value>,
    /// The text of the running turn: a switch to another agent sends it again.
    turn_text: String,
    /// The queued or running checks of a result: the commit they check, and whether a newer
    /// result came meanwhile.
    gate: Option<(Option<String>, bool)>,
    /// The check-run results of one clean tree: a repeat on that tree answers from them.
    stored_checks: Option<StoredChecks>,
    /// The look the owner was last shown (`pictures::signature`): a round whose look repeats it,
    /// with the same picture bytes, whatever its words, posts nothing.
    looked: Option<u64>,
    /// The newest look of the round, its pictures kept: posted once when the round ends
    /// (`post_held_look`), replaced by a newer result's. Also in the task's `held-look.json`, so a
    /// host that restarts in the middle of the round posts it.
    held_look: Option<pictures::Held>,
    /// The contract files this land adds to and changes no line of: the main chat hears of them
    /// once the land is done (`require_contracts_kept`).
    stricter_contracts: Vec<String>,
    /// The context of the worker's last model call, from the log when the host starts.
    context_tokens: u64,
    /// The turn that waits while the worker writes its handoff notes, and why the
    /// conversation ends: it starts the conversation that follows.
    /// ref: docs/tasks.md "Context rotation"
    rotating: Option<(String, Handoff)>,
    /// What started the running turn, logged on its result.
    trigger: TurnTrigger,
    /// When the agent last answered (unix ms), from the log when the host starts.
    answered_ms: u64,
    /// Ping turns since the last real turn, and what starts once the running ping ends.
    /// ref: docs/tasks.md "Context rotation"
    pings: u32,
    after_ping: Option<TurnTrigger>,
    started: Instant,
    /// The running review job of the ready revision, and the count of jobs started: a line of
    /// an older job is dropped. The worker's `generation` stays its own.
    review: Option<ReviewJob>,
    reviews: u64,
}

/// A host that cannot load its record posts one alert to the project's main chat (`wsx task
/// post --level bad`, once per 10 minutes) with the file and the cause, and ends; it ended
/// without a word before. When the alert cannot be posted either, the error says both.
fn alert_unreadable(dir: &TaskDir, error: anyhow::Error) -> Result<()> {
    use super::cmd::routine::{post_when_free, POST_KEY_WINDOW_SECS};
    let id = dir.id;
    let line = format!(
        "task t{id} has no host: {} does not load: {error:#}",
        dir.file(RECORD_FILE).display()
    );
    let key: String = format!("host.{id}.{}", dir.project_id)
        .chars()
        .take(64)
        .collect();
    store::post_once(
        &dir.project_id,
        &key,
        now_unix_ms() / 1000,
        POST_KEY_WINDOW_SECS,
        || {
            let (name, main) = super::project_by_id(&dir.project_id)?;
            post_when_free(&main, &name, "task host", Some(Level::Bad), || {
                vec![line.clone()]
            })
        },
    )
    .map(drop)
    .with_context(|| format!("{line}; the alert was not posted"))
}

pub fn run(project_id: &str, id: u32) -> Result<()> {
    let dir = TaskDir::open(project_id, id)?;
    let mut record = match dir.read_record() {
        Ok(record) => record,
        Err(error) => return alert_unreadable(&dir, error),
    };
    if record.state == TaskState::Closed {
        bail!("task t{id} is closed");
    }
    let socket = dir.socket_path();
    let listener = hosting::bind(&socket)?;
    let broker_socket = dir.broker_path();
    let brokered = hosting::bind(&broker_socket)?;
    record.pane_id = hosting::own_pane();
    let (events, receiver) = channel();
    // ^ A look the round held before a restart is posted when the round ends.
    let held = pictures::held(&dir);
    let mut host = Host {
        dir,
        stopped: record.stopped_by_request(),
        record,
        policy: broker::SharedPolicy::default(),
        events: events.clone(),
        agent: None,
        generation: 0,
        turn: None,
        pending: VecDeque::new(),
        notices: Vec::new(),
        carried: false,
        stop_requested: false,
        agent_model: String::new(),
        checks_epoch: 0,
        last_result: None,
        last_denials: Vec::new(),
        check_retries: 0,
        looked: None,
        held_look: held,
        review: None,
        reviews: 0,
        result_asked: false,
        binary: Binary::capture(),
        reexec: false,
        after_rebase: None,
        disk_wait: None,
        disk_queue: None,
        disk_slot: None,
        turn_slot: None,
        load_since: None,
        load_poll: Duration::from_secs(TurnGate::default().poll_secs),
        limit_wait: None,
        limit_attempt: 0,
        limit_queue: None,
        limit_slot: None,
        background_wait: None,
        check_run: None,
        touched_for: None,
        check_run_next: None,
        reported: None,
        turn_text: String::new(),
        gate: None,
        stored_checks: None,
        stricter_contracts: Vec::new(),
        context_tokens: 0,
        rotating: None,
        trigger: TurnTrigger::Step,
        answered_ms: 0,
        pings: 0,
        after_ping: None,
        started: Instant::now(),
    };
    (host.context_tokens, host.answered_ms) = host.last_context();
    if host.dir.restore_question(&mut host.record) {
        host.save();
    }
    let to_host = events.clone();
    let policy = host.policy.clone();
    let (project_id, copy) = (
        host.record.project_id.clone(),
        host.record.working_copy.clone(),
    );
    let (task_id, project_name) = (host.record.id, host.record.project.clone());
    let (default_branch, project_path) = (
        host.record.default_branch.clone(),
        host.record.project_path.clone(),
    );
    std::thread::spawn(move || {
        broker::serve(brokered, move |request| {
            // ^ A `wsx memory` or `wsx skill` command runs for the worker in its project's scope.
            if request
                .argv
                .first()
                .is_some_and(|first| first == "memory" || first == "skill")
            {
                return match std::env::current_exe() {
                    Ok(exe) => {
                        broker::run_memory(&exe, request, &copy, (&project_id, ""), policy.get())
                    }
                    Err(error) => broker::refused(format!("cannot find the wsx binary: {error}")),
                };
            }
            // ^ The worker's role grants `result`, `check-run`, `scoped` and `run`, nothing else.
            if let Err(error) = broker::allowed(&request.argv, policy.get()) {
                return broker::refused(format!("{error:#}"));
            }
            // ^ A role with `read` lists secret names; nothing else of `wsx secret` passes above.
            if request.argv.first().is_some_and(|first| first == "secret") {
                return broker::run_listed(request, &copy, policy.get());
            }
            // ^ A run request names this task as the asker, in this task's project only.
            if request.argv.get(1).is_some_and(|sub| sub == "run") {
                return ask_run(&request.argv, &copy, &project_name, task_id);
            }
            // ^ The profile's tests of the touched parts: the worker's own tree, read here.
            if request.argv.get(1).is_some_and(|sub| sub == "scoped") {
                let profiles = load_task_config(&project_path).map(|settings| settings.profiles);
                return match profiles
                    .map_err(anyhow::Error::msg)
                    .and_then(|profiles| profile::scoped_lines(&copy, &profiles, &default_branch))
                {
                    Ok(stdout) => broker::Response {
                        stdout,
                        stderr: String::new(),
                        code: 0,
                    },
                    Err(error) => broker::refused(format!("{error:#}")),
                };
            }
            let (reply, answer) = channel();
            // ^ An adapter without structured output returns its result here (docs/tasks.md
            // "Agents"): `wsx task result -` with the JSON on stdin.
            let event = match request.argv.get(1).map(String::as_str) {
                Some("result") => Event::Reported(request.stdin, reply),
                _ => Event::CheckRun(request.argv, reply),
            };
            if to_host.send(event).is_err() {
                return broker::refused("the task host is closing".into());
            }
            answer
                .recv()
                .unwrap_or_else(|_| broker::refused("the task host is closing".into()))
        })
    });
    // ^ A land answers after its rebase, bounded by git's own timeouts.
    std::thread::spawn(move || {
        hosting::serve(
            listener,
            events,
            Event::Request,
            MAX_REQUEST_BYTES,
            Duration::from_secs(330),
        )
    });
    let result = host.run(receiver);
    if let Some(agent) = host.agent.take() {
        agent.stop();
    }
    // ^ A replaced host's review job starts again in the new one (`resume_state`).
    if let Some(job) = host.review.take() {
        job.agent.stop();
    }
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(&broker_socket);
    if let (true, Some(binary)) = (host.reexec, &host.binary) {
        let error = binary.exec();
        host.say(&format!("cannot start the new wsx: {error}"));
        let reason = format!("cannot start the replaced wsx binary: {error}");
        host.log(LogEvent::Stopped {
            reason: reason.clone(),
        });
        host.wait(WaitOn::Owner, reason);
    }
    host.report_agent(false);
    result
}

impl Host {
    fn run(&mut self, receiver: Receiver<Event>) -> Result<()> {
        self.say(&format!(
            "task t{} on {} in {}",
            self.record.id,
            self.record.branch,
            self.record.working_copy.display()
        ));
        // ^ A host that exec'd its replaced binary starts the turn the old one handed over.
        if let Some((text, trigger)) = self.take_handoff() {
            self.say("restarted with the replaced wsx binary");
            self.carried = true;
            self.start_turn(&text, trigger);
        } else {
            self.resume_state()?;
        }
        let mut disk_checked = Instant::now();
        loop {
            // ^ Here, not after an event: a turn a timer starts (after a full disk, a limit or
            // a background wait's deadline) hands over to a replaced binary too, and no event
            // may come for hours.
            if self.reexec {
                std::thread::sleep(Duration::from_millis(200));
                return Ok(());
            }
            self.check_orphan();
            // ^ The one place a review job starts: whenever the task is the review job's
            // (`status::under_review`, what its status says), whatever made it so (a result, a
            // resume, the end of an `after` wait). A ready task whose `after` wait ended sat a
            // day as "under review" with no review, as only some paths started one (2026-12-08).
            if self.record.state == TaskState::Ready && self.turn.is_none() {
                self.start_review();
            }
            // ^ The limit slot is held only while the agent runs a turn.
            // ref: docs/tasks.md "Claude adapter"
            if self.turn.is_none() {
                self.limit_slot = None;
                self.turn_slot = None;
            }
            if self
                .disk_slot
                .as_ref()
                .is_some_and(|(_, taken)| taken.elapsed() >= disk_settle())
            {
                self.disk_slot = None;
            }
            // ^ On a deadline, not after a quiet spell: status calls arrive all the time.
            let poll = match self.record.waiting.as_ref().map(|waiting| waiting.on) {
                Some(WaitOn::Load) => self.load_poll,
                _ => disk_poll(),
            };
            let disk_due = self
                .disk_wait
                .as_ref()
                .map(|_| poll.saturating_sub(disk_checked.elapsed()));
            let settle_due = self
                .disk_slot
                .as_ref()
                .map(|(_, taken)| disk_settle().saturating_sub(taken.elapsed()));
            let limit_due = self
                .limit_wait
                .as_ref()
                .map(|wait| Duration::from_millis(wait.next_ms.saturating_sub(now_unix_ms())));
            let background_due = self
                .background_wait
                .as_ref()
                .filter(|wait| wait.turn.is_some())
                .map(|wait| wait.deadline.saturating_duration_since(Instant::now()));
            let ping_due = self
                .ping_due()
                .map(|due| Duration::from_millis(due.saturating_sub(now_unix_ms())));
            // ^ A turn with no output for the quiet bound ends: a hung agent must not hold the
            // task forever. ref: docs/tasks.md "Agents"
            let quiet_due = self.turn.as_ref().map(stall::Turn::left);
            let review_due = self
                .review
                .as_ref()
                .map(|job| REVIEW_LIMIT.saturating_sub(job.started.elapsed()));
            let event = match disk_due
                .into_iter()
                .chain(limit_due)
                .chain(background_due)
                .chain(settle_due)
                .chain(ping_due)
                .chain(quiet_due)
                .chain(review_due)
                .min()
            {
                None => receiver.recv().ok(),
                Some(due) => match receiver.recv_timeout(due) {
                    Ok(event) => Some(event),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if settle_due == Some(due) {
                            // ^ Dropped at the top of the loop.
                        } else if disk_due == Some(due) {
                            disk_checked = Instant::now();
                            self.resume_after_disk();
                        } else if background_due == Some(due) {
                            self.background_timed_out();
                        } else if ping_due == Some(due) {
                            self.ping();
                        } else if quiet_due == Some(due) {
                            self.turn_hung();
                        } else if review_due == Some(due) {
                            let why = format!(
                                "it took longer than {}",
                                status::span(REVIEW_LIMIT.as_millis() as u64)
                            );
                            self.finish_review(None, &why, None);
                        } else {
                            self.resume_after_limit();
                        }
                        continue;
                    }
                    Err(_) => None,
                },
            };
            let Some(event) = event else { break };
            match event {
                Event::Request(HostRequest::Land, reply)
                    if self.record.state == TaskState::Ready && self.must_follow_binary() =>
                {
                    // ^ Only a ready task lands, and has no agent turn to follow a deploy at, so its land
                    // would run the old code. The request is dropped unanswered: the caller
                    // sends it again (`call_host_waiting`, 3 s) and the new host lands it.
                    drop(reply);
                    self.reexec = true;
                    self.say(
                        "the wsx binary was replaced: the host restarts with it before the land",
                    );
                }
                Event::Request(request, reply) => {
                    let close = matches!(request, HostRequest::Close { .. });
                    let response = self.handle(request);
                    // ^ A refused close leaves the task as it was, with its host.
                    let closed = close && response.ok;
                    let _ = reply.send(response);
                    if closed {
                        // ^ Give the socket thread time to write the answer.
                        std::thread::sleep(Duration::from_millis(200));
                        return Ok(());
                    }
                }
                Event::Agent(generation, line) if generation == self.generation => {
                    self.on_agent(line)
                }
                Event::Agent(..) => {}
                Event::ChecksDone(epoch, results) => self.on_checks(epoch, results),
                Event::CheckRun(argv, reply) => self.check_run(&argv, reply),
                Event::Reported(text, reply) => {
                    let _ = reply.send(self.reported(text));
                }
                Event::CheckRunDone(results, response, stored) => {
                    self.check_run_done(results, response, stored)
                }
                Event::CheckQueued(reason, run) => self.check_queued(reason, run),
                Event::CheckSlot(error, run) => self.check_slot(error, run),
                Event::Review(generation, line) => self.on_review(generation, line),
            }
        }
        Ok(())
    }

    /// The worker's check-run ended: its waiting calls get the answer, and the worker gets it
    /// as a turn or, after its result, as recorded evidence. A run on a newer commit that
    /// waited for this one starts now. ref: docs/tasks.md "Check-run"
    fn check_run_done(
        &mut self,
        results: Vec<CheckResult>,
        mut response: broker::Response,
        stored: Option<StoredChecks>,
    ) {
        let found = self.shared_failures(&results);
        let shared = found
            .iter()
            .map(|failure| failure.sentence(self.record.id))
            .collect::<Vec<_>>()
            .join("\n");
        if !shared.is_empty() {
            response.stdout = format!("{}\n{shared}", response.stdout.trim_end());
        }
        let known = self.known_failure(&results, &found);
        let run = self.check_run.take();
        let label = run
            .as_ref()
            .map_or_else(String::new, |run| run.label.clone());
        for reply in run.iter().flat_map(|run| &run.replies) {
            let _ = reply.send(response.clone());
        }
        let tree_kept = stored.is_some();
        if let Some((tree, ran)) = stored {
            match &mut self.stored_checks {
                Some((on, results)) if *on == tree => results.extend(ran),
                _ => self.stored_checks = Some((tree, ran)),
            }
        }
        self.log(LogEvent::CheckRun { results });
        // ^ The worker finishes with the proof it asked for, then the checks run.
        let commit = run.as_ref().map_or("", |run| short_commit(&run.commit));
        // ^ Every failing check is known (other tasks fail it the same way, or its scenario's
        // paths name no changed path): a short answer with no rerun, and when all are outside the
        // change the host records that as evidence.
        // ref: docs/tasks.md "Shared failure"
        let answer = match known {
            Some(outside) => CheckAnswer {
                text: format!(
                    "Your check-run ended on commit {commit}. {shared}\nIt is a known failure: \
                     do not run it again. Name it in your result and return your result again."
                ),
                proof: (outside && tree_kept).then(|| Evidence {
                    check: format!(
                        "wsx task check-run {label} failed outside the task's changed paths: {} {RECORDED_BY_HOST}",
                        found
                            .iter()
                            .map(|failure| failure.shown.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    proof: shared.clone(),
                }),
                fails: false,
            },
            None => CheckAnswer {
                text: format!(
                    "Your check-run ended. Its answer, on commit {commit}:\n{}\nPut it in your \
                     result's evidence (fix what fails in code you changed) and return your \
                     result again.",
                    response.stdout.trim_end()
                ),
                proof: (response.code == 0 && tree_kept).then(|| Evidence {
                    check: format!("wsx task check-run {label} passed {RECORDED_BY_HOST}"),
                    proof: response.stdout.trim_end().into(),
                }),
                fails: response.code != 0,
            },
        };
        // ^ A run that outlived the land: its answer has no turn to go to.
        if self.record.state == TaskState::Landed {
            self.drop_check_run_mark();
            return self.landed_run_done(&label, commit, answer.fails, &response.stdout);
        }
        // ^ A run on a newer commit waited for this one: it supersedes this answer, which joins
        // the next turn. One that does not start (refused, or every check kept) adds its words,
        // and this answer takes its usual way.
        if let Some(argv) = self.check_run_next.take().filter(|_| !self.stopped) {
            let (reply, said) = std::sync::mpsc::channel();
            self.check_run(&argv, reply);
            // ^ A turn that runs gets the answer with its result; with none, it is settled.
            let settled = self.turn.is_none();
            if let Some(next) = &mut self.check_run {
                next.queued = true;
                next.settled = settled;
                self.say("check-run: the run on the newer commit starts");
                self.notices.push(answer.text);
                return;
            }
            if let Ok(said) = said.try_recv() {
                self.notices.push(format!(
                    "Your check-run on the newer commit did not start: {}{}",
                    said.stdout,
                    said.stderr.trim_end()
                ));
            }
        }
        if let Some(run) = run {
            let facts = self.answer_facts(&run, &answer);
            self.apply_answer(&facts, run, answer);
        }
        // ^ The answer is handled unless the run holds it for the worker's result.
        if self.check_run.is_none() {
            self.drop_check_run_mark();
        }
        self.give_back_build();
    }

    /// Whether every check that failed in `results` is a failure `found` shows (in other tasks,
    /// or outside the change), and no other check of the tree's kept results failed: `Some(true)` when
    /// their scenarios' paths name no changed path (the host records that as evidence).
    fn known_failure(
        &self,
        results: &[CheckResult],
        found: &[failure::SharedFailure],
    ) -> Option<bool> {
        let failed: Vec<&CheckResult> = results.iter().filter(|c| c.exit != Some(0)).collect();
        let kept_failure = self
            .stored_checks
            .iter()
            .flat_map(|(_, kept)| kept.values())
            .any(|c| c.exit != Some(0) && !results.iter().any(|r| r.command == c.command));
        let known = |check: &CheckResult| found.iter().find(|f| f.command == check.command);
        (!failed.is_empty() && !kept_failure && failed.iter().all(|c| known(c).is_some()))
            .then(|| failed.iter().all(|c| known(c).is_some_and(|f| f.outside)))
    }

    /// Whether this host must exec the wsx file that replaced it before it starts more work:
    /// not while a check-run waits or owes its answer (the exec would drop the run), nor
    /// before the turn after a limit (the exec would drop the limit slot).
    fn must_follow_binary(&self) -> bool {
        self.check_run.is_none()
            && self.limit_slot.is_none()
            && self.binary.as_ref().is_some_and(Binary::replaced)
    }

    /// The turn a replaced host handed over, and what started it. A file from an older host
    /// has no trigger line: it reads as `Restart`.
    fn take_handoff(&self) -> Option<(String, TurnTrigger)> {
        let bytes = self
            .dir
            .read_file(HANDOFF_FILE, MAX_HANDOFF_BYTES)
            .ok()
            .flatten()?;
        let _ = std::fs::remove_file(self.dir.file(HANDOFF_FILE));
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let named = text.strip_prefix(HANDOFF_TRIGGER).and_then(|rest| {
            let (name, text) = rest.split_once('\n')?;
            Some((text.to_string(), serde_json::from_str(name).ok()?))
        });
        Some(named.unwrap_or((text, TurnTrigger::Restart)))
    }

    /// The first turn of a new task: its prompt, the context and the first step.
    fn first_turn(&mut self) -> Result<()> {
        let prompt = self.dir.prompt()?.context("the task log has no prompt")?;
        // ^ The adds that came before the first turn (the task waited on `after`) follow the
        // prompt: each is in the log, so a restart of the host loses none.
        let mut text = vec![prompt];
        text.extend(self.dir.adds()?);
        text.extend(self.task_context());
        text.extend(self.step_text());
        if self.record.plan {
            text.push(PLAN_REQUEST.into());
        }
        self.start_turn(&text.join("\n\n"), TurnTrigger::Step);
        Ok(())
    }

    /// Whether the task was created with `new --after` and has not had its first turn: it
    /// waits on the owner only in name, with no conversation and no result.
    fn awaits_start(&self) -> bool {
        self.record.state == TaskState::Waiting
            && self.record.waits_on(WaitOn::Owner)
            && self.record.agent_session.is_none()
            && self
                .dir
                .last_event(|event| matches!(event, LogEvent::Result { .. }).then_some(()))
                .ok()
                .flatten()
                .is_none()
    }

    /// The files of the skills the review step names that the owner has (`TaskRecord::review_skills`).
    fn review_files(&self) -> Vec<std::path::PathBuf> {
        super::claude::skill_files(&self.dir.path, &self.record.review_skills())
    }

    /// Whether a step of the workflow follows the one the worker is in.
    fn steps_remain(&self) -> bool {
        self.record.step as usize + 1 < self.record.steps.len()
    }

    /// The step that waits for the `after` task to land, for a task parked `--because files`
    /// or `check` whose steps have a `plan`: the one after it. Every step before it runs at
    /// once; `needs` and a `--plan` task wait whole. ref: docs/tasks.md "After another task"
    fn build_step(&self) -> Option<usize> {
        let after = self.record.after.as_ref()?;
        if after.because == AfterKind::Needs || self.record.plan {
            return None;
        }
        let plan = self
            .record
            .steps
            .iter()
            .position(|step| step.name == "plan")?;
        (plan + 1 < self.record.steps.len()).then_some(plan + 1)
    }

    /// Whether the task planned and its build waits for the `after` task (`build_step`).
    /// The build step has never run: a stop or a restart while parked keeps it parked, and a
    /// worker that ran it and asks the owner is not parked.
    fn build_parked(&self) -> bool {
        let Some(build) = self
            .build_step()
            .filter(|at| *at == self.record.step as usize)
        else {
            return false;
        };
        let name = self.record.steps.get(build).map(|step| step.name.clone());
        let ran = self.dir.last_event(|event| match event {
            LogEvent::Result { step, .. } => Some(step.clone()),
            _ => None,
        });
        self.record.agent_session.is_some()
            && self.record.state == TaskState::Waiting
            && self.record.waits_on(WaitOn::Owner)
            && ran.ok().flatten() != Some(name)
    }

    /// The adds since the worker's last result: they wait for the parked build. They are in the
    /// log, so a host restart loses none.
    fn adds_since_result(&self) -> Vec<String> {
        let log = self.dir.read_log().unwrap_or_default();
        let from = log
            .iter()
            .rposition(|entry| matches!(entry.event, LogEvent::Result { .. }))
            .map_or(0, |at| at + 1);
        log[from..]
            .iter()
            .filter_map(|entry| match &entry.event {
                LogEvent::Message {
                    mode: MessageKind::Add,
                    text,
                } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The copy follows the default branch, where the task waited for landed. A conflict is
    /// left to the worker: its words join the turn that starts.
    fn follow_default_branch(&mut self) -> Result<Option<String>> {
        let tip = self.default_tip()?;
        let note = match copy::rebase(&self.record.working_copy, &tip) {
            Ok(Rebase::Conflict(paths)) => Some(format!(
                "Your branch does not rebase cleanly onto {} at {tip:.12} ({}): rebase it first.",
                self.record.default_branch,
                paths.join(", ")
            )),
            // ^ A dirty copy refuses the rebase: the worker rebases it with its changes.
            Err(error) => Some(format!(
                "Your copy did not move onto {} at {tip:.12} ({error:#}): rebase it first.",
                self.record.default_branch
            )),
            Ok(_) => None,
        };
        // ^ The copy moved without a revision: the stored fork point follows it.
        let working_copy = &self.record.working_copy;
        self.record.base = copy::fork_point(working_copy, "HEAD", &self.record.default_branch)?;
        self.save();
        self.say(&format!(
            "follows {} at {tip:.12}",
            self.record.default_branch
        ));
        Ok(note)
    }

    /// The parked build starts: the copy follows the default branch, then the build step's
    /// turn carries the adds that waited and `text`, the lead's words for the end of the
    /// wait.
    fn start_parked_build(&mut self, text: Option<String>) -> Result<String> {
        let note = self.follow_default_branch()?;
        // ^ A ping's text waits in `pending`; the adds are read from the log, less those already
        // queued as notices for the turn (a land notice is both).
        let mut words: Vec<String> = self.pending.drain(..).collect();
        words.extend(
            self.adds_since_result()
                .into_iter()
                .filter(|text| !self.notices.contains(text)),
        );
        words.extend(note);
        words.extend(text);
        words.extend(self.step_text());
        self.start_turn(&words.join("\n\n"), TurnTrigger::Step);
        Ok("the build starts".into())
    }

    /// The wait of a task that has not started is over: its copy follows the default branch,
    /// where the task it waited for landed, and its first turn starts.
    fn start_after_wait(&mut self) -> Result<()> {
        if let Some(conflict) = self.follow_default_branch()? {
            bail!("{conflict}");
        }
        self.first_turn()
    }

    fn resume_state(&mut self) -> Result<()> {
        match self.record.state {
            // ^ A new task: no conversation yet, so its first turn has not run.
            // ^ One created with `new --after` waits for that task first.
            TaskState::Working if self.record.agent_session.is_none() => match &self.record.after {
                // ^ Parked for its files: it plans now, only its build waits.
                Some(_) if self.build_step().is_some() => self.first_turn()?,
                Some(after) => {
                    let reason = format!("waits for #{} to land", after.task);
                    self.wait(WaitOn::Owner, reason);
                }
                None => self.first_turn()?,
            },
            // ^ The checks of a result do not depend on the host that lost them: they run
            // again on the worker's last result, as the land or retry that follows would.
            TaskState::Checking => {
                self.last_result = Some(self.current_result());
                self.say("the host restarted during the checks: they run again");
                self.start_checks();
            }
            TaskState::Working => {
                // ^ A restarted pane cannot rejoin a turn of the process it lost.
                let reason = "the host restarted during a turn".to_string();
                self.log(LogEvent::Stopped {
                    reason: reason.clone(),
                });
                self.wait(WaitOn::Owner, reason);
            }
            // ^ A limit wait outlives its host: the restarted one asks the account's record
            // at once, as every look of the wait does.
            TaskState::Waiting if self.record.waits_on(WaitOn::Limit) => {
                let now = now_unix_ms();
                self.limit_wait = Some(LimitWait {
                    text: LIMIT_CONTINUE.into(),
                    until_ms: now,
                    next_ms: now,
                });
                self.resume_after_limit();
            }
            // ^ A stopped landing stays: its reason is the last landing event after the revision,
            // also in a record from before `WaitOn::LandStopped`.
            TaskState::Ready => {
                let waiting = self
                    .dir
                    .last_event(|event| match event {
                        LogEvent::LandStopped { reason } => Some(Some(reason.clone())),
                        LogEvent::Revision { .. } => Some(None),
                        _ => None,
                    })
                    .ok()
                    .flatten()
                    .flatten()
                    .map(|reason| Waiting {
                        on: WaitOn::LandStopped,
                        reason,
                        until_ms: None,
                    });
                self.move_to(TaskState::Ready, waiting);
            }
            state => {
                self.set_state(state);
            }
        }
        self.resume_check_run();
        Ok(())
    }

    fn drop_check_run_mark(&self) {
        let _ = std::fs::remove_file(self.dir.file(CHECK_RUN_FILE));
    }

    /// The run a host owed an answer for when it ended (`check-run.json`) runs again on the
    /// same commit, and its answer comes as a queued run's does. A task
    /// that was stopped keeps the answer for its next add. ref: docs/tasks.md "Check-run"
    fn resume_check_run(&mut self) {
        let mark = match self.dir.read_file(CHECK_RUN_FILE, 1 << 20) {
            Ok(Some(bytes)) => serde_json::from_slice::<CheckRunMark>(&bytes).ok(),
            _ => None,
        };
        let Some(mark) = mark else {
            self.drop_check_run_mark();
            return;
        };
        let same = head(&self.record.working_copy).is_some_and(|head| head == mark.commit);
        if !self.record.state.is_open() || self.record.state == TaskState::Checking || !same {
            self.drop_check_run_mark();
            return;
        }
        self.say("the host restarted during a check-run: it runs again");
        let indexes = mark.picked.iter().map(|(index, _)| *index).collect();
        let (reply, _) = channel();
        self.start_check_run(mark.picked, (mark.label, indexes, mark.commit), reply);
        // ^ Nobody waits for the call: its answer is a turn, or a background answer when the
        // worker's result already settled.
        let settled = self.record.state != TaskState::Working;
        match &mut self.check_run {
            Some(run) => {
                run.queued = true;
                run.settled = settled;
                run.replies.clear();
            }
            None => {
                self.drop_check_run_mark();
            }
        }
    }

    fn handle(&mut self, request: HostRequest) -> HostResponse {
        // ^ While the owner works by hand nothing else writes the copy or its conversation.
        let held = self.record.waits_on(WaitOn::Hand)
            && matches!(
                request,
                HostRequest::Steer { .. }
                    | HostRequest::Add { .. }
                    | HostRequest::Land
                    | HostRequest::Notice { .. }
                    | HostRequest::AfterEnd { .. }
            );
        let message = match request {
            _ if held => Err(self.by_hand_refusal()),
            HostRequest::Status => Ok("".to_string()),
            HostRequest::Steer { text } => self.steer(text),
            HostRequest::Add { text, files, title } => self.add(text, files, title),
            HostRequest::Stop => self.stop(),
            HostRequest::Land => self.land(false),
            HostRequest::Hold { reason, by } => self.hold(reason, by),
            HostRequest::Move { chat, by } => Ok(self.move_to_chat(chat, by)),
            HostRequest::After {
                task,
                text,
                because,
                by,
            } => self.after(task, text, because, by),
            HostRequest::AfterEnd { task, text } => self.after_end(task, text),
            HostRequest::Hand => self.hand(),
            HostRequest::Handback => self.handback(),
            HostRequest::ChildLanded { child, commits } => self.child_landed(child, commits),
            HostRequest::Notice { text } => self.notice(text),
            HostRequest::Close { discard } => self.close(discard),
        };
        let (ok, message) = match message {
            Ok(message) => (true, message),
            Err(error) => (false, format!("{error:#}")),
        };
        HostResponse {
            ok,
            state: self.record.state,
            message,
            binary: self.binary.clone(),
        }
    }

    /// Stop the agent and log the task closed; the caller ends the host. A close first keeps
    /// what it drops: when that fails nothing is dropped and the task stays.
    fn close(&mut self, discard: bool) -> Result<String> {
        if let Some(agent) = self.agent.take() {
            agent.stop();
        }
        // ^ Read with the agent stopped: nothing writes the copy meanwhile.
        let kept = copy::keep_dropped(&self.record, discard);
        self.end_turn(match kept {
            Ok(_) => "the task closed",
            Err(_) => "the close stopped",
        });
        let dropped = match kept {
            Ok(dropped) => dropped,
            Err(error) => {
                let reason = format!("the close stopped: cannot keep what it drops: {error:#}");
                if matches!(self.record.state, TaskState::Working | TaskState::Checking) {
                    self.wait(WaitOn::Owner, reason.clone());
                }
                bail!(reason);
            }
        };
        self.record.after = None;
        self.log(LogEvent::Closed {
            discarded: discard,
            dropped,
        });
        // ^ A landed task keeps `landed`: its work is on the default branch.
        if self.record.state != TaskState::Landed || discard {
            self.set_state(TaskState::Closed);
        }
        Ok("closed".into())
    }

    /// A landed or closed task takes no message: a turn would make it `working` again, and the
    /// close that follows its landing would then leave it `closed`, its commits on the default
    /// branch.
    fn require_open(&self) -> Result<()> {
        if !self.record.state.is_open() {
            bail!(
                "task t{} is {}: it takes no more messages",
                self.record.id,
                self.state_words()
            );
        }
        Ok(())
    }

    fn steer(&mut self, text: String) -> Result<String> {
        check_message(&text)?;
        self.require_open()?;
        if self.turn.is_none() {
            self.log(LogEvent::Message {
                mode: MessageKind::Add,
                text: text.clone(),
            });
            self.deliver_or_queue(text);
            return Ok("no turn was running, so this was sent as an add".into());
        }
        let agent = self.agent.as_mut().context("the agent is not running")?;
        agent.send(&text)?;
        self.say(&format!("steer: {}", first_line(&text)));
        self.log(LogEvent::Message {
            mode: MessageKind::Steer,
            text,
        });
        Ok("steered the running turn".into())
    }

    fn add(&mut self, text: String, files: Vec<String>, title: Option<String>) -> Result<String> {
        check_message(&text)?;
        self.require_open()?;
        let title = title.as_deref().map(checked_title).transpose()?;
        if !files.is_empty() {
            self.record.files = checked_files(&self.record.files, &files)?;
        }
        // ^ The words an add widened the task by name it: the title is what the lists, the
        // events and the owner read (docs/tasks.md "Title").
        let retitled = title.is_some();
        if retitled {
            self.record.title = title;
        }
        if retitled || !files.is_empty() {
            self.save();
        }
        self.log(LogEvent::Message {
            mode: MessageKind::Add,
            text: text.clone(),
        });
        Ok(self.deliver_or_queue(text))
    }

    /// Another task's land changed files this one shares. The text joins the worker's next
    /// turn, at its step boundary, and starts none; a task with no turn to come (ready,
    /// checking, failed) gets nothing, as its own land rebases it. ref: docs/tasks.md "Landing"
    fn notice(&mut self, text: String) -> Result<String> {
        check_message(&text)?;
        // ^ A task that has not started follows the default branch when it does.
        if self.awaits_start() {
            return Ok(format!("not sent: t{} has not started", self.record.id));
        }
        if self.turn.is_none() && self.record.state != TaskState::Waiting {
            return Ok(format!(
                "not sent: t{} is {}",
                self.record.id,
                self.state_words()
            ));
        }
        self.log(LogEvent::Message {
            mode: MessageKind::Add,
            text: text.clone(),
        });
        self.notices.push(text);
        Ok("queued for the worker's next turn".into())
    }

    /// `task move`: the chat owns the task from now on, in any state.
    fn move_to_chat(&mut self, chat: String, by: Actor) -> String {
        self.record.moved_to = Some(chat.clone());
        self.save();
        self.log(LogEvent::Moved {
            chat: chat.clone(),
            by,
        });
        format!("moved to chat {chat}")
    }

    fn hold(&mut self, reason: Option<String>, by: Actor) -> Result<String> {
        if !self.record.state.is_open() {
            bail!("task t{} is {}", self.record.id, self.state_words());
        }
        let reason = reason.as_deref().map(view::checked_hold).transpose()?;
        if self.record.hold == reason {
            return Ok("unchanged".into());
        }
        self.record.hold = reason.clone();
        self.save();
        let message = match &reason {
            Some(reason) => format!("held for the owner to try: {reason}"),
            None => "no longer held".into(),
        };
        self.log(LogEvent::Hold { reason, by });
        self.say(&message);
        Ok(message)
    }

    /// Wait for task `task` to land and then add `text`, or wait no more (`None`). The
    /// chat host ends the wait. ref: docs/tasks.md "After another task"
    fn after(
        &mut self,
        task: Option<u32>,
        text: String,
        because: Option<AfterKind>,
        by: Actor,
    ) -> Result<String> {
        if !self.record.state.is_open() {
            bail!("task t{} is {}", self.record.id, self.state_words());
        }
        let wait = match task {
            Some(task) => {
                check_message(&text)?;
                if task == self.record.id {
                    bail!("a task cannot wait for itself");
                }
                let Some(because) = because else {
                    bail!("a wait needs a reason: --because needs|files|check");
                };
                Some(After {
                    task,
                    text: text.clone(),
                    since_unix_ms: now_unix_ms(),
                    because,
                })
            }
            None => None,
        };
        if self.record.after.is_none() && wait.is_none() {
            return Ok("unchanged".into());
        }
        // ^ The build starts while the wait is still set: a failure keeps it for the next try.
        if task.is_none() && self.build_parked() {
            self.start_parked_build(None)?;
        }
        self.record.after = wait;
        self.save();
        let message = match task {
            Some(task) => format!("waits for #{task} to land, then gets: {text}"),
            None => "waits for no task".into(),
        };
        self.log(LogEvent::After {
            task,
            text,
            because,
            by,
        });
        self.say(&message);
        if task.is_none() && self.awaits_start() {
            self.start_after_wait()?;
        }
        Ok(message)
    }

    /// The task waited for `task`, which landed (`text` is the add) or was closed. A wait
    /// that is gone, or on another task, is left as it is.
    fn after_end(&mut self, task: u32, text: Option<String>) -> Result<String> {
        if self
            .record
            .after
            .as_ref()
            .is_none_or(|after| after.task != task)
        {
            return Ok("unchanged".into());
        }
        let parked = self.build_parked();
        if parked {
            self.start_parked_build(text.clone())?;
        }
        self.record.after = None;
        self.save();
        let landed = text.is_some();
        self.log(LogEvent::AfterEnded { task, landed });
        // ^ A task that has not started starts, also when `task` was closed: the lead hears
        // of it from the event of the closing.
        if self.awaits_start() {
            self.start_after_wait()?;
            return Ok(format!("#{task} is over: the first turn started"));
        }
        if parked {
            return Ok(format!("#{task} is over: the build started"));
        }
        // ^ An `after` with no text (`--because files`) has nothing to add.
        match text.filter(|text| !text.trim().is_empty()) {
            Some(text) => self.add(text, Vec::new(), None),
            None if landed => Ok(format!("#{task} landed: the wait is over")),
            None => Ok(format!("#{task} was closed: the wait is over")),
        }
    }

    fn deliver_or_queue(&mut self, text: String) -> String {
        // ^ A task that waits on `after` has not read its prompt: the add is in the log and
        // joins the first turn, which starts when the wait ends.
        let unstarted = self.awaits_start();
        if unstarted && self.record.after.is_some() {
            return "queued: it follows the prompt when the wait ends".into();
        }
        // ^ The add is in the log: the build turn reads it from there (`adds_since_result`).
        if self.build_parked() {
            return "queued: the build starts with it when the wait ends".into();
        }
        self.check_retries = 0;
        self.stopped = false;
        if self.turn.is_some() || self.record.state == TaskState::Checking {
            self.pending.push_back(text);
            "queued until the current turn ends".into()
        } else if unstarted {
            // ^ Never started, and no wait: the first turn carries the prompt, then this add.
            match self.first_turn() {
                Ok(()) => "started the first turn".into(),
                Err(error) => format!("cannot start the first turn: {error:#}"),
            }
        } else {
            self.start_turn(&text, TurnTrigger::Message);
            match self.disk_wait {
                Some(_) => "joined the work that waits for disk".into(),
                None => "started a new turn".into(),
            }
        }
    }

    fn stop(&mut self) -> Result<String> {
        if self.stopped {
            return Ok("already stopped; the next add resumes the same conversation".into());
        }
        if !self.record.state.is_open() || self.record.waits_on(WaitOn::Hand) {
            bail!(
                "task t{} is {}; only an open task that is not worked by hand is stopped",
                self.record.id,
                self.state_words()
            );
        }
        self.stopped = true;
        let dropped = self.drop_work(STOPPED_BY_REQUEST);
        self.log(LogEvent::Stopped {
            reason: STOPPED_BY_REQUEST.into(),
        });
        self.wait(WaitOn::Owner, STOPPED_BY_REQUEST.into());
        Ok(if dropped == 0 {
            "stopped; the next add resumes the same conversation".into()
        } else {
            format!("stopped and dropped {dropped} queued add(s); the next add resumes")
        })
    }

    /// A stop or the owner's hands: the agent and the running turn stop, and every source that
    /// would start work by itself ends, so a wake in the same second cannot outlive it. The
    /// killed process may still have lines in the channel: they belong to no turn. A `check_run`
    /// stays to record its answer. Gives the count of queued messages dropped.
    fn drop_work(&mut self, reason: &str) -> usize {
        if let Some(agent) = self.agent.take() {
            self.stop_requested = true;
            agent.stop();
        }
        self.generation += 1;
        self.end_turn(reason);
        self.limit_wait = None;
        self.limit_queue = None;
        self.limit_slot = None;
        self.disk_wait = None;
        self.disk_queue = None;
        self.rotating = None;
        self.after_ping = None;
        self.after_rebase = None;
        self.background_wait = None;
        self.reported = None;
        self.result_asked = false;
        self.gate = None;
        self.checks_epoch += 1;
        self.check_run_next = None;
        std::mem::take(&mut self.pending).len()
    }

    fn by_hand_refusal(&self) -> anyhow::Error {
        anyhow::anyhow!(
            "the owner works on task t{} by hand; run `wsx task hand {} --back` first",
            self.record.id,
            self.record.id
        )
    }

    /// The owner takes the task over in its own working copy: the running turn stops, queued
    /// messages are dropped, and no turn, check or landing starts until `handback`.
    /// ref: docs/tasks.md "By hand"
    fn hand(&mut self) -> Result<String> {
        let state = self.record.state;
        if !state.is_open() || state == TaskState::Checking || self.record.waits_on(WaitOn::Hand) {
            bail!(
                "task t{} is {}; an open task that is not checking is worked by hand",
                self.record.id,
                self.state_words()
            );
        }
        self.stopped = false;
        let dropped = self.drop_work("the owner took it by hand") as u32;
        self.log(LogEvent::Hand {
            by: Actor::Owner,
            dropped,
        });
        self.wait(WaitOn::Hand, "the owner works on it by hand".into());
        Ok(match dropped {
            0 => "the owner works on it by hand".into(),
            n => format!("the owner works on it by hand; dropped {n} queued message(s)"),
        })
    }

    /// The owner's commits become the next revision: its checks run and the task becomes
    /// ready or failed as after a worker result, so auto land and the close after it apply.
    fn handback(&mut self) -> Result<String> {
        if !self.record.waits_on(WaitOn::Hand) {
            bail!(
                "task t{} is {}; only a task worked by hand is handed back",
                self.record.id,
                self.state_words()
            );
        }
        let changes = copy::tracked_changes(&self.record.working_copy)?;
        if !changes.is_empty() {
            bail!(
                "the working copy has uncommitted changes: {}; commit them, then run `wsx task hand {} --back` again",
                changes.join(", "),
                self.record.id
            );
        }
        // ^ Commits after the last revision (before the first: after where the branch left the
        // default branch, since a wait's end moves the copy without a revision).
        let since = match self.record.revision {
            0 => copy::fork_point(
                &self.record.working_copy,
                "HEAD",
                &self.record.default_branch,
            )
            .unwrap_or_else(|_| self.record.base.clone()),
            revision => format!("refs/wsx/task/{}/r{revision}", self.record.id),
        };
        let commits = copy::unlanded_commits(&self.record.working_copy, "HEAD", &since)?;
        self.log(LogEvent::Handback {
            by: Actor::Owner,
            commits,
        });
        self.revise(format!(
            "The owner worked on the task by hand: {commits} commit(s) after r{}.",
            self.record.revision
        ));
        Ok(format!(
            "handed back with {commits} commit(s); the checks run on the next revision"
        ))
    }

    /// A child task landed on this task's branch: its commits become the next revision, as
    /// a handback's do. A parent that is not at rest refused the land, so only a race gets
    /// here otherwise: its next checks, or its own land, check the commits.
    /// ref: docs/tasks.md "Parent tasks"
    fn child_landed(&mut self, child: u32, commits: u32) -> Result<String> {
        self.log(LogEvent::ChildLanded { child, commits });
        if !self.record.at_rest() {
            return Ok(format!("#{child} landed; the next checks include it"));
        }
        self.revise(format!(
            "#{child} landed {commits} commit(s) on this task after r{}.",
            self.record.revision
        ));
        Ok(format!(
            "#{child} landed; the checks run on the next revision"
        ))
    }

    /// Commits made outside the worker's turns become a `done` result whose checks run as
    /// the next revision.
    fn revise(&mut self, summary: String) {
        // ^ The worker's memo still describes the work.
        let previous = self.current_result();
        let result = WorkerResult {
            status: "done".into(),
            summary,
            memo: previous.memo,
            pull_request: previous.pull_request,
            ..WorkerResult::default()
        };
        self.last_denials.clear();
        self.write_result(&result, &[]);
        self.last_result = Some(result);
        // ^ A failed check goes back to whoever made the commits, not to the worker.
        self.check_retries = MAX_CHECK_RETRIES;
        self.set_state(TaskState::Working);
        self.start_checks();
    }

    fn start_turn(&mut self, text: &str, trigger: TurnTrigger) {
        // ^ Every path that starts a turn ends here: none runs for a task that left (`landed`),
        // and none while the owner works by hand.
        if !self.record.state.is_open() {
            self.say(&format!("{}: no agent turn starts", self.state_words()));
            return;
        }
        if self.record.waits_on(WaitOn::Hand) {
            self.say("by hand: no agent turn starts until handback");
            return;
        }
        // ^ A stopped task starts no turn but an add's (which clears `stopped`): the text joins it.
        if self.stopped {
            self.say("stopped: no agent turn starts until the next add");
            self.notices.push(text.to_string());
            return;
        }
        self.reported = None;
        build::warm(&self.record.project_path, &self.record.working_copy);
        let carried;
        let text = if self.notices.is_empty() {
            text
        } else {
            carried = format!(
                "{text}\n\n{}",
                self.notices.drain(..).collect::<Vec<_>>().join("\n\n")
            );
            carried.as_str()
        };
        if let Err(error) = self.try_start_turn(text, trigger) {
            let reason = format!("cannot start the agent: {error:#}");
            self.say(&reason);
            self.log(LogEvent::Stopped {
                reason: reason.clone(),
            });
            // ^ As the result, so the ledger and the report name the reason too.
            let result = WorkerResult {
                status: "failed".into(),
                summary: reason,
                ..WorkerResult::default()
            };
            self.write_result(&result, &[]);
            self.last_result = Some(result);
            self.set_state(TaskState::Failed);
        }
    }

    fn try_start_turn(&mut self, text: &str, trigger: TurnTrigger) -> Result<()> {
        // ^ A turn that comes during a ping starts once the ping's answer is in.
        if self.pinging() {
            self.pending.push_back(text.to_string());
            self.after_ping.get_or_insert(trigger);
            return Ok(());
        }
        // ^ A message during a usage limit joins the turn that continues after it.
        if let Some(wait) = &mut self.limit_wait {
            wait.text = format!("{}\n\n{text}", wait.text);
            return Ok(());
        }
        // ^ Before a turn, the one rule of where the task goes (`agent::next`): a wait while its
        // account refuses turns. A steer into a running turn goes to that turn.
        // ref: docs/tasks.md "Agents"
        if self.turn.is_none() {
            let now = now_unix_ms();
            if let Next::Wait(until_ms) = self.ask(Ask::Turn, now) {
                self.wait_at_home(text.to_string(), until_ms, now);
                return Ok(());
            }
        }
        // ^ A message during a disk wait joins the held turn, or follows the held checks: it
        // never starts a turn of its own, which would skip the disk queue and drop the held
        // prompt. ref: docs/tasks.md "Free disk"
        match &mut self.disk_wait {
            Some(DiskWait::Turn(waiting)) => {
                *waiting = format!("{waiting}\n\n{text}");
                return Ok(());
            }
            Some(DiskWait::Checks) => {
                self.pending.push_back(text.to_string());
                return Ok(());
            }
            None => {}
        }
        // ^ Not while a check-run waits or owes its answer: the exec would drop the run. Not for
        // the turn after a limit either: the exec would drop the limit slot before the agent
        // answers, so the next task in the limit queue would go first; the next turn follows.
        if self.must_follow_binary() {
            // ^ Every turn gets the replaced binary's launch: this host hands the turn over
            // and execs it once the caller has its answer; the new host resumes the agent.
            let handoff = format!(
                "{HANDOFF_TRIGGER}{}\n{text}",
                serde_json::to_string(&trigger)?
            );
            self.dir.write_file(HANDOFF_FILE, handoff.as_bytes())?;
            self.reexec = true;
            self.set_state(TaskState::Working);
            self.say("the wsx binary was replaced: the host restarts with it");
            return Ok(());
        }
        if self.wait_for_disk(DiskWait::Turn(text.to_string()))
            || self.wait_for_load(DiskWait::Turn(text.to_string()))
        {
            return Ok(());
        }
        let handoff;
        let (sent, rotating) = match self.rotation_due(trigger) {
            Some(why) => {
                // ^ The notes the next conversation gets are this request's or none.
                self.clear_notes();
                handoff = self.handoff_request(&why);
                (handoff.as_str(), Some((text.to_string(), why)))
            }
            None => (text, None),
        };
        self.send_to_agent(sent)?;
        // ^ Only once the request went: a failed send left it set, and the next real result was
        // taken as the notes.
        self.rotating = rotating;
        self.turn_text = sent.to_string();
        self.trigger = trigger;
        self.pings = 0;
        self.set_state(TaskState::Working);
        Ok(())
    }

    /// Starts the agent when it does not run, and sends it one turn's message.
    fn send_to_agent(&mut self, text: &str) -> Result<()> {
        // ^ No turn runs here: a program updated since the agent started is replaced by one
        // that resumes the same conversation, through the start below.
        if self.record.agent_session.is_some() {
            if let Some(change) = self.agent.as_ref().and_then(Agent::replaced) {
                self.say(&format!("agent {} {change}", self.record.adapter));
                self.stop_agent();
            }
        }
        // ^ A step that runs on another model (`turn_model`) starts the agent again on it,
        // resuming the same conversation. Never inside a turn: a steer goes to that turn.
        let model = self.model();
        if self.agent.is_some() && self.turn.is_none() && self.agent_model != model {
            self.say(&format!(
                "agent {} moves from {} to {model}",
                self.record.adapter, self.agent_model
            ));
            self.stop_agent();
        }
        if self.agent.is_none() {
            let (session, resume) = match &self.record.agent_session {
                Some(session) => (session.clone(), true),
                None => (new_session_id()?, false),
            };
            self.generation += 1;
            let generation = self.generation;
            self.stop_requested = false;
            let launch = Launch::worker(
                &self.record,
                &model,
                &self.dir.broker_path(),
                &self.dir.path,
            )?;
            self.agent_model.clone_from(&model);
            self.policy.set(launch.boundary.policy());
            self.agent = Some(Agent::spawn(
                &self.record.adapter,
                &launch,
                &session,
                resume,
                if resume { self.session_cost() } else { 0 },
                self.events.clone(),
                move |line| Event::Agent(generation, line),
            )?);
        }
        self.agent
            .as_mut()
            .context("the agent is not running")?
            .send(text)?;
        let agent = format!("{}/{}", self.record.adapter, self.agent_model);
        let quiet_ms = stall::turn_quiet_ms(self.settings().check_timeout_secs);
        self.turn = Some(stall::Turn::start(&self.dir.path, agent, quiet_ms));
        Ok(())
    }

    /// End the running turn's record with `reason`; none runs after it.
    fn end_turn(&mut self, reason: &str) {
        if let Some(turn) = self.turn.take() {
            turn.end(&self.dir.path, reason);
        }
    }

    fn pinging(&self) -> bool {
        self.turn.is_some() && self.trigger == TurnTrigger::Ping
    }

    /// When the next ping is due (unix ms): the worker waits on the checks, its last answer is younger than Claude's 1-hour prompt cache, and fewer than
    /// `KEEP_WARM_PINGS` came since its last turn. Never in a usage limit, a disk wait, by
    /// hand, or when the next turn rotates by size anyway. ref: docs/tasks.md "Context rotation"
    fn ping_due(&self) -> Option<u64> {
        // ^ A known wait: its checks, or the check-run a `waits_on` result waits on.
        let waits = self.record.state == TaskState::Checking
            || (self.record.state == TaskState::Waiting && self.record.waits_on(WaitOn::CheckRun));
        // ^ Claude's cache lives 1 hour; Pi's default lives 5 minutes, which no ping keeps.
        if !waits
            || self.stopped
            || self.record.adapter != "claude"
            || self.turn.is_some()
            || self.pings >= KEEP_WARM_PINGS
            || self.answered_ms == 0
            || self.record.agent_session.is_none()
            || self.limit_wait.is_some()
            || self.disk_wait.is_some()
            || self.rotating.is_some()
            || self.reexec
            || self.record.waits_on(WaitOn::Hand)
        {
            return None;
        }
        let config = load_task_config(&self.record.project_path).unwrap_or_default();
        let now = now_unix_ms();
        let cold = now.saturating_sub(self.answered_ms) >= PROMPT_CACHE_MS;
        if config.keep_warm_seconds == 0
            || cold
            || self.context_tokens >= config.rotate_tokens
            || store::limited_until(&self.account(), now).is_some()
        {
            return None;
        }
        Some(self.answered_ms + config.keep_warm_seconds * 1000)
    }

    /// One no-op turn that keeps the prompt cache warm: no step, no result, no checks.
    fn ping(&mut self) {
        if self.ping_due().is_none_or(|due| due > now_unix_ms()) {
            return;
        }
        // ^ Counted before the send: a failed send never loops.
        self.pings += 1;
        match self.send_to_agent(KEEP_WARM_TEXT) {
            Ok(()) => {
                self.trigger = TurnTrigger::Ping;
                self.say(&format!(
                    "ping {} of {KEEP_WARM_PINGS}: keeps the prompt cache warm",
                    self.pings
                ));
            }
            Err(error) => self.say(&format!("cannot ping the agent: {error:#}")),
        }
    }

    /// A ping's answer: logged as `ping`, then the turn that came meanwhile starts.
    fn on_ping(&mut self, turn: TurnResult) {
        self.end_turn(&turn.ended());
        let now = now_unix_ms();
        if turn.usage.context_tokens > 0 {
            self.context_tokens = turn.usage.context_tokens;
        }
        // ^ A limit is no answer, and the ping waits for nothing: Claude's refusal costs
        // nothing, and the next real turn meets the limit and waits as usual.
        if turn.limit.is_none() {
            // ^ The cache is warm again: the idle rotation counts from here.
            self.answered_ms = now;
        }
        self.spend(turn.usage.cost_micro_usd, now);
        self.log(LogEvent::Ping {
            usage: Some(turn.usage),
        });
        self.after_ping_ends();
    }

    /// What came during a ping starts now; a message held for the checks keeps waiting.
    fn after_ping_ends(&mut self) {
        let after = self.after_ping.take();
        if after.is_some() || self.record.state != TaskState::Checking {
            self.deliver_pending(after.unwrap_or(TurnTrigger::Message));
        }
    }

    fn on_agent(&mut self, line: Option<AgentLine>) {
        match line {
            Some(AgentLine::Init(session)) => {
                if self.record.agent_session.as_deref() != Some(&session) {
                    self.record.agent_session = Some(session);
                    self.save();
                }
            }
            Some(AgentLine::Progress { text, said }) => {
                // ^ The agent answers again: the next task in the limit queue may try.
                self.limit_slot = None;
                if let Some(turn) = &mut self.turn {
                    turn.output(&self.dir.path);
                }
                self.say(&text);
                // ^ A ping's one word is no progress of the task.
                if !self.pinging() {
                    self.log(LogEvent::Agent { text, said });
                }
            }
            Some(AgentLine::Result(mut result)) => {
                if result.structured.is_none() {
                    result.structured = self.reported.take();
                }
                self.on_result(*result)
            }
            // ^ Read at the next turn's start (`rotation_due`), never inside a turn: a steer with
            // the handoff request raced the turn's end, so a turn's own result was taken as the
            // notes, or the notes answer as the task's result (2026-11-25).
            Some(AgentLine::Context(tokens)) => self.context_tokens = tokens,
            None => {
                self.agent = None;
                // ^ A handoff turn that never ended leaves no notes: no later result is one.
                self.rotating = None;
                // ^ A ping lost with its process costs the task nothing: the next turn resumes.
                if self.pinging() {
                    self.end_turn("the agent process ended");
                    self.after_ping_ends();
                } else if self.turn.is_some() && !self.stop_requested {
                    self.end_turn("the agent process ended during a turn");
                    self.log(LogEvent::Stopped {
                        reason: "the agent process ended during a turn".into(),
                    });
                    self.set_state(TaskState::Failed);
                }
            }
        }
    }

    fn on_result(&mut self, turn: TurnResult) {
        if turn.answers_nothing() {
            self.log(LogEvent::Agent {
                said: false,
                text: "claude ended its own turn with no result: ignored".into(),
            });
            return;
        }
        if self.pinging() {
            return self.on_ping(turn);
        }
        if let Some(step) = self.record.steps.get(self.record.step as usize) {
            let mut fresh = Vec::new();
            if let Some(ran) = self
                .record
                .skills
                .iter_mut()
                .find(|ran| ran.step == step.name)
            {
                for read in &turn.skills_read {
                    if !ran.read.contains(read) {
                        ran.read.push(read.clone());
                        fresh.push(read.clone());
                    }
                }
            }
            let step = step.name.clone();
            for name in fresh {
                self.skill_use(Use::Read, &name, &step);
            }
        }
        // ^ The review step's picks are known only when it begins: its own skill read at an
        // earlier step counts, one of the work's kind only when read during it.
        self.record.reviewed = self.record.reviewed || self.record.review_proved();
        self.save();
        // ^ A result is the agent answering again, also one that waits for background jobs.
        self.limit_slot = None;
        let Some(turn) = self.wait_for_background(turn) else {
            return;
        };
        self.end_turn(&turn.ended());
        self.answered_ms = now_unix_ms();
        // ^ An error without a model call (a session limit) says nothing of the context.
        if turn.usage.context_tokens > 0 {
            self.context_tokens = turn.usage.context_tokens;
        }
        // ^ A usage limit is no result: no checks, no check retry. The same session
        // continues once it resets. ref: docs/tasks.md "Claude adapter"
        if let Some(limit) = &turn.limit {
            self.limit_attempt += 1;
            let now = now_unix_ms();
            let (until_ms, problem) = agent::record_limit(
                &self.record.adapter,
                &self.model(),
                limit,
                self.limit_attempt,
                now,
            );
            if let Some(message) = problem {
                self.say(&message);
            }
            // ^ The agent has the turn in its history: the resume continues it.
            let mut text = vec![LIMIT_CONTINUE.to_string()];
            text.extend(self.pending.drain(..));
            self.wait_at_home(text.join("\n\n"), until_ms, now);
            return;
        }
        // ^ A failed sign-in: the running process keeps its old credentials, so the turn is
        // sent again to a new one, and the sign-in record on the account decides where.
        if turn.is_error && agent::auth_failed(&turn.text) {
            let now = now_unix_ms();
            let (until_ms, problem) =
                agent::record_sign_in_failed(&self.record.adapter, &self.model(), now);
            if let Some(message) = problem {
                self.say(&message);
            }
            self.stop_agent();
            let mut text = vec![std::mem::take(&mut self.turn_text)];
            text.extend(self.pending.drain(..));
            self.wait_at_home(text.join("\n\n"), until_ms, now);
            return;
        }
        self.limit_attempt = 0;
        self.turn_text.clear();
        self.spend(turn.usage.cost_micro_usd, now_unix_ms());
        if !turn.is_error {
            store::clear_sign_in_failed(&self.account());
        }
        if let Some((waiting, why)) = self.rotating.take() {
            self.log(LogEvent::Agent {
                said: false,
                text: format!("handoff notes: {}", first_line(&turn.text)),
            });
            match why {
                Handoff::Size => self.rotate(waiting, None),
                Handoff::Idle(idle) => self.rotate(waiting, Some(idle)),
            }
            return;
        }
        let structured = turn
            .structured
            .and_then(|value| serde_json::from_value::<WorkerResult>(value).ok());
        // ^ Each such job's notice later starts Claude's own turn: the log counts them.
        // ref: docs/tasks.md "Claude adapter"
        if structured.is_some() && turn.background > 0 {
            self.log(LogEvent::Agent {
                said: false,
                text: format!(
                    "the result came while {} background job(s) run",
                    turn.background
                ),
            });
        }
        // ^ A model turn that left out its result is asked for it once.
        if structured.is_none()
            && !turn.is_error
            && !std::mem::replace(&mut self.result_asked, true)
        {
            self.say("the turn ended without a result: asked for it once");
            self.start_turn(RESULT_RETRY, TurnTrigger::ResultRetry);
            return;
        }
        // ^ The same rule as `wsx task result -`, for a result the turn ended with: the worker
        // corrects it once, else it settles as it is (an orphan its chat hears of).
        if let Some(why) = structured
            .as_ref()
            .and_then(|result| {
                result_refused(result, self.check_run.is_some(), &self.record.working_copy)
            })
            .filter(|_| !std::mem::replace(&mut self.result_asked, true))
        {
            self.say(&format!("the result was refused: {why}"));
            self.start_turn(
                &format!("Your result was refused: {why}. Return your result now."),
                TurnTrigger::ResultRetry,
            );
            return;
        }
        self.result_asked = false;
        self.background_wait = None;
        let mut result = structured.unwrap_or_else(|| WorkerResult {
            status: "failed".into(),
            summary: if turn.text.is_empty() {
                format!("the agent ended with {} and no result", turn.subtype)
            } else {
                turn.text.clone()
            },
            ..WorkerResult::default()
        });
        if turn.is_error && result.status == "done" {
            result.status = "failed".into();
        }
        // ^ A done result that asks the owner something is a blocked one.
        let result = result.normalized();
        let reexec = std::mem::take(&mut self.carried);
        self.log(LogEvent::Result {
            status: result.status.clone(),
            summary: result.summary.clone(),
            usage: Some(turn.usage.clone()),
            denials: turn.denials.clone(),
            step: self
                .record
                .steps
                .get(self.record.step as usize)
                .map(|step| step.name.clone()),
            trigger: Some(self.trigger),
            reexec,
        });
        self.say(&format!(
            "result {}: {}",
            result.status,
            first_line(&result.summary)
        ));
        self.last_denials = turn.denials.clone();
        self.write_result(&result, &[]);
        self.last_result = Some(result.clone());
        // ^ A check-run never holds the result: it settles now, and the run's answer comes after
        // it. One that ended during the turn goes where `answer_to` says; as the next turn it
        // replaces the settle, which could start a step or the checks. ref: docs/tasks.md "Check-run"
        if let Some(run) = &mut self.check_run {
            run.settled = true;
        }
        let Some(mut run) = self.check_run.take_if(|run| run.answer.is_some()) else {
            return self.settle_result();
        };
        self.drop_check_run_mark();
        let answer = run.answer.take().expect("taken for its answer");
        let facts = self.answer_facts(&run, &answer);
        if phase::answer_to(&facts) != AnswerTo::Turn {
            self.settle_result();
        }
        self.apply_answer(&facts, run, answer);
    }

    /// A done result starts the scenarios its change touches, as the worker's own check-run of
    /// them would, in the background: the result settles without them. Once per commit; while
    /// a check-run is pending they start after its answer. ref: docs/tasks.md "Scenarios"
    fn run_touched_scenarios(&mut self) {
        let done = self
            .last_result
            .as_ref()
            .is_some_and(|result| result.status == "done");
        // ^ Only a clean tree keeps the answer: on a dirty one each result would run them again.
        let clean = || {
            copy::clean_tree(&self.record.working_copy)
                .ok()
                .flatten()
                .is_some()
        };
        let commit = head(&self.record.working_copy);
        if !done
            || !self.record.state.is_open()
            || self.stopped
            || self.record.plan
            // ^ A step that is not the last has no checks yet: its scenarios wait for the last.
            || self.steps_remain()
            || self.check_run.is_some()
            || commit.is_none()
            || self.touched_for == commit
            || !clean()
        {
            return;
        }
        self.start_touched_scenarios(commit);
    }

    /// Start, in the background, each scenario the change of HEAD touches. Nobody waits on the call.
    fn start_touched_scenarios(&mut self, commit: Option<String>) {
        let names: Vec<String> = self
            .scenarios_touched("HEAD")
            .into_iter()
            .filter_map(|(name, _, touched)| touched.then_some(name))
            .collect();
        if names.is_empty() {
            return;
        }
        let argv: Vec<String> = ["task", "check-run"]
            .into_iter()
            .map(String::from)
            .chain(names)
            .collect();
        let (reply, answer) = std::sync::mpsc::channel();
        self.check_run(&argv, reply);
        if let Some(run) = &mut self.check_run {
            // ^ Only a run that started counts for its commit: a refused one is tried again.
            self.touched_for = commit;
            run.settled = true;
            let label = run.label.clone();
            self.say(&format!(
                "the scenarios its change touches run in the background: {label}"
            ));
        } else if let Ok(response) = answer.try_recv() {
            // ^ Every one of them already ran on this tree.
            if response.code == 0 {
                self.touched_for = commit;
                return;
            }
            let refusal = response.stderr.trim();
            self.say(refusal);
            // ^ A landed task has no later result to try again at: its chat hears of it.
            if self.record.state == TaskState::Landed {
                let id = self.record.id;
                let owner = self.record.owner_chat().map(str::to_string);
                self.tell_chat(
                    format!("landed-unrun-{id}"),
                    format!("#{id} landed, but its scenarios did not run: {refusal}"),
                    owner,
                    false,
                );
            }
        }
    }

    /// A land leaves the scenarios its change touches out or unrun: a run still out goes on, and
    /// with none for this commit they start now, so a failure reaches the owner's chat
    /// (`landed_run_done`) and not the next deploy. True while a run is out.
    /// ref: docs/tasks.md "Scenarios"
    fn run_landed_scenarios(&mut self) -> bool {
        let commit = head(&self.record.working_copy);
        if self.check_run.is_none()
            && self.record.parent.is_none()
            && commit.is_some()
            && self.touched_for != commit
        {
            self.start_touched_scenarios(commit);
        }
        self.check_run.is_some()
    }

    /// The run that went on past the land ended: a failure is an event in the owner's chat, which
    /// has no turn of the task to reopen; then the task closes.
    fn landed_run_done(&self, label: &str, commit: &str, failed: bool, output: &str) {
        if failed {
            let tail: String = output.trim_end().chars().rev().take(800).collect();
            let tail: String = tail.chars().rev().collect();
            let owner = self.record.owner_chat().map(str::to_string);
            self.tell_chat(
                format!("landed-run-{}-{commit}", self.record.id),
                format!(
                    "#{} landed, but `check-run {label}` failed on {commit}:\n{tail}",
                    self.record.id
                ),
                owner,
                true,
            );
        }
        self.spawn_close();
    }

    /// Each scenario with `paths` as (name, command, whether the change of `head` touches
    /// it); empty when the config or git cannot tell.
    fn scenarios_touched(&self, head: &str) -> Vec<(String, String, bool)> {
        let Ok(config) = load_task_config(&self.record.project_path) else {
            return Vec::new();
        };
        // ^ A landed change is on the default branch: its fork point is HEAD, so the change is
        // read from the revision's base.
        let touched = match self.record.state {
            TaskState::Landed => {
                copy::touched_since(&self.record.working_copy, &self.record.base, head, &config)
            }
            _ => copy::touched_scenarios(
                &self.record.working_copy,
                head,
                &self.record.default_branch,
                &config,
            ),
        }
        .unwrap_or_else(|error| {
            self.say(&format!(
                "cannot tell the scenarios the change touches: {error:#}"
            ));
            BTreeMap::new()
        });
        touched
            .into_iter()
            .filter_map(|(name, touched)| {
                let command = config.scenarios.get(&name)?.command.clone();
                Some((name, command, touched))
            })
            .collect()
    }

    /// What follows the worker's result, held in `last_result`: the block, plan and step
    /// rules, then the checks.
    fn settle_result(&mut self) {
        let Some(result) = self.last_result.clone() else {
            return;
        };
        self.run_touched_scenarios();
        // ^ Claude's own turn (a background task's notice) can answer while the checks of an
        // earlier result run: those checks answer it, never a second run beside them.
        if let Some((_, newer)) = &mut self.gate {
            *newer = true;
        }
        self.keep_look(&result);
        let step = self.record.step as usize;
        let to = phase::settle_to(&phase::Settle {
            status: &result.status,
            plan: self.record.plan,
            more_steps: self.steps_remain(),
            build_waits: self.build_step() == Some(step + 1),
            // ^ The agent's stream is the record of a read skill; a second miss shows in the
            // ready event.
            review_unrun: !self.record.small
                && !self.record.reviewed
                && !self.record.review_asked
                && self.pending.is_empty()
                && !self.review_files().is_empty()
                // ^ No change to the repository: nothing to review.
                && !matches!(self.delivery(&result), Some(Ok(_))),
            checks_out: self.gate.is_some(),
        });
        match to {
            // ^ With no run out, nobody would move it on. ref: docs/tasks.md "Check-run"
            SettleTo::CheckRun => self.wait_on_check_run(),
            SettleTo::Blocked => {
                self.log(LogEvent::Blocked {
                    denials: self.last_denials.clone(),
                });
                self.wait(WaitOn::Owner, question(result.asked()));
                // ^ A worker stopped by a full disk continues once there is space again.
                self.wait_for_disk(DiskWait::Turn(
                    "The disk was full; there is space again. Continue the task where it stopped."
                        .into(),
                ));
            }
            SettleTo::Plan => {
                self.record.plan = false;
                self.wait(WaitOn::Plan, "the worker wrote its plan".into());
            }
            SettleTo::Step | SettleTo::BuildWaits => {
                self.record.step += 1;
                self.save();
                if let (SettleTo::BuildWaits, Some(after)) = (to, &self.record.after) {
                    let reason = format!("planned; its build waits for #{} to land", after.task);
                    return self.wait(WaitOn::Owner, reason);
                }
                let mut text: Vec<String> = self.pending.drain(..).collect();
                text.extend(self.step_text());
                self.start_turn(&text.join("\n\n"), TurnTrigger::Step);
            }
            SettleTo::ReviewSkill => {
                self.record.review_asked = true;
                self.save();
                self.say("review skill did not run: sent back to the worker");
                let files: Vec<String> = self
                    .review_files()
                    .iter()
                    .map(|file| format!("`{}`", file.display()))
                    .collect();
                let text = format!(
                    "The review skill did not run in this task. Read {} with your file read \
                     tool (one is enough) and follow it on your changes now, commit what it \
                     changes, then finish as before.",
                    files.join(" or ")
                );
                self.start_turn(&text, TurnTrigger::ReviewSkill);
            }
            SettleTo::JoinChecks => {
                self.say("the checks of an earlier result still run: they answer this one");
                if self.record.state != TaskState::Checking {
                    self.set_state(TaskState::Checking);
                }
            }
            SettleTo::Checks => self.start_checks(),
        }
    }

    /// A turn without a result that ends while its background jobs run is no missing result:
    /// it waits for Claude's own turn after they end, at most `tasks.checkTimeoutSeconds`
    /// from the first such turn. ref: docs/tasks.md "Claude adapter"
    fn wait_for_background(&mut self, turn: TurnResult) -> Option<TurnResult> {
        if turn.background == 0
            || turn.is_error
            || turn.structured.is_some()
            || self.rotating.is_some()
        {
            return Some(turn);
        }
        let now = Instant::now();
        let bound = Duration::from_secs(self.record.check_timeout_secs);
        let wait = self.background_wait.get_or_insert(BackgroundWait {
            deadline: now + bound,
            turn: None,
        });
        if wait.deadline <= now {
            return Some(turn);
        }
        let text = format!(
            "the turn ended while {} background job(s) run: waiting for their notice",
            turn.background
        );
        wait.turn = Some(turn);
        self.say(&text);
        self.log(LogEvent::Agent { text, said: false });
        None
    }

    /// No notice came in time: the waiting turn ended without its result.
    fn background_timed_out(&mut self) {
        let Some(mut turn) = self
            .background_wait
            .as_mut()
            .and_then(|wait| wait.turn.take())
        else {
            return;
        };
        // ^ Claude's own turn after a result, or an agent that ended: no turn of the host's
        // waits, and the next one gets its own bound.
        if self.turn.is_none() {
            self.background_wait = None;
            return;
        }
        let text = format!(
            "no notice from {} background job(s) in {} s: the turn ended without a result",
            turn.background, self.record.check_timeout_secs
        );
        self.say(&text);
        self.log(LogEvent::Agent { text, said: false });
        turn.background = 0;
        self.on_result(turn);
    }

    /// Whether the next turn goes to a fresh conversation, after the handoff notes: the
    /// context reached `tasks.agent.rotateTokens`, or it is at least half of that and the
    /// agent was idle past `tasks.agent.rotateIdleSeconds` (`Some(Some(reason))`), since the
    /// prompt cache is gone then and a resume writes the whole context again. Never for the
    /// result the last turn left out, nor while a `check-run` waits (its answer goes to this
    /// conversation).
    fn rotation_due(&self, trigger: TurnTrigger) -> Option<Handoff> {
        let config = load_task_config(&self.record.project_path).unwrap_or_default();
        if self.rotating.is_some()
            || self.check_run.is_some()
            || trigger == TurnTrigger::ResultRetry
            || self.record.agent_session.is_none()
        {
            return None;
        }
        if self.context_tokens >= config.rotate_tokens {
            return Some(Handoff::Size);
        }
        let idle_ms = now_unix_ms().saturating_sub(self.answered_ms);
        (config.rotate_idle_seconds > 0
            && self.answered_ms > 0
            && idle_ms > config.rotate_idle_seconds * 1000
            && self.context_tokens >= config.rotate_tokens / 2)
            .then(|| Handoff::Idle(format!("idle {} min", idle_ms / 60_000)))
    }

    /// The message of the turn before a rotation: the worker writes its notes and ends the old
    /// conversation; the waiting turn goes on in a fresh one (`rotate`). Sent as a turn of its
    /// own, never into a running turn. ref: docs/tasks.md "Context rotation"
    fn handoff_request(&self, why: &Handoff) -> String {
        let context = format!("context {}k", self.context_tokens / 1000);
        let (said, why, next) = match why {
            Handoff::Size => (context, "past this task's limit".to_string(), "a fresh one"),
            Handoff::Idle(idle) => (
                format!("{context}, {idle}"),
                "this conversation was idle past this task's limit, so its prompt cache is gone"
                    .to_string(),
                "a fresh one",
            ),
        };
        self.say(&format!(
            "{said}: the worker writes handoff notes, then {next} continues"
        ));
        format!(
            "Your context is {}k tokens, {why}. This conversation ends after \
             this turn and {next} continues the task; your working copy and commits stay. \
             Do no other work now. Write {} for that conversation, at most 12 KB: what \
             the task is doing now, what is done, what remains and the next action, decisions \
             and why, the files and functions that matter, the checks you ran and how they \
             ended, and what you learned that the code does not show. Then return your result: \
             status done and a one-line summary. That result is not checked.",
            self.context_tokens / 1000,
            self.dir.file(ROTATE_NOTES).display()
        )
    }

    /// Remove `rotate-notes.md`: before each handoff request and once a conversation change took
    /// the notes in, so no later change reads them as current. A file left from an earlier
    /// rotation was fed to a fresh conversation and stored in memory again (2026-11-25).
    fn clear_notes(&self) {
        if let Err(error) = std::fs::remove_file(self.dir.file(ROTATE_NOTES)) {
            if error.kind() != std::io::ErrorKind::NotFound {
                self.say(&format!("cannot clear the handoff notes: {error}"));
            }
        }
    }

    /// The handoff notes of a conversation that ends, as an episode of the project's memory.
    /// The worker wrote them for the next conversation: no extra turn. ref: docs/memory.md "Capture"
    fn remember_rotation(&self, notes: &str) {
        let done = Store::project(
            &self.record.project_id,
            &self.record.project,
            &self.record.project_path,
        )
        .and_then(|store| {
            memory_manage::add_episode(
                &store.without_rules(),
                &format!("rotation-{}", self.record.id),
                &format!("task:{}", self.record.id),
                notes,
                &self.dir.file(ROTATE_NOTES),
            )
        });
        if let Err(error) = done {
            self.say(&format!("cannot remember the handoff notes: {error}"));
        }
    }

    /// End the conversation after its handoff notes and start `waiting` in a fresh one,
    /// with the task as asked, what was sent since, the notes and the step (`rotation_prompt`).
    fn rotate(&mut self, waiting: String, reason: Option<String>) {
        let tokens = self.context_tokens;
        if let Some(agent) = self.agent.take() {
            self.stop_requested = true;
            agent.stop();
        }
        self.record.agent_session = None;
        self.context_tokens = 0;
        self.save();
        self.log(LogEvent::Rotated { tokens, reason });
        // ^ Notes too long to inline are read from their file.
        let notes = match self.dir.read_file(ROTATE_NOTES, MAX_ROTATE_NOTES_BYTES) {
            Ok(Some(bytes)) if !bytes.trim_ascii().is_empty() => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                self.remember_rotation(&text);
                // ^ Inlined: the file has done its job. Notes too long to inline stay for the
                // fresh conversation to read; the next request clears them.
                self.clear_notes();
                format!("The earlier conversation's handoff notes:\n{text}")
            }
            Ok(_) => "The earlier conversation wrote no handoff notes.".into(),
            Err(_) => format!(
                "Read the earlier conversation's handoff notes first: {}",
                self.dir.file(ROTATE_NOTES).display()
            ),
        };
        // ^ The step belongs to the turn that ends, not to the record: a message after the
        // result is a free turn, and the record's step stays at the last one.
        let index = self.record.step as usize;
        let step = matches!(self.trigger, TurnTrigger::Step | TurnTrigger::CheckRetry)
            .then(|| self.record.steps.get(index))
            .flatten()
            .map(|step| (index, self.record.steps.len(), step));
        let prompt = self.dir.prompt().ok().flatten();
        let text = rotation_prompt(
            tokens,
            prompt.as_deref(),
            step,
            &waiting,
            self.pending.drain(..).collect(),
            &notes,
        );
        // ^ The picks of the step come again: the new conversation never saw them.
        let text = match step
            .and_then(|(_, _, step)| self.record.skills.iter().find(|ran| ran.step == step.name))
            .and_then(|ran| {
                skills::note(
                    &super::claude::skills_dir(&self.dir.path),
                    &super::claude::project_skills_dir(&self.dir.path),
                    &ran.picked,
                )
            }) {
            Some(note) => format!("{text}\n\n{note}"),
            None => text,
        };
        self.start_turn(&text, TurnTrigger::Rotation);
    }

    /// The host's task context for the first turn: the task's files, the open tasks that
    /// share them and the memory's start block (area briefs, and
    /// rules, the records about the files and the task's words), so the worker needs no turn of its own to
    /// load context. None when it has nothing. ref: docs/tasks.md "Workflow"
    fn task_context(&self) -> Option<String> {
        let mut out = Vec::new();
        if !self.record.files.is_empty() {
            out.push(format!("Files: {}", self.record.files.join(", ")));
        }
        if let Ok(tasks) = view::project_tasks(&self.record.project_id) {
            let records: Vec<&TaskRecord> = tasks
                .iter()
                .filter_map(|(_, record)| record.as_ref().ok())
                .collect();
            for row in view::overlaps(&self.record, &records, true) {
                let Some(other) = records.iter().find(|other| row.id == other.id) else {
                    continue;
                };
                let paths: Vec<&str> = row.paths.iter().flatten().map(String::as_str).collect();
                out.push(format!(
                    "Open task #{} \"{}\" ({}) shares: {}",
                    other.id,
                    other.title.as_deref().unwrap_or(""),
                    other.state.as_str(),
                    paths.join(", ")
                ));
            }
        }
        // ^ The area briefs and the rules that meet the files: one rule, in the core. No fact
        // records: the paid evaluation found they gave no gain. ref: docs/memory.md "Start set"
        let areas = load_project_config(&self.record.project_path).memory_areas;
        if let Ok(store) = Store::project(
            &self.record.project_id,
            &self.record.project,
            &self.record.project_path,
        ) {
            let start = Start {
                files: &self.record.files,
                areas: &areas,
            };
            let block =
                memory_start::block(&store.without_rules(), &start, memory_start::BUDGET_BYTES);
            if !block.is_empty() {
                out.push(block);
            }
        }
        (!out.is_empty()).then(|| format!("Task context from the host:\n{}", out.join("\n")))
    }

    /// The skills wsx picks for step `index`, with the reasons, from the task's files and diff
    /// and the flows of earlier landings; kept in the record and told to the task's log.
    /// None when the owner has no skills or nothing fits. ref: docs/design/skill-routing/README.md
    fn route_step(&mut self, index: usize) -> Option<String> {
        let step = self.record.steps.get(index)?.clone();
        // ^ The first step's text is made before the agent starts, which is when the link to
        // the owner's skills is made: make it now (it is the same link either way).
        let root = super::claude::config_root(&self.record.project_path).ok()?;
        let folder = super::claude::skills_dir(&self.dir.path);
        let _ = super::claude::skills_link(&self.dir.path, root.as_deref());
        let _ = super::claude::project_skills(
            &self.dir.path,
            (
                &self.record.project_id,
                &self.record.project,
                &self.record.project_path,
            ),
        );
        let project_folder = super::claude::project_skills_dir(&self.dir.path);
        let skills = skills::Index::scan(&folder).with_project(&project_folder);
        if skills.is_empty() {
            return None;
        }
        let mut paths = self.record.files.clone();
        if let Ok((diff, _)) =
            copy::changed_paths(&self.record.working_copy, &self.record.base, "HEAD")
        {
            paths.extend(diff);
        }
        let store = Store::project(
            &self.record.project_id,
            &self.record.project,
            &self.record.project_path,
        )
        .ok();
        let stage = skills::Stage::of(&step);
        let kinds = skills::kinds(&paths);
        let flows = skills::flows(store.as_ref(), &kinds, stage);
        let routed = skills::route(&skills, &step, &paths, &flows);
        for notice in &routed.notices {
            self.skills_log(notice.clone());
        }
        let said: Vec<String> = routed
            .picks
            .iter()
            .map(|pick| format!("/{} ({})", pick.skill, pick.why))
            .collect();
        self.skills_log(format!(
            "skills for step {}: {}",
            step.name,
            said.join(", ")
        ));
        let note = skills::note(&folder, &project_folder, &routed.picks);
        for pick in routed.picks.iter().filter(|pick| pick.project) {
            self.skill_use(Use::Pick, &pick.skill, &step.name);
        }
        let read = match self
            .record
            .skills
            .iter()
            .position(|have| have.step == step.name)
        {
            Some(at) => self.record.skills.remove(at).read,
            None => Vec::new(),
        };
        self.record.skills.push(skills::StepSkills {
            step: step.name,
            picked: routed.picks,
            kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
            read,
        });
        self.save();
        note
    }

    /// A line of the task's log about its skills, also on the host's progress.
    fn skills_log(&self, text: String) {
        self.say(&text);
        self.log(LogEvent::Agent { said: false, text });
    }

    /// The store of the project's own skills, as this task's host reads it.
    fn skill_store(&self) -> Option<SkillStore> {
        let settings = crate::cli::load_config()
            .map(|config| config.skills)
            .unwrap_or_default();
        SkillStore::open(
            &self.record.project_id,
            &self.record.project,
            &self.record.project_path,
            settings,
            super::owner_skill_names(),
        )
        .ok()
    }

    /// Count a use of the project's skill `name` at `step`; a name that is no served project
    /// skill (the owner's own) counts nothing. ref: docs/skills.md "Uses"
    fn skill_use(&self, kind: Use, name: &str, step: &str) -> bool {
        self.skill_store().is_some_and(|store| {
            store
                .note_use(now_unix_ms(), kind, name, self.record.id, step)
                .unwrap_or(false)
        })
    }

    /// The project's skills this task read, when it failed or needed revisions: each is counted
    /// as a failed use and the lead is told once, to revise the skill if it is why.
    /// ref: docs/skills.md "Uses"
    fn skills_failed(&self, what: &str) {
        let mut told: Vec<&str> = Vec::new();
        for ran in &self.record.skills {
            for name in ran.read.iter().map(String::as_str) {
                if told.contains(&name) || !self.skill_use(Use::Failed, name, &ran.step) {
                    continue;
                }
                told.push(name);
                self.tell_chat(
                    format!("skill-failed-{}-{name}", self.record.id),
                    format!(
                        "#{} {what} after its worker read the project skill {name}: if the skill \
                         is why, `wsx skill revise {name}` with --source task:{}",
                        self.record.id, self.record.id
                    ),
                    None,
                    false,
                );
            }
        }
    }

    /// Stale what no one used for the owner's `skills.stale_days`, retire the stale, and rebuild
    /// the index; a skill that fails its check is said. ref: docs/skills.md "Lifecycle"
    fn sweep_skills(&self) {
        let Some(store) = self.skill_store() else {
            return;
        };
        match store.sweep(now_unix_ms()) {
            Ok(swept) => {
                for (name, why) in swept.refused {
                    self.say(&format!("project skill {name} is not served: {why}"));
                }
            }
            Err(error) => self.say(&format!("cannot sweep the project's skills: {error}")),
        }
    }

    /// A clean landing's skills, as the flow of its kind of work at each stage: what its worker
    /// read per step. ref: docs/design/skill-routing/README.md "Flow"
    fn remember_flow(&self) {
        if self.record.revision > 1 || self.record.skills.iter().all(|step| step.read.is_empty()) {
            return;
        }
        let Ok(store) = Store::project(
            &self.record.project_id,
            &self.record.project,
            &self.record.project_path,
        ) else {
            return;
        };
        let index = skills::Index::scan(&super::claude::skills_dir(&self.dir.path))
            .with_project(&super::claude::project_skills_dir(&self.dir.path));
        // ^ Under the kinds each step was routed with: the key its flow is read by.
        let mut flows: Vec<(Vec<String>, skills::Stage, Vec<String>)> = Vec::new();
        for ran in &self.record.skills {
            let Some(step) = self.record.steps.iter().find(|step| step.name == ran.step) else {
                continue;
            };
            let stage = skills::Stage::of(step);
            match flows
                .iter_mut()
                .find(|(kinds, have, _)| *kinds == ran.kinds && *have == stage)
            {
                Some((_, _, read)) => read.extend(ran.read.iter().cloned()),
                None => flows.push((ran.kinds.clone(), stage, ran.read.clone())),
            }
        }
        for (kinds, stage, read) in flows {
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            if let Err(error) =
                skills::record_flow(&store, &index, self.record.id, &kinds, stage, &read)
            {
                self.say(&format!(
                    "cannot remember the skills of {}: {error}",
                    stage.as_str()
                ));
            }
        }
    }

    /// The turn text of the current workflow step, when the task has steps.
    fn step_text(&mut self) -> Option<String> {
        let total = self.record.steps.len();
        let index = self.record.step as usize;
        let skills_note = self.route_step(index);
        let step = self.record.steps.get(index)?;
        let end = match index + 1 == total {
            true => {
                "This is the last step: finish the task and return your final result, with \
                 its memo."
            }
            false => {
                "Do only this step. When it is done, return status done with what it found \
                      or did; the next step follows."
            }
        };
        self.say(&format!("step {} of {total}: {}", index + 1, step.name));
        // ^ A job that ends after the result wakes the worker for a turn that answers nothing
        // new. ref: docs/tasks.md "Workflow"
        Some(format!(
            "Step {} of {total}, {}: {}\n{}{end} Before the result, wait for or stop each \
             background job you started.",
            index + 1,
            step.name,
            step.prompt,
            skills_note.map_or_else(String::new, |note| format!("{note}\n")),
        ))
    }

    /// Hold `what` while less than `tasks.minFreeGb` is free: the task shows the reason and
    /// resumes by itself, without spending a check retry. True when it waits.
    /// ref: docs/tasks.md "Checks, revisions and report"
    fn wait_for_disk(&mut self, what: DiskWait) -> bool {
        let Some((free_mb, need)) = self.low_disk() else {
            return false;
        };
        self.disk_wait = Some(match (self.disk_wait.take(), what) {
            (Some(DiskWait::Turn(waiting)), DiskWait::Checks) => DiskWait::Turn(waiting),
            (_, what) => what,
        });
        self.log(LogEvent::DiskWait {
            free_mb,
            min_gb: need.min_mb / 1024,
        });
        let reason = need.reason(free_mb);
        self.say(&format!("waiting for disk space: {reason}"));
        self.wait(WaitOn::Disk, reason);
        true
    }

    /// The turns' queue place for this task, with `tasks.turns` of its project.
    fn turn_want(&self) -> Want {
        let mut want = Want::new(Lane::Turns, self.urgency());
        want.gate = self.settings().turns;
        want
    }

    /// A turn starts only when the Mac has room now (`schedule::decide_turn`, in the order of
    /// `schedule::urgency`); turns that fit start together. It holds a turn slot for its life. A
    /// turn that waits keeps its place in the turn queue and resumes by itself; its text joins
    /// `disk_wait` like a turn held for disk. True when it waits.
    /// ref: docs/design/scheduler.md
    fn wait_for_load(&mut self, what: DiskWait) -> bool {
        // ^ A fixture (`WSX_SCENARIO_SLOTS`) starts its turns at once: its tests read the first wait.
        if self.turn_slot.is_some() || !slot::ruled() {
            return false;
        }
        let want = self.turn_want();
        let ticket = match want.ticket() {
            Ok(ticket) => ticket,
            Err(error) => {
                self.say(&format!("cannot join the turn queue: {error}"));
                return false;
            }
        };
        match slot::admit(&ticket, &want, &self.slot_label(), &mut self.load_since) {
            Ok(taken) => {
                self.turn_slot = Some(taken);
                false
            }
            Err(reason) => {
                self.disk_queue = Some(ticket);
                self.disk_wait = Some(what);
                self.load_poll = Duration::from_secs(want.gate.poll_secs);
                self.say(&format!("waiting in the turn queue: {reason}"));
                self.wait(WaitOn::Load, reason);
                true
            }
        }
    }

    /// "<project> t<id>", how a queue names this task's holder.
    fn slot_label(&self) -> String {
        format!("{} t{}", self.record.project, self.record.id)
    }

    /// Resume once there is space. Tasks resume one at a time, oldest wait first, each
    /// `disk_settle()` after the one before: resumed at once, they would fill the disk again.
    /// ref: docs/tasks.md "Checks, revisions and report"
    fn resume_after_disk(&mut self) {
        if self.low_disk().is_some() {
            return;
        }
        if let Some(queue) = &self.disk_queue {
            let label = self.slot_label();
            let on_load =
                self.record.waiting.as_ref().map(|waiting| waiting.on) == Some(WaitOn::Load);
            let want = self.turn_want();
            let taken = match on_load {
                true => slot::admit(queue, &want, &label, &mut self.load_since),
                false => queue.try_take(&label),
            };
            match taken {
                Ok(taken) if on_load => self.turn_slot = Some(taken),
                Ok(taken) => self.disk_slot = Some((taken, Instant::now())),
                Err(reason) => {
                    // ^ Not again for new CPU figures in a load reason (`schedule::wait_key`).
                    let same = self.record.waiting.as_ref().is_some_and(|w| {
                        schedule::wait_key(&w.reason) == schedule::wait_key(&reason)
                    });
                    if !same {
                        self.say(&reason);
                        let on = self.record.waiting.as_ref().map_or(WaitOn::Disk, |w| w.on);
                        self.wait(on, reason);
                    }
                    return;
                }
            }
        }
        self.disk_queue = None;
        self.load_since = None;
        let Some(what) = self.disk_wait.take() else {
            return;
        };
        match what {
            DiskWait::Turn(text) => self.start_turn(&text, TurnTrigger::Disk),
            DiskWait::Checks => self.start_checks(),
        }
    }

    /// The model this task's turn runs on now (`wsx_core::task::turn_model`): every launch,
    /// limit, sign-in, spend and turn record asks it, none reads `record.model` itself.
    fn model(&self) -> String {
        turn_model(&self.record, &self.settings()).to_string()
    }

    /// The settings of the project, as every turn reads them.
    fn settings(&self) -> wsx_core::model::workspace::TaskConfig {
        load_task_config(&self.record.project_path).unwrap_or_default()
    }

    /// Where the task goes (`agent::next`, the one rule): asked before every turn and at every
    /// look of a wait. ref: docs/tasks.md "Agents"
    fn ask(&self, ask: Ask, now: u64) -> Next {
        agent::next((&self.record.adapter, &self.model()), ask, now)
    }

    /// Stop the agent process; its end is no lost turn.
    fn stop_agent(&mut self) {
        if let Some(agent) = self.agent.take() {
            self.stop_requested = true;
            agent.stop();
        }
    }

    /// Wait at home for the own account until `until_ms` (as the record names it now) with
    /// `text` the turn that continues; the record ends the wait (`resume_after_limit`).
    fn wait_at_home(&mut self, text: String, until_ms: u64, now: u64) {
        // ^ A sign-in's try must run in a new process: the running one keeps its credentials.
        if store::sign_in_failed_until(&self.account(), now).is_some() {
            self.stop_agent();
        }
        self.limit_slot = None;
        self.log(LogEvent::LimitWait { until_ms });
        self.wait_for_limit(text, until_ms);
    }

    /// Hold the turn `text` until the account's limit ends, in the machine's limit queue.
    /// `until_ms` is the record's reset as shown, not what ends the wait: the record does
    /// (`resume_after_limit`).
    fn wait_for_limit(&mut self, text: String, until_ms: u64) {
        let now = now_unix_ms();
        // ^ A wait looks every 10 s, for the account's record ending early.
        self.limit_wait = Some(LimitWait {
            text,
            until_ms,
            next_ms: until_ms.min(now + HOME_POLL_MS),
        });
        let reason = self.limit_reason(until_ms, now);
        self.say(&reason);
        self.wait(WaitOn::Limit, reason);
    }

    /// The reason of the wait now: the failed sign-in's retry, else the window and reset the
    /// limit record names.
    fn limit_reason(&self, until_ms: u64, now: u64) -> String {
        limit::wait_reason(&self.record.adapter, &self.account(), until_ms, now)
    }

    /// The account this task's turns run on.
    fn account(&self) -> String {
        agent::account(&self.record.adapter, &self.model())
    }

    /// A turn with no line from the agent past its record's deadline ends: the agent is stopped and
    /// the turn is its failed result. ref: docs/tasks.md "Agents"
    fn turn_hung(&mut self) {
        let quiet = self
            .turn
            .as_ref()
            .map_or(Duration::ZERO, stall::Turn::quiet);
        let turn = agent::hung_turn(quiet);
        self.say(&turn.text);
        self.stop_agent();
        self.on_result(turn);
    }

    /// Continue after a usage limit or a failed sign-in. The account's record decides: it ends
    /// the wait when it is gone (a probe, or another agent's call, found the account answering)
    /// or past, and it names the reset shown meanwhile. Tasks resume one at a time, oldest wait
    /// first, on their own agent: each holds the limit
    /// slot until its agent answers, so a limit that has not lifted stops only one.
    /// ref: docs/tasks.md "Claude adapter"
    fn resume_after_limit(&mut self) {
        let now = now_unix_ms();
        let Some(wait) = self.limit_wait.as_ref().filter(|wait| wait.next_ms <= now) else {
            return;
        };
        let shown_ms = wait.until_ms;
        if self.record.adapter == "claude" {
            super::claude::probe_account();
        }
        match self.ask(Ask::Look, now) {
            Next::Wait(until_ms) => {
                let wait = self.limit_wait.as_mut().expect("the wait is on");
                wait.until_ms = until_ms;
                wait.next_ms = until_ms.min(now + HOME_POLL_MS);
                if shown_ms != until_ms {
                    let reason = self.limit_reason(until_ms, now);
                    self.say(&reason);
                    self.wait(WaitOn::Limit, reason);
                }
                return;
            }
            Next::Stay => {}
        }
        if let Some(queue) = &self.limit_queue {
            let label = format!("{} t{}", self.record.project, self.record.id);
            match queue.try_take(&label) {
                Ok(taken) => self.limit_slot = Some(taken),
                Err(reason) => {
                    let wait = self.limit_wait.as_mut().expect("the wait is on");
                    wait.next_ms = now + LIMIT_POLL_MS;
                    let reason = format!("usage limit has reset; {reason}");
                    if self.record.waiting.as_ref().map(|w| &w.reason) != Some(&reason) {
                        self.say(&reason);
                        self.wait(WaitOn::Limit, reason);
                    }
                    return;
                }
            }
        }
        self.limit_queue = None;
        if let Some(wait) = self.limit_wait.take() {
            self.say("the account answers again: the agent continues");
            self.start_turn(&wait.text, TurnTrigger::Limit);
        }
    }

    /// The free MiB and what the copy's next turn needs, when less than that is free.
    fn low_disk(&self) -> Option<(u64, build::DiskNeed)> {
        let (min_gb, reclaim_gb) = load_task_config(&self.record.project_path)
            .map_or((5, 15), |settings| {
                (settings.min_free_gb, settings.reclaim_below_gb)
            });
        let need = build::disk_need(&self.record, min_gb);
        let free = || store::free_mb(&self.record.working_copy);
        if free().is_some_and(|free_mb| free_mb < need.total_mb()) {
            // ^ Before a task waits, the idle copies of the project give their build folders back.
            let goal = need.total_mb().max(build::reclaim_below_mb(reclaim_gb));
            build::reclaim(
                &self.record.project_id,
                Some(&self.record.working_copy),
                goal,
                free,
            );
        }
        free()
            .filter(|free_mb| *free_mb < need.total_mb())
            .map(|free_mb| (free_mb, need))
    }

    /// Wait for `on`: nothing runs until it happens. ref: docs/tasks.md "Store"
    fn wait(&mut self, on: WaitOn, reason: String) {
        let queue = match on {
            WaitOn::Disk => Some((&mut self.disk_queue, "disk")),
            WaitOn::Limit => Some((&mut self.limit_queue, "limit")),
            _ => None,
        };
        if let Some((queue @ None, what)) = queue {
            match slot::Ticket::join(&format!("{what}-slot"), what, 1, Priority::Normal) {
                Ok(ticket) => *queue = Some(ticket),
                Err(error) => self.say(&format!("cannot join the {what} queue: {error}")),
            }
        }
        // ^ A host that restarts during a limit wait resumes at the same time.
        let until_ms = match on {
            WaitOn::Limit => self.limit_wait.as_ref().map(|wait| wait.until_ms),
            _ => None,
        };
        let waiting = Waiting {
            on,
            reason,
            until_ms,
        };
        self.move_to(TaskState::Waiting, Some(waiting));
    }

    /// A `waits_on` result: the task waits for its check-run, whose answer is the worker's next
    /// turn; with no run out it is an orphan. ref: docs/tasks.md "Check-run"
    fn wait_on_check_run(&mut self) {
        let reason = self.check_run.as_ref().map(|run| {
            format!(
                "the worker waits on the check-run {} on {}",
                run.label,
                short_commit(&run.commit)
            )
        });
        // ^ A message queued during the turn is the next turn, whose result decides again.
        if !self.pending.is_empty() {
            return self.deliver_pending(TurnTrigger::Message);
        }
        match reason {
            Some(reason) => self.wait(WaitOn::CheckRun, reason),
            None => self.orphan("the worker waits on a check-run, and none is out".into()),
        }
    }

    /// Whether the worker waits on its check-run: its last result is `waits_on` (also while a
    /// turn that started meanwhile, an add's, has not answered), or the record's `check_run`
    /// wait says so after a restart. A stop or the owner's hands end it.
    fn awaits_run(&self) -> bool {
        let waits = self
            .last_result
            .as_ref()
            .is_some_and(|result| result.status == "waits_on")
            || self.record.waits_on(WaitOn::CheckRun);
        waits && self.record.state.is_open() && !self.stopped && !self.record.waits_on(WaitOn::Hand)
    }

    /// No orphan: an open task always has a mover (a turn, a run, a timer, the owner). One that
    /// lost it is logged and waits on the owner; the chat that owns it hears it first
    /// (`status::wakes_its_chat`). ref: docs/tasks.md "Status"
    fn orphan(&mut self, reason: String) {
        self.say(&format!("orphan: {reason}"));
        self.log(LogEvent::Orphan {
            reason: reason.clone(),
        });
        self.wait(WaitOn::Owner, reason);
    }

    /// The no-orphan check of each loop: a wait the host ends (`WaitOn::by_host`) whose mover is
    /// gone. A host that restarted without the run or the held work, or a run dropped, ends here.
    fn check_orphan(&mut self) {
        let Some(on) = self.record.waiting.as_ref().map(|w| w.on) else {
            return;
        };
        if self.turn.is_some() || self.record.state != TaskState::Waiting {
            return;
        }
        let reason = match on {
            WaitOn::CheckRun if self.check_run.is_none() => {
                "the check-run the worker waits on is no longer out".to_string()
            }
            // ^ Either timer moves either wait: a turn a limit wait resumes joins the held disk
            // turn when one waits too, so the record shows `limit` while only `disk_wait` holds it.
            WaitOn::Disk | WaitOn::Load | WaitOn::Limit
                if self.disk_wait.is_none() && self.limit_wait.is_none() =>
            {
                format!(
                    "nothing ends its {} wait: the work it held is gone",
                    on.as_str()
                )
            }
            // ^ Moved, or a person's to end; a check slot's never holds in `waiting` (`TaskRecord::move_to`).
            WaitOn::CheckRun
            | WaitOn::Disk
            | WaitOn::Load
            | WaitOn::Limit
            | WaitOn::CheckSlot
            | WaitOn::Owner
            | WaitOn::Plan
            | WaitOn::Hand
            | WaitOn::LandStopped => return,
        };
        self.orphan(reason);
    }

    /// "ready", "waiting (the owner works on it by hand)" or "checking (queued for ...)".
    fn state_words(&self) -> String {
        match &self.record.waiting {
            Some(waiting) => format!(
                "{} ({})",
                self.record.state.as_str(),
                first_line(&waiting.reason)
            ),
            None => self.record.state.as_str().into(),
        }
    }

    /// Keep a reported result for the turn that ends next; the last one of a turn counts.
    fn reported(&mut self, text: Option<String>) -> broker::Response {
        let Some(text) = text.filter(|_| self.turn.is_some()) else {
            return broker::refused(
                "`wsx task result -` takes the result JSON on stdin during a turn".into(),
            );
        };
        // ^ A `waits_on` with no run out waits on nothing: refused while the worker can still
        // correct it. ref: docs/tasks.md "Check-run"
        let run_out = self.check_run.is_some();
        match serde_json::from_str::<serde_json::Value>(&text).map(|value| {
            let valid = serde_json::from_value::<WorkerResult>(value.clone()).map(|result| {
                match result.status.as_str() {
                    "done" | "blocked" | "failed" | "waits_on" => {
                        result_refused(&result, run_out, &self.record.working_copy)
                            .map_or(Ok(()), Err)
                    }
                    _ => Err("status must be done, blocked, waits_on or failed".to_string()),
                }
            });
            (value, valid)
        }) {
            Ok((value, Ok(Ok(())))) => {
                self.reported = Some(value);
                broker::Response {
                    stdout: "result kept: it counts when this turn ends; end the turn now\n".into(),
                    stderr: String::new(),
                    code: 0,
                }
            }
            Ok((_, Ok(Err(why)))) => broker::refused(why),
            Ok((_, Err(error))) | Err(error) => {
                broker::refused(format!("the result is not valid: {error}"))
            }
        }
    }

    /// `wsx task check-run [<n>...]` from the worker: the declared checks (all, or by number)
    /// run as after a result, in a thread, and answer the worker; no revision is recorded.
    fn check_run(&mut self, argv: &[String], reply: Sender<broker::Response>) {
        let refuse = |message: String| {
            let _ = reply.send(broker::refused(message));
        };
        let numbers: Vec<&String> = match argv {
            [task, sub, args @ ..] if task == "task" && sub == "check-run" => args.iter().collect(),
            _ => return refuse("a worker may run only `wsx task check-run [<n>...]`".into()),
        };
        if self.record.waits_on(WaitOn::Hand) {
            return refuse(format!("{:#}", self.by_hand_refusal()));
        }
        // ^ A late call after the result: the checks of that result run now, in one slot.
        if self.record.state == TaskState::Checking {
            return refuse("the checks after your result run now".into());
        }
        // ^ The host runs every check once, after the last step's result: one before it is a
        // rerun on every commit. A named check (a test that needs a PTY) and a scenario stay.
        // ref: docs/design/check-first.md "Why workers ran full check-runs"
        if numbers.is_empty() && self.steps_remain() {
            return refuse(
                "the host runs all the checks once, after your last step's result: until then \
                 iterate with the profile's quick check and `wsx task scoped`; name a check or a \
                 scenario (`wsx task check-run 4`) for what only the host can run"
                    .into(),
            );
        }
        self.follow_checks();
        let (picked, label) = match self.pick_checks(&numbers) {
            Ok(picked) => picked,
            Err(message) => return refuse(message),
        };
        let indexes: Vec<usize> = picked.iter().map(|(index, _)| *index).collect();
        let commit = head(&self.record.working_copy).unwrap_or_default();
        let Some(reply) = self.join_check_run(argv, (&indexes, &commit), reply) else {
            return;
        };
        self.start_check_run(picked, (label, indexes, commit), reply);
    }

    /// The checks a `check-run` names, as (index, command), and the label of the run. A
    /// scenario's number or name comes after the checks; a scenario runs only when named.
    /// Refuses with the reason for the worker.
    fn pick_checks(&self, numbers: &[&String]) -> Result<(Vec<(usize, String)>, String), String> {
        // ^ The scenarios come after the checks, numbered on from them, and run only when
        // named: like the checks, they are the main checkout's, never the worker's.
        let scenarios = load_task_config(&self.record.project_path)
            .map(|settings| settings.scenarios)
            .unwrap_or_default();
        let mut runnable = self.record.checks.clone();
        runnable.extend(scenarios.values().map(|scenario| scenario.command.clone()));
        let checks = self.record.checks.len();
        let picked: Result<Vec<(usize, String)>, String> = match numbers {
            [] => Ok(runnable.iter().take(checks).cloned().enumerate().collect()),
            numbers => numbers
                .iter()
                .map(|word| {
                    word.parse::<usize>()
                        .ok()
                        .filter(|n| (1..=runnable.len()).contains(n))
                        .map(|n| n - 1)
                        .or_else(|| {
                            scenarios
                                .keys()
                                .position(|name| name == *word)
                                .map(|at| checks + at)
                        })
                        .map(|index| (index, runnable[index].clone()))
                        .ok_or_else(|| {
                            let names: Vec<&str> = scenarios.keys().map(String::as_str).collect();
                            format!(
                                "{word} is not a check number 1..={} or a scenario ({})",
                                runnable.len(),
                                if names.is_empty() {
                                    "none".into()
                                } else {
                                    names.join(", ")
                                }
                            )
                        })
                })
                .collect(),
        };
        let picked = picked?;
        if picked.is_empty() {
            return Err("the project declares no checks".into());
        }
        let checks = self.record.checks.len();
        let label = picked
            .iter()
            .map(|(index, _)| match index.checked_sub(checks) {
                Some(at) => scenarios.keys().nth(at).cloned().unwrap_or_default(),
                None => (index + 1).to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        Ok((picked, label))
    }

    /// A `check-run` while one is pending in this working copy: the same checks on the same
    /// commit join it, other checks wait, and a newer commit's run starts when the pending one
    /// ends. Gives the reply back when none is pending.
    fn join_check_run(
        &mut self,
        argv: &[String],
        (indexes, commit): (&[usize], &str),
        reply: Sender<broker::Response>,
    ) -> Option<Sender<broker::Response>> {
        let refuse = |message: String| {
            let _ = reply.send(broker::refused(message));
        };
        // ^ A run that ended with its answer held for the result is pending no more: another
        // call starts anew, and the held answer joins the next turn.
        let other = |run: &CheckRun| run.commit != commit || run.indexes != indexes;
        if let Some(run) = self
            .check_run
            .take_if(|run| run.answer.is_some() && other(run))
        {
            self.notices.extend(run.answer.map(|answer| answer.text));
            self.drop_check_run_mark();
            return Some(reply);
        }
        if let Some(run) = self.check_run.as_ref().filter(|run| run.commit != commit) {
            let _ = reply.send(broker::Response {
                stdout: format!(
                    "queued behind your check-run on commit {}: {CHECK_RUN_QUEUED}",
                    short_commit(&run.commit)
                ),
                stderr: String::new(),
                code: 0,
            });
            self.say("check-run: on a newer commit, it starts when the pending run ends");
            self.check_run_next = Some(argv.to_vec());
            return None;
        }
        if let Some(run) = &mut self.check_run {
            // ^ A queued run answers only after the result, also when it already ended.
            if run.queued && run.indexes == indexes {
                let _ = reply.send(queued_response());
                return None;
            }
            if run.indexes != indexes {
                let numbers: Vec<String> =
                    run.indexes.iter().map(|i| (i + 1).to_string()).collect();
                refuse(format!(
                    "a check-run of checks {} still runs; run it again to wait for its answer",
                    numbers.join(" ")
                ));
                return None;
            }
            // ^ The call gets the answer itself: no background turn repeats it.
            run.settled = false;
            run.replies.push(reply);
            self.say("check-run: joined the run of the same checks");
            return None;
        }
        Some(reply)
    }

    /// Run the picked checks in a thread and answer the worker (or `queued`, when the run waits
    /// for a slot); no revision is recorded. `label` names the run in the replies that wait for it.
    fn start_check_run(
        &mut self,
        picked: Vec<(usize, String)>,
        (label, indexes, commit): (String, Vec<usize>, String),
        reply: Sender<broker::Response>,
    ) {
        let checks = self.record.checks.len();
        let working_copy = self.record.working_copy.clone();
        let (tree, stored, to_run) = self.kept_checks(&picked);
        if to_run.is_empty() {
            self.say("check-run: every check already ran on this tree");
            let _ = reply.send(check_run_response(&picked, &stored, &BTreeMap::new()));
            return;
        }
        build::warm(&self.record.project_path, &working_copy);
        if let Some((free_mb, need)) = self.low_disk() {
            let _ = reply.send(broker::refused(format!(
                "not run, disk space is low: {}",
                need.reason(free_mb)
            )));
            return;
        }
        let limit = Duration::from_secs(self.record.check_timeout_secs) * to_run.len() as u32;
        let mark = CheckRunMark {
            picked: picked.clone(),
            label: label.clone(),
            commit: commit.clone(),
        };
        if let Err(error) = serde_json::to_vec(&mark)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| self.dir.write_file(CHECK_RUN_FILE, &bytes))
        {
            self.say(&format!("check-run: cannot keep the run's mark: {error:#}"));
        }
        self.check_run = Some(CheckRun {
            indexes,
            replies: vec![reply],
            settled: false,
            queued: false,
            answer: None,
            label,
            limit,
            deadline_ms: None,
            commit,
        });
        // ^ A run of checks that only format or compile is light: it takes no slot. One that
        // names a scenario takes the scenarios lane, else the checks lane.
        let want =
            (!to_run.iter().all(|(_, command)| light(command))).then(|| self.want(&to_run, checks));
        // ^ A run without a slot starts now; one with a slot when it takes it (`check_slot`).
        if want.is_none() {
            self.start_check_run_clock();
        }
        let events = self.events.clone();
        let kept = (tree, stored, to_run.clone());
        self.spawn_checks(want, "check-run", to_run, move |results| {
            let _ = events.send(check_run_event(&picked, kept, &working_copy, results));
        });
    }

    /// How urgent this task's next heavy run is (`schedule::urgency`).
    fn urgency(&self) -> Priority {
        let records: Vec<_> = wsx_core::task::view::project_tasks(&self.record.project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, record)| record.ok())
            .collect();
        schedule::urgency(&self.record, &status::waiters(&records, self.record.id))
    }

    /// The place of a worker's run in its lane: a scenario's in the scenarios lane, by the task's
    /// urgency; plain checks in the checks lane.
    fn want(&self, to_run: &[(usize, String)], checks: usize) -> Want {
        if !to_run.iter().any(|(index, _)| *index >= checks) {
            return Want::new(Lane::Checks, Priority::Normal);
        }
        let mut want = Want::new(Lane::Scenarios, self.urgency());
        want.min_free_mb = load_task_config(&self.record.project_path)
            .map_or(0, |settings| settings.min_free_gb * 1024);
        want
    }

    /// A check that ran on this clean tree with the same command gives the same answer: the
    /// clean tree, those kept results (`stored: true`, no wait) and the checks left to run.
    fn kept_checks(&self, checks: &[(usize, String)]) -> KeptChecks {
        let tree = copy::clean_tree(&self.record.working_copy).ok().flatten();
        let kept = match (&tree, &self.stored_checks) {
            (Some(tree), Some((on, results))) if tree == on => checks
                .iter()
                .filter_map(|(index, command)| {
                    let check = results
                        .get(index)
                        .filter(|check| check.command == *command)?;
                    let check = CheckResult {
                        queued_ms: 0,
                        stored: true,
                        ..check.clone()
                    };
                    Some((*index, check))
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        let to_run = checks
            .iter()
            .filter(|(index, _)| !kept.contains_key(index))
            .cloned()
            .collect();
        (tree, kept, to_run)
    }

    /// Take `tasks.checks` and their timeout from the main checkout's config as it is now:
    /// the gate a task lands through is the default branch's, also for a task started
    /// before it changed. A config that does not load keeps the record's.
    /// ref: docs/tasks.md "Checks, revisions and report"
    fn follow_checks(&mut self) {
        let Ok(settings) = load_task_config(&self.record.project_path) else {
            return;
        };
        if settings.checks == self.record.checks
            && settings.check_timeout_secs == self.record.check_timeout_secs
        {
            return;
        }
        self.say(&format!(
            "the project's checks changed: {}",
            settings.checks.join(" | ")
        ));
        self.record.checks = settings.checks;
        self.record.check_timeout_secs = settings.check_timeout_secs;
        self.save();
    }

    fn start_checks(&mut self) {
        if self.record.waits_on(WaitOn::Hand) {
            return;
        }
        if self.wait_for_disk(DiskWait::Checks) {
            return;
        }
        self.follow_checks();
        self.set_state(TaskState::Checking);
        self.checks_epoch += 1;
        let epoch = self.checks_epoch;
        self.gate = Some((head(&self.record.working_copy), false));
        let priority = match self.after_rebase {
            Some(AfterRebase::Land) => Priority::Land,
            _ => Priority::Normal,
        };
        let events = self.events.clone();
        // ^ The worker learns of a picture in its commits here, before a land refuses it.
        if let Ok(Some(refusal)) = self.leak_refusal() {
            self.say("the commits add copies of look pictures: the checks fail");
            let failed = CheckResult {
                command: "no copies of look pictures in the commits".to_string(),
                exit: Some(1),
                timed_out: false,
                output: refusal,
                ms: 0,
                queued_ms: 0,
                stored: false,
            };
            let _ = events.send(Event::ChecksDone(epoch, vec![failed]));
            return;
        }
        // ^ A delivery leaves the repository as it was: a check would prove nothing of it, and
        // its failure would send the worker back to commit something.
        let delivers = self.after_rebase.is_none()
            && matches!(self.delivery(&self.current_result()), Some(Ok(_)));
        let checks: Vec<(usize, String)> = match delivers {
            true => Vec::new(),
            false => self.record.checks.iter().cloned().enumerate().collect(),
        };
        // ^ #137 ran fmt, build and nextest twice on one tree.
        let (_, mut stored, to_run) = self.kept_checks(&checks);
        if to_run.is_empty() {
            self.say(match delivers {
                true => "no change to the repository: no check runs on its artifacts",
                false => "every check already ran on this tree",
            });
            let _ = events.send(Event::ChecksDone(epoch, stored.into_values().collect()));
            return;
        }
        build::warm(&self.record.project_path, &self.record.working_copy);
        let indexes: Vec<usize> = to_run.iter().map(|(index, _)| *index).collect();
        self.spawn_checks(
            Some(Want::new(Lane::Checks, priority)),
            "check",
            to_run,
            move |results| {
                stored.extend(indexes.into_iter().zip(results));
                let _ = events.send(Event::ChecksDone(epoch, stored.into_values().collect()));
            },
        );
    }

    /// Run `checks` in a thread, holding a machine check slot when it `want`s one;
    /// each check's timeout counts from the slot. The checks of a run in the scenarios lane
    /// run at once (a scenario starts its own parts); others run one after another. Check `n`'s
    /// whole output goes to `<kind>-<n>.log` in the task folder. ref: docs/tasks.md "Checks, revisions and report"
    fn spawn_checks(
        &self,
        want: Option<Want>,
        kind: &str,
        checks: Vec<(usize, String)>,
        done: impl FnOnce(Vec<CheckResult>) + Send + 'static,
    ) {
        let timeout = Duration::from_secs(self.record.check_timeout_secs);
        let working_copy = self.record.working_copy.clone();
        let env = self.record.env.clone();
        let born = std::time::UNIX_EPOCH + Duration::from_millis(self.record.created_unix_ms);
        let events = self.events.clone();
        let label = format!("{} t{}", self.record.project, self.record.id);
        let owner = wsx_core::stale::task_owner(&self.record.project_id, self.record.id);
        let checks = checks
            .into_iter()
            .map(|(index, command)| (command, self.dir.file(&format!("{kind}-{}.log", index + 1))))
            .collect::<Vec<_>>();
        let of_run = kind == "check-run";
        let together = want
            .as_ref()
            .is_some_and(|want| matches!(want.lane, Lane::Scenarios));
        std::thread::spawn(move || {
            let queued = std::time::Instant::now();
            let held = want.and_then(|want| {
                let taken = slot::take(&want, &label, |reason| {
                    let _ = events.send(Event::CheckQueued(reason, of_run));
                });
                let error = taken.as_ref().err().map(ToString::to_string);
                let _ = events.send(Event::CheckSlot(error, of_run));
                taken.ok()
            });
            // ^ The wait is the run's: each of its results carries it.
            let queued_ms = queued.elapsed().as_millis() as u64;
            let run = |(command, log): &(String, PathBuf)| {
                let mark = run_mark(&owner);
                let ran = run_check(&working_copy, command, &env, &mark, timeout, log);
                CheckResult { queued_ms, ..ran }
            };
            let results: Vec<CheckResult> = match together {
                true => std::thread::scope(|scope| {
                    let started: Vec<_> = checks
                        .iter()
                        .map(|check| scope.spawn(move || run(check)))
                        .collect();
                    started
                        .into_iter()
                        .map(|check: std::thread::ScopedJoinHandle<CheckResult>| {
                            check
                                .join()
                                .unwrap_or_else(|e| std::panic::resume_unwind(e))
                        })
                        .collect()
                }),
                false => checks.iter().map(run).collect(),
            };
            drop(held);
            build::prune(&working_copy, born);
            done(results);
        });
    }

    /// The facts `phase::answer_to` decides a check-run's answer on.
    fn answer_facts(&self, run: &CheckRun, answer: &CheckAnswer) -> phase::Answer {
        phase::Answer {
            settled: run.settled,
            queued: run.queued,
            fails: answer.fails,
            current: self.record.state.is_open()
                && head(&self.record.working_copy).is_some_and(|head| head == run.commit),
            stopped: self.stopped,
            awaits_run: self.awaits_run(),
            worker_turn: self.turn.is_some() && !self.pinging(),
        }
    }

    /// Runs where a check-run's answer goes (`phase::answer_to`). ref: docs/tasks.md "Check-run"
    fn apply_answer(&mut self, facts: &phase::Answer, run: CheckRun, answer: CheckAnswer) {
        let on = short_commit(&run.commit).to_string();
        match phase::answer_to(facts) {
            AnswerTo::Caller => {}
            AnswerTo::Notice => {
                self.say("check-run ended while stopped: its answer joins the next turn");
                self.notices.push(answer.text);
            }
            AnswerTo::Hold => {
                self.say("check-run ended: its answer waits for the turn's result");
                // ^ Queued: a repeat call gets `queued`, never the held answer.
                self.check_run = Some(CheckRun {
                    answer: Some(answer),
                    queued: true,
                    ..run
                });
            }
            AnswerTo::Turn => {
                self.say(&format!(
                    "check-run on {on}: its answer is the worker's next turn"
                ));
                self.pending.push_back(answer.text);
                // ^ The checks of a result run now: it is the turn after them, never after a ping.
                if self.record.state == TaskState::Checking {
                } else if self.turn.is_none() {
                    self.deliver_pending(TurnTrigger::CheckRun);
                } else if self.pinging() {
                    self.after_ping.get_or_insert(TurnTrigger::CheckRun);
                }
            }
            AnswerTo::Proof => {
                let done = self
                    .last_result
                    .as_mut()
                    .filter(|result| facts.current && result.status == "done");
                if let (Some(proof), Some(result)) = (answer.proof, done) {
                    result.evidence.push(proof);
                    let kept = result.clone();
                    self.write_result(&kept, &[]);
                }
                self.say(&format!(
                    "check-run on {on} ended with no failure of the task's own"
                ));
                // ^ The scenarios its change touches waited for this run: they start now.
                self.run_touched_scenarios();
            }
            AnswerTo::Drop => self.say(&format!(
                "check-run on {on} failed, but the task moved on: no turn for it"
            )),
        }
    }

    /// Checks wait for the slot. The checks after a result show it on the record; a check-run's
    /// wait is only logged, since a run never holds the task, and its calls get `queued` at once.
    /// ref: docs/tasks.md "Check-run"
    fn check_queued(&mut self, reason: String, run: bool) {
        if run {
            if let Some(run) = &mut self.check_run {
                run.queued = true;
                for reply in run.replies.drain(..) {
                    let _ = reply.send(queued_response());
                }
            }
            self.log(LogEvent::CheckQueued {
                reason: reason.clone(),
            });
            return self.say(&format!("check-run: {reason}"));
        }
        if self.record.state == TaskState::Waiting {
            return;
        }
        if !self.record.waits_on(WaitOn::CheckSlot) {
            self.log(LogEvent::CheckQueued {
                reason: reason.clone(),
            });
        }
        self.say(&reason);
        let waiting = Waiting {
            on: WaitOn::CheckSlot,
            reason,
            until_ms: None,
        };
        self.move_to(self.record.state, Some(waiting));
    }

    fn check_slot(&mut self, error: Option<String>, run: bool) {
        if let Some(error) = error {
            self.say(&format!(
                "no check slot, so the checks run unqueued: {error}"
            ));
        }
        if run {
            return self.start_check_run_clock();
        }
        if self.record.waits_on(WaitOn::CheckSlot) {
            self.say("took the check slot");
            self.move_to(self.record.state, None);
        }
    }

    /// The worker's check-run starts now: its time limit counts from here, as its checks'.
    fn start_check_run_clock(&mut self) {
        if let Some(run) = self
            .check_run
            .as_mut()
            .filter(|run| run.deadline_ms.is_none())
        {
            run.deadline_ms = Some(now_unix_ms() + run.limit.as_millis() as u64);
        }
    }

    /// Results that decide nothing now: a result that came during the checks (a block keeps its
    /// wait, a turn that runs gives the next result, a new commit runs the checks once more) or
    /// a full disk, which is not the worker's failure. They are logged; true when they are.
    fn checks_deferred(&mut self, results: &[CheckResult]) -> bool {
        // ref: docs/tasks.md "Checks, revisions and report"
        if let Some((commit, true)) = self.gate.take() {
            let blocked = self
                .last_result
                .as_ref()
                .is_some_and(|r| matches!(r.status.as_str(), "blocked" | "waits_on"));
            if blocked || self.turn.is_some() {
                self.log(LogEvent::Checks {
                    results: results.to_vec(),
                });
                return true;
            }
            if commit.is_none() || commit != head(&self.record.working_copy) {
                self.say("a newer result is on another commit: the checks run again");
                self.start_checks();
                return true;
            }
        }
        // ^ A full disk is not the worker's failure: the checks run again once there is space.
        if results.iter().any(|check| check.output.contains(NO_SPACE)) {
            self.log(LogEvent::Checks {
                results: results.to_vec(),
            });
            self.wait_for_disk(DiskWait::Checks);
            if self.disk_wait.is_none() {
                self.disk_wait = Some(DiskWait::Checks);
                self.wait(WaitOn::Disk, "a check ran out of disk space".into());
            }
            return true;
        }
        false
    }

    /// The revision the checks produced is recorded: the result and report are written, then the
    /// task is ready, sent back to the worker (a failed check, bounded), landed again (a
    /// conflict it resolved) or continues the landing or push that waited for them.
    fn checked_revision(
        &mut self,
        (revision, commit): (u32, &str),
        (result, results): (&WorkerResult, &[CheckResult]),
        (passed, relands): (bool, bool),
    ) {
        let state = if passed {
            TaskState::Ready
        } else {
            TaskState::Failed
        };
        let after_rebase = self.after_rebase.take();
        // ^ Readers act on the state: the result and report must be complete before it.
        self.write_result(result, results);
        self.write_report();
        self.say(&format!("revision r{revision} at {commit:.12}"));
        if state == TaskState::Ready && after_rebase.is_none() {
            match self.delivery(result) {
                // ^ From checking straight to landed, as a landing goes.
                Some(Ok(artifacts)) => return self.settle_landed(commit, false, artifacts),
                Some(Err(reason)) => {
                    self.say(&format!("its artifacts do not end the task: {reason}"));
                    self.log(LogEvent::Undelivered { reason });
                }
                None => {}
            }
        }
        // ^ A landing goes from checking straight to landed, or to ready with
        // land_stopped: readers never see a ready task that is still landing.
        let failed: Vec<&CheckResult> = results
            .iter()
            .filter(|check| check.exit != Some(0))
            .collect();
        match after_rebase {
            // ^ A worker that says done but fails a check gets the failure back,
            // bounded, before the task fails. ref: docs/tasks.md "Checks, revisions and report"
            None if state == TaskState::Failed
                && result.status == "done"
                && !failed.is_empty()
                && self.pending.is_empty()
                && self.check_retries < MAX_CHECK_RETRIES =>
            {
                self.check_retries += 1;
                let attempt = self.check_retries;
                self.log(LogEvent::CheckRetry {
                    revision,
                    attempt,
                    commands: failed.iter().map(|check| check.command.clone()).collect(),
                });
                self.say(&format!(
                    "checks failed on r{revision}: sent back to the worker ({attempt} of {MAX_CHECK_RETRIES})"
                ));
                let text = check_retry_request(&failed, attempt);
                self.start_turn(&text, TurnTrigger::CheckRetry);
            }
            // ^ A ready task goes to its review job (`start_review`); one that resolved
            // the conflict of a landing lands again at once when the project lands
            // by itself and has checks to prove it, from checking to landed without
            // a stop at ready. A message that waits for the worker comes first: its
            // answer is a new revision. ref: docs/tasks.md "Landing"
            None if state == TaskState::Ready
                && relands
                && !results.is_empty()
                && self.record.hold.is_none()
                && self.record.after.is_none()
                && self.pending.is_empty()
                && self.auto_land() =>
            {
                let landed = self.land(true);
                self.finish_landing(landed, state);
            }
            None => self.set_state(state),
            // ^ An add is new work from its sender: a task with one waiting does not land by
            // itself. It goes to the worker next (`deliver_pending`) and takes the usual way
            // to ready, review and land again. ref: docs/tasks.md "Landing"
            Some(AfterRebase::Land) if !self.pending.is_empty() => self.set_state(state),
            Some(AfterRebase::Land) => {
                let finished = if state == TaskState::Ready {
                    self.land_on_tip()
                } else {
                    Err(anyhow::anyhow!("checks failed on the rebased revision"))
                };
                self.finish_landing(finished, state);
            }
        }
        self.give_back_build();
    }

    /// The last check passed: the copy's build output goes (`profile::outputs`), and the seed of
    /// new copies is made from it first, which land used to make. Nothing builds in the copy
    /// until a turn, a check-run or checks start it again (`build::warm`). It waits for what
    /// still builds there: a turn, a message that starts one, a run of scenarios, whose end
    /// comes back here. ref: docs/tasks.md "Build output"
    fn give_back_build(&mut self) {
        if self.record.state != TaskState::Ready
            || self.turn.is_some()
            || !self.pending.is_empty()
            || self.check_run.is_some()
        {
            return;
        }
        let copy = self.record.working_copy.clone();
        let folders: Vec<String> = profile::outputs(&copy, &self.settings().profiles)
            .into_iter()
            .filter(|folder| std::fs::symlink_metadata(copy.join(folder)).is_ok())
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        if folders.is_empty() {
            return;
        }
        if let Err(error) = copy::seed(&self.record.project_path, &copy) {
            self.say(&format!("{error:#}"));
        }
        let mut removed = Vec::new();
        for folder in folders {
            match wsx_core::fs_util::remove_tree(&copy.join(&folder)) {
                Ok(()) => removed.push(folder),
                Err(error) => {
                    self.say(&format!("cannot remove its build output {folder}: {error}"))
                }
            }
        }
        if !removed.is_empty() {
            self.log(LogEvent::BuildRemoved { folders: removed });
        }
    }

    /// Whether a done result ends the task as delivered: it declares artifacts and the task
    /// changed nothing in the repository. None: the result goes the usual way (no artifacts,
    /// commits to land, or something that keeps the task open: a hold, a wait, a queued
    /// message, an open child). `Err`: why the declared artifacts
    /// do not end it. ref: docs/tasks.md "Artifacts"
    fn delivery(&self, result: &WorkerResult) -> Option<Result<Vec<String>, String>> {
        let record = &self.record;
        if result.status != "done"
            || result.artifacts.is_empty()
            || record.hold.is_some()
            || record.after.is_some()
            || !self.pending.is_empty()
            || view::refuse_open_children(&record.project_id, record.id, "end").is_err()
        {
            return None;
        }
        let copy = &record.working_copy;
        let judged = || -> Result<bool> {
            let target = &record.default_branch;
            // ^ HEAD too: a commit on a detached HEAD goes with the copy as well.
            if copy::commits_after(copy, Some(target), "HEAD")? > 0
                || copy::unlanded_commits(&record.project_path, &record.branch, target)? > 0
            {
                return Ok(false);
            }
            // ^ A picture of the look may sit in the copy: it is kept with the task.
            let captures: Vec<&Path> = result
                .look
                .pictures
                .iter()
                .map(|path| {
                    Path::new(path)
                        .strip_prefix(copy)
                        .unwrap_or(Path::new(path))
                })
                .collect();
            let changed: Vec<String> = copy::uncommitted(copy)?
                .into_iter()
                .filter(|path| !captures.contains(&Path::new(path)))
                .collect();
            if !changed.is_empty() {
                bail!(
                    "the working copy has uncommitted changes: {}",
                    changed.join(", ")
                );
            }
            let inside = copy.canonicalize()?;
            let checkout = record.project_path.canonicalize()?;
            for path in &result.artifacts {
                if !Path::new(path).is_absolute() {
                    bail!("{path} is not an absolute path");
                }
                let real = Path::new(path)
                    .canonicalize()
                    .with_context(|| format!("cannot find {path}"))?;
                if real.starts_with(&inside) {
                    bail!("{path} is in the working copy, which goes with the task");
                }
                if real.starts_with(&checkout) {
                    bail!("{path} is in the repository's checkout, where a change is committed");
                }
            }
            Ok(true)
        };
        match judged() {
            Ok(true) => Some(Ok(result.artifacts.clone())),
            Ok(false) => None,
            Err(error) => Some(Err(format!("{error:#}"))),
        }
    }

    /// Start the review job of a ready revision when it is due (`status::under_review`: the
    /// project lands by itself, checks prove the task, nothing holds it, no review of this
    /// revision ended) and no message waits for the worker. A fresh agent of the project's
    /// lead reads what the task was asked and its diff and answers `land` or `changes`.
    /// After `MAX_REVIEW_ROUNDS` rounds of changes the owner decides. ref: docs/tasks.md "Review"
    fn start_review(&mut self) {
        if self.review.is_some()
            || !self.pending.is_empty()
            || !status::under_review(&self.dir, &self.record, self.auto_land())
        {
            return;
        }
        let revision = self.record.revision;
        // ^ The rounds of changes since the last prompt, add or steer: a person's word starts
        // a new chain of rounds.
        let mut earlier: Vec<Vec<String>> = Vec::new();
        for entry in self.dir.read_log().unwrap_or_default() {
            match entry.event {
                LogEvent::Message { .. } => earlier.clear(),
                LogEvent::Review {
                    verdict: ReviewVerdict::Changes,
                    findings,
                    ..
                } => earlier.push(findings),
                _ => {}
            }
        }
        let round = earlier.len() as u32 + 1;
        if round > MAX_REVIEW_ROUNDS {
            let why = format!(
                "the review asked for changes {} times; you decide",
                earlier.len()
            );
            return self.no_verdict(revision, round, why);
        }
        let started = (|| -> Result<ReviewJob> {
            let material = super::cmd::work::ReviewMaterial::read(&self.dir)?.text();
            let folder = self.dir.path.join("review");
            std::fs::create_dir_all(&folder)?;
            let (adapter, launch) = Launch::reviewer(&self.record, &folder)?;
            let label = format!("{adapter}/{}", launch.model);
            self.reviews += 1;
            let generation = self.reviews;
            let mut agent = Agent::spawn(
                &adapter,
                &launch,
                &new_session_id()?,
                false,
                0,
                self.events.clone(),
                move |line| Event::Review(generation, line),
            )?;
            let mut prompt = format!("Review round {round} of {MAX_REVIEW_ROUNDS}.\n\n");
            if let Some(last) = earlier.last() {
                prompt += &format!(
                    "Your findings of the round before, which the worker answered with this revision:\n- {}\n\n",
                    last.join("\n- ")
                );
            }
            if let Some(report) = report::compose(&self.dir, &self.record) {
                prompt += &format!("== report ==\n{}\n\n", report.trim_end());
            }
            prompt += &material;
            agent.send(prompt.trim_end())?;
            Ok(ReviewJob {
                generation,
                agent,
                revision,
                round,
                label,
                started: Instant::now(),
            })
        })();
        match started {
            Ok(job) => {
                self.say(&format!(
                    "review round {round} of r{revision} on {}",
                    job.label
                ));
                self.review = Some(job);
            }
            Err(error) => self.no_verdict(
                revision,
                round,
                format!("the review could not start: {error:#}"),
            ),
        }
    }

    /// A review of `revision` that ended before any agent answered: the owner decides.
    fn no_verdict(&mut self, revision: u32, round: u32, why: String) {
        self.log(LogEvent::Review {
            revision,
            round,
            verdict: ReviewVerdict::None,
            findings: vec![why],
            agent: String::new(),
            usage: None,
        });
        self.save();
    }

    /// A line of the review job: its result ends the review; a process that ended without
    /// one ends it with no verdict.
    fn on_review(&mut self, generation: u64, line: Option<AgentLine>) {
        if self.review.as_ref().map(|job| job.generation) != Some(generation) {
            return;
        }
        match line {
            Some(AgentLine::Result(result)) => {
                if result.limit.is_some() {
                    return self.finish_review(
                        None,
                        "the reviewer's agent is at its usage limit",
                        None,
                    );
                }
                let answer = (!result.is_error)
                    .then(|| wsx_core::task::parse_review(result.structured.as_ref(), &result.text))
                    .flatten();
                match answer {
                    Some(answer) => self.finish_review(Some(answer), "", Some(result.usage)),
                    None => {
                        self.finish_review(None, "the reviewer gave no verdict", Some(result.usage))
                    }
                }
            }
            Some(_) => {}
            None => {
                self.finish_review(None, "the reviewer's process ended without a verdict", None)
            }
        }
    }

    /// Act on the review's end, then log it: `land` lands the revision, `changes` sends the
    /// findings to the worker as a turn, no verdict leaves the task ready for the owner.
    fn finish_review(
        &mut self,
        answer: Option<(ReviewVerdict, Vec<String>)>,
        why: &str,
        usage: Option<TurnUsage>,
    ) {
        let Some(job) = self.review.take() else {
            return;
        };
        job.agent.stop();
        // ^ A land would run the old code: the new host reviews the revision again and lands
        // it (the same rule as a `land` request, `must_follow_binary`).
        if matches!(answer, Some((ReviewVerdict::Land, _))) && self.must_follow_binary() {
            self.say(
                "the wsx binary was replaced: the host restarts with it before the review's land",
            );
            self.reexec = true;
            return;
        }
        // ^ The task moved on while the reviewer read (a new revision, a hold, a wait, a message
        // for the worker): its verdict is logged and decides nothing.
        let current = self.record.revision == job.revision
            && self.pending.is_empty()
            && status::under_review(&self.dir, &self.record, self.auto_land());
        let (verdict, findings) = answer.unwrap_or((ReviewVerdict::None, vec![why.to_string()]));
        let review = LogEvent::Review {
            revision: job.revision,
            round: job.round,
            verdict,
            findings: findings.clone(),
            agent: job.label,
            usage,
        };
        // ^ The verdict is logged after the act: a logged verdict ends `under_review`, and a
        // ready task out of review is the owner's, so logged first, a landing or a sent-back
        // revision showed as a need (a push counted it, 2026-11-23). A host that dies before the
        // log reviews the revision again.
        match verdict {
            ReviewVerdict::Land if current => {
                self.say(&format!("the review lands r{}", job.revision));
                let landed = self.land(true);
                self.log(review);
                self.finish_landing(landed, TaskState::Ready);
            }
            ReviewVerdict::Changes if current => {
                self.say(&format!(
                    "the review sent {} finding(s) on r{} back to the worker",
                    findings.len(),
                    job.revision
                ));
                let text = format!(
                    "A review of your revision r{} asks for changes before it lands. Fix each, \
                     commit, and return your result:\n- {}",
                    job.revision,
                    findings.join("\n- ")
                );
                self.start_turn(&text, TurnTrigger::Review);
                self.log(review);
            }
            _ => {
                if current {
                    self.say(&format!("the review ended without a verdict: {why}"));
                }
                self.log(review);
                self.save();
            }
        }
    }

    fn on_checks(&mut self, epoch: u64, results: Vec<CheckResult>) {
        // ^ A run a stop left running: its output is logged, it decides nothing.
        if epoch != self.checks_epoch {
            self.log(LogEvent::Checks { results });
            return;
        }
        if self.checks_deferred(&results) {
            return;
        }
        for check in &results {
            self.say(&format!(
                "check {}: {}",
                check.command,
                check
                    .exit
                    .map_or("no exit code".into(), |code| format!("exit {code}"))
            ));
        }
        self.log(LogEvent::Checks {
            results: results.clone(),
        });
        self.shared_failures(&results);
        // ^ A host that started again at ready has no last_result: the stored one is the worker's.
        let result = self.current_result();
        let passed = result.status == "done" && results.iter().all(|check| check.exit == Some(0));
        // ^ Read before this revision is logged: its review job (or the owner) landed it already.
        let relands = view::resolving_conflict(&self.dir);
        match self.record_revision() {
            Ok((revision, commit)) => {
                self.checked_revision((revision, &commit), (&result, &results), (passed, relands))
            }
            Err(error) => {
                self.say(&format!("cannot record a revision: {error:#}"));
                self.set_state(TaskState::Failed);
            }
        }
        self.deliver_pending(TurnTrigger::Message);
        // ^ No turn came: the land rebases this task, a notice would only wake the worker.
        self.notices.clear();
    }

    /// Whether the project lands ready tasks by itself (`tasks.land.auto`), and is not stopped:
    /// a stop starts no review job. ref: docs/tasks.md "Stop all"
    fn auto_land(&self) -> bool {
        status::land_auto(&self.record) && !store::project_stopped(&self.dir.project_id)
    }

    /// Say what a landing did, or log why it stopped and settle the task in `state`.
    fn finish_landing(&mut self, finished: Result<String>, state: TaskState) {
        match finished {
            Ok(message) => self.say(&message),
            Err(error) => {
                let reason = format!("{error:#}");
                self.say(&format!("landing stopped: {reason}"));
                self.log(LogEvent::LandStopped {
                    reason: reason.clone(),
                });
                // ^ A ready task waits on the owner to land it again; a failed one is failed.
                let waiting = (state == TaskState::Ready).then_some(Waiting {
                    on: WaitOn::LandStopped,
                    reason,
                    until_ms: None,
                });
                self.move_to(state, waiting);
            }
        }
    }

    /// Send the messages queued during the turn or the checks as one new turn.
    fn deliver_pending(&mut self, trigger: TurnTrigger) {
        if !self.pending.is_empty() {
            let text: Vec<String> = self.pending.drain(..).collect();
            self.start_turn(&text.join("\n\n"), trigger);
        }
    }

    /// The last result's context (a session limit's error result has none), or 0 when a
    /// rotation came after it: a host that starts again (after a session limit, a re-exec)
    /// rotates a large conversation on its first turn. Then when the agent last answered: a
    /// result or a session limit.
    fn last_context(&self) -> (u64, u64) {
        let context = self.dir.last_event(|event| match event {
            LogEvent::Result {
                usage: Some(usage), ..
            } if usage.context_tokens > 0 => Some(usage.context_tokens),
            LogEvent::Rotated { .. } => Some(0),
            _ => None,
        });
        let answered = self.dir.last_entry(|entry| match entry.event {
            LogEvent::Result { .. } | LogEvent::LimitWait { .. } | LogEvent::Ping { .. } => {
                Some(entry.unix_ms)
            }
            _ => None,
        });
        (
            context.ok().flatten().unwrap_or(0),
            answered.ok().flatten().unwrap_or(0),
        )
    }

    /// The worker conversation's last `session_cost_micro_usd`.
    fn session_cost(&self) -> u64 {
        self.dir
            .last_event(|event| match event {
                LogEvent::Result { usage, .. } => usage.as_ref().map(|u| u.session_cost_micro_usd),
                _ => None,
            })
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// Rewrite `report.md`, the git facts of the current revision (`report::compose` adds the
    /// rest when a reader asks).
    fn write_report(&self) {
        let revision = self.record.revision;
        let Some(commit) = self
            .dir
            .read_log()
            .unwrap_or_default()
            .iter()
            .rev()
            .find_map(|entry| match &entry.event {
                LogEvent::Revision {
                    revision: logged,
                    commit,
                    ..
                } if *logged == revision => Some(commit.clone()),
                _ => None,
            })
        else {
            return;
        };
        let text = report::render_changes(&self.record, &commit);
        if let Err(error) = self.dir.write_file(REPORT_FILE, text.as_bytes()) {
            self.say(&format!("cannot write the report: {error:#}"));
        }
    }

    /// Land the current revision on the default branch (docs/tasks.md "Landing").
    /// `auto`: the checks of this revision just passed, so the task is not yet `ready`.
    fn land(&mut self, auto: bool) -> Result<String> {
        self.require_ready(auto)?;
        if !self.pending.is_empty() {
            bail!("an add waits for the worker; the task lands after its next turn");
        }
        view::refuse_open_children(&self.record.project_id, self.record.id, "land")?;
        self.require_committed()?;
        if let Some(pr) = self.record.pull_request.clone() {
            return self.end_at_pull_request(&pr);
        }
        self.require_contracts_kept(auto)?;
        if let Some(refusal) = self.leak_refusal()? {
            bail!("{refusal}; nothing was landed");
        }
        self.land_on_tip()
    }

    /// The words that refuse a branch whose commits add what wsx keeps itself: a copy of a
    /// picture wsx sent the owner for this task (by its bytes, under any name), or a file under
    /// a skill folder (`.claude/skills/`), or `None`. Neither belongs in the repository.
    /// ref: docs/tasks.md "Looks"; docs/skills.md "Store"
    fn leak_refusal(&self) -> Result<Option<String>> {
        let sent: Vec<_> = TaskDir::open(&self.record.project_id, self.record.id)
            .map(|dir| {
                pictures::files(&dir)
                    .into_iter()
                    .map(|file| file.0)
                    .collect()
            })
            .unwrap_or_default();
        let found = copy::sent_pictures_added(
            &self.record.working_copy,
            "HEAD",
            &self.record.default_branch,
            &sent,
        )?;
        let skills = copy::project_skills_added(
            &self.record.working_copy,
            "HEAD",
            &self.record.default_branch,
        )?;
        let mut said = Vec::new();
        if !found.is_empty() {
            said.push(format!(
                "the commits add copies of pictures wsx sent the owner for this task: {}. Remove \
                 them (a look's pictures go in .work/look/, which git ignores) and rewrite the \
                 branch so no commit has them",
                found.join(", ")
            ));
        }
        if !skills.is_empty() {
            said.push(format!(
                "the commits add skill files to the repository: {}. A project's skills are wsx's \
                 own (`wsx skill propose`, which checks them for secrets and machine paths): \
                 remove them and rewrite the branch so no commit has them",
                skills.join(", ")
            ));
        }
        Ok((!said.is_empty()).then(|| said.join("; ")))
    }

    /// A change that edits a line of a contract file (`tasks.contracts`) lands only by a land the
    /// owner asked for, never by itself; one that only adds lines is a stricter contract: it
    /// lands, and the main chat hears of it with no turn once it landed. ref: docs/tasks.md
    /// "Contracts"
    fn require_contracts_kept(&mut self, auto: bool) -> Result<()> {
        // ^ A config wsx cannot read names no contract it could skip: the land stops.
        let settings = load_task_config(&self.record.project_path)
            .map_err(|error| anyhow::anyhow!("{error}; nothing was landed"))?;
        let (changed, stricter) = copy::contract_change(
            &self.record.working_copy,
            "HEAD",
            &self.record.default_branch,
            &settings.contracts,
        )?;
        if auto && !changed.is_empty() {
            anyhow::bail!(
                "it changes the contract {}: the owner lands it with `wsx task land {}`",
                changed.join(", "),
                self.record.id
            );
        }
        self.stricter_contracts = stricter;
        Ok(())
    }

    /// Fast-forward when the branch has the default branch tip, else rebase onto it. The
    /// checks of a rebased revision come back here, so a tip that moved while they ran
    /// rebases and checks again (#84 stopped on it, 2026-10-27).
    fn land_on_tip(&mut self) -> Result<String> {
        self.require_parent_at_rest()?;
        let working_copy = self.record.working_copy.clone();
        let tip = self.default_tip()?;
        let head = copy::resolve_commit(&working_copy, "HEAD")?;
        // ^ Only a checked tree fast-forwards: a child that landed on this task moved HEAD
        // past the ready revision.
        let revision = format!("refs/wsx/task/{}/r{}", self.record.id, self.record.revision);
        if copy::is_ancestor(&working_copy, &tip, &head)? {
            let tree = copy::tree(&working_copy, "HEAD")?;
            if copy::tree(&working_copy, &revision)? == tree {
                return self.fast_forward();
            }
            return Ok(self.check_then_land("HEAD moved after the ready revision"));
        }
        match copy::rebase(&working_copy, &tip)? {
            Rebase::Conflict(paths) => Ok(self.resolve_conflict(&tip, &paths)),
            // ^ The rebase kept the tree whose checks passed: their results stand.
            Rebase::Done if self.rebase_kept_tree()? => self.fast_forward(),
            Rebase::Done => Ok(self.check_then_land(&format!(
                "rebased onto {} at {tip:.12}",
                self.record.default_branch
            ))),
        }
    }

    /// Run the checks on HEAD as a new revision; it lands when they pass.
    fn check_then_land(&mut self, why: &str) -> String {
        self.after_rebase = Some(AfterRebase::Land);
        self.start_checks();
        format!("{why}; checks run on the new revision and it lands when they pass")
    }

    /// A child lands only on a parent at rest, ready or failed: its commits would join a
    /// running turn or checks, and its new revision would drop a wait for the owner or a
    /// plan. The child stays ready and the lead lands it again on the parent's next
    /// event. ref: docs/tasks.md "Parent tasks"
    fn require_parent_at_rest(&self) -> Result<()> {
        let Some(parent) = self.record.parent else {
            return Ok(());
        };
        let record = TaskDir::open(&self.record.project_id, parent)?.read_record()?;
        if !record.at_rest() {
            let state = match (&record.waiting, record.state) {
                (Some(waiting), TaskState::Waiting) => {
                    format!("waiting on {}", waiting.on.as_str())
                }
                _ => record.state.as_str().to_string(),
            };
            bail!(
                "parent #{parent} is busy ({state}); #{} stays ready and lands when #{parent} is ready",
                self.record.id
            );
        }
        Ok(())
    }

    /// Log a rebase conflict and start the worker turn that resolves it.
    fn resolve_conflict(&mut self, tip: &str, paths: &[String]) -> String {
        self.log(LogEvent::Conflict {
            onto: tip.to_string(),
            paths: paths.to_vec(),
        });
        self.start_turn(
            &format!(
                "Landing needs branch {branch} rebased onto {tip} (the current {default}). \
             Run `git rebase {tip}`, resolve the conflicts in {paths}, `git add` them and \
             `git rebase --continue`, then report. Run no `wsx task check-run`: the host \
             runs the checks on your report.",
                branch = self.record.branch,
                default = self.record.default_branch,
                paths = paths.join(", "),
            ),
            TurnTrigger::Conflict,
        );
        format!(
            "the rebase onto {} conflicted in {}; the worker is resolving it{}",
            self.record.default_branch,
            paths.join(", "),
            if self.auto_land() && self.record.hold.is_none() && self.record.after.is_none() {
                ", and the task lands when its checks pass"
            } else {
                ". Act again when the task is ready"
            }
        )
    }

    fn require_ready(&self, auto: bool) -> Result<()> {
        if !auto && self.record.state != TaskState::Ready {
            bail!(
                "task t{} is {}; only a ready task lands",
                self.record.id,
                self.record.state.as_str()
            );
        }
        Ok(())
    }

    fn require_committed(&self) -> Result<()> {
        let changes = copy::tracked_changes(&self.record.working_copy)?;
        if !changes.is_empty() {
            bail!(
                "the working copy has uncommitted changes: {}; ask the worker to commit them",
                changes.join(", ")
            );
        }
        Ok(())
    }

    /// Whether HEAD has the tree of the current revision and the project's checks are the
    /// ones that passed on it.
    fn rebase_kept_tree(&mut self) -> Result<bool> {
        let working_copy = &self.record.working_copy;
        let revision = format!("refs/wsx/task/{}/r{}", self.record.id, self.record.revision);
        if copy::tree(working_copy, &revision)? != copy::tree(working_copy, "HEAD")? {
            return Ok(false);
        }
        self.follow_checks();
        let passed: Vec<String> = view::read_result(&self.dir)
            .and_then(|result| {
                serde_json::from_value::<Vec<CheckResult>>(result["checks"].clone()).ok()
            })
            .unwrap_or_default()
            .into_iter()
            .map(|check| check.command)
            .collect();
        Ok(!passed.is_empty() && passed == self.record.checks)
    }

    fn default_tip(&self) -> Result<String> {
        copy::resolve_commit(
            &self.record.project_path,
            &format!("refs/heads/{}", self.record.default_branch),
        )
    }

    fn fast_forward(&mut self) -> Result<String> {
        let tip = self.default_tip()?;
        let head = copy::resolve_commit(&self.record.working_copy, "HEAD")?;
        // ^ A `land: pr` project hands the checked revision to GitHub instead; a child lands
        // into its parent's branch as always.
        let pr = self.record.parent.is_none()
            && load_task_config(&self.record.project_path).is_ok_and(|settings| settings.land_pr);
        if pr {
            return self.open_pr(&head);
        }
        let cleared = match copy::move_branch(
            &self.record.project_path,
            &self.record.default_branch,
            &tip,
            &head,
            false,
        ) {
            Ok(cleared) => cleared,
            // ^ Each task has its own host: another task can land between `land_on_tip`'s
            // check and this move. A tip HEAD no longer contains is rebased onto and checked
            // like a tip that moved during the checks (docs/tasks.md "Landing" 3).
            Err(_)
                if !copy::is_ancestor(&self.record.working_copy, &self.default_tip()?, &head)? =>
            {
                return self.land_on_tip();
            }
            Err(error) => return Err(error),
        };
        if let Some(lock) = cleared {
            self.log(LogEvent::LockCleared {
                path: lock.path.display().to_string(),
                age_s: lock.age_s,
            });
        }
        self.landed(&head);
        if let Some(parent) = self.record.parent {
            self.tell_parent(parent, &tip, &head);
        }
        Ok(format!(
            "landed r{} on {} at {head:.12}",
            self.record.revision, self.record.default_branch
        ))
    }

    /// Push the task's branch to `origin` and open (or find) its pull request into the default
    /// branch, then end the task as landed: the default branch does not move, so no open task is
    /// told to rebase and no deploy is due. ref: docs/tasks.md "Landing"
    fn open_pr(&mut self, head: &str) -> Result<String> {
        let title = self
            .record
            .title
            .clone()
            .unwrap_or_else(|| format!("Task #{}", self.record.id));
        let report = report::compose(&self.dir, &self.record).unwrap_or_default();
        let body = format!(
            "{}\n\nOpened by `wsx task land` for task #{} at revision r{}.",
            report.trim(),
            self.record.id,
            self.record.revision
        );
        let url = copy::open_pr(
            &self.record.project_path,
            super::cmd::deploy::PUSH_REMOTE,
            (&self.record.branch, &self.record.default_branch),
            head,
            (&title, body.trim()),
        )?;
        self.log(LogEvent::PrOpened {
            url: url.clone(),
            branch: self.record.branch.clone(),
            commit: head.to_string(),
        });
        self.settle_landed(head, false, Vec::new());
        Ok(format!(
            "opened {url} for r{} at {head:.12}",
            self.record.revision
        ))
    }

    /// The owner merged the task's pull request on the remote: the task ends as landed, and the
    /// default branch does not move (as after `open_pr`). ref: docs/tasks.md "Ready"
    fn end_at_pull_request(&mut self, pr: &PullRequest) -> Result<String> {
        let working_copy = &self.record.working_copy;
        let revision = format!("refs/wsx/task/{}/r{}", self.record.id, self.record.revision);
        if copy::tree(working_copy, &revision)? != copy::tree(working_copy, "HEAD")? {
            bail!("HEAD moved after the ready revision; the pull request is not this revision");
        }
        let head = copy::resolve_commit(working_copy, "HEAD")?;
        self.log(LogEvent::PrOpened {
            url: pr.url.clone(),
            branch: self.record.branch.clone(),
            commit: head.clone(),
        });
        self.settle_landed(&head, false, Vec::new());
        Ok(format!("ended with {} at {head:.12}", pr.url))
    }

    /// Tell each open task that shares files with this land to rebase onto `commit` at its
    /// next step boundary, without a check-run. ref: docs/tasks.md "Landing"
    fn tell_overlaps(&self, commit: &str) {
        let Ok(tasks) = view::project_tasks(&self.record.project_id) else {
            return;
        };
        let records: Vec<&TaskRecord> = tasks
            .iter()
            .filter_map(|(_, record)| record.as_ref().ok())
            .collect();
        let overlaps = view::overlaps(&self.record, &records, true);
        for row in &overlaps {
            let Some((dir, _)) = tasks.iter().find(|(dir, _)| row.id == dir.id) else {
                continue;
            };
            let paths: Vec<&str> = row.paths.iter().flatten().map(String::as_str).collect();
            let text = format!(
                "#{} landed on {} at {commit}, changing files this task shares: {}. At your \
                 next step boundary run `git rebase {commit}`, resolve any conflict and commit, \
                 then go on. Run no `wsx task check-run` for it: the checks after your result \
                 run on the rebased tree.",
                self.record.id,
                self.record.default_branch,
                paths.join(", ")
            );
            let request = HostRequest::Notice { text };
            match call_host(&dir.socket_path(), &request, HOST_TIMEOUT) {
                Ok(response) => self.say(&format!("#{}: {}", row.id, response.message)),
                Err(error) => self.say(&format!("#{} did not hear the land: {error:#}", row.id)),
            }
        }
    }

    /// Ask the parent's host to check the commits this land put on its branch.
    fn tell_parent(&self, parent: u32, old_tip: &str, head: &str) {
        let told =
            copy::unlanded_commits(&self.record.working_copy, head, old_tip).and_then(|commits| {
                let dir = TaskDir::open(&self.record.project_id, parent)?;
                let request = HostRequest::ChildLanded {
                    child: self.record.id,
                    commits,
                };
                let response = call_host(&dir.socket_path(), &request, HOST_TIMEOUT)?;
                Ok(response.message)
            });
        match told {
            Ok(message) => self.say(&format!("parent #{parent}: {message}")),
            // ^ Its land checks a HEAD that moved past its ready revision first.
            Err(error) => self.say(&format!("parent #{parent} did not answer: {error:#}")),
        }
    }

    /// The revision is on the default branch.
    fn landed(&mut self, commit: &str) {
        self.settle_landed(commit, true, Vec::new());
    }

    /// The task is `landed` at `commit`. `moved`: its target branch moved (a local land), so open
    /// tasks that overlap hear of it and a deploy may be due; a pull request moves nothing.
    /// With `artifacts` it ended as delivered: nothing landed, its result is those files.
    fn settle_landed(&mut self, commit: &str, moved: bool, artifacts: Vec<String>) {
        self.log(match artifacts.is_empty() {
            true => LogEvent::Landed {
                commit: commit.to_string(),
            },
            false => LogEvent::Delivered { artifacts },
        });
        self.notices.clear();
        self.write_report();
        self.record.after = None;
        self.set_state(TaskState::Landed);
        self.remember_flow();
        if self.record.revision > 1 {
            self.skills_failed(&format!("needed {} revisions", self.record.revision));
        }
        self.sweep_skills();
        if moved && self.record.parent.is_none() {
            self.tell_overlaps(commit);
        }
        if moved {
            // ^ Normally the seed came at the last check (`give_back_build`) and the copy has no build
            // output left: `copy::seed` leaves it then.
            if let Err(error) = copy::seed(&self.record.project_path, &self.record.working_copy) {
                self.say(&format!("{error:#}"));
            }
        }
        let stricter = std::mem::take(&mut self.stricter_contracts);
        if !stricter.is_empty() {
            self.tell_chat(
                format!(
                    "contract-stricter-{}-r{}",
                    self.record.id, self.record.revision
                ),
                format!(
                    "#{} adds to the contract {} and changes none of its lines",
                    self.record.id,
                    stricter.join(", ")
                ),
                None,
                false,
            );
        }
        self.after_landing(moved);
        // ^ A land is no wait for the scenarios; the task closes when their run has ended.
        if !(moved && self.run_landed_scenarios()) {
            self.spawn_close();
        }
    }

    /// A result's look is kept with the task: its pictures go to `captures/` and the newest look of
    /// the round is held for `post_held_look`, so a worker's steps post none of their own.
    /// ref: docs/tasks.md "Looks"
    fn keep_look(&mut self, result: &WorkerResult) {
        let look = &result.look;
        let (mut loaded, mut sources) = (Vec::new(), Vec::new());
        for path in &look.pictures {
            match pictures::load(&self.record.working_copy, path) {
                Ok(picture) => {
                    loaded.push(picture);
                    sources.push(path);
                }
                Err(error) => self.say(&format!("picture not kept: {error:#}")),
            }
        }
        if loaded.is_empty() {
            return;
        }
        let signature = pictures::signature(&loaded);
        let now = now_unix_ms();
        let mut kept = Vec::new();
        for (k, picture) in loaded.iter().enumerate() {
            match pictures::save(&self.dir, now, k, picture) {
                Ok(name) => kept.push((sources[k].clone(), name)),
                Err(error) => self.say(&format!("picture not kept: {error:#}")),
            }
        }
        if !kept.is_empty() {
            // ^ Where each picture sits among the words is fixed here, once (`pictures::parts`).
            let held = pictures::Held {
                signature,
                parts: pictures::parts(&look.say, &kept),
            };
            if let Err(error) = pictures::hold(&self.dir, &held) {
                self.say(&format!("look not held for a restart: {error:#}"));
            }
            self.held_look = Some(held);
        }
    }

    /// The round ended (`round_ends`): its held look is one message in the task's topic thread,
    /// with the words the worker chose. A look that repeats the last posted one posts nothing.
    /// ref: docs/tasks.md "Looks"
    fn post_held_look(&mut self) {
        let Some(pictures::Held { signature, parts }) = self.held_look.take() else {
            return;
        };
        pictures::release(&self.dir);
        if self.looked == Some(signature) {
            return;
        }
        self.looked = Some(signature);
        let id = self.record.id;
        let count = parts
            .iter()
            .filter(|part| matches!(part, pictures::Part::Picture { .. }))
            .count();
        let text = format!(
            "#{id} showed the owner {count}: {}",
            pictures::words(&parts)
        );
        let owner = self.record.owner_chat().map(str::to_string);
        self.tell_chat_as(
            format!("look-{id}-{}", now_unix_ms()),
            text,
            owner,
            Short::look(id, parts),
        );
    }

    /// Deploy the default branch when the project deploys by itself. It runs as its own
    /// `wsx task` command that outlives this host. ref: docs/tasks.md "Deploy and release"
    fn after_landing(&self, moved: bool) {
        let project = self.record.project.as_str();
        // ^ The deploy is due when the default branch is ahead of the last deploy: a child's land
        // moves its parent's branch, so it starts none; a pull request moves no branch.
        let deploy = match moved {
            true => super::cmd::deploy::spawn_quiet_deploy(
                project,
                &self.record.project_id,
                &self.record.project_path,
            ),
            false => Ok(()),
        };
        if let Err(error) = deploy {
            self.say(&format!("cannot start a follow-up of the land: {error:#}"));
        }
    }

    /// Close this task, as its own `wsx task` command that outlives this host: its work is on
    /// the default branch, and its copy and build only take space. ref: docs/tasks.md "Close"
    fn spawn_close(&self) {
        let (project, id) = (self.record.project.as_str(), self.record.id.to_string());
        let close = store::follow_up_log(&self.record.project_id).and_then(|log| {
            hosting::spawn_wsx(
                &["task", "close", id.as_str(), "-p", project, "--json"],
                log,
                None,
            )
        });
        if let Err(error) = close {
            self.say(&format!("cannot start a follow-up of the land: {error:#}"));
        }
    }

    /// The worker result of the current revision, from `result.json`.
    fn current_result(&self) -> WorkerResult {
        if let Some(result) = &self.last_result {
            return result.clone();
        }
        self.dir
            .read_file(RESULT_FILE, MAX_RESULT_BYTES as u64 * 2)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| serde_json::from_value(value.get("result")?.clone()).ok())
            .unwrap_or_default()
    }

    fn record_revision(&mut self) -> Result<(u32, String)> {
        let working_copy = &self.record.working_copy;
        let commit = head(working_copy)
            .with_context(|| format!("git rev-parse HEAD failed in {}", working_copy.display()))?;
        let revision = self.record.revision + 1;
        let reference = format!("refs/wsx/task/{}/r{revision}", self.record.id);
        let status = git_cmd(working_copy)
            .args(["update-ref", &reference, &commit])
            .status()
            .context("cannot run git update-ref")?;
        if !status.success() {
            bail!("git update-ref {reference} failed");
        }
        // ^ After a rebase the fork point moved: base..r<k> must name only the task's own work.
        if let Ok(base) = copy::fork_point(working_copy, &commit, &self.record.default_branch) {
            self.record.base = base;
        }
        // ^ A branch the worker moved onto the remote's main and pushed as a pull request is
        // measured from that commit: the commits between it and the local fork point are the
        // remote's, not the task's. `result_refused` checked the base is an ancestor.
        let pr = self.current_result().pull_request;
        self.record.pull_request = (!pr.url.is_empty() && !pr.base.is_empty()).then_some(pr);
        let working_copy = &self.record.working_copy;
        if let Some(pr) = &self.record.pull_request {
            if copy::is_ancestor(working_copy, &pr.base, &commit).unwrap_or(false) {
                self.record.base = pr.base.clone();
            }
        }
        let (paths, paths_total) = copy::changed_paths(working_copy, &self.record.base, &commit)?;
        self.record.commits =
            copy::commits_after(working_copy, Some(&self.record.base), &commit).unwrap_or_default();
        self.record.revision = revision;
        self.record.paths = paths;
        self.record.paths_total = paths_total;
        self.log(LogEvent::Revision {
            revision,
            commit: commit.clone(),
            base: self.record.base.clone(),
            paths_total,
        });
        Ok((revision, commit))
    }

    fn write_result(&self, result: &WorkerResult, checks: &[CheckResult]) {
        let file = wsx_core::task::ResultFile {
            revision: self.record.revision,
            result: result.clone(),
            checks: checks.to_vec(),
            denials: self.last_denials.clone(),
        };
        let mut bytes = serde_json::to_vec_pretty(&file).unwrap_or_default();
        if bytes.len() > MAX_RESULT_BYTES {
            bytes = serde_json::to_vec_pretty(&wsx_core::task::ResultFile {
                result: WorkerResult {
                    status: "failed".into(),
                    summary: format!("the worker result was larger than {MAX_RESULT_BYTES} bytes"),
                    ..WorkerResult::default()
                },
                denials: Vec::new(),
                ..file
            })
            .unwrap_or_default();
        }
        if let Err(error) = self.dir.write_result(&bytes) {
            self.say(&format!("cannot write the result: {error:#}"));
        }
    }

    /// Move to `state`: a wait stays only in `waiting` (see `wait`).
    fn set_state(&mut self, state: TaskState) {
        let waiting = self
            .record
            .waiting
            .clone()
            .filter(|_| state == TaskState::Waiting);
        self.move_to(state, waiting);
    }

    /// Every move of the task goes through `TaskRecord::move_to`'s table; a refused one is
    /// logged and changes nothing. ref: docs/tasks.md "Status"
    fn move_to(&mut self, state: TaskState, waiting: Option<Waiting>) {
        let changed = self.record.state != state;
        if let Err(error) = self.record.move_to(state, waiting) {
            let reason = format!("{error:#}");
            self.say(&reason);
            self.log(LogEvent::MoveRefused { reason });
            return;
        }
        if changed && state == TaskState::Failed {
            self.skills_failed("failed");
        }
        if !matches!(state, TaskState::Working | TaskState::Checking) {
            self.disk_slot = None;
        }
        // ^ A review reads one ready revision: any other move ends it unheard.
        if state != TaskState::Ready {
            if let Some(job) = self.review.take() {
                job.agent.stop();
                self.say("the review stopped: the task left ready");
            }
        }
        self.save();
        if changed {
            self.say(&format!("state {}", state.as_str()));
        }
        if round_ends(state, self.record.waiting.as_ref()) {
            self.post_held_look();
        }
        self.report_agent(state != TaskState::Closed);
    }

    fn save(&mut self) {
        self.record.updated_unix_ms = now_unix_ms();
        if let Err(error) = self.dir.write_record(&self.record) {
            self.say(&format!("cannot write the task record: {error:#}"));
        }
    }

    /// The failures of `results` that other tasks of the project show too: each is posted to
    /// the lead once, as one event that wakes a turn; returns them for the worker whose
    /// run it was. ref: docs/tasks.md "Checks, revisions and report"
    fn shared_failures(&self, results: &[CheckResult]) -> Vec<failure::SharedFailure> {
        let now = now_unix_ms();
        let mut found =
            failure::shared_failures(&self.record.project_id, self.record.id, results, now);
        // ^ A scenario whose paths the run's change does not touch fails on main: a finding.
        let head = self
            .check_run
            .as_ref()
            .map(|run| run.commit.clone())
            .filter(|commit| !commit.is_empty())
            .unwrap_or_else(|| "HEAD".into());
        let outside: Vec<String> = self
            .scenarios_touched(&head)
            .into_iter()
            .filter_map(|(_, command, touched)| (!touched).then_some(command))
            .collect();
        for result in results.iter().filter(|r| outside.contains(&r.command)) {
            match found.iter_mut().find(|f| f.command == result.command) {
                Some(failure) => failure.outside = true,
                None => found.extend(failure::outside(self.record.id, result)),
            }
        }
        // ^ A failure of this task alone, inside its change, is its own: no event.
        for failure in found.iter().filter(|f| f.tasks.len() > 1 || f.outside) {
            self.tell_chat(failure.key(), failure.event(), None, false);
        }
        found
    }

    /// Post `text` as one event, once per `key` a day, to the chat `chat` (none: the main chat).
    /// With `wakes` it starts a turn; without, the owner reads it and the chat reads it with its
    /// next turn, as a task's events (docs/tasks.md "Chat host"). The chat starts if it does not
    /// run, and a busy host takes a while to answer, so it goes from its own thread.
    fn tell_chat(&self, key: String, text: String, chat: Option<String>, wakes: bool) {
        let short = Short::plain(&text);
        self.tell_chat_as(key, text, chat, if wakes { short } else { short.quiet() });
    }

    /// `tell_chat` with the event line it shows (`Short`).
    fn tell_chat_as(&self, key: String, text: String, chat: Option<String>, short: Short) {
        let (project, main, project_id) = (
            self.record.project.clone(),
            self.record.project_path.clone(),
            self.record.project_id.clone(),
        );
        let now = now_unix_ms();
        std::thread::spawn(move || {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let _ = store::post_once(&project_id, &key, now / 1000, SHARED_WINDOW_SECS, || {
                let sent = owner::say(
                    &project,
                    &main,
                    &exe,
                    chat.as_deref(),
                    super::launch_chat(&main),
                    text.clone(),
                    Some(Author::Events),
                    vec![short.clone()],
                    None,
                    None,
                )?;
                anyhow::ensure!(sent.ok, "{}", sent.message);
                Ok(())
            });
        });
    }

    fn log(&self, event: LogEvent) {
        if let Err(error) = self.dir.append(event) {
            self.say(&format!("cannot append to the log: {error:#}"));
        }
    }

    /// Count a turn's cost on this task's account and say what that did.
    fn spend(&self, micro_usd: u64, now_ms: u64) {
        if let Some(message) =
            super::agent::note_spend(&self.record.adapter, &self.model(), micro_usd, now_ms)
        {
            self.say(&message);
        }
    }

    fn say(&self, text: &str) {
        hosting::progress(self.started, text);
    }

    /// Show the task state in wsx lists through the existing agent report path.
    fn report_agent(&self, attached: bool) {
        let Some(pane_id) = self.record.pane_id else {
            return;
        };
        // ^ An idle worker whose task waits for another to land asks nobody.
        let idle = status::owner_waits_after(&self.dir, &self.record);
        let state = match (
            self.record.state,
            self.record.waiting.as_ref().map(|w| w.on),
        ) {
            (TaskState::Working | TaskState::Checking, _)
            | (TaskState::Waiting, Some(WaitOn::CheckRun)) => runtime::AgentState::Working,
            (TaskState::Waiting, Some(WaitOn::Owner)) if !idle => runtime::AgentState::Blocked,
            (TaskState::Waiting, _) | (TaskState::Closed, _) => runtime::AgentState::Idle,
            (TaskState::Ready | TaskState::Landed, _) => runtime::AgentState::Done,
            (TaskState::Failed, _) => runtime::AgentState::Error,
        };
        if let Some(problem) = hosting::report_pane(pane_id, "task", state, attached) {
            self.say(&problem);
        }
    }
}

/// What a land does after the checks of its rebased revision pass.
#[derive(Clone, Copy)]
enum AfterRebase {
    Land,
}

fn check_message(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("the message is empty");
    }
    if text.len() > MAX_MESSAGE_BYTES {
        bail!("the message is larger than the limit of {MAX_MESSAGE_BYTES} bytes");
    }
    Ok(())
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// The working copy's HEAD commit.
fn head(working_copy: &Path) -> Option<String> {
    let output = git_cmd(working_copy)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// A tree id and the check results that ran on it, by check index.
type StoredChecks = (String, BTreeMap<usize, CheckResult>);
/// The event of a finished `check-run`: the worker's answer, and the results to keep when the
/// tree did not change. `kept` is what the tree already had and what ran.
fn check_run_event(
    picked: &[(usize, String)],
    (tree, stored, to_run): KeptChecks,
    working_copy: &Path,
    results: Vec<CheckResult>,
) -> Event {
    let ran: BTreeMap<usize, CheckResult> = to_run
        .iter()
        .map(|(index, _)| *index)
        .zip(results.iter().cloned())
        .collect();
    let response = check_run_response(picked, &stored, &ran);
    // ^ A tree that changed during the run, a timeout or a full disk is not stored.
    let unchanged =
        tree.filter(|tree| copy::clean_tree(working_copy).ok().flatten().as_ref() == Some(tree));
    let ran = ran
        .into_iter()
        .filter(|(_, check)| {
            check.exit.is_some() && check.exit != Some(TEMPFAIL) && !check.output.contains(NO_SPACE)
        })
        .collect();
    Event::CheckRunDone(results, response, unchanged.map(|tree| (tree, ran)))
}

type KeptChecks = (
    Option<String>,
    BTreeMap<usize, CheckResult>,
    Vec<(usize, String)>,
);

/// What a temporary failure (exit 75) tells the worker: nothing was kept for it.
fn tempfail_note(check: &CheckResult) -> &'static str {
    match check.exit == Some(TEMPFAIL) {
        true => " (a temporary failure, not kept: the next check-run runs it again)",
        false => "",
    }
}

/// The answer to a worker's `check-run`: each picked check and how it ended (the output of a
/// failed one), exit 0 when all passed: from `ran`, or `stored` from an earlier run.
fn check_run_response(
    picked: &[(usize, String)],
    stored: &BTreeMap<usize, CheckResult>,
    ran: &BTreeMap<usize, CheckResult>,
) -> broker::Response {
    let result = |index| ran.get(index).or_else(|| stored.get(index));
    let mut stdout = String::new();
    for (index, _) in picked {
        let Some(check) = result(index) else {
            continue;
        };
        let ended = match (check.timed_out, check.exit) {
            (true, _) => "timed out".to_string(),
            (false, Some(code)) => format!("exit {code}{}", tempfail_note(check)),
            (false, None) => "no exit code".to_string(),
        };
        let note = if ran.contains_key(index) {
            ""
        } else {
            " (stored: it ran on this tree before)"
        };
        stdout.push_str(&format!(
            "check {} `{}`: {ended}{note}\n",
            index + 1,
            check.command
        ));
        if check.exit != Some(0) {
            stdout.push_str(&check.output);
            if !check.output.ends_with('\n') {
                stdout.push('\n');
            }
        }
    }
    let passed = picked
        .iter()
        .all(|(index, _)| result(index).is_some_and(|check| check.exit == Some(0)));
    broker::Response {
        stdout,
        stderr: String::new(),
        code: if passed { 0 } else { 1 },
    }
}

fn queued_response() -> broker::Response {
    broker::Response {
        stdout: format!("queued for the machine's check slot: {CHECK_RUN_QUEUED}"),
        stderr: String::new(),
        code: 0,
    }
}

/// Checks a worker's `check-run` runs without the slot: one plain command that only formats
/// or compiles, so no timing test meets the load of another task's checks.
pub(super) fn light(command: &str) -> bool {
    const LIGHT: [&str; 3] = ["cargo fmt", "cargo build", "cargo check"];
    let plain = !command.contains(['&', '|', ';', '\n', '`', '$', '(', '<', '>']);
    let words: Vec<&str> = command.split_whitespace().take(2).collect();
    plain
        && LIGHT
            .iter()
            .any(|light| light.split(' ').eq(words.iter().copied()))
}

/// A project command's environment: no `WSX_*` variable from the caller, so its tests act as
/// the owner, not as the worker or lead that started it. Checks and deploys share it. `WSX_HOME`
/// stays: it names which wsx this is, not who acts (docs/daemon-discovery.md "Folders").
/// When wsxd cannot name the stored secrets (the store is still loading behind a Keychain
/// prompt, or unreadable), the check gets only `CHECK_ENV` of this host's environment: it may
/// hold values it cannot name.
pub(super) fn clean_env(process: &mut std::process::Command) {
    match dropped_env() {
        Ok(names) => {
            for name in names {
                process.env_remove(name);
            }
        }
        Err(_) => {
            process.env_clear().envs(
                std::env::vars().filter(|(name, _)| {
                    CHECK_ENV.contains(&name.as_str()) || name.starts_with("LC_")
                }),
            );
        }
    }
}

/// What a check keeps of its host's environment when the stored names are unknown.
const CHECK_ENV: [&str; 19] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "TERM",
    "LANG",
    "TZ",
    "SSH_AUTH_SOCK",
    wsx_core::folders::WSX_HOME_ENV,
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
];

/// This process's environment without what `clean_env` drops, for a command wsxd starts. A
/// deploy gets the project's values anyway, so stored names wsxd cannot list stay.
pub(super) fn kept_env() -> Vec<(String, String)> {
    let dropped = dropped_env().unwrap_or_else(|_| wsx_env());
    std::env::vars()
        .filter(|(name, _)| !dropped.iter().any(|drop| drop == name))
        .collect()
}

/// `WSX_*` but `WSX_HOME`, and every stored secret's name: a check gets no secret, also when
/// this host was started from a session that has the project's values (docs/secrets.md
/// "Who gets a value").
fn dropped_env() -> Result<Vec<String>, String> {
    let mut names = wsx_env();
    let stored =
        wsx_core::secret::stored_names(&wsx_core::runtime::Client::local()).map_err(|error| {
            format!("wsxd cannot name the stored secrets this host may hold: {error}")
        })?;
    names.extend(stored);
    Ok(names)
}

fn wsx_env() -> Vec<String> {
    std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with("WSX_") && name != wsx_core::folders::WSX_HOME_ENV)
        .collect()
}

/// The mark of one check run of `owner` (`process::OWNER_ENV`): `<owner>:check:<pid>-<n>`.
pub(super) fn run_mark(owner: &str) -> String {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{owner}:check:{}-{run}", std::process::id())
}

/// `env`: `tasks.env`, as the worker's commands have it. Every process of the run carries
/// `mark` (`run_mark`), and what is still running when the shell ends (a test's daemon, a
/// scenario's driver) is stopped then: a check leaves nothing behind.
/// ref: docs/tasks.md "Config", "Close"
pub(super) fn run_check(
    working_copy: &Path,
    command: &str,
    env: &BTreeMap<String, String>,
    mark: &str,
    timeout: Duration,
    log: &Path,
) -> CheckResult {
    // ^ The shell sends the whole output to `log`, in the order it was written; the result
    // keeps its end, so a check-run's answer stays small however much a check prints.
    let quoted = log.to_string_lossy().replace('\'', "'\\''");
    let mut process = std::process::Command::new("/bin/sh");
    process
        .args(["-c", &format!("exec >'{quoted}' 2>&1\n{command}")])
        .current_dir(working_copy)
        .stdin(std::process::Stdio::null());
    clean_env(&mut process);
    process.envs(env).env(wsx_core::process::OWNER_ENV, mark);
    // ^ The pipes get only what the shell says before its redirection, such as a log it
    // cannot open; then no earlier run's log stands in for this one.
    let _ = std::fs::remove_file(log);
    let started = std::time::Instant::now();
    let (exit, timed_out, said) =
        match output_with_timeout_tail(&mut process, timeout, CHECK_OUTPUT_BYTES) {
            Ok(output) => (output.status.code(), false, output_text(&output)),
            Err(error) => (
                None,
                error.kind() == std::io::ErrorKind::TimedOut,
                error.to_string(),
            ),
        };
    let left = wsx_core::process::owned(&wsx_core::process::scan(), &[], Some(mark));
    wsx_core::process::stop(&left, wsx_core::process::STOP_GRACE);
    CheckResult {
        command: command.into(),
        exit,
        timed_out,
        output: joined([log_tail(log).unwrap_or_default(), said]),
        ms: started.elapsed().as_millis() as u64,
        queued_ms: 0,
        stored: false,
    }
}

/// The last `CHECK_OUTPUT_BYTES` of a check's log: a long output (a test run) ends with its
/// failures and summary. A cut log is named first, so the reader can open the whole of it.
fn log_tail(log: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(log)?;
    let (bytes, cut) = store::read_tail_bytes(&mut file, CHECK_OUTPUT_BYTES as u64)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if cut == 0 {
        return Ok(text);
    }
    Ok(format!(
        "[the first {cut} bytes are cut; the whole output is in {}]\n{text}",
        log.display()
    ))
}

/// A command's output as one text: stdout, then stderr.
pub(super) fn output_text(output: &std::process::Output) -> String {
    joined([&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes).into()))
}

/// `parts` with trailing whitespace trimmed, the empty ones left out, one per line.
fn joined(parts: [String; 2]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|part| part.trim_end())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n")
}

/// The failed checks for the worker: each command, how it ended and the end of its output.
fn check_retry_request(failed: &[&CheckResult], attempt: u32) -> String {
    let mut text = format!(
        "The checks failed after your result (automatic retry {attempt} of {MAX_CHECK_RETRIES}). \
         Fix the cause, commit, and return your result again."
    );
    for check in failed {
        let ended = if check.timed_out {
            "timed out".to_string()
        } else {
            check
                .exit
                .map_or("ended without an exit code".into(), |code| {
                    format!("exit {code}{}", tempfail_note(check))
                })
        };
        let output = check.output.trim_end();
        let mut start = output.len().saturating_sub(CHECK_TAIL_BYTES);
        while !output.is_char_boundary(start) {
            start += 1;
        }
        text.push_str(&format!(
            "\n\n`{}`: {ended}\n```\n{}\n```",
            check.command,
            &output[start..]
        ));
    }
    text
}

/// The first prompt of the conversation after a rotation. The task as asked comes first, then
/// the turn and the messages since, then the notes: the newest instruction wins where they
/// differ. `step` is (index, count, step) and only for a turn that was a step's.
fn rotation_prompt(
    tokens: u64,
    asked: Option<&str>,
    step: Option<(usize, usize, &WorkflowStep)>,
    waiting: &str,
    pending: Vec<String>,
    notes: &str,
) -> String {
    let mut text = vec![format!(
        "You continue a task whose earlier conversation reached {}k tokens of context and \
         was closed. Its working copy and commits are as that conversation left them; see \
         them with git status, git log and git diff. Load the project knowledge you need \
         again (the recall or seek skill when you have it), and read only the parts of \
         files you need.",
        tokens / 1000
    )];
    if let Some(asked) = asked {
        text.push(format!("The task as it was asked:\n{asked}"));
    }
    text.push(
        "What follows came after: where it differs from the task as asked or from the notes, \
         the newest instruction wins."
            .into(),
    );
    if let Some((index, count, step)) = step.filter(|(_, _, step)| !waiting.contains(&step.prompt))
    {
        text.push(format!(
            "You are in step {} of {count}, {}: {}",
            index + 1,
            step.name,
            step.prompt
        ));
    }
    text.push(waiting.to_string());
    text.extend(pending);
    text.push(notes.to_string());
    text.join("\n\n")
}

/// A worker's `wsx project run`: the CLI records the request with this task as the asker
/// (`WORKER_ENV`), in the task's own project. ref: docs/tasks.md "Approved runs"
fn ask_run(argv: &[String], copy: &Path, project: &str, task: u32) -> broker::Response {
    let names_project = argv[2..]
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word.starts_with("-p") || word.starts_with("--project"));
    if names_project {
        return broker::refused("a worker asks for a run in its own project only".into());
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return broker::refused(format!("cannot find the wsx binary: {error}")),
    };
    // ^ `-p` goes before the run's own words: after `--` it would be part of the command.
    let output = std::process::Command::new(exe)
        .args(&argv[..2])
        .arg("-p")
        .arg(project)
        .args(&argv[2..])
        .current_dir(copy)
        .env(super::cmd::run::WORKER_ENV, task.to_string())
        .env_remove(wsx_core::task::owner::ACTOR_ENV)
        .env_remove(broker::BROKER_ENV)
        .stdin(std::process::Stdio::null())
        .output();
    match output {
        Ok(output) => broker::Response {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            code: output.status.code().unwrap_or(1),
        },
        Err(error) => broker::refused(format!("cannot run wsx: {error}")),
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;

    fn step() -> WorkflowStep {
        WorkflowStep {
            name: "review".into(),
            prompt: "Run the simplify skill".into(),
        }
    }

    // The studio-app #120 failure: a message after the result rotated and was told it was in the
    // last step, so the worker reviewed work that was never built.
    #[test]
    fn free_turn_names_no_step_and_step_turn_does() {
        let step = step();
        let free = rotation_prompt(
            210_000,
            Some("stop after mockups"),
            None,
            "Build it now",
            vec!["and add tests".into()],
            "NOTES",
        );
        assert!(!free.contains("You are in step"), "{free}");
        let at = |needle: &str| {
            free.find(needle)
                .unwrap_or_else(|| panic!("{needle}: {free}"))
        };
        assert!(at("stop after mockups") < at("Build it now"));
        assert!(at("Build it now") < at("and add tests"));
        assert!(at("and add tests") < at("NOTES"));
        assert!(free.contains("newest instruction wins"));
        let stepped = rotation_prompt(
            210_000,
            None,
            Some((2, 3, &step)),
            "continue",
            vec![],
            "NOTES",
        );
        assert!(stepped.contains("You are in step 3 of 3, review: Run the simplify skill"));
        let started = rotation_prompt(
            1000,
            None,
            Some((2, 3, &step)),
            "Run the simplify skill",
            vec![],
            "N",
        );
        assert!(!started.contains("You are in step"), "{started}");
    }
}

#[cfg(test)]
mod pull_request_tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    // ref: docs/tasks.md "Ready"
    #[test]
    fn a_pull_request_base_must_be_a_commit_of_the_branch() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.work")
            .join(format!("pr-base-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "remote"]);
        let base = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "own"]);
        let with = |url: &str, base: &str| WorkerResult {
            status: "done".into(),
            pull_request: PullRequest {
                url: url.into(),
                base: base.into(),
            },
            ..WorkerResult::default()
        };
        let refused = |result: &WorkerResult| result_refused(result, false, &dir);
        assert_eq!(refused(&with("", "")), None);
        assert_eq!(refused(&with("https://github.com/o/r/pull/3", &base)), None);
        for bad in [
            with("https://github.com/o/r/pull/3", &"0".repeat(40)),
            with("https://github.com/o/r/pull/3", ""),
            with("", &base),
            with("file:///etc/passwd", &base),
        ] {
            assert!(refused(&bad).is_some(), "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
