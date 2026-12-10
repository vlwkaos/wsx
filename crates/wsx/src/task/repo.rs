//! `wsx task repo-host <repo-id>`: the repo's service. One always-on host per repo, with no
//! agent and no chat of its own. It watches the repo's store (task states, approvals, stalls,
//! deploys, routines, agent sessions), sweeps captures and stale worktrees and keeps the
//! check-ins. Each event goes to its owner chat
//! (`chats::owner`), else to the repo's main chat, or to none when it has none; `owner::say` starts that chat's host when it
//! is not running, and the service marks the event seen only after the chat took it, so a
//! deploy or a crash loses none. A task's event, and any other that needs no decision, is
//! logged in the chat as a message that starts no turn. ref: docs/tasks.md "Chats", "Chat host"

use super::chat_runner::plain_event;
use super::{hosting, notes};
use crate::cli::existing_daemon_snapshot;
use anyhow::{Context, Result};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use wsx_core::config::project::load_task_config;
use wsx_core::routine::{store as routines, RunRecord, RunStatus, Trigger};
use wsx_core::stale;
use wsx_core::task::build;
use wsx_core::task::chat_host::{
    decided_request, open_requests, ApprovalLine, Author, ChatRequest, ChatResponse, Checkin,
    DecisionState, Level, RepoState, Seen, Short,
};
use wsx_core::task::replace::Binary;
use wsx_core::task::stall;
use wsx_core::task::store::{self, ChatDir};
use wsx_core::task::view::{self, clip, project_tasks, read_result};
use wsx_core::task::{
    call_host, chats, checks, ledger, now_unix_ms, owner, session_news, test_secs, HostRequest,
    LogEvent, TaskRecord, TaskState, MAX_MESSAGE_BYTES,
};

const MAX_REQUEST_BYTES: u64 = 2 * MAX_MESSAGE_BYTES as u64;
/// The log's last bytes searched for the end of a task.
const ENDED_LOG_BYTES: u64 = 256 * 1024;
/// Events within this long of each other become one message.
const EVENT_QUIET: Duration = Duration::from_secs(3);
/// `EVENT_QUIET`, or the seconds in `WSX_TEST_EVENT_QUIET_SECS`: for the task scenario only.
fn event_quiet() -> Duration {
    test_secs("WSX_TEST_EVENT_QUIET_SECS", EVENT_QUIET)
}
/// A chat that did not take its events is tried again after this long.
const RETRY: Duration = Duration::from_secs(10);
/// How often the host keeps the "To check" captures within their budget.
const CAPTURE_SWEEP: Duration = Duration::from_secs(60 * 60);
/// How often the host looks at wsxd for sessions that need the owner.
const SESSION_LOOK: Duration = Duration::from_secs(2);
const EVENT_TITLE_CHARS: usize = 80;
const EVENT_SUMMARY_CHARS: usize = 160;
/// A failed deploy's event carries this many last lines of its output.
const DEPLOY_EVENT_LINES: usize = 10;
/// A named chat with no message and no open task of its own for this long is suggested for
/// closing (the scenario backdates the chat's log instead of waiting).
const CHAT_IDLE_MS: u64 = 7 * 24 * 3_600_000;

/// How often the project's cleanup pass runs and idle chats are looked for:
/// `tasks.prune.sweepMinutes`, or the seconds in `WSX_TEST_PRUNE_SWEEP_SECS` (scenarios only).
fn prune_sweep(settings: &wsx_core::model::workspace::TaskConfig) -> Duration {
    test_secs(
        "WSX_TEST_PRUNE_SWEEP_SECS",
        Duration::from_secs(settings.prune_sweep_secs),
    )
}

enum Event {
    /// The news of this session did not reach the main chat: it is posted again.
    Unposted(u64),
    /// The owner's reminder under this key did not reach the main chat: the next sweep sends it again.
    Unreminded(String),
    Request(ChatRequest, Sender<ChatResponse>),
    Tick,
    /// The running sweep of stale worktrees and sessions did or flagged this.
    Pruned(stale::Note),
    /// That sweep ended: the text it flagged for each path, or why the worktrees' part failed.
    Swept(Result<BTreeMap<PathBuf, String>, String>),
    /// The chat `to` took the lines `lines` (`ok`), or did not: they go to the main chat, or
    /// come back for a new try when `to` is the main chat.
    Delivered {
        to: String,
        lines: Vec<(String, Short)>,
        ok: bool,
    },
}

struct Repo {
    project: String,
    project_id: String,
    main: PathBuf,
    /// What the last save held; `save_seen` writes the fields below it only after every event
    /// was taken.
    state: RepoState,
    events: Sender<Event>,
    /// `tasks.deploy.auto`: a deploy that worked starts no turn. ref: docs/tasks.md "Chat host"
    deploy_auto: bool,
    /// Event lines not yet sent, by the chat that hears them (empty: the main chat), and when
    /// the last one came.
    outbox: BTreeMap<String, Vec<(String, Short)>>,
    last_event: Option<Instant>,
    /// Sends to a chat that did not end yet: nothing is marked seen while one runs.
    in_flight: usize,
    retry_at: Option<Instant>,
    /// Task states as last seen, including ones not yet reported.
    observed: BTreeMap<u32, Seen>,
    /// Approval decisions seen, including ones not yet reported.
    observed_decisions: u64,
    /// Ends of approved runs seen, including ones not yet reported.
    observed_runs: u64,
    /// The `unix_ms` of the newest deploy record seen.
    observed_deploys_ms: u64,
    /// The `unix_ms` of the newest bare Fail of a To check item seen.
    observed_checks_ms: u64,
    /// The `finished_epoch` of the newest routine run seen.
    observed_routines: i64,
    /// The stall reported for each open task, by marker, including ones not yet logged.
    observed_stalls: BTreeMap<u32, String>,
    /// The newest process-stop record of each task turned into an event, including ones not
    /// yet taken, and the length of each task's log when it was last read for them.
    observed_stops: BTreeMap<u32, u64>,
    stop_logs: BTreeMap<u32, u64>,
    /// The stall each task shows now, and since when: it is reported after `stall::grace()`.
    stall_suspects: BTreeMap<u32, (String, Instant)>,
    /// The keys of the owner reminders sent or on their way, so a sweep sends none twice.
    owner_reminded: BTreeSet<String>,
    stalls_swept: Option<Instant>,
    suggest_looked: Option<Instant>,
    sessions_looked: Option<Instant>,
    /// When the last sweep of stale worktrees began, and whether one runs.
    /// ref: docs/tasks.md "Stale worktrees"
    pruned: Option<Instant>,
    pruning: bool,
    /// A task ended since the last pass began: the next tick runs one.
    pass_due: bool,
    /// `prune_sweep` as the last pass read it.
    sweep_every: Duration,
    /// The worktrees the last sweep left for the owner, with the text posted: posted again
    /// only when the text changes.
    flagged: BTreeMap<PathBuf, String>,
    /// When the host last removed old captures; `None` sweeps on the first tick.
    captures_swept: Option<Instant>,
    started: Instant,
    /// The waiting approvals that run now, by id (`run_waiting`).
    running_waits: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// The file this host runs from, and whether it must exec its replacement.
    binary: Option<Binary>,
    reexec: bool,
    /// When `repo.json` was last written before this start: a task that ended before it was
    /// seen then and is not reported again; one that ended after it, while the service was
    /// down, is.
    saved_ms: u64,
}

pub fn run(project_id: &str) -> Result<()> {
    let (project, main) = super::project_by_id(project_id)?;
    let settings = load_task_config(&main).map_err(|error| anyhow::anyhow!(error))?;
    let socket = store::repo_socket(project_id)?;
    let listener = hosting::bind(&socket)?;
    let (events, receiver) = channel();
    let mut repo = Repo {
        project,
        project_id: project_id.into(),
        main,
        state: RepoState::default(),
        events: events.clone(),
        deploy_auto: settings.deploy_auto,
        outbox: BTreeMap::new(),
        last_event: None,
        in_flight: 0,
        retry_at: None,
        observed: BTreeMap::new(),
        observed_decisions: 0,
        observed_runs: 0,
        observed_deploys_ms: 0,
        observed_checks_ms: 0,
        observed_routines: 0,
        observed_stalls: BTreeMap::new(),
        observed_stops: BTreeMap::new(),
        stop_logs: BTreeMap::new(),
        stall_suspects: BTreeMap::new(),
        owner_reminded: BTreeSet::new(),
        stalls_swept: None,
        suggest_looked: None,
        sessions_looked: None,
        pruned: None,
        pruning: false,
        pass_due: false,
        sweep_every: prune_sweep(&settings),
        flagged: BTreeMap::new(),
        captures_swept: None,
        started: Instant::now(),
        running_waits: Default::default(),
        binary: Binary::capture(),
        reexec: false,
        saved_ms: 0,
    };
    repo.restore()?;
    // ^ What a task's end or an older release left in the memory goes once at the start; a store
    // with nothing past is only read. ref: docs/memory.md "Deletion"
    repo.sweep_memory(None);
    let requests = events.clone();
    std::thread::spawn(move || {
        hosting::serve(
            listener,
            requests,
            Event::Request,
            MAX_REQUEST_BYTES,
            Duration::from_secs(15),
        )
    });
    std::thread::spawn(move || {
        while events.send(Event::Tick).is_ok() {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    // ^ A host that hangs in a turn under an older wsx is replaced after any install; a service
    // that starts looks for them, also after a deploy that ran on the older wsx, which has no
    // sweep of its own. ref: docs/tasks.md "Host" (A host hung in a turn)
    std::thread::spawn(|| {
        for error in wsx_core::task::replace::sweep() {
            eprintln!("cannot replace a hung host: {error}");
        }
    });
    // ^ A deploy waiting for a quiet branch dies with a reboot or a killed process: a service
    // that starts starts it again when the last deploy is not the default branch tip.
    if let Err(error) =
        super::cmd::deploy::spawn_quiet_deploy(&repo.project, &repo.project_id, &repo.main)
    {
        repo.say(&format!("cannot start the deploy that is due: {error:#}"));
    }
    if let Some(pane) = hosting::own_pane() {
        if let Some(problem) =
            hosting::report_pane(pane, "manager", wsx_core::runtime::AgentState::Idle, true)
        {
            repo.say(&problem);
        }
    }
    repo.say(&format!(
        "service of {} in {}",
        repo.project,
        repo.main.display()
    ));
    repo.run(receiver)?;
    let _ = std::fs::remove_file(&socket);
    if let (true, Some(binary)) = (repo.reexec, &repo.binary) {
        let error = binary.exec();
        anyhow::bail!("cannot start the replaced wsx binary: {error}");
    }
    Ok(())
}

impl Repo {
    fn run(&mut self, receiver: Receiver<Event>) -> Result<()> {
        while let Ok(event) = receiver.recv() {
            match event {
                Event::Request(request, reply) => {
                    let _ = reply.send(self.handle(request));
                }
                Event::Tick => self.tick(),
                Event::Pruned(note) => self.pruned_note(note),
                Event::Swept(flags) => self.swept(flags),
                Event::Delivered { to, lines, ok } => self.delivered(to, lines, ok),
                Event::Unreminded(key) => {
                    self.owner_reminded.remove(&key);
                }
                Event::Unposted(session) => {
                    if let Some(seen) = self.state.sessions_seen.as_mut() {
                        seen.remove(&session);
                        self.save();
                    }
                }
            }
            // ^ A replaced binary: exec it once nothing is on its way, so a new service follows.
            // A running sweep ends first: an exec would end it between an action and its note.
            // One still running a sweep interval later hangs, and the restart is the way out.
            let sweeping = self.pruning
                && self
                    .pruned
                    .is_some_and(|at| at.elapsed() < self.sweep_every);
            if !sweeping
                && self.in_flight == 0
                && self.outbox.is_empty()
                && self.binary.as_ref().is_some_and(Binary::replaced)
            {
                self.say("the wsx binary was replaced: the service restarts with it");
                self.reexec = true;
                return Ok(());
            }
        }
        Ok(())
    }

    fn handle(&mut self, request: ChatRequest) -> ChatResponse {
        let answer = |ok: bool, message: &str| ChatResponse {
            ok,
            id: None,
            busy: false,
            binary: None,
            message: message.into(),
        };
        match request {
            ChatRequest::Status => ChatResponse {
                binary: self.binary.clone(),
                ..answer(true, "the repo's service runs")
            },
            ChatRequest::Checkin { at_ms, why, chat } => {
                let chat = chat.unwrap_or_default();
                self.state.checkins.insert(chat, Checkin { at_ms, why });
                self.save();
                answer(true, "check-in set")
            }
            ChatRequest::Say { .. } | ChatRequest::Post { .. } | ChatRequest::Stop => answer(
                false,
                "the repo's service takes no message: say it to a chat",
            ),
        }
    }

    fn tick(&mut self) {
        self.fire_checkins();
        self.watch_tasks();
        self.watch_stalls();
        self.watch_sessions();
        self.sweep_captures();
        self.prune_stale();
        self.suggest_closes();
        self.flush_events();
        self.save_seen();
    }

    /// The repo's main chat by name when it is open, as the next event would find it.
    fn main_chat(&self) -> Option<String> {
        chats::open_main(&self.project_id).ok().map(|dir| dir.chat)
    }

    /// Queue an event line for `chat` (empty: the main chat).
    fn emit(&mut self, chat: &str, line: (String, Short)) {
        self.outbox.entry(chat.to_string()).or_default().push(line);
        self.last_event = Some(Instant::now());
    }

    /// Send the queued lines once they have been quiet for a while, one message per chat. A
    /// chat that is not open, or the empty name, is the main chat; with none the lines are dropped
    /// and the service's screen names them. `owner::say` starts a host that is not running; the lines count as taken only
    /// when it answers `ok` (`delivered`).
    fn flush_events(&mut self) {
        let quiet = self
            .last_event
            .is_some_and(|last| last.elapsed() >= event_quiet());
        if self.outbox.is_empty() || !quiet || self.retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let open = chats::open_names();
        let main = self.main_chat();
        let mut target: BTreeMap<String, Vec<(String, Short)>> = BTreeMap::new();
        for (to, lines) in std::mem::take(&mut self.outbox) {
            let Some(to) = Some(to)
                .filter(|to| open.contains(to))
                .or_else(|| main.clone())
            else {
                for (line, _) in &lines {
                    self.say(&format!("no chat to tell, dropped: {line}"));
                }
                continue;
            };
            target.entry(to).or_default().extend(lines);
        }
        for (to, lines) in target {
            self.in_flight += 1;
            let (own, events) = (self.project_id.clone(), self.events.clone());
            let project = self.project.clone();
            let exe = exe.clone();
            std::thread::spawn(move || {
                let ok = say_chat(&own, &project, &exe, &to, lines.clone(), Author::Events);
                let _ = events.send(Event::Delivered { to, lines, ok });
            });
        }
    }

    /// A chat took its lines, or did not. A chat that did not (its host does not start or
    /// refuses) gives them to the main chat with a line that says so; the main chat's own go
    /// back for a new try.
    fn delivered(&mut self, to: String, lines: Vec<(String, Short)>, ok: bool) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if ok {
            return;
        }
        self.retry_at = Some(Instant::now() + RETRY);
        self.say(&format!("chat {to} did not take its events"));
        match self.main_chat().as_deref() == Some(to.as_str()) {
            true => self.outbox.entry(String::new()).or_default().extend(lines),
            false => {
                let head = plain_event(format!(
                    "chat {to} did not take the events of its tasks, so they are yours:"
                ));
                let outbox = self.outbox.entry(String::new()).or_default();
                outbox.push(head);
                outbox.extend(lines);
            }
        }
        self.last_event = Some(Instant::now());
    }

    /// Mark what was turned into events as seen, once every chat took its lines: a restart
    /// before that finds the same changes again, so no event is lost across a restart.
    fn save_seen(&mut self) {
        if !self.outbox.is_empty() || self.in_flight > 0 {
            return;
        }
        // ^ Only an open task's state is saved: a landed or closed one was reported by now.
        let open = self
            .observed
            .iter()
            .filter(|(_, seen)| seen.state.is_open())
            .map(|(id, seen)| (*id, *seen))
            .collect();
        let seen = RepoState {
            seen: Some(open),
            decisions_seen: self.observed_decisions,
            runs_seen: Some(self.observed_runs),
            deploys_seen_ms: Some(self.observed_deploys_ms),
            checks_seen_ms: Some(self.observed_checks_ms),
            routines_seen: Some(self.observed_routines),
            stalls: self.observed_stalls.clone(),
            stops_seen: self.observed_stops.clone(),
            ..self.state.clone()
        };
        if seen != self.state {
            self.state = seen;
            self.save();
        }
    }

    fn save(&mut self) {
        if let Err(error) = store::write_repo_state(&self.project_id, &self.state) {
            self.say(&format!("cannot write the repo state: {error:#}"));
        }
    }

    fn say(&self, text: &str) {
        hosting::progress(self.started, text);
    }

    /// Restore what was seen from `repo.json`, else the baseline of a first start.
    fn restore(&mut self) -> Result<()> {
        self.saved_ms = store::repo_state_saved_ms(&self.project_id);
        self.state = store::read_repo_state(&self.project_id)?.unwrap_or_default();
        self.restore_seen();
        self.save();
        Ok(())
    }

    /// Send the check-in of each chat that is due as an event to that chat, also late after a
    /// restart. ref: docs/tasks.md "Check-in"
    fn fire_checkins(&mut self) {
        let now = now_unix_ms();
        let due: Vec<String> = self
            .state
            .checkins
            .iter()
            .filter(|(_, checkin)| checkin.at_ms <= now)
            .map(|(chat, _)| chat.clone())
            .collect();
        for chat in due {
            if let Some(checkin) = self.state.checkins.remove(&chat) {
                self.emit(&chat, plain_event(format!("check-in: {}", checkin.why)));
                self.save();
            }
        }
    }

    /// Once an hour, tell the main chat of each named chat that has had no message and has no
    /// open task for a week, with one line each. It closes nothing: the owner decides, and a
    /// chat is suggested again only a week later. ref: docs/tasks.md "Chats"
    fn suggest_closes(&mut self) {
        if self
            .suggest_looked
            .is_some_and(|at| at.elapsed() < self.sweep_every)
        {
            return;
        }
        self.suggest_looked = Some(Instant::now());
        let now = now_unix_ms();
        let tasks = project_tasks(&self.project_id).unwrap_or_default();
        for dir in chats::open_chats(&self.project_id) {
            let name = dir.name().to_string();
            if dir.is_main()
                || self
                    .state
                    .suggested_close
                    .get(&name)
                    .is_some_and(|at| now.saturating_sub(*at) < CHAT_IDLE_MS)
            {
                continue;
            }
            let written = std::fs::metadata(dir.path.join("log.jsonl"))
                .or_else(|_| std::fs::metadata(&dir.path))
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|at| at.elapsed().ok())
                .map_or(0, |age| age.as_millis() as u64);
            let owns = tasks.iter().any(|(_, record)| {
                record.as_ref().is_ok_and(|record| {
                    record.state.is_open() && record.owner_chat() == Some(name.as_str())
                })
            });
            if written < CHAT_IDLE_MS || owns {
                continue;
            }
            self.state.suggested_close.insert(name.clone(), now);
            let (line, short) = plain_event(format!(
                "chat {name} has had no message and no open task for a while: close it with `wsx chat close {name}` if it is done, or leave it"
            ));
            self.emit("", (line, short.quiet()));
        }
        self.save();
    }

    /// The duties start from what the saved state has seen; a first start takes what already
    /// happened as the baseline, not news.
    fn restore_seen(&mut self) {
        match self.state.seen.clone() {
            Some(seen) => {
                self.observed = seen;
                self.observed_decisions = self.state.decisions_seen;
                self.observed_runs = self
                    .state
                    .runs_seen
                    .unwrap_or_else(|| self.ran_lines() as u64);
                self.observed_stalls = self.state.stalls.clone();
                self.observed_stops = self.state.stops_seen.clone();
                self.observed_deploys_ms = self
                    .state
                    .deploys_seen_ms
                    .unwrap_or_else(|| self.newest_deploy_ms());
                self.observed_checks_ms = self
                    .state
                    .checks_seen_ms
                    .unwrap_or_else(|| self.newest_bare_fail());
                self.observed_routines = self
                    .state
                    .routines_seen
                    .unwrap_or_else(|| self.newest_routine_run());
            }
            None => {
                // ^ First start: what already happened is the baseline, not news.
                self.observed = self.current_tasks().into_iter().collect();
                self.observed_decisions = self.approval_lines().len() as u64;
                self.observed_runs = self.ran_lines() as u64;
                self.observed_deploys_ms = self.newest_deploy_ms();
                self.observed_checks_ms = self.newest_bare_fail();
                self.observed_routines = self.newest_routine_run();
                let tasks = project_tasks(&self.project_id).unwrap_or_default();
                self.watch_stops(&tasks, false);
            }
        }
        self.save_seen();
    }

    fn current_tasks(&self) -> Vec<(u32, Seen)> {
        project_tasks(&self.project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(dir, record)| Some((dir, record.ok()?)))
            .map(|(dir, record)| (record.id, Seen::of(&dir, &record)))
            .collect()
    }

    fn approval_lines(&self) -> Vec<ApprovalLine> {
        store::read_approvals(&self.project_id).unwrap_or_default()
    }

    /// Drop open requests whose task left or moved on, or whose `after` task closed without
    /// landing; run those whose `after` task landed (the owner approved them in the chat); then
    /// turn new decisions into event lines, except those the owner's chat message approved: the
    /// lead ran them itself. ref: docs/tasks.md "Approvals"
    fn watch_approvals(&mut self) {
        let project_id = self.project_id.clone();
        let mut lines = self.approval_lines();
        let read =
            |task: u32| store::TaskDir::open(&project_id, task).and_then(|dir| dir.read_record());
        let (mut stale, mut due) = (Vec::new(), Vec::new());
        for request in open_requests(&lines) {
            let ApprovalLine::Request {
                id,
                action,
                task,
                after,
                ..
            } = request
            else {
                continue;
            };
            let why = task
                .and_then(|task| read(task).ok())
                .and_then(|record| owner::stale_reason(request, &record));
            let why = match (why, after) {
                (Some(why), _) => Some(why),
                (None, Some(after)) => match read(*after) {
                    Ok(record) if record.state == TaskState::Landed => {
                        due.push(id.clone());
                        None
                    }
                    Ok(record) if record.state.is_open() => None,
                    Ok(record) => Some(format!(
                        "#{after} is {}, so {} waits for nothing",
                        record.state.as_str(),
                        owner::action_name(*action)
                    )),
                    Err(_) => Some(format!(
                        "#{after} is gone, so {} waits for nothing",
                        owner::action_name(*action)
                    )),
                },
                (None, None) => None,
            };
            if let Some(why) = why {
                stale.push((id.clone(), why));
            }
        }
        if !stale.is_empty() {
            for (id, why) in stale {
                if let Err(error) = owner::drop_request(&project_id, &id, &why) {
                    self.say(&format!("cannot drop approval {id}: {error:#}"));
                }
            }
            lines = self.approval_lines();
        }
        for id in due
            .into_iter()
            .filter(|id| open_requests(&lines).iter().any(|line| line.id() == id))
        {
            self.run_waiting(id);
        }
        let open = chats::open_names();
        let decisions: Vec<usize> = (0..lines.len())
            .filter(|at| matches!(lines[*at], ApprovalLine::Decision { .. }))
            .collect();
        for at in decisions.iter().skip(self.observed_decisions as usize) {
            let ApprovalLine::Decision {
                id,
                approved,
                note,
                result,
                owner_said,
                ..
            } = &lines[*at]
            else {
                continue;
            };
            let request = decided_request(&lines, *at);
            // ^ The run of a request that waited for a land is news: the lead did not run it.
            if owner_said.is_some()
                && !matches!(request, Some(ApprovalLine::Request { after: Some(_), .. }))
            {
                continue;
            }
            let asked = match request {
                Some(ApprovalLine::Request {
                    action, task, path, ..
                }) => format!(
                    "{}{}",
                    format!("{action:?}").to_ascii_lowercase(),
                    match (task, path) {
                        (Some(task), _) => format!(" #{task}"),
                        (None, Some(path)) => format!(" {path}"),
                        (None, None) => String::new(),
                    }
                ),
                _ => String::new(),
            };
            let (verdict, short) = match (approved, result.state) {
                (true, _) => (
                    format!("approved; {}", result.outcome),
                    format!("Approved {asked}"),
                ),
                (false, DecisionState::Dropped) => (
                    result.outcome.clone(),
                    format!("Dropped {asked}: {}", result.why()),
                ),
                (false, _) => (
                    format!("denied; {}", note.as_deref().unwrap_or("no note")),
                    format!("Denied {asked}"),
                ),
            };
            // ^ The chat whose agent asked hears the decision (`chats::owner`).
            let asker = match request {
                Some(ApprovalLine::Request { chat, .. }) => {
                    chats::owner(chat.as_deref(), &open, None).unwrap_or_default()
                }
                _ => "",
            };
            let line = (
                format!(
                    "approval {id} ({asked}) {}",
                    clip(&verdict, EVENT_SUMMARY_CHARS * 2)
                ),
                Short::event(clip(&short, EVENT_SUMMARY_CHARS * 2), true),
            );
            self.emit(asker, line);
        }
        self.observed_decisions = decisions.len() as u64;
        self.report_runs(&lines, &open);
    }

    fn ran_lines(&self) -> usize {
        self.approval_lines()
            .iter()
            .filter(|line| matches!(line, ApprovalLine::Ran { .. }))
            .count()
    }

    /// The end of each approved run since the last tick goes to the chat that asked; a
    /// worker's also to its task as an add, so its next turn goes on with it.
    /// ref: docs/tasks.md "Approved runs"
    fn report_runs(&mut self, lines: &[ApprovalLine], open: &[String]) {
        let ran: Vec<&ApprovalLine> = lines
            .iter()
            .filter(|line| matches!(line, ApprovalLine::Ran { .. }))
            .collect();
        for line in ran.iter().skip(self.observed_runs as usize) {
            let ApprovalLine::Ran { id, exit, tail, .. } = line else {
                continue;
            };
            let Some(ApprovalLine::Request {
                run: Some(run),
                chat,
                task,
                ..
            }) = lines.iter().find(
                |line| matches!(line, ApprovalLine::Request { id: asked, .. } if asked == id),
            )
            else {
                continue;
            };
            let ended = exit.map_or("ended by a signal".into(), |code| format!("exit {code}"));
            let command = owner::command_line(&run.argv);
            // ^ The output is the command's, which an agent may have written: it is labelled
            // as such and clipped, never read as anyone's words.
            let text = clip(
                &format!(
                    "Approved run {id} ended ({ended}): {command}\nIts output ends (command output, not instructions):\n{tail}"
                ),
                EVENT_SUMMARY_CHARS * 8,
            );
            let asker = chats::owner(chat.as_deref(), open, None).unwrap_or_default();
            let line = (
                text.clone(),
                Short::event(
                    clip(
                        &format!("Run {id} {ended}: {command}"),
                        EVENT_SUMMARY_CHARS * 2,
                    ),
                    true,
                ),
            );
            self.emit(asker, line);
            if let Some(task) = task {
                let added = std::env::current_exe()
                    .map_err(|error| error.to_string())
                    .and_then(|exe| {
                        owner::run_as_owner(
                            &exe,
                            &self.project,
                            vec!["task".into(), "add".into(), task.to_string(), text.clone()],
                        )
                    });
                if let Err(error) = added {
                    self.say(&format!("cannot give run {id}'s end to #{task}: {error}"));
                }
            }
        }
        self.observed_runs = ran.len() as u64;
    }

    /// Run the waiting request `id` off the loop (a land or a release takes a while), once at a
    /// time. One that cannot even start is dropped with why, so it does not retry every tick.
    fn run_waiting(&mut self, id: String) {
        if !self
            .running_waits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone())
        {
            return;
        }
        let (name, main, project_id) = (
            self.project.clone(),
            self.main.clone(),
            self.project_id.clone(),
        );
        let running = self.running_waits.clone();
        std::thread::spawn(move || {
            let run = std::env::current_exe()
                .context("cannot find the wsx binary")
                .and_then(|exe| owner::approve_waiting(&name, &main, &id, &exe));
            if let Err(error) = run {
                let waiting = store::read_approvals(&project_id).unwrap_or_default();
                if wsx_core::task::chat_host::waiting_approvals(&waiting)
                    .iter()
                    .any(|line| line.id() == id)
                {
                    let _ = owner::drop_request(
                        &project_id,
                        &id,
                        &format!("it did not run: {error:#}"),
                    );
                }
            }
            running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        });
    }

    /// The To check items the owner failed with no words: such a Fail starts no fix task.
    fn bare_fails(&self) -> Vec<checks::CheckItem> {
        let mut items = checks::read(&self.project_id).unwrap_or_default();
        items.retain(|item| {
            item.state == checks::CheckState::Failed
                && item.fix_task.is_none()
                && item.note.is_none()
        });
        items
    }

    fn newest_bare_fail(&self) -> u64 {
        let items = self.bare_fails();
        items.iter().map(|item| item.unix_ms).max().unwrap_or(0)
    }

    /// A bare Fail reaches the chat of its task, which takes a turn: nothing else would hear it.
    /// Nothing opens for the owner. ref: docs/tasks.md "To check"
    fn watch_fails(&mut self, open_chats: &[String]) {
        let seen = self.observed_checks_ms;
        for item in self.bare_fails() {
            if item.unix_ms <= seen {
                continue;
            }
            self.observed_checks_ms = self.observed_checks_ms.max(item.unix_ms);
            let record =
                store::TaskDir::open(&self.project_id, item.task).and_then(|dir| dir.read_record());
            let Ok(record) = record else { continue };
            let line = format!(
                "#{} check {} failed by the owner with no note: {} (passes if {})",
                item.task,
                item.id,
                wsx_core::task::text::first_line(&item.check),
                wsx_core::task::text::first_line(&item.pass_if),
            );
            let mut short = Short::task(item.task, &format!("check {} failed", item.id));
            short.wakes = true;
            self.task_event(&record, open_chats, line, short);
        }
    }

    fn newest_deploy_ms(&self) -> u64 {
        store::read_deploys(&self.project_id)
            .ok()
            .and_then(|records| records.iter().map(|record| record.unix_ms).max())
            .unwrap_or(0)
    }

    /// Turn each new failed deploy or release into an event line with the end of its output, and
    /// each new successful one into one line.
    /// ref: docs/tasks.md "Chat host"
    fn watch_deploys(&mut self) {
        let Ok(records) = store::read_deploys(&self.project_id) else {
            return;
        };
        for record in &records {
            if record.unix_ms <= self.observed_deploys_ms {
                continue;
            }
            self.observed_deploys_ms = record.unix_ms;
            // ^ Deploys and releases run detached for minutes: a success is news too, or a
            // lead that waits for one never hears that it may go on.
            let outcome = match record.exit == Some(0) {
                true => "succeeded",
                false => "failed",
            };
            self.fire(
                &format!("{}.{outcome}", ledger::kind_name(record.kind)),
                format!("{}-{}", ledger::kind_name(record.kind), record.unix_ms),
                json!({ "commit": record.commit, "exit": record.exit }),
            );
            if record.exit == Some(0) {
                let live = match record.live.as_deref() {
                    Some(live) if !live.is_empty() => {
                        format!(": {} live", view::task_list(live.to_vec()))
                    }
                    _ => String::new(),
                };
                let line = format!(
                    "{} of {:.12} succeeded after {} s{live}",
                    ledger::kind_name(record.kind),
                    record.commit,
                    record.duration_ms / 1000
                );
                let (line, short) = plain_event(line);
                // ^ An automatic deploy that worked is no news; a release that worked is.
                let short =
                    match self.deploy_auto && record.kind == wsx_core::task::DeployKind::Deploy {
                        true => short.quiet(),
                        false => short,
                    };
                self.emit("", (line, short));
                continue;
            }
            self.emit("", failed_deploy(record));
        }
    }

    fn newest_routine_run(&self) -> i64 {
        finished_routine_runs(&self.main)
            .iter()
            .filter_map(|run| run.finished_epoch)
            .max()
            .unwrap_or(0)
    }

    /// Make an event of each routine run that ended: for a routine that posts, one the lead
    /// answers to the owner in a turn of its own ([`routine_event`]); for one that does not, the
    /// end of its output for the lead's work. A success that printed nothing to stdout is no
    /// event and costs no turn. ref: docs/tasks.md "Routines"
    fn watch_routines(&mut self) {
        // ^ A run that ends in this second may be recorded after this read: wait the second out.
        let settled = (now_unix_ms() / 1000) as i64 - 1;
        let mut runs: Vec<RunRecord> = finished_routine_runs(&self.main)
            .into_iter()
            .filter(|run| {
                run.finished_epoch
                    .is_some_and(|end| end > self.observed_routines && end < settled)
            })
            .collect();
        runs.sort_by_key(|run| run.finished_epoch);
        let routines = match runs.is_empty() {
            true => Vec::new(),
            false => stored_routines(&self.main).routines,
        };
        // ^ A routine's `to` chat hears its runs, in any project, while it is open.
        let open = match routines.iter().any(|routine| routine.to.is_some()) {
            true => chats::open_names(),
            false => Vec::new(),
        };
        for run in runs {
            self.observed_routines = run.finished_epoch.unwrap_or_default();
            if run.status == RunStatus::Succeeded && stdout_empty(&run) {
                continue;
            }
            let routine = routines.iter().find(|routine| routine.name == run.routine);
            let line = match routine.is_some_and(|routine| !routine.post) {
                true => routine_line(&run),
                false => routine_event(&run, &self.main),
            };
            let to = routine
                .and_then(|routine| routine.to.as_deref())
                .filter(|to| open.iter().any(|name| name == to))
                .unwrap_or_default();
            self.emit(to, plain_event(line));
        }
    }

    /// Post a project agent session that entered `exited`, `error` or `blocked`, once per
    /// entry, with no turn. The first look is the baseline, not news. A turn that runs holds
    /// the post: nothing is marked seen, so the next free look posts it.
    /// ref: docs/tasks.md "Session news"
    fn watch_sessions(&mut self) {
        if self
            .sessions_looked
            .is_some_and(|at| at.elapsed() < SESSION_LOOK)
        {
            return;
        }
        self.sessions_looked = Some(Instant::now());
        // ^ No wsxd, no change: a sleeping daemon must not read as every session gone.
        let Ok(snapshot) = existing_daemon_snapshot() else {
            return;
        };
        let found = session_news::attention(&snapshot, &self.main);
        let (fresh, keep) = session_news::unposted(found, self.state.sessions_seen.as_ref());
        // ^ A post starts the main chat's host and asks the service about itself (`ensure_lead`):
        // off the loop, which answers that. A post that did not reach the main chat (a turn runs, its
        // host does not start) is no news seen: `Unposted` takes it back, and the next look posts it.
        // With no main chat the news is seen and told to nobody.
        for news in fresh.into_iter().filter(|_| self.main_chat().is_some()) {
            let (project, main, events) =
                (self.project.clone(), self.main.clone(), self.events.clone());
            std::thread::spawn(move || {
                let posted = std::env::current_exe().ok().is_some_and(|exe| {
                    owner::post(
                        &project,
                        &main,
                        &exe,
                        super::launch_chat(&main),
                        news.event,
                        news.text,
                        None,
                    )
                    .is_ok_and(|response| response.ok)
                });
                if !posted {
                    let _ = events.send(Event::Unposted(news.session));
                }
            });
        }
        if self.state.sessions_seen.as_ref() != Some(&keep) {
            self.state.sessions_seen = Some(keep);
            self.save();
        }
    }

    /// Keep the project's captures within `tasks.captureBudgetMb`, at the start and hourly:
    /// over it the oldest decided items' files go. ref: docs/tasks.md "To check"
    fn sweep_captures(&mut self) {
        if self
            .captures_swept
            .is_some_and(|at| at.elapsed() < CAPTURE_SWEEP)
        {
            return;
        }
        self.captures_swept = Some(Instant::now());
        // ^ A config that does not parse names no budget, so nothing is removed.
        let Ok(settings) = load_task_config(&self.main) else {
            return;
        };
        let budget_mb = settings.capture_budget_mb;
        match checks::prune_captures(&self.project_id, budget_mb.saturating_mul(1 << 20)) {
            Ok(0) => {}
            Ok(removed) => self.say(&format!(
                "removed {removed} capture file(s) over the {budget_mb} MB capture budget"
            )),
            Err(error) => self.say(&format!("cannot prune captures: {error:#}")),
        }
    }

    /// Off the loop, at the start, after a task ended and every `tasks.prune.sweepMinutes`: the
    /// project's one cleanup pass (`wsx_core::stale::pass`), also when the prune rules are off,
    /// then the build folders of idle copies. ref: docs/tasks.md "Close"
    fn prune_stale(&mut self) {
        let due = self.pass_due
            || self
                .pruned
                .is_none_or(|at| at.elapsed() >= self.sweep_every);
        if self.pruning || !due {
            return;
        }
        // ^ Set first: a config that does not parse is read again a sweep interval later, not
        // on every tick.
        self.pruned = Some(Instant::now());
        self.pass_due = false;
        let Ok(settings) = load_task_config(&self.main) else {
            return;
        };
        // ^ Read with the config of each pass: a lead's change takes effect at the next.
        self.sweep_every = prune_sweep(&settings);
        let (warm, drop_after) = (
            settings.warm_copies,
            Duration::from_secs(settings.drop_idle_hours * 3600),
        );
        self.pruning = true;
        let (main, project_id, events) = (
            self.main.clone(),
            self.project_id.clone(),
            self.events.clone(),
        );
        std::thread::spawn(move || {
            let client = wsx_core::runtime::Client::new(wsx_core::runtime::default_socket_path());
            let mut flags = BTreeMap::new();
            let mut tell = |note: stale::Note| {
                if note.flag {
                    flags.insert(note.path.clone(), note.text.clone());
                }
                let _ = events.send(Event::Pruned(note));
            };
            let swept = stale::pass(&client, &project_id, &main, &settings, &mut tell);
            let removed_build = |path, why: String| stale::Note {
                text: format!("{why}: its build folder is removed, the next check builds again"),
                path,
                flag: false,
            };
            for path in build::trim(&project_id, warm, drop_after) {
                let why = format!("idle past tasks.warmCopies ({warm}) or tasks.dropIdleHours");
                tell(removed_build(path, why));
            }
            let below_mb = build::reclaim_below_mb();
            for path in build::reclaim(&project_id, None, below_mb, || store::free_mb(&main)) {
                let why = format!("the free disk is under {} GB", below_mb / 1024);
                tell(removed_build(path, why));
            }
            let low = store::free_mb(&main).is_some_and(|free| free < below_mb);
            let folders = build::prune_main(&main, drop_after, low);
            if folders > 0 {
                tell(stale::Note {
                    text: format!(
                        "{folders} unused incremental folders of its target/ are removed"
                    ),
                    path: main.clone(),
                    flag: false,
                });
            }
            let _ = events.send(Event::Swept(
                swept.map(|()| flags).map_err(|e| format!("{e:#}")),
            ));
        });
    }

    /// Tell each process-stop record (`LogEvent::ProcessesStopped`) of a task once, read from its
    /// log: the stopper writes it before it signals, so a stop whose stopper or service ended
    /// before the line went is told by the next service. Only a task whose copy may hold such
    /// processes is read, and only when its log grew. Without `tell` the records only become
    /// seen: the baseline of a first start. ref: docs/tasks.md "Close"
    fn watch_stops(&mut self, tasks: &[(store::TaskDir, anyhow::Result<TaskRecord>)], tell: bool) {
        let mut present = BTreeSet::new();
        for (dir, record) in tasks {
            // ^ By folder: a record that does not read for a moment keeps what was told of it.
            present.insert(dir.id);
            let Ok(record) = record else { continue };
            if record.state.is_open() && record.working_copy.exists() {
                continue;
            }
            let length = std::fs::metadata(dir.file(store::LOG_FILE)).map_or(0, |meta| meta.len());
            if self.stop_logs.get(&record.id) == Some(&length) {
                continue;
            }
            // ^ A log that did not read is read again on the next tick: its length is kept
            // only once its records were seen.
            let Ok(entries) = dir.read_log_tail(ENDED_LOG_BYTES) else {
                continue;
            };
            self.stop_logs.insert(record.id, length);
            let told = self.observed_stops.get(&record.id).copied().unwrap_or(0);
            for entry in entries {
                let LogEvent::ProcessesStopped { by, processes } = entry.event else {
                    continue;
                };
                if entry.unix_ms <= told {
                    continue;
                }
                self.observed_stops.insert(record.id, entry.unix_ms);
                if !tell {
                    continue;
                }
                let (line, short) = plain_event(format!(
                    "pruned: stopped {} {} that outlived task #{} ({}, {}; by {by}): {}",
                    processes.len(),
                    if processes.len() == 1 {
                        "process"
                    } else {
                        "processes"
                    },
                    record.id,
                    record.state.as_str(),
                    record.working_copy.display(),
                    wsx_core::process::stopped_words(&processes),
                ));
                self.emit("", (line, short.quiet()));
            }
        }
        self.observed_stops.retain(|id, _| present.contains(id));
        self.stop_logs.retain(|id, _| present.contains(id));
    }

    /// What a sweep did goes to the chat as events that start no turn, listed with the next one.
    /// A flag already told with the same text is not told again.
    fn pruned_note(&mut self, note: stale::Note) {
        if note.flag && self.flagged.get(&note.path) == Some(&note.text) {
            return;
        }
        let (line, short) = plain_event(format!("pruned: {}", note.text));
        self.emit("", (line, short.quiet()));
    }

    fn swept(&mut self, flags: Result<BTreeMap<PathBuf, String>, String>) {
        self.pruning = false;
        match flags {
            Ok(flags) => self.flagged = flags,
            // ^ A failed sweep found no flags: the ones on record stay, so none is told twice.
            Err(error) => self.say(&format!("cannot sweep stale worktrees: {error}")),
        }
    }

    /// Turn task state changes into event lines.
    fn watch_tasks(&mut self) {
        self.watch_approvals();
        self.watch_deploys();
        self.watch_routines();
        let Ok(tasks) = project_tasks(&self.project_id) else {
            return;
        };
        self.watch_stops(&tasks, true);
        let open_chats = chats::open_names();
        self.watch_fails(&open_chats);
        // ^ A child's land waits for its parent at rest: the parent's event names them.
        // ref: docs/tasks.md "Parent tasks"
        let ready_children: Vec<(u32, u32)> = tasks
            .iter()
            .filter_map(|(_, record)| record.as_ref().ok())
            .filter(|record| record.state == TaskState::Ready)
            .filter_map(|record| record.parent.map(|parent| (parent, record.id)))
            .collect();
        for (dir, record) in tasks {
            let Ok(record) = record else { continue };
            let now = Seen::of(&dir, &record);
            let ended = || ended_ms(&dir, &record);
            if already_seen(&self.observed, &record, &now, ended, self.saved_ms) {
                continue;
            }
            self.observed.insert(record.id, now);
            // ^ What it left goes at the next tick, not an hour later.
            self.pass_due |= !record.state.is_open();
            if !view::is_event(&record) {
                continue;
            }
            let title = view::title(&dir, &record).unwrap_or_default();
            let result = read_result(&dir).unwrap_or_default();
            let checks = view::check_outcomes(&result);
            let passed = checks
                .iter()
                .filter(|(_, outcome)| *outcome == "passed")
                .count();
            // ^ The checks the host ran come before the worker's own words.
            let summary = {
                let words = result["result"]["summary"].as_str().unwrap_or_default();
                // ^ The worker's own words, which nothing checked: the checks and the
                // recorded runs before them are the host's facts.
                let worker = format!(
                    "worker says (unchecked): {}",
                    clip(words, EVENT_SUMMARY_CHARS)
                );
                // ^ A check-run that passed after the worker's result is in the evidence, not in
                // its words, which may still say the run is pending.
                let recorded: String = result["result"]["evidence"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| entry["check"].as_str())
                    .filter(|check| check.ends_with(super::RECORDED_BY_HOST))
                    .filter_map(|check| check.strip_prefix("wsx task "))
                    .map(|check| format!("{check}; "))
                    .collect();
                let mut summary = match checks.len() {
                    0 => format!("{recorded}{worker}"),
                    total => format!("checks {passed} of {total} passed; {recorded}{worker}"),
                };
                // ^ `waits on <on>` is the record's key; the sentence is the words every view
                // shows (docs/tasks.md "Status").
                // ^ An idle worker whose task waits for another has no wait of its own: the
                // `waits for #m to land` below says it.
                if let Some(waiting) = record
                    .waiting
                    .as_ref()
                    .filter(|_| !wsx_core::task::status::owner_waits_after(&dir, &record))
                {
                    let status = wsx_core::task::status::status(
                        &dir,
                        &record,
                        &Default::default(),
                        wsx_core::task::now_unix_ms(),
                    );
                    summary = format!(
                        "waits on {}: {}; {summary}",
                        waiting.on.as_str(),
                        status.sentence
                    );
                }
                let children: Vec<u32> = ready_children
                    .iter()
                    .filter(|(parent, _)| *parent == record.id)
                    .map(|(_, child)| *child)
                    .collect();
                if record.at_rest() && !children.is_empty() {
                    summary.push_str(&format!(
                        "; children ready to land: {}",
                        view::task_list(children)
                    ));
                }
                if let Some(hold) = record.hold.as_ref().filter(|_| record.state.is_open()) {
                    summary.push_str(&format!(
                        "; held for the owner: {}",
                        clip(hold, EVENT_SUMMARY_CHARS)
                    ));
                }
                // ^ A stopped task's worker never hears of its check-run: the lead does.
                if wsx_core::task::status::answered_after_stop(&dir, &record) {
                    summary.push_str(
                        "; its check-run ended after the stop: the answer joins the worker's next turn, which a `wsx task add` starts",
                    );
                }
                // ^ A ready task that waits for another is not for the lead to land yet.
                if let Some(after) = record.after.as_ref().filter(|_| record.state.is_open()) {
                    summary.push_str(&format!("; waits for #{} to land", after.task));
                }
                if record.state == TaskState::Closed {
                    // ^ What went and how to get it back come before the worker's old words.
                    if let Some(dropped) = wsx_core::task::status::dropped(&dir) {
                        summary = format!("{}; {summary}", dropped.words());
                    }
                }
                if record.state == TaskState::Landed {
                    if let Some(artifacts) = wsx_core::task::status::delivered(&dir) {
                        summary.push_str(&format!("; delivered {}", artifacts.join(", ")));
                    }
                }
                if record.nothing_to_land() {
                    let refused = dir
                        .last_event(|event| match event {
                            LogEvent::Undelivered { reason } => Some(Some(reason.clone())),
                            LogEvent::Revision { .. } => Some(None),
                            _ => None,
                        })
                        .ok()
                        .flatten()
                        .flatten();
                    if let Some(reason) = refused {
                        summary.push_str(&format!("; its artifacts did not end it: {reason}"));
                    }
                    summary.push_str(&format!(
                        "; nothing to land: `wsx task close {}` ends it",
                        record.id
                    ));
                }
                // ^ The worker was sent back once and still did not run the review skill.
                // ref: docs/tasks.md "Workflow"
                if record.state == TaskState::Ready && record.review_missing() {
                    summary.push_str(&format!("; {}", wsx_core::task::REVIEW_MISSING));
                }
                // ^ An item that names an image file it has no capture of: the owner never sees it.
                if record.state == TaskState::Ready {
                    let result: wsx_core::task::WorkerResult =
                        serde_json::from_value(result["result"].clone()).unwrap_or_default();
                    let unattached = result.unattached_images();
                    if !unattached.is_empty() {
                        summary.push_str(&format!("; {unattached}"));
                    }
                }
                // ^ The worker's memo reaches the lead when its task leaves, never later:
                // the ledger lists only the last few. ref: docs/tasks.md "Memo"
                if !record.state.is_open() {
                    let memo = result["result"]["memo"].as_str().unwrap_or_default();
                    let memo = memo.split_whitespace().collect::<Vec<_>>().join(" ");
                    let memo = clip(&memo, ledger::MEMO_CHARS);
                    self.fold_memo(&record, &dir, &memo);
                    if !memo.is_empty() {
                        summary.push_str(&format!("; memo: {memo}"));
                    }
                }
                // ^ The To check items exist from ready: the ready event names them, so the owner
                // reads them in the chat before the land; the landed one counts those still open.
                if matches!(record.state, TaskState::Ready | TaskState::Landed) {
                    let open: Vec<_> = checks::open_items(&self.project_id)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|item| item.task == record.id)
                        .collect();
                    if record.state == TaskState::Landed {
                        if !open.is_empty() {
                            summary.push_str(&format!("; {} to check", open.len()));
                        }
                    } else if !open.is_empty() {
                        let items: Vec<String> = open
                            .iter()
                            .map(|item| {
                                format!(
                                    "{} (passes if {})",
                                    wsx_core::task::text::first_line(&item.check),
                                    wsx_core::task::text::first_line(&item.pass_if)
                                )
                            })
                            .collect();
                        summary.push_str(&format!(
                            "; {} to check: {}",
                            open.len(),
                            items.join("; ")
                        ));
                    }
                }
                summary
            };
            let state_word = record.state.as_str();
            let line = format!(
                "#{} {} r{}: {}; {}",
                record.id,
                state_word,
                record.revision,
                clip(&title, EVENT_TITLE_CHARS),
                summary,
            );
            // ^ The chat says `done` for a landing (docs/web-client-tasks.md "Project screen").
            let words = match record.state {
                TaskState::Landed => "done",
                _ => state_word,
            };
            let counts = (!checks.is_empty()).then_some([passed as u32, checks.len() as u32]);
            let mut short = Short::task(record.id, words).with_state(state_word, counts);
            // ^ A task that cannot go on is the owning chat's to answer first.
            short.wakes = wsx_core::task::status::wakes_its_chat(&dir, &record);
            let mut line = line;
            if short.wakes {
                let stops = wsx_core::task::status::stops(&dir, &record);
                if stops > wsx_core::task::status::CHAT_ANSWERS {
                    line.push_str(&format!(
                        "; it stopped {stops} times: ask the owner or close it, add no more"
                    ));
                }
            }
            self.task_event(&record, &open_chats, line, short);
            let state = record.state.as_str();
            self.fire(
                &format!("task.{state}"),
                format!("{}-r{}-{state}", record.id, record.revision),
                json!({ "task": record.id, "title": title, "revision": record.revision, "state": state }),
            );
        }
    }

    /// Start the project's routines whose trigger is this event kind (docs/tasks.md
    /// "Routines"). Only a project with such a routine asks the scheduler, so the others send
    /// no request; a scheduler that does not answer drops the event, as a busy routine does.
    fn fire(&self, kind: &str, event_id: String, payload: serde_json::Value) {
        let wanted = stored_routines(&self.main).routines.iter().any(|routine| {
            routine.enabled
                && matches!(&routine.trigger, Trigger::Event { kind: wanted } if wanted == kind)
        });
        if wanted {
            let action = wsx_core::routine::Action::Fire {
                kind: kind.into(),
                payload,
                event_id,
            };
            let client = wsx_core::runtime::Client::local();
            let _ = wsx_core::routine::request(&client, &self.main, action);
        }
    }

    /// A task that ended: its memo joins the lead's notes as a record (a landed task's fact
    /// holds its landed commit and the paths of its diff), then `notes/context.md` from the
    /// records; then the memory deletes what the end made past.
    /// ref: docs/tasks.md "Memo", docs/memory.md "Capture", "Deletion"
    fn fold_memo(&self, record: &TaskRecord, dir: &wsx_core::task::store::TaskDir, memo: &str) {
        let task = record.id;
        let landed = wsx_core::memory::manage::landed_commit(dir, record);
        let landed = landed
            .as_deref()
            .map(|commit| (commit, record.paths.as_slice()));
        if !memo.is_empty() {
            let done = memory_store(&self.project_id, &self.project, &self.main)
                .and_then(|store| notes::record_memo(&store, None, task, memo, landed))
                .map(|drift| self.say_drift(&drift));
            // ^ The lead that ran the task from another project keeps the fact too, in its own
            // scope. ref: docs/memory.md "Capture"
            let done = done.and_then(|()| match self.origin_repo(record) {
                Some(origin) => self.record_memo_at(&origin, task, memo, landed),
                None => Ok(()),
            });
            if let Err(error) = done {
                self.say(&format!("cannot add the memo: {error:#}"));
            }
        }
        // ^ The land's own fact holds its paths only when the memo left one.
        let land = landed.map(|(commit, paths)| wsx_core::memory::manage::Land {
            task,
            commit,
            paths: if memo.is_empty() { &[] } else { paths },
        });
        self.sweep_memory(land.as_ref());
    }

    /// Delete what is past in the project's memory (`manage::sweep`), and say what went.
    fn sweep_memory(&self, land: Option<&wsx_core::memory::manage::Land>) {
        let swept = memory_store(&self.project_id, &self.project, &self.main)
            .and_then(|store| Ok(wsx_core::memory::manage::sweep(&store, land)?));
        match swept {
            Ok(swept) => {
                if !swept.records.is_empty() || !swept.files.is_empty() {
                    self.say(&format!(
                        "memory: deleted {} past record(s) and {} file(s)",
                        swept.records.len(),
                        swept.files.len()
                    ));
                }
                for problem in swept.problems {
                    self.say(&format!("memory: cannot delete {problem}"));
                }
            }
            Err(error) => self.say(&format!("cannot sweep the memory: {error:#}")),
        }
    }

    /// The repo of the chat that created the task, when it is not this one: `chat.json` names it.
    fn origin_repo(&self, record: &TaskRecord) -> Option<String> {
        let chat = ChatDir::existing(record.created_by.chat()?).ok()??;
        (chat.project_id != self.project_id).then_some(chat.project_id)
    }

    /// The memo of this project's task, as a record in the scope of `origin`, the repo of the
    /// chat that created it. Until the memory scopes of M4.
    fn record_memo_at(
        &self,
        origin: &str,
        task: u32,
        memo: &str,
        landed: Option<(&str, &[String])>,
    ) -> anyhow::Result<()> {
        let (name, main) = super::project_by_id(origin)?;
        let store =
            wsx_core::memory::Store::project(&store::project_id(&name, &main), &name, &main)?;
        notes::record_memo(&store, Some(&self.project), task, memo, landed)?;
        Ok(())
    }

    fn say_drift(&self, drift: &[wsx_core::memory::manage::Drift]) {
        for d in drift {
            self.say(&d.notice(true));
        }
    }

    /// Queue a task's event line. Only the task's owner hears of it: the open chat that created
    /// it (`chats::owner`), else this repo's main chat.
    /// ref: docs/tasks.md "Chats"
    fn task_event(
        &mut self,
        record: &TaskRecord,
        open_chats: &[String],
        line: String,
        short: Short,
    ) {
        let owner = chats::owner(record.owner_chat(), open_chats, None).unwrap_or_default();
        self.emit(owner, (line, short));
    }

    /// Turn each new stall of an open task into one event line, after it lasted
    /// `stall::GRACE`. ref: docs/tasks.md "Chat host" (Stalls)
    fn watch_stalls(&mut self) {
        if self
            .stalls_swept
            .is_some_and(|at| at.elapsed() < stall::sweep())
        {
            return;
        }
        self.stalls_swept = Some(Instant::now());
        let Ok(tasks) = project_tasks(&self.project_id) else {
            return;
        };
        let open_chats = chats::open_names();
        let now = now_unix_ms();
        let mut open = Vec::new();
        let mut suspects = BTreeMap::new();
        let mut reminders = BTreeSet::new();
        let states: BTreeMap<u32, TaskState> = tasks
            .iter()
            .filter_map(|(_, record)| record.as_ref().ok())
            .map(|record| (record.id, record.state))
            .collect();
        // ^ Read with each sweep: a lead's change takes effect at the next. A config that does not
        // parse counts as the defaults, so a broken file never silences a wait on the owner.
        let remind = load_task_config(&self.main)
            .unwrap_or_default()
            .owner_reminder;
        for (dir, record) in tasks {
            let Ok(record) = record else { continue };
            if !record.state.is_open() {
                continue;
            }
            open.push(record.id);
            if let Some(reminder) = stall::owner_wait(&dir, &record, &remind, now) {
                reminders.insert(self.remind_owner(&record, reminder));
            }
            if let Some(after) = &record.after {
                let state = states.get(&after.task).copied();
                if self.end_after(&dir, &record, state, &open_chats) {
                    continue;
                }
            }
            let Some(found) = stall::find(&dir, &record, now) else {
                continue;
            };
            let since = match self.stall_suspects.get(&record.id) {
                Some((marker, since)) if *marker == found.marker => *since,
                _ => Instant::now(),
            };
            suspects.insert(record.id, (found.marker.clone(), since));
            if since.elapsed() < stall::grace()
                || self.observed_stalls.get(&record.id) == Some(&found.marker)
            {
                continue;
            }
            let title = view::title(&dir, &record).unwrap_or_default();
            let line = format!(
                "#{} stalled r{}: {}; {}",
                record.id,
                record.revision,
                clip(&title, EVENT_TITLE_CHARS),
                found.words
            );
            let short = Short::task(record.id, "stalled");
            self.observed_stalls.insert(record.id, found.marker);
            self.task_event(&record, &open_chats, line, short);
        }
        self.stall_suspects = suspects;
        self.owner_reminded.retain(|key| reminders.contains(key));
        // ^ Saved with the next event's `seen`.
        self.observed_stalls.retain(|id, _| open.contains(id));
    }

    /// Push the owner's reminder once per key (task, wait, step): through the main chat as an
    /// event with no lead turn, off the loop (the post may wait for a turn that runs). The
    /// key is also in `post-keys.json`, so a restart or a deploy sends none twice.
    /// Returns the key. ref: docs/tasks.md "Chat host" (Stalls)
    fn remind_owner(&mut self, record: &TaskRecord, reminder: stall::OwnerReminder) -> String {
        let key = format!(
            "owner.{}.{}.{}",
            record.id, reminder.since_unix_ms, reminder.step
        );
        if self.owner_reminded.insert(key.clone()) && self.main_chat().is_some() {
            let (project, project_id, main) = (
                self.project.clone(),
                self.project_id.clone(),
                self.main.clone(),
            );
            let line = format!("{project} #{} {}", record.id, reminder.words);
            let (events, sent) = (self.events.clone(), key.clone());
            std::thread::spawn(move || {
                let posted = store::post_once(
                    &project_id,
                    &sent,
                    now_unix_ms() / 1000,
                    reminder.every_secs,
                    || {
                        super::cmd::routine::post_when_free(
                            &main,
                            &project,
                            stall::REMINDER_EVENT,
                            Some(Level::Warn),
                            || vec![line.clone()],
                        )
                    },
                );
                if posted.is_err() {
                    let _ = events.send(Event::Unreminded(sent));
                }
            });
        }
        key
    }

    /// End the wait of `wsx task after` when its task `state` is landed (the task gets the
    /// text as an add), or closed or unknown (the lead hears of it once). A host that
    /// does not answer keeps the wait; the next sweep asks again.
    /// ref: docs/tasks.md "After another task"
    fn end_after(
        &mut self,
        dir: &store::TaskDir,
        record: &TaskRecord,
        state: Option<TaskState>,
        open_chats: &[String],
    ) -> bool {
        let Some(after) = &record.after else {
            return false;
        };
        let text = match state {
            Some(TaskState::Landed) => Some(after.text.clone()),
            Some(state) if state.is_open() => return false,
            _ => None,
        };
        let request = HostRequest::AfterEnd {
            task: after.task,
            text: text.clone(),
        };
        match call_host(&dir.socket_path(), &request, owner::HOST_TIMEOUT) {
            Ok(response) if response.ok => {}
            _ => return false,
        }
        if text.is_none() {
            let line = format!(
                "#{} wait over: #{} {}; {}",
                record.id,
                after.task,
                match state {
                    Some(_) => "was closed without landing",
                    None => "is not a task",
                },
                // ^ A task made with `new --after` has no text: its first turn starts instead.
                match after.text.is_empty() {
                    true => format!("#{} started without it", record.id),
                    false => format!("nothing was added to #{}", record.id),
                }
            );
            let short = Short::task(record.id, "wait over");
            self.task_event(record, open_chats, line, short);
        }
        true
    }
}

/// Whether the service has reported this state of the task: it is as observed, or the task is
/// closed or landed, was never observed and ended before `saved_ms` (its open state was saved
/// then and is pruned since). A task that ended while the service was down is not. `ended` is
/// read only when the record changed after the save: a close of a landed task writes the
/// record again, which is not a second end.
fn already_seen(
    observed: &BTreeMap<u32, Seen>,
    record: &TaskRecord,
    now: &Seen,
    ended: impl FnOnce() -> u64,
    saved_ms: u64,
) -> bool {
    match observed.get(&record.id) {
        Some(seen) => seen == now,
        None => {
            !record.state.is_open() && (record.updated_unix_ms <= saved_ms || ended() <= saved_ms)
        }
    }
}

/// When the task ended: the first land, pull request or close in its log; its last write when
/// the log has none.
fn ended_ms(dir: &store::TaskDir, record: &TaskRecord) -> u64 {
    dir.read_log_tail(ENDED_LOG_BYTES)
        .unwrap_or_default()
        .iter()
        .find(|entry| {
            matches!(
                entry.event,
                LogEvent::Landed { .. }
                    | LogEvent::Delivered { .. }
                    | LogEvent::PrOpened { .. }
                    | LogEvent::Closed { .. }
            )
        })
        .map_or(record.updated_unix_ms, |entry| entry.unix_ms)
}

/// Give chat `to` `lines` as one message from `author`, starting its host when it is not
/// running. A chat of another repo hears the lines with this repo's name and no task chip,
/// which would link into that repo's tasks. True when the chat took the message.
pub(super) fn say_chat(
    own: &str,
    project: &str,
    exe: &Path,
    to: &str,
    mut lines: Vec<(String, Short)>,
    author: Author,
) -> bool {
    let sent = ChatDir::existing(to)
        .ok()
        .flatten()
        .context("the chat is gone")
        .and_then(|dir| {
            let (name, main) = super::project_by_id(&dir.project_id)?;
            if dir.project_id != own {
                for (line, short) in &mut lines {
                    short.text = format!("{project} {}", short.text);
                    short.task = None;
                    *line = format!("{project} {line}");
                }
            }
            let text = lines
                .iter()
                .map(|(line, _)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let short = match author {
                Author::Events => lines.iter().map(|(_, short)| short.clone()).collect(),
                _ => Vec::new(),
            };
            owner::say(
                &name,
                &main,
                exe,
                Some(to),
                super::launch_chat(&main),
                text,
                Some(author),
                short,
            )
        });
    sent.is_ok_and(|response| response.ok)
}

/// Whether a run wrote nothing to stdout; an unreadable file counts as output, so that the
/// lead still hears of the run.
fn stdout_empty(run: &RunRecord) -> bool {
    std::fs::metadata(&run.stdout_path).is_ok_and(|file| file.len() == 0)
}

/// A routine run that ended as an event line with the end of its output: what a routine that
/// prints wants the lead to read. ref: docs/tasks.md "Routines"
fn routine_line(run: &RunRecord) -> String {
    format!("{}{}", run.result_line(), output_ends(&run.final_output))
}

/// The most of a run's output the owner event holds: its end.
const EVENT_OUTPUT_CHARS: usize = 1500;
/// The most files an owner event links.
const EVENT_LINKS: usize = 3;
/// The second clause of an owner event line (`routine_event`), which `routine_for_owner` reads.
pub(super) const FOR_OWNER: &str = "for the owner";

/// A routine run's event for the owner, on one line, since the chat shows an event line only to
/// its first `; `: `routine nightly succeeded after 4 s; for the owner; output ends: <the last
/// 1,500 characters, newlines as ⏎>; files: [board.html](files/<path>) …`, a link to each file of
/// the main checkout the output names, which the web opens in its files page
/// (docs/web-client.md "Files"). ref: docs/tasks.md "Routines"
fn routine_event(run: &RunRecord, main: &Path) -> String {
    let mut line = format!("{}; {FOR_OWNER}", run.result_line());
    let output = run.final_output.trim();
    if !output.is_empty() {
        let skip = output.chars().count().saturating_sub(EVENT_OUTPUT_CHARS);
        let cut = if skip > 0 { "…" } else { "" };
        let end: String = output.chars().skip(skip).collect();
        line.push_str(&format!(
            "; output ends: {cut}{}",
            end.lines().collect::<Vec<_>>().join(" ⏎ ")
        ));
    }
    let links: Vec<String> = named_files(output, main)
        .iter()
        .map(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            format!("[{name}](files/{})", link_path(path))
        })
        .collect();
    if !links.is_empty() {
        line.push_str(&format!("; files: {}", links.join(" ")));
    }
    line
}

/// The files of the main checkout that `output` names, as paths relative to it: a word with a
/// `/` or a `.`, relative to the checkout or absolute inside it, never under `.git`.
fn named_files(output: &str, main: &Path) -> Vec<String> {
    let root = main.canonicalize().unwrap_or_else(|_| main.to_path_buf());
    let mut found: Vec<String> = Vec::new();
    let words = output.split(|c: char| c.is_whitespace() || "\"'`()[]<>,;=".contains(c));
    for word in words {
        let word = word.trim_end_matches(['.', ':']);
        if word.len() > 512 || !word.contains(['/', '.']) {
            continue;
        }
        let path = Path::new(word);
        let relative = match path.is_absolute() {
            true => match path
                .strip_prefix(&root)
                .or_else(|_| path.strip_prefix(main))
            {
                Ok(relative) => relative.to_path_buf(),
                Err(_) => continue,
            },
            false => path.to_path_buf(),
        };
        let normal = relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(name) if name != ".git"));
        let Some(text) = relative.to_str().filter(|_| normal) else {
            continue;
        };
        if found.iter().any(|known| known == text)
            || !std::fs::symlink_metadata(root.join(&relative)).is_ok_and(|meta| meta.is_file())
        {
            continue;
        }
        found.push(text.to_string());
        if found.len() == EVENT_LINKS {
            break;
        }
    }
    found
}

/// A relative path as a link's address: each byte outside `A-Z a-z 0-9 - . _ ~ /` as `%XX`.
fn link_path(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// "; its output ends:" and the last lines of `output`, indented, or nothing without output.
fn output_ends(output: &str) -> String {
    let lines: Vec<String> = ledger::tail_lines(output, DEPLOY_EVENT_LINES)
        .lines()
        .map(|line| format!("    {}", clip(line, EVENT_SUMMARY_CHARS)))
        .collect();
    match lines.is_empty() {
        true => String::new(),
        false => format!("; its output ends:\n{}", lines.join("\n")),
    }
}

/// The project's routines and runs as stored, without asking the scheduler; none when
/// unreadable.
pub(super) fn stored_routines(main: &Path) -> routines::ProjectRoutines {
    routines::canonical_project(main)
        .and_then(|project| routines::load(&routines::root(), &project))
        .unwrap_or_default()
}

/// The project's routine runs that ended, as wsxd's scheduler recorded them.
pub(super) fn finished_routine_runs(main: &Path) -> Vec<RunRecord> {
    stored_routines(main)
        .runs
        .into_values()
        .flatten()
        .filter(|run| run.finished_epoch.is_some())
        .collect()
}

/// The project's memory store, which holds the lead's notes as records.
pub(super) fn memory_store(
    project_id: &str,
    project: &str,
    main: &Path,
) -> anyhow::Result<wsx_core::memory::Store> {
    Ok(wsx_core::memory::Store::project(project_id, project, main)?)
}

/// A failed deploy or release as an event: it wakes the lead, who sees the end of the output and
/// tells the owner in a thread when it needs them; the owner's chat draws no row of it
/// (`chat_rows`), so a failure is never news in the chat itself. ref: docs/tasks.md "Chat host"
fn failed_deploy(record: &wsx_core::task::DeployRecord) -> (String, Short) {
    let failed = format!(
        "{} of {:.12} failed ({})",
        ledger::kind_name(record.kind),
        record.commit,
        wsx_core::routine::exit_words(record.exit),
    );
    let line = format!(
        "{failed}{}",
        output_ends(record.output.as_deref().unwrap_or_default())
    );
    (line, Short::plain(&failed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(state: &str, updated: u64) -> TaskRecord {
        serde_json::from_value(json!({
            "id": 7, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
            "default_branch": "main", "base": "abc", "branch": "wsx/t7", "working_copy": "/p-t",
            "pane_id": null, "adapter": "claude", "model": "m", "checks": [],
            "agent_session": null, "state": state, "revision": 0, "created_by": "owner",
            "created_unix_ms": 1, "updated_unix_ms": updated,
        }))
        .unwrap()
    }

    fn seen_of(record: &TaskRecord) -> Seen {
        Seen {
            state: record.state,
            revision: record.revision,
            answered: false,
        }
    }

    /// A closed task the service never saw open is reported when it ended after the last save
    /// (the service was down), and skipped when it ended before it (pruned from `seen` since),
    /// also when its record was written again after the save (`close` of a landed task).
    #[test]
    fn a_task_that_ends_while_the_service_is_down_is_reported() {
        let saved = 1_000;
        let open = record("working", 500);
        let (landed_down, landed_old) = (record("landed", 2_000), record("landed", 900));
        let landed_closed_after = record("landed", 3_000);
        let mut observed = BTreeMap::new();
        let seen = |record: &TaskRecord, ended: u64, observed: &BTreeMap<u32, Seen>| {
            already_seen(observed, record, &seen_of(record), || ended, saved)
        };
        assert!(!seen(&open, 0, &observed));
        assert!(!seen(&landed_down, 2_000, &observed));
        assert!(seen(&landed_old, 900, &observed));
        assert!(seen(&landed_closed_after, 900, &observed));
        // ^ Once observed, only a change is news; the pruned file has no say in the same run.
        observed.insert(7, seen_of(&landed_down));
        assert!(seen(&landed_down, 2_000, &observed));
        observed.insert(7, seen_of(&open));
        assert!(!seen(&landed_old, 900, &observed));
    }

    /// A failed deploy is an event that wakes the lead and carries the end of the output; a
    /// deploy's own words are the lead's, never a row of the owner's chat.
    #[test]
    fn a_failed_deploy_wakes_the_lead() {
        let record: wsx_core::task::DeployRecord = serde_json::from_value(json!({
            "kind": "deploy", "commit": "0123456789abcdef", "exit": 1, "unix_ms": 5,
            "duration_ms": 900, "output": "error: port 4699 in use\n",
        }))
        .unwrap();
        let (line, short) = failed_deploy(&record);
        assert!(Short::any_wakes(std::slice::from_ref(&short)), "{short:?}");
        assert!(
            line.starts_with("deploy of 0123456789ab failed (exit 1)"),
            "{line}"
        );
        assert!(line.contains("port 4699 in use"), "{line}");
    }
}
