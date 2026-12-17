//! `wsx task chat-host <chat>`: one chat's host in a hidden session in the chat's repo's main
//! checkout. It edits no project file but a commit of the owner's own changes on the owner's
//! yes; it answers from the ledger, acts through `wsx chat`, `wsx task` and `wsx project` commands and keeps notes in the
//! chat's folder. It only talks: the repo's service (`repo.rs`) hands it the events of its
//! tasks, and it leaves `CHAT_LINGER` after its queue is empty, started again by the next
//! message. ref: docs/tasks.md "Chat host", "Chats"

use super::agent::{
    self, new_session_id, Agent, AgentLine, Ask, Launch, Next, TurnResult, PROMPT_CACHE_MS,
};
use super::boundary::Boundary;
use super::claude::{account_env, config_root, project_skills, skills_link, skills_note};
use super::{broker, claude, floor, hosting, limit, notes};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::chats_rotate_limit;
use wsx_core::routine::RunRecord;
use wsx_core::runtime;
use wsx_core::task::chat;
use wsx_core::task::chat_host::{
    asked_for_owner, instructions_digest, pending_approvals, says_nothing, ApprovalLine, Quote,
    Thread, STOPPED_BY_OWNER,
};
use wsx_core::task::chat_host::{
    Author, ChatEntry, ChatEvent, ChatRequest, ChatResponse, ChatState, Level, LimitHold, Party,
    Seen, Short,
};
use wsx_core::task::compose;
use wsx_core::task::local;
use wsx_core::task::policy;
use wsx_core::task::replace::Binary;
use wsx_core::task::stall;
use wsx_core::task::status;
use wsx_core::task::store;
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread;
use wsx_core::task::view::{self, clip, project_tasks};
use wsx_core::task::{chats, owner, private_copy, Actor};
use wsx_core::task::{ledger, now_unix_ms, TaskRecord, TaskState, TurnUsage, MAX_MESSAGE_BYTES};

use wsx_core::task::owner::ACTOR_ENV;
const MAX_REQUEST_BYTES: u64 = 2 * MAX_MESSAGE_BYTES as u64;
const START_RETRY: Duration = Duration::from_secs(30);
/// The follow-up when a turn thought far more than it said. A turn about events may hold
/// nothing for the owner: it answers `-`. ref: docs/tasks.md "Reply text"
const THOUGHT_ASKED: &str = "Your answer to the owner was only in your thinking. Write it now as \
reply text, or reply - if it held nothing for the owner.";
/// The turn after a usage limit: the messages of the turn it ended got no answer yet.
const LIMIT_CONTINUE: &str = "The usage limit has reset. Answer the messages before this one \
that got no reply yet, then any below.";
/// The first turn after a failed sign-in works again; the held messages follow in full.
const AUTH_CONTINUE: &str = "The sign-in works again. These messages got no answer because the \
sign-in had failed (one may already be above, if the sign-in failed during its turn); answer each \
once, then any below.";
/// The first turn of a new conversation that takes over a held turn (errors in a row).
const SWITCH_CONTINUE: &str = "The earlier conversation stopped before it answered these \
messages; you continue in a new conversation. Answer them, then any below.";
/// What a stand-in is told. ref: docs/tasks.md "Agents"
const STAND_IN: &str = "You stand in for a project's runner for a short while, because its agent \
is at its usage limit. You have no tools: you cannot read files, start tasks or change anything. \
Answer the owner from the notes, the last exchanges and the ledger below, in a few short lines. \
Say what you do not know. Promise nothing. The manager's agent reads your reply and answers the \
owner itself when it returns; say so only if the owner asked for work.";
/// The context past which a chat on a model that may only answer starts afresh: half of the
/// 32768-token window the local model needs.
const LOCAL_ROTATE_TOKENS: u64 = 16_384;
/// How much of the notes a stand-in's prompt carries: the small model drowns in more.
const STAND_IN_NOTES_BYTES: usize = 4096;
/// A stand-in that has not answered by then has failed; a failed one is left alone this long.
const STAND_IN_TIMEOUT: Duration = Duration::from_secs(180);
const STAND_IN_RETRY_MS: u64 = 5 * 60_000;
const STAND_IN_LOOK: Duration = Duration::from_secs(10);
/// A stand-in answers the held messages together once the newest is this old: the owner's
/// burst of messages gets one reply, not one each.
const STAND_IN_SETTLE_MS: u64 = 20_000;
/// Agent errors in a row after which the conversation itself may be the cause.
const ERROR_ROTATE_ATTEMPTS: u32 = 3;
/// A chat's host leaves after this long with no message and no turn; `say` starts it again.
const CHAT_LINGER: Duration = Duration::from_secs(20);
/// A message in a handover: one line, clipped, so a quote never reads as a new message.
fn one_line(text: &str) -> String {
    clip(
        &text.split_whitespace().collect::<Vec<_>>().join(" "),
        HANDOVER_CHARS,
    )
}

/// The handover of a fresh conversation: this many last messages and replies, each clipped.
const HANDOVER_ENTRIES: usize = 8;
/// A quote by id reads this much of the log's end first, more until it reaches the id.
const QUOTE_READ_BYTES: u64 = 256 * 1024;
const HANDOVER_CHARS: usize = 600;
/// The owner's answers a handover carries, the newest kept first (`handover_answers`): at most
/// this many, in at most this many bytes, a third of the notes' 24 KiB.
const HANDOVER_ANSWERS: usize = 30;
const HANDOVER_ANSWER_BYTES: usize = 8 * 1024;
/// The ledger summary at the end of a turn's message: at most this many task lines.
const SUMMARY_ROWS: usize = 12;
const SUMMARY_TITLE_CHARS: usize = 60;

pub(super) enum Event {
    Request(ChatRequest, Sender<ChatResponse>),
    Agent(u64, Option<AgentLine>),
    Tick,
    /// The agent's `say --from-chat` reached a chat of this project or another project's
    /// first chat (`to` is the `Party` key).
    Sent {
        to: String,
        text: String,
        reply: bool,
    },
}

/// Answers this lead owes other projects' chats: one per message from one of them
/// that a turn delivered. A `say --from-chat --reply` spends one, so a reply is never
/// answered and a message is answered once. ref: docs/tasks.md "Chats"
type Owed = std::sync::Arc<std::sync::Mutex<BTreeMap<String, u32>>>;

/// `url.<base>.pushInsteadOf` with an empty prefix rewrites every push URL to `<base><url>`:
/// `git push` then answers "'remote-wsx-task-push' is not a git command".
const NO_PUSH_KEY: &str = "url.wsx-task-push::.pushInsteadOf";

struct ChatRunner {
    dir: ChatDir,
    project: String,
    main: PathBuf,
    /// `tasks.chats.adapter`: the headless adapter the lead runs on.
    adapter: String,
    /// A stand-in's call runs: which agent and when it began.
    stand_in: Option<(agent::Choice, Instant)>,
    /// A hold runs for hours: looking for a stand-in reads config and log, so not every tick.
    stand_in_look: Option<Instant>,
    model: String,
    /// `tasks.chats.eventModel`: the model of a turn with only events and no review due.
    event_model: Option<String>,
    /// The model the running agent process uses now.
    agent_model: String,
    /// The chat's goal (`chats::goal`) the running agent's instructions began with.
    agent_goal: String,
    /// Its agent's name (`chats::lead_name`) as they began with it.
    agent_name: String,
    /// The agent that runs works in a private chat's copy of the project (`private_copy`).
    agent_in_copy: bool,
    /// The owner's limit (`chats::Runs`); `rotate_limit` is the size that counts.
    rotate_tokens: Option<u64>,
    /// `tasks.chats.effort`, passed to every launch.
    effort: String,
    state: ChatState,
    events: Sender<Event>,
    agent: Option<Agent>,
    generation: u64,
    /// Logged messages not yet delivered, oldest first.
    queue: VecDeque<Queued>,
    /// The ids of the messages in the running turn.
    turn: Option<Vec<u64>>,
    /// The running turn holds only events or chats' replies, and nothing for the owner
    /// (`Batch::for_owner`): no owner message is steered into it, and a hold of it owes nothing.
    turn_events: bool,
    pane: Option<u64>,
    started: Instant,
    /// When a message was logged, or a turn ran.
    last_activity: Instant,
    /// The running turn's record (`stall::Turn`, `turn.json`): past its deadline with no line
    /// from the agent, the turn ends (`end_hung_turn`).
    turn_record: Option<stall::Turn>,
    /// The file this host runs from, and whether it must exec its replacement.
    binary: Option<Binary>,
    reexec: bool,
    owed: Owed,
    /// The policy of the agent that runs now, which the broker checks commands against.
    policy: broker::SharedPolicy,
    /// When the agent last failed to start a turn; the next try waits `START_RETRY`.
    start_failed: Option<Instant>,
    /// A chat host that is closed or idle: it leaves.
    leaving: bool,
    /// Asked for an answer that sat in thinking: not again until the owner writes.
    thought_asked: bool,
    /// A hand edit of `decisions.md` or `context.md` was said once; no second notice until the
    /// owner writes again or the views are whole.
    drift_said: bool,
}

/// The lead's lean project context in its notes folder. ref: docs/tasks.md "Memo"
pub(super) const CONTEXT_FILE: &str = "context.md";
/// The owner's decisions, one line each, appended by the lead as they are made.
pub(super) const DECISIONS_FILE: &str = "decisions.md";
/// A conversation idle past `PROMPT_CACHE_MS` lost Claude's prompt cache: past this context, a
/// fresh conversation costs less than the cold resume. Below it the resume keeps what a fresh
/// start loses (11-15 to 11-22: 27 of 32 wsx rotations were idle ones at 66k to 270k, and the
/// owner said "context broke again" a minute after one).
const IDLE_ROTATE_TOKENS: u64 = 150_000;
/// Changed instructions go to a warm conversation under this context as a message.
const INSTRUCTION_MESSAGE_TOKENS: u64 = 100_000;
// ^ The agent writes the notes: a link or a huge file must not reach the host's read.
const MAX_NOTES_READ: u64 = 256 * 1024;

/// A chat's instructions open with its name, and its goal when it has one, then the lead's: one
/// text for every chat. The main chat is the project's lead, with or without a goal (docs/tasks.md
/// "Lead"). `name` is the agent's own (`chats::lead_name`), which it signs what it sends to
/// another chat with.
fn chat_preamble(chat: Option<&str>, project: &str, goal: &str, name: &str) -> String {
    let goal = goal.trim();
    let signs = format!("Your name is {name}: sign what you send to another chat with it.");
    let who = match chat {
        Some(chat) => format!("You are {chat}, a chat of the project {project}. {signs}"),
        None => format!("You are the lead of the project {project}: its always-open chat. {signs}"),
    };
    let purpose = (!goal.is_empty()).then(|| format!("This chat's goal:\n{goal}"));
    let parts: Vec<String> = [who].into_iter().chain(purpose).collect();
    parts.join(" ") + "\n\n"
}

/// What a private chat's agent is told: why it cannot do what it cannot, and where it writes.
/// `copy`: its copy of the project at `main`, none when the project has no commit to copy.
/// ref: docs/tasks.md "Private chats"
fn private_note(dir: &Path, main: &Path, copy: Option<&Path>) -> String {
    let project = match copy {
        Some(copy) => format!(
            "Your working directory, {}, is your own copy of the project, a git clone: edit and \
             commit there. The project itself, {}, is read only for you; the owner reads your \
             copy's changes against it and applies or drops them.",
            copy.display(),
            main.display()
        ),
        None => "The project's files are read only for you: say what to change, and the owner \
                 moves it out."
            .into(),
    };
    format!(
        "This chat is private: it runs on this Mac's own model and its words stay here. You \
         message no other chat, write no memory and open no task; your reach is the owner. You \
         write only inside {} (its `tmp` is your TMPDIR), where no other agent reads. {project} \
         You have no network but your model's.",
        dir.display()
    )
}

/// The lead's boundary profile as text. ref: scripts/test-manager-boundary.py
pub fn print_profile(project: &str, main: &Path, untrusted: bool) -> Result<()> {
    let project_id = store::project_id(project, main);
    let dir = chats::open_main(&project_id)?;
    let (trust, adapter) = match untrusted {
        true => (policy::Trust::Untrusted, "pi"),
        false => (policy::Trust::Trusted, "claude"),
    };
    let policy = policy::Policy::of(trust, policy::Role::Lead, None);
    print!(
        "{}",
        Boundary::manager(main, &dir.path, policy)?
            .adapter(adapter, None)
            .broker(&dir.broker_path())
            .profile()
    );
    Ok(())
}

pub fn run(chat: &str) -> Result<()> {
    let dir = chats::open_chat(chat)?;
    let project_id = dir.project_id.clone();
    let (project, main) = super::project_by_id(&project_id)?;
    let settings = load_task_config(&main).map_err(|error| anyhow::anyhow!(error))?;
    let listener = hosting::bind(&dir.socket_path())?;
    let brokered = hosting::bind(&dir.broker_path())?;
    // ^ Before anything reads the log: a log of before stored places is rewritten once (goes with
    // `chat_migrate` once no log line holds `"to":[`, docs/design/chat-places.md), and each task
    // gets its topic and its own thread's entries move into it (`chat_topics`).
    for problem in wsx_core::task::chat_migrate::sweep(Some(&dir.chat)).problems {
        eprintln!("{problem}");
    }
    let state = dir.read_state()?;
    let chats::Runs {
        adapter,
        model,
        event_model,
        rotate_tokens,
    } = chats::runs_on(&dir, &settings);
    let (events, receiver) = channel();
    let mut runner = ChatRunner {
        dir,
        project,
        main,
        adapter,
        stand_in: None,
        stand_in_look: None,
        model,
        effort: settings.chats_effort,
        event_model,
        agent_model: String::new(),
        agent_goal: String::new(),
        agent_name: String::new(),
        agent_in_copy: false,
        rotate_tokens,
        state,
        events: events.clone(),
        agent: None,
        generation: 0,
        queue: VecDeque::new(),
        turn: None,
        turn_events: false,
        pane: hosting::own_pane(),
        started: Instant::now(),
        last_activity: Instant::now(),
        turn_record: None,
        binary: Binary::capture(),
        reexec: false,
        owed: Owed::default(),
        policy: broker::SharedPolicy::default(),
        start_failed: None,
        leaving: false,
        thought_asked: false,
        drift_said: false,
    };
    runner.restore()?;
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
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    let folder = runner.main.clone();
    let (own, project_id, owed, sent, actor) = (
        runner.project.clone(),
        runner.dir.project_id.clone(),
        runner.owed.clone(),
        events.clone(),
        runner.actor(),
    );
    let policy = runner.policy.clone();
    std::thread::spawn(move || {
        broker::serve_chat(
            brokered,
            broker::ChatBroker {
                exe,
                fallback_cwd: folder,
                own,
                project_id,
                actor: actor.into(),
                owed,
                policy,
            },
            move |to, text, reply| {
                let _ = sent.send(Event::Sent { to, text, reply });
            },
        )
    });
    std::thread::spawn(move || {
        while events.send(Event::Tick).is_ok() {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    runner.say(&format!(
        "{} of {} in {}",
        runner.dir.name(),
        runner.project,
        runner.main.display()
    ));
    runner.report(runtime::AgentState::Idle);
    runner.run(receiver)?;
    if runner.leaving {
        // ^ The sockets go first: a `say` during the agent's stop (up to 5 s) starts the next
        // host, which refuses to bind while this one still accepts on the same path.
        let _ = std::fs::remove_file(runner.dir.socket_path());
        let _ = std::fs::remove_file(runner.dir.broker_path());
        if let Some(agent) = runner.agent.take() {
            agent.stop();
        }
        return Ok(());
    }
    if let (true, Some(binary)) = (runner.reexec, &runner.binary) {
        if let Some(agent) = runner.agent.take() {
            agent.stop();
        }
        let _ = std::fs::remove_file(runner.dir.socket_path());
        let _ = std::fs::remove_file(runner.dir.broker_path());
        let error = binary.exec();
        anyhow::bail!("cannot start the replaced wsx binary: {error}");
    }
    Ok(())
}

/// A message waiting for a turn.
struct Queued {
    id: u64,
    from: Author,
    text: String,
    /// It starts a turn of its own (`Short::wakes`).
    wakes: bool,
    /// A chat's answer to a question asked for the owner (`ChatEvent::Message::for_owner`).
    answers_owner: bool,
}

impl Queued {
    /// It is reason enough for a turn: anything but an event that needs no judgment.
    fn needs_turn(&self) -> bool {
        self.from != Author::Events || self.wakes
    }
}

/// The messages of one lead turn, taken off the queue by `take_batch`.
struct Batch {
    /// The author the turn answers.
    first: Author,
    ids: Vec<u64>,
    text: String,
    /// What left the queue, to put back when the agent does not start.
    taken: Vec<Queued>,
    /// A routine event for the owner, or a chat's answer to the owner's question, is among
    /// them.
    for_owner: bool,
}

/// The heading of a message in the turn's text.
fn author_heading(author: &Author) -> String {
    match author {
        Author::Owner => "Owner".to_string(),
        Author::Events => "Events".to_string(),
        Author::Recap => "Recap request from wsx".to_string(),
        // ^ A chat's, this project's lead's or another project's message is answered once
        // (docs/tasks.md "Chats").
        Author::Peer { from, reply } => {
            let who = match from {
                Party::Chat(name) => format!("Chat {name}"),
            };
            match reply {
                true => format!("{who} replies"),
                false => who,
            }
        }
    }
}

impl ChatRunner {
    fn run(&mut self, receiver: Receiver<Event>) -> Result<()> {
        while let Ok(event) = receiver.recv() {
            match event {
                Event::Request(request, reply) => {
                    let _ = reply.send(self.handle(request));
                }
                Event::Agent(generation, line) if generation == self.generation => {
                    self.on_agent(line)
                }
                Event::Agent(..) => {}
                Event::Tick
                    if self
                        .stand_in
                        .as_ref()
                        .is_some_and(|(_, began)| began.elapsed() >= STAND_IN_TIMEOUT) =>
                {
                    self.stand_in_done(None)
                }
                Event::Tick => {
                    self.end_hung_turn();
                    self.leave_when_done()
                }
                Event::Sent { to, text, reply } => self.log(ChatEvent::Sent { to, text, reply }),
            }
            if self.turn.is_none() {
                self.next_turn();
            } else {
                self.last_activity = Instant::now();
            }
            if self.reexec {
                std::thread::sleep(Duration::from_millis(200));
                return Ok(());
            }
            if self.leaving {
                return Ok(());
            }
        }
        Ok(())
    }

    fn handle(&mut self, request: ChatRequest) -> ChatResponse {
        let busy = self.turn.is_some();
        match request {
            ChatRequest::Status => ChatResponse {
                ok: true,
                id: None,
                busy,
                binary: self.binary.clone(),
                message: format!("{} message(s) waiting", self.queue.len()),
            },
            ChatRequest::Say {
                text,
                from,
                short,
                quote,
                thread,
            } => {
                // ^ `from: None` is the owner typing in this chat; forwarded words name `Owner`.
                let typed = from.is_none();
                let from = from.unwrap_or(Author::Owner);
                match self.accept(from, typed, text, short, quote, thread) {
                    Ok(id) => ChatResponse {
                        ok: true,
                        id: Some(id),
                        busy,
                        binary: None,
                        message: if busy {
                            "the chat's running turn takes it, or its next turn".into()
                        } else {
                            "sent to the chat".into()
                        },
                    },
                    Err(error) => ChatResponse {
                        ok: false,
                        id: None,
                        busy,
                        binary: None,
                        message: format!("{error:#}"),
                    },
                }
            }
            ChatRequest::Post { event, text, level } => {
                let refusal = match (busy, text.trim().is_empty(), text.len() > MAX_MESSAGE_BYTES) {
                    (true, ..) => Some("a chat turn runs"),
                    (_, true, _) => Some("the text is empty"),
                    (.., true) => Some("the text is larger than the limit"),
                    _ => None,
                };
                if refusal.is_none() {
                    self.post(event, text, level);
                    // ^ As a message: the host answers before it can leave (`owner::send_starting`).
                    self.last_activity = Instant::now();
                }
                ChatResponse {
                    ok: refusal.is_none(),
                    id: None,
                    busy,
                    binary: None,
                    message: refusal.unwrap_or("posted to the chat").into(),
                }
            }
            ChatRequest::Stop => ChatResponse {
                ok: true,
                id: None,
                busy,
                binary: None,
                message: self.stop_by_owner(),
            },
            // ^ A check-in belongs to the chat that set it and the repo's service fires it.
            ChatRequest::Checkin { .. } => ChatResponse {
                ok: false,
                id: None,
                busy,
                binary: None,
                message: "a check-in goes to the repo's service".into(),
            },
        }
    }

    /// Write to the owner with no turn: a delivered events message, so that no restart hands it
    /// to the agent, and the reply to it, which the web pushes. The reply
    /// has no usage and is marked `post`, which the chats read.
    fn post(&mut self, event: String, text: String, level: Option<Level>) {
        let id = self.next_id();
        self.log(ChatEvent::Message {
            id,
            from: Author::Events,
            text: event,
            short: Vec::new(),
            quote: None,
            for_owner: Vec::new(),
            thread: None,
        });
        self.log(ChatEvent::Delivered { ids: vec![id] });
        let reply = self.next_id();
        self.log(ChatEvent::Reply {
            id: reply,
            answers: vec![id],
            text,
            usage: None,
            quiet: false,
            asks: false,
            provisional: None,
            level,
            post: true,
            quote: None,
            thread: None,
            see: None,
            about: None,
        });
    }

    /// The first failed turn of a hold (an agent error, a 403, a hung turn, a failed sign-in) or
    /// a turn whose agent ended reaches the owner at once: a post at level bad, which the web
    /// pushes, with the reason, the retry and the open tasks. A usage limit and a move to a
    /// fallback post none: a stand-in or the next agent answers. ref: docs/tasks.md "Chat host"
    fn alert_failed(&mut self, reason: &str, until_ms: Option<u64>) {
        let records: Vec<TaskRecord> = project_tasks(&self.dir.project_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(_, record)| record.ok())
            .collect();
        let (count, states) = open_counts(&records);
        let open = match count {
            0 => "No task is open.".to_string(),
            1 => format!("1 open task: {states}."),
            n => format!("{n} open tasks: {states}."),
        };
        let retry = until_ms.map_or(String::new(), |until| {
            format!(
                " It tries again at {}.",
                status::resume_time(until, now_unix_ms())
            )
        });
        let text = format!("{}.{retry} {open}", reason.trim_end_matches('.'));
        self.post("turn failed".into(), text, Some(Level::Bad));
    }

    /// Queue again what no turn ended with (`thread::to_queue`), and note a move or fork that
    /// did not finish.
    /// ^ No event is lost across a restart: a change reported in no logged message is
    /// found again because `seen` is saved only when its message is logged, and a limit hold
    /// keeps its own ids, which the turn after the limit delivers.
    fn restore(&mut self) -> Result<()> {
        let log = self.dir.read_log()?;
        // ^ The router's messages are another chat's; one whose move or fork the host did not
        // see through (it stopped first) is noted, and the owner says it again.
        for (at, entry) in log.iter().enumerate() {
            let ChatEvent::Routed { message, to } = &entry.event else {
                continue;
            };
            let settled = log[at..].iter().any(|later| match &later.event {
                ChatEvent::Forked { message: m, .. } | ChatEvent::MoveFailed { message: m, .. } => {
                    m == message
                }
                ChatEvent::ForkUndone { to: undone } => undone == to,
                _ => false,
            });
            if !settled {
                self.log(ChatEvent::MoveFailed {
                    to: to.clone(),
                    message: *message,
                    reason: "wsx stopped before it got there".into(),
                });
            }
        }
        let held = self.state.limit.as_ref().map_or(&[][..], |hold| &hold.ids);
        let queued = thread::to_queue(&log, held);
        for entry in log {
            if let ChatEvent::Message {
                id,
                from,
                text,
                short,
                for_owner,
                ..
            } = entry.event
            {
                if queued.contains(&id) {
                    let wakes = Short::any_wakes(&short);
                    self.enqueue(Queued {
                        id,
                        from,
                        text,
                        wakes,
                        answers_owner: !for_owner.is_empty(),
                    });
                }
            }
        }
        Ok(())
    }

    fn approval_lines(&self) -> Vec<ApprovalLine> {
        store::read_approvals(&self.dir.project_id).unwrap_or_default()
    }

    /// A chat's host leaves when its chat is closed, or after `CHAT_LINGER` with no message
    /// and no turn: an idle chat costs no agent and no pane.
    fn leave_when_done(&mut self) {
        let closed = !chats::is_open(&self.dir);
        let idle = self.turn.is_none()
            && !self.work_waiting()
            && self.state.limit.is_none()
            && self.last_activity.elapsed()
                >= wsx_core::task::test_secs("WSX_TEST_CHAT_LINGER_SECS", CHAT_LINGER);
        if closed || idle {
            self.say(match closed {
                true => "the chat is closed: its host leaves",
                false => "idle: the chat's host leaves until the next message",
            });
            self.leaving = true;
        }
    }

    /// Who the agent's commands act as (`WSX_TASK_ACTOR`): the lead, or the chat.
    fn actor(&self) -> Actor {
        Actor::Chat(self.dir.name().to_string())
    }

    /// Log a message and queue it; owner messages go before events.
    /// `typed`: the owner wrote it in this chat, so the router's rules apply; words a fork or a
    /// move forwards are not routed again.
    fn accept(
        &mut self,
        from: Author,
        typed: bool,
        text: String,
        short: Vec<Short>,
        mut quote: Option<Quote>,
        mut thread: Option<Thread>,
    ) -> Result<u64> {
        if from != Author::Owner {
            (quote, thread) = (None, None);
        }
        // ^ A quote of a To check item (`Quote::Check`) is from a page of before looks: the words stand alone.
        if matches!(quote, Some(Quote::Check { .. })) {
            quote = None;
        }
        self.place(&mut quote, &mut thread);
        if text.trim().is_empty() {
            anyhow::bail!("the message is empty");
        }
        if text.len() > MAX_MESSAGE_BYTES {
            anyhow::bail!("the message is larger than the limit of {MAX_MESSAGE_BYTES} bytes");
        }
        // ^ The router: `/new <name>` sends the owner's message on; this chat logs it
        // as delivered and takes no turn on it (docs/tasks.md "Router").
        if typed {
            if let Some(route) = chats::route_rule(&text)? {
                return self.route_away(route, text, short, quote);
            }
        }
        // ^ The owner's own words end the project's stop. ref: docs/tasks.md "Stop all"
        if typed && from == Author::Owner {
            if let Err(error) = store::set_project_stopped(&self.dir.project_id, false) {
                self.say(&format!("cannot end the project's stop: {error:#}"));
            }
        }
        let id = self.next_id();
        let wakes = Short::any_wakes(&short);
        // ^ Here, while the log still holds the question: the chat's window may not.
        let for_owner = match &from {
            Author::Peer { from, reply: true } => asked_for_owner(&self.dir.read_log()?, from),
            _ => Vec::new(),
        };
        let answers_owner = !for_owner.is_empty();
        self.dir.append(ChatEvent::Message {
            id,
            from: from.clone(),
            text: text.clone(),
            short,
            quote,
            for_owner,
            thread,
        })?;
        self.last_activity = Instant::now();
        // ^ The first owner message of a chat with no goal is its goal, as a fork's words are.
        // An agent that began with no goal has the message itself: it does not start again on it.
        if from == Author::Owner && chats::goal(&self.dir).trim().is_empty() {
            let goal = owner::fork_goal(&text);
            match chats::set_goal(&self.dir.chat, &goal) {
                Ok(()) if self.agent_goal.is_empty() => self.agent_goal = goal,
                Ok(()) => {}
                Err(error) => self.say(&format!("cannot set the chat's goal: {error:#}")),
            }
        }
        self.drift_said &= from != Author::Owner;
        self.thought_asked &= from != Author::Owner;
        // ^ The owner may have just signed in again: a sign-in hold tries at once.
        if from == Author::Owner {
            if let Some(hold) = self.state.limit.as_mut().filter(|hold| hold.auth) {
                hold.until_ms = hold.until_ms.min(now_unix_ms());
                self.save();
            }
        }
        self.enqueue(Queued {
            id,
            from,
            text,
            wakes,
            answers_owner,
        });
        Ok(id)
    }

    /// Log the owner's message as delivered here, then send it on along `route` from its own
    /// thread (a chat's host may take a while to start): a fork into a new chat, or a move to an
    /// open chat of any project. A name used before is refused at once, with nothing logged.
    fn route_away(
        &mut self,
        route: chats::Route,
        text: String,
        short: Vec<Short>,
        quote: Option<Quote>,
    ) -> Result<u64> {
        let chats::Route::New { name, .. } = &route;
        if store::chats_root().join(name).exists() {
            anyhow::bail!("chat {name} was opened before: a fork needs a new name");
        }
        let id = self.next_id();
        // ^ `Routed` first: a restart between the two finds no message to take.
        let chats::Route::New { name: to, .. } = &route;
        let to = to.clone();
        self.dir.append(ChatEvent::Routed { message: id, to })?;
        self.dir.append(ChatEvent::Message {
            id,
            from: Author::Owner,
            text,
            short,
            quote,
            for_owner: Vec::new(),
            thread: None,
        })?;
        self.last_activity = Instant::now();
        let (origin, project, main) = (self.dir.clone(), self.project.clone(), self.main.clone());
        std::thread::spawn(move || {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let (to, sent) = match route {
                chats::Route::New { name, text } => {
                    let sent = owner::fork(
                        (&project, &main),
                        &exe,
                        super::launch_chat(&main),
                        &origin,
                        id,
                        text,
                        &name,
                        None,
                    );
                    (name, sent.map(|_| ()))
                }
            };
            // ^ A fork that failed after its start notes `fork_undone` itself; any other failure is
            // noted here.
            if let Err(error) = sent {
                let undone = |entry: &ChatEntry| matches!(&entry.event, ChatEvent::ForkUndone { to: undone } if *undone == to);
                if !matches!(origin.read_log(), Ok(log) if log.iter().any(undone)) {
                    let _ = origin.append(ChatEvent::MoveFailed {
                        to,
                        message: id,
                        reason: format!("{error:#}"),
                    });
                }
            }
        });
        Ok(id)
    }

    /// Owner messages go first, then other chats', then events.
    fn enqueue(&mut self, message: Queued) {
        let rank = |author: &Author| match author {
            Author::Owner => 0,
            Author::Peer { .. } => 1,
            Author::Events => 2,
            Author::Recap => 3,
        };
        let at = self
            .queue
            .iter()
            .position(|queued| rank(&queued.from) > rank(&message.from))
            .unwrap_or(self.queue.len());
        self.queue.insert(at, message);
    }

    /// A message of a chat or a chat is answered once (docs/tasks.md "Chats").
    fn owe(&self, author: &Author) {
        let Author::Peer { from, reply: false } = author else {
            return;
        };
        *self
            .owed
            .lock()
            .expect("owed lock")
            .entry(from.key())
            .or_default() += 1;
    }

    fn next_id(&mut self) -> u64 {
        self.state.next_id += 1;
        self.save();
        self.state.next_id
    }

    /// The messages of the next turn, off the queue: those of the first author that wakes the
    /// lead, then the events that need no judgment, which go along after them.
    fn take_batch(&mut self) -> Batch {
        let first = self
            .queue
            .iter()
            .find(|queued| queued.needs_turn())
            .or(self.queue.front())
            .map_or(Author::Owner, |queued| queued.from.clone());
        let mut ids = Vec::new();
        let mut text = String::new();
        let mut said = String::new();
        // ^ Events that need no judgment go along with a turn that runs anyway, after its
        // own messages.
        let mut along = Vec::new();
        // ^ What left the queue, to put back when the agent does not start.
        let mut taken = Vec::new();
        let mut for_owner = false;
        // ^ The last `#<n> <state> r<k>` line of each task in the turn's events.
        let mut heads: BTreeMap<u32, (String, u32)> = BTreeMap::new();
        if first != Author::Events {
            while let Some(at) = self.queue.iter().position(|queued| !queued.needs_turn()) {
                along.push(self.queue.remove(at).expect("position is in the queue"));
            }
        }
        // ^ An owner message is named with its place and what it quotes.
        let owners: Vec<u64> = self
            .queue
            .iter()
            .filter(|queued| queued.from == Author::Owner)
            .map(|queued| queued.id)
            .collect();
        let log = match first {
            Author::Owner => self.log_of(&owners),
            _ => Vec::new(),
        };
        while self
            .queue
            .front()
            .is_some_and(|queued| queued.from == first)
        {
            let queued = self.queue.pop_front().expect("checked above");
            let (id, body) = (queued.id, &queued.text);
            let heading = author_heading(&queued.from);
            for_owner |= queued.answers_owner
                || (queued.from == Author::Events && body.lines().any(routine_for_owner));
            if queued.from == Author::Events {
                heads.extend(body.lines().filter_map(event_head));
            }
            let named = match queued.from {
                Author::Owner => named(&log, id),
                _ => format!("message {id}"),
            };
            text.push_str(&format!("{heading} ({named}):\n{body}\n\n"));
            if queued.from == Author::Owner {
                said.push_str(body);
                said.push('\n');
            }
            ids.push(id);
            taken.push(queued);
        }
        // ^ The small model that may only answer gets no more words after the question.
        if !said.is_empty() && !self.answers_only() {
            text.push_str(&self.memory_matching(&said));
        }
        // ^ Events that go along must not take the owner's answer: a fresh turn of 2284 with
        // two events answered only the events.
        if first == Author::Owner && !along.is_empty() {
            let owner = ids.iter().map(u64::to_string).collect::<Vec<_>>();
            text.push_str(&format!(
                "Answer message{} {} first.\n\n",
                if owner.len() > 1 { "s" } else { "" },
                owner.join(", ")
            ));
        }
        for queued in along {
            let (id, body) = (queued.id, &queued.text);
            heads.extend(body.lines().filter_map(event_head));
            text.push_str(&format!("Events (message {id}):\n{body}\n\n"));
            ids.push(id);
            taken.push(queued);
        }
        if let Some(since) = self.since_then(&heads) {
            text.push_str(&format!("{since}\n\n"));
        }
        Batch {
            first,
            ids,
            text,
            taken,
            for_owner,
        }
    }

    /// "since then: #426 working r1, #427 landed r1": the tasks of the turn's events that are
    /// in another state or revision now than their last `#<n> <state> r<k>` line says. A turn
    /// reads events minutes or hours after wsx wrote them (on 11-13 three limit waits were
    /// read 25 min after the limit ended and relayed as current): the line that says what
    /// holds now is wsx's, read at the turn's start. None when nothing changed.
    /// ref: docs/tasks.md "Chat host" (Events)
    fn since_then(&self, heads: &BTreeMap<u32, (String, u32)>) -> Option<String> {
        if heads.is_empty() {
            return None;
        }
        let tasks = project_tasks(&self.dir.project_id).unwrap_or_default();
        let changed: Vec<String> = heads
            .iter()
            .filter_map(|(id, (word, revision))| {
                let record = tasks
                    .iter()
                    .filter_map(|(_, record)| record.as_ref().ok())
                    .find(|record| record.id == *id)?;
                let now = record.state.as_str();
                if (now, record.revision) == (word.as_str(), *revision) {
                    return None;
                }
                let on = match (&record.waiting, record.state) {
                    (Some(waiting), TaskState::Waiting) => format!(" on {}", waiting.on.as_str()),
                    _ => String::new(),
                };
                Some(format!("#{id} {now} r{}{on}", record.revision))
            })
            .collect();
        match changed.is_empty() {
            true => None,
            false => Some(format!("since then: {}", changed.join(", "))),
        }
    }

    fn next_turn(&mut self) {
        // ^ A start that failed waits: its messages are back in the queue.
        if self
            .start_failed
            .is_some_and(|failed| failed.elapsed() < START_RETRY)
        {
            return;
        }
        // ^ A replaced binary: exec it before this turn, also while a hold waits, so a fix
        // to the wait reaches a held host. The messages stay logged and not delivered, so
        // the new host queues them again (`restore`); a hold stays in the state.
        if (self.state.limit.is_some() || self.work_waiting())
            && self.binary.as_ref().is_some_and(Binary::replaced)
        {
            self.say("the wsx binary was replaced: the chat restarts with it");
            self.reexec = true;
            return;
        }
        // ^ A stopped project starts no turn: the owner's next message ends the stop as it
        // comes in (`accept`), and what waited goes with it. ref: docs/tasks.md "Stop all"
        if store::project_stopped(&self.dir.project_id) {
            return;
        }
        if self.choose_agent() {
            return;
        }
        let held = self.state.limit.clone();
        if held.is_none() && !self.work_waiting() {
            return;
        }
        let Batch {
            first,
            ids,
            mut text,
            taken,
            for_owner,
        } = self.take_batch();
        // ^ The limit preface is no owner message: a held turn is events-only when its
        // held and its new messages all are. Another lead's or a chat's reply is used, not
        // answered: like events. ref: docs/tasks.md "Chat host"
        let events_only = held.as_ref().is_none_or(|hold| hold.events)
            && if ids.is_empty() {
                held.is_some()
            } else {
                matches!(first, Author::Events | Author::Peer { reply: true, .. })
            };
        match &held {
            // ^ A wait no turn met: no message waits for an answer.
            Some(hold) if hold.ids.is_empty() => {}
            Some(hold) if hold.switched => {
                text = format!(
                    "{SWITCH_CONTINUE}\n\n{}{text}",
                    self.held_messages(&hold.ids)
                )
            }
            // ^ A failed sign-in ends the turn before any model call, and whether the conversation
            // kept the message is the client's matter: the held messages go again in full.
            Some(hold) if hold.auth => {
                text = format!("{AUTH_CONTINUE}\n\n{}{text}", self.held_messages(&hold.ids))
            }
            Some(_) => text = format!("{LIMIT_CONTINUE}\n\n{text}"),
            None => {}
        }
        // ^ The ids of its last reply: a quote names a message by id, and the agent never sees
        // the ids of its own replies. Older ones: `wsx chat read`.
        let answers_only = self.answers_only();
        if !self.state.last_replies.is_empty() && !events_only && !answers_only {
            let said: Vec<String> = self
                .state
                .last_replies
                .iter()
                .map(|(id, thread)| format!("{id} ({})", compose::place_words(*thread)))
                .collect();
            text.push_str(&format!("Your last reply: {}.\n\n", said.join(", ")));
        }
        if !answers_only {
            text.push_str(&self.open_questions());
        }
        if std::mem::take(&mut self.state.provisional) {
            text = self.provisional_note() + &text;
        }
        let again = held.as_ref().map_or(&[][..], |hold| &hold.ids);
        if let Err(error) = self.send_turn(text.trim_end(), events_only, (again, &taken)) {
            self.say(&format!("cannot start the chat agent: {error:#}"));
            // ^ One `stopped` entry for a run of failures. A start that failed logged no
            // delivery; a send that failed logged one no reply answers, which `restore` queues.
            self.put_back(taken);
            if self.start_failed.replace(Instant::now()).is_none() {
                let reason = format!("cannot start the chat agent: {error:#}");
                self.log(ChatEvent::Stopped {
                    reason: reason.clone(),
                });
                let retry = now_unix_ms() + START_RETRY.as_millis() as u64;
                self.alert_failed(&reason, Some(retry));
            }
            return;
        }
        self.start_failed = None;
        // ^ A sign-in hold logged no pause, so it logs no resume: the chat reads a `limit`
        // without a time as the end of a hold (`waiting_ids`), and each retry would say it.
        if held
            .as_ref()
            .is_some_and(|hold| !hold.switched && !hold.auth)
        {
            self.log(self.limit_entry(None, now_unix_ms()));
        }
        let mut turn = held.map(|hold| hold.ids).unwrap_or_default();
        turn.extend(ids);
        self.turn = Some(turn);
        // ^ A turn with something for the owner (`Batch::for_owner`) is not events only; the model
        // choice stays with `events_only`.
        self.turn_events = events_only && !for_owner;
        self.report(runtime::AgentState::Working);
    }

    /// What a turn or a steer took reached the agent: a peer's message is owed one answer, and
    /// the log marks the ids delivered. `again`: those of a held turn, whose messages are in a
    /// turn again and read as such until its reply.
    fn delivered(&mut self, again: &[u64], taken: &[Queued]) {
        for queued in taken {
            self.owe(&queued.from);
        }
        let ids: Vec<u64> = (again.iter().copied())
            .chain(taken.iter().map(|queued| queued.id))
            .collect();
        if !ids.is_empty() {
            self.log(ChatEvent::Delivered { ids });
        }
    }

    /// The messages go back to the front, in order, for the next try.
    fn put_back(&mut self, taken: Vec<Queued>) {
        for item in taken.into_iter().rev() {
            self.queue.push_front(item);
        }
    }

    /// The owner's messages that came during a turn go into it at its next tool call, so one
    /// thought written as several messages gets one reply. Not while the agent writes its last
    /// text (a steer then runs a second turn), in a turn of only events, or in a stand-in's call:
    /// those messages wait for the next turn. ref: docs/tasks.md "Chat host" (Messages during a turn)
    fn steer_waiting(&mut self) {
        let owner_waits = self
            .queue
            .front()
            .is_some_and(|queued| queued.from == Author::Owner);
        if !owner_waits || self.turn.is_none() || self.turn_events || self.stand_in.is_some() {
            return;
        }
        let Batch {
            ids, text, taken, ..
        } = self.take_batch();
        let sent = self
            .agent
            .as_mut()
            .context("the chat agent is not running")
            .and_then(|agent| agent.send(text.trim_end()));
        if let Err(error) = sent {
            // ^ The next turn takes them; the agent's own end is reported by its stream.
            self.say(&format!(
                "cannot hand a message to the running turn: {error:#}"
            ));
            return self.put_back(taken);
        }
        self.delivered(&[], &taken);
        if let Some(turn) = &mut self.turn {
            turn.extend(ids);
        }
    }

    /// The model of a turn: `eventModel` for one with only events, else the lead's.
    /// ref: docs/tasks.md "Chat host"
    fn turn_model(&self, events_only: bool) -> String {
        match &self.event_model {
            Some(model) if events_only => model.clone(),
            _ => self.model.clone(),
        }
    }

    fn work_waiting(&self) -> bool {
        self.queue.iter().any(Queued::needs_turn)
    }

    /// Before every turn, the one rule of where the lead goes (`agent::next`): a hold on the
    /// own account's record while it refuses turns (a limit or a failed sign-in), which ends
    /// when the record does. Only with a turn to run. True while the turn waits: a hold on an
    /// error's backoff waits on its time, one on the account on its record, and the stand-in
    /// answers the owner meanwhile. ref: docs/tasks.md "Agents"
    fn choose_agent(&mut self) -> bool {
        let now = now_unix_ms();
        // ^ The own account's probe, whatever agent runs now.
        if self.adapter == "claude" {
            claude::probe_account();
        }
        let held = self.state.limit.clone();
        if held.is_none() && !self.work_waiting() {
            return false;
        }
        let hold = held.as_ref().filter(|hold| now < hold.until_ms);
        if hold.is_some_and(|hold| !hold.account) {
            self.stand_in();
            return true;
        }
        let (ids, events) = held.map_or((Vec::new(), true), |hold| (hold.ids, hold.events));
        match self.next(Ask::Look, now) {
            Next::Stay => {
                if let Some(hold) = self.state.limit.as_mut().filter(|hold| now < hold.until_ms) {
                    hold.until_ms = now;
                    let why = if hold.auth {
                        "the sign-in is tried again"
                    } else {
                        "the usage limit has lifted"
                    };
                    self.say(&format!("{why}: the chat continues"));
                    self.save();
                }
                false
            }
            Next::Wait(until_ms) => {
                let announce = self.state.limit.is_none();
                let auth = store::sign_in_failed_until(&self.account(), now).is_some();
                self.hold_on_account(until_ms, 0, ids, events, announce, auth);
                self.ask_sign_in();
                self.stand_in();
                true
            }
        }
    }

    /// Where the lead goes (`agent::next`): its own agent is `tasks.chats.adapter` and `model`.
    fn next(&self, ask: Ask, now: u64) -> Next {
        agent::next((&self.adapter, &self.model), ask, now)
    }

    /// The account refused the turn (a usage limit or a failed sign-in, on record until
    /// `until_ms`, the `attempt`-th in a row); the turn's `ids` are held. `auth`: the turn's
    /// result says which, whatever the record reads by now. ref: docs/tasks.md "Agents"
    fn refused(&mut self, until_ms: u64, attempt: u32, ids: Vec<u64>, auth: bool, now: u64) {
        let events = self.turn_events;
        self.say(&limit::wait_reason(
            &self.adapter,
            &self.account(),
            until_ms,
            now,
        ));
        self.hold_on_account(until_ms, attempt, ids, events, true, auth);
    }

    /// Hold the turn `ids` on the own account until its record ends (`until_ms` as it reads
    /// now); `announce` logs the hold's `limit` entry. ref: docs/tasks.md "Agents"
    fn hold_on_account(
        &mut self,
        until_ms: u64,
        attempt: u32,
        ids: Vec<u64>,
        events: bool,
        announce: bool,
        auth: bool,
    ) {
        // ^ A sign-in's try must run in a new process: the running one keeps its credentials.
        if let Some(agent) = auth.then(|| self.agent.take()).flatten() {
            agent.stop();
        }
        let before = self.state.limit.as_ref();
        self.state.limit = Some(LimitHold {
            until_ms,
            attempt,
            ids,
            events,
            switched: before.is_some_and(|hold| hold.switched),
            auth,
            untold: before.and_then(|hold| hold.untold.clone()),
            account: true,
        });
        self.save();
        // ^ A `limit` entry names a reset the owner waits for. A sign-in has none: its `stopped`
        // entry says to sign in again, and a `limit` would show a pause with a time. It follows
        // the saved hold: whoever sees the entry finds the hold in the state.
        if announce && !auth {
            let now = now_unix_ms();
            self.log(self.limit_entry(Some(status::resume_time(until_ms, now)), now));
        }
    }

    /// Tell the owner to sign in again, once per hold and only when the account's record asks:
    /// for Claude, after a refresh outside the boundary did not help. ref: docs/tasks.md "Chat host"
    fn ask_sign_in(&mut self) {
        let account = self.account();
        let Some(hold) = self.state.limit.as_mut() else {
            return;
        };
        let until_ms = hold.until_ms;
        let asks = |_: &mut String| store::sign_in_asks_owner(&account).is_some();
        let Some(reason) = hold.untold.take_if(asks) else {
            return;
        };
        self.save();
        self.log(ChatEvent::Stopped {
            reason: format!(
                "{reason}. Sign in again (`claude /login`); the runner retries every {} min.",
                store::sign_in_retry_ms().div_ceil(60_000)
            ),
        });
        self.alert_failed(&reason, Some(until_ms));
    }

    /// `wsx project stop`: the running turn and a hold end with no retry and no reply, and the
    /// queued events and chats' messages go; the owner's queued messages stay for the turn the
    /// owner's next message starts. The logged `stopped` is the cut `restore` keeps.
    /// ref: docs/tasks.md "Stop all"
    fn stop_by_owner(&mut self) -> String {
        let running = self.turn.take().is_some();
        if running {
            // ^ A late line of the stopped process is not a turn of the lead's.
            self.generation += 1;
            if let Some(agent) = self.agent.take() {
                agent.stop();
            }
            self.end_turn_record(STOPPED_BY_OWNER);
            self.turn_events = false;
        }
        let before = self.queue.len();
        self.queue.retain(|queued| queued.from == Author::Owner);
        let dropped = before - self.queue.len();
        // ^ A held turn would resume the stopped work with "Continue".
        self.state.limit = None;
        self.log(ChatEvent::Stopped {
            reason: STOPPED_BY_OWNER.into(),
        });
        self.save();
        self.report(runtime::AgentState::Idle);
        format!(
            "{}; {dropped} queued message(s) dropped",
            match running {
                true => "its turn was stopped",
                false => "no turn ran",
            }
        )
    }

    /// A turn with no line from the agent past its record's deadline ends: the agent is
    /// stopped and the turn is its error, which holds and retries.
    /// ref: docs/tasks.md "Agents"
    fn end_hung_turn(&mut self) {
        if self.turn.is_none() || self.stand_in.is_some() {
            return;
        }
        let Some(quiet) = self
            .turn_record
            .as_ref()
            .filter(|turn| turn.left().is_zero())
            .map(stall::Turn::quiet)
        else {
            return;
        };
        let turn = agent::hung_turn(quiet);
        self.say(&turn.text);
        // ^ A late line of the stopped process is not a turn of the lead's.
        self.generation += 1;
        if let Some(agent) = self.agent.take() {
            agent.stop();
        }
        self.on_result(turn);
    }

    /// The `limit` entry of a hold or its end: the agent's name, whether a stand-in answers meanwhile, and
    /// why none does. `until` is the time only; the cause goes in `why`.
    fn limit_entry(&self, until: Option<String>, now: u64) -> ChatEvent {
        let settings = load_task_config(&self.main).unwrap_or_default();
        let stand_in =
            agent::stand_in(&settings.chats_stand_ins, now, chats::is_private(&self.dir)).is_some();
        ChatEvent::Limit {
            why: (until.is_some() && !stand_in).then(floor::down_why),
            until,
            agent: Some(self.adapter.clone()),
            stand_in,
        }
    }

    /// During a hold, an owner message with no answer yet gets one from an agent that fills the organizer role, one
    /// call with no tools. The message stays due: the own agent answers it after the hold and
    /// is told of this reply. ref: docs/tasks.md "Agents"
    fn stand_in(&mut self) {
        let done = self.state.provisional_to;
        let queued: Vec<u64> = self
            .queue
            .iter()
            .filter(|queued| queued.from == Author::Owner && queued.id > done)
            .map(|queued| queued.id)
            .collect();
        // ^ A hold of only events owes the owner nothing, and this runs on every tick.
        let held: Vec<u64> = self
            .state
            .limit
            .as_ref()
            .filter(|hold| !hold.events)
            .map_or(Vec::new(), |hold| {
                hold.ids.iter().copied().filter(|id| *id > done).collect()
            });
        if queued.is_empty() && held.is_empty() {
            return;
        }
        if self
            .stand_in_look
            .is_some_and(|look| look.elapsed() < STAND_IN_LOOK)
        {
            return;
        }
        self.stand_in_look = Some(Instant::now());
        let now = now_unix_ms();
        let settings = load_task_config(&self.main).unwrap_or_default();
        let private = chats::is_private(&self.dir);
        let Some(agent) = agent::stand_in(&settings.chats_stand_ins, now, private) else {
            return;
        };
        let account = agent::account(&agent.adapter, &agent.model);
        let log = self.dir.read_log().unwrap_or_default();
        let (mut asked, mut said_by, mut newest) = (Vec::new(), String::new(), 0);
        for entry in &log {
            if let ChatEvent::Message {
                id,
                from: Author::Owner,
                text: said,
                ..
            } = &entry.event
            {
                if queued.contains(id) || held.contains(id) {
                    asked.push(*id);
                    newest = newest.max(entry.unix_ms);
                    let named = named(&log, *id);
                    said_by.push_str(&format!("Owner ({named}):\n{said}\n\n"));
                }
            }
        }
        if asked.is_empty() || now.saturating_sub(newest) < STAND_IN_SETTLE_MS {
            return;
        }
        // ^ One reply for the batch: each message is answered under its own marker line, which
        // `compose_reply` files in the message's place.
        let recent = recent_exchanges(&log, HANDOVER_ENTRIES);
        // ^ The lead's own next summary must still name what changed since its last turn.
        let seen = self.state.turn_seen.clone();
        let ledger = self.ledger_summary();
        self.state.turn_seen = seen;
        let prompt = stand_in_prompt(&ledger, &self.notes_preamble(), &recent, &said_by, &asked);
        let until = self
            .state
            .limit
            .as_ref()
            .map(|hold| hold.until_ms)
            .filter(|until| *until > now)
            .map(|until| status::resume_time(until, now));
        let instructions = stand_in_instructions(&agent.name, &self.adapter, until.as_deref());
        // ^ The held conversation stays resumable: its process has nothing to do now.
        if let Some(agent) = self.agent.take() {
            agent.stop();
        }
        self.generation += 1;
        let generation = self.generation;
        let started = self
            .launch_for(&agent.adapter, &agent.model)
            .and_then(|launch| {
                let launch = Launch {
                    model: agent.model.clone(),
                    instructions,
                    minimal: true,
                    ..launch
                };
                let mut spawned = Agent::spawn(
                    &agent.adapter,
                    &launch,
                    &new_session_id()?,
                    false,
                    0,
                    self.events.clone(),
                    move |line| Event::Agent(generation, line),
                )?;
                spawned.send(prompt.trim_end())?;
                Ok(spawned)
            });
        match started {
            Ok(spawned) => {
                self.agent = Some(spawned);
                self.stand_in = Some((agent, Instant::now()));
                self.turn = Some(asked);
                self.turn_events = false;
            }
            Err(error) => {
                self.say(&format!("cannot start {}: {error:#}", agent.name));
                let _ = store::mark_limited(&account, now + STAND_IN_RETRY_MS, now, false, None);
            }
        }
    }

    /// A stand-in's call ended, or `result` is none: it died or took too long.
    fn stand_in_done(&mut self, result: Option<TurnResult>) {
        let Some((stand_in, _)) = self.stand_in.take() else {
            return;
        };
        // ^ A late line of the stopped process is not a turn of the lead's.
        self.generation += 1;
        if let Some(agent) = self.agent.take() {
            agent.stop();
        }
        let to = self.turn.take().unwrap_or_default();
        let now = now_unix_ms();
        let name = stand_in.name;
        match result.filter(|result| !result.is_error && !result.text.trim().is_empty()) {
            Some(result) => {
                self.spend(
                    &stand_in.adapter,
                    &stand_in.model,
                    result.usage.cost_micro_usd,
                    now,
                );
                let answered = to.iter().copied().max().unwrap_or(0);
                let ids =
                    self.write_reply(&result.text, to, Some(result.usage), Some(name.clone()));
                let ids: Vec<String> = ids.iter().map(|(id, _)| id.to_string()).collect();
                self.say(&format!("{name} stood in: reply {}", ids.join(", ")));
                self.state.provisional_to = answered;
                self.state.provisional = true;
                self.save();
            }
            None => {
                self.say(&format!("{name} could not stand in"));
                let account = agent::account(&stand_in.adapter, &stand_in.model);
                let _ = store::mark_limited(&account, now + STAND_IN_RETRY_MS, now, false, None);
            }
        }
    }

    /// What the own agent must know of the replies a stand-in gave since its last turn.
    fn provisional_note(&self) -> String {
        let log = self.dir.read_log().unwrap_or_default();
        let mut replies: Vec<String> = log
            .iter()
            .rev()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Reply {
                    answers,
                    text,
                    provisional,
                    see: None,
                    about: None,
                    ..
                } => Some((answers, text, provisional)),
                _ => None,
            })
            .map_while(|(to, text, provisional)| {
                let to: Vec<String> = to.iter().map(u64::to_string).collect();
                Some(format!(
                    "{} to message {}: {}",
                    provisional.as_ref()?,
                    to.join(", "),
                    one_line(text)
                ))
            })
            .collect();
        replies.reverse();
        format!(
            "While you were away, a stand-in model with no tools answered these. Its words are \
             not yours and may be wrong: check them, say so in your reply where they were wrong, \
             and do not repeat what was right.\n{}\n\n",
            replies.join("\n")
        )
    }

    /// The account the lead's turns run on.
    fn account(&self) -> String {
        agent::account(&self.adapter, &self.model)
    }

    /// The context size past which the next turn starts a fresh conversation, for the adapter
    /// that runs.
    fn rotate_limit(&self) -> u64 {
        let limit = chats_rotate_limit(self.rotate_tokens, &self.adapter);
        // ^ The local model's window is 32768 tokens (docs/local-model.md): its conversation
        // starts afresh at half of it, before a turn can fill the window and end unanswered.
        match self.answers_only() {
            true => limit.min(LOCAL_ROTATE_TOKENS),
            false => limit,
        }
    }

    fn role(&self) -> policy::Role {
        match chats::runs_as_lead(&self.dir) {
            true => policy::Role::Lead,
            false => policy::Role::Chat,
        }
    }

    /// Whether the agent that runs may only answer (`Policy::answers_only`): it is told the
    /// answer-first rules and gets the question last, not the lead's text.
    fn answers_only(&self) -> bool {
        agent::policy(self.role(), &self.adapter, &self.model, &[]).answers_only()
    }

    /// The held turn of a switch in full: a new conversation never saw its messages.
    fn held_messages(&self, ids: &[u64]) -> String {
        let log = self.log_of(ids);
        log.iter()
            .filter_map(|entry| match &entry.event {
                ChatEvent::Message { id, from, text, .. } if ids.contains(id) => {
                    let head = match from {
                        Author::Owner => format!("Owner ({})", named(&log, *id)),
                        _ => format!("Message {id}"),
                    };
                    Some(format!("{head}:\n{text}\n\n"))
                }
                _ => None,
            })
            .collect()
    }

    /// The log back to every message of `ids` and to what each quotes.
    fn log_of(&self, ids: &[u64]) -> Vec<ChatEntry> {
        let read = |ids: &[u64]| {
            self.dir
                .read_holding(QUOTE_READ_BYTES, ids)
                .unwrap_or_default()
        };
        let log = read(ids);
        let quoted = |entry: &ChatEntry| match entry.quote() {
            Some(Quote::Entry(of)) if entry.id().is_some_and(|id| ids.contains(&id)) => Some(*of),
            _ => None,
        };
        let mut wanted: Vec<u64> = log.iter().filter_map(quoted).collect();
        if wanted
            .iter()
            .all(|of| log.iter().any(|entry| entry.id() == Some(*of)))
        {
            return log;
        }
        wanted.extend(ids);
        read(&wanted)
    }

    /// The replies of this chat that still ask the owner (`chat::asking`, the one rule), one
    /// line each, so the agent asks none of them again; empty when none is open.
    /// ref: docs/tasks.md "Questions"
    fn open_questions(&self) -> String {
        let asks = chat::asking(&self.dir, now_unix_ms()).unwrap_or_default();
        if asks.is_empty() {
            return String::new();
        }
        let lines: String = asks
            .iter()
            .map(|ask| {
                let place = compose::place_words(ask.thread);
                format!("- {} ({place}): {}\n", ask.id, ask.quote)
            })
            .collect();
        format!(
            "Open questions (the owner has them; do not ask again; unanswered: do not act on one until the owner answers):\n{lines}\n"
        )
    }

    /// A few lines of the ledger for the end of a turn's message: the open tasks by state,
    /// the tasks changed since the last turn (every open one in a fresh conversation), the
    /// approval counts and the deploy. The lead reads the full ledger only
    /// when it needs more. ref: docs/tasks.md "Chat host"
    fn ledger_summary(&mut self) -> String {
        // ^ The chat's own tasks and approvals (`chats::Viewer`), as its page lists them.
        let viewer = chats::Viewer::new(&self.dir.project_id, Some(&self.dir.chat));
        let tasks: Vec<(store::TaskDir, wsx_core::task::TaskRecord)> =
            project_tasks(&self.dir.project_id)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(dir, record)| record.ok().map(|record| (dir, record)))
                .filter(|(_, record)| viewer.owns(record.owner_chat()))
                .collect();
        let open = match open_counts(tasks.iter().map(|(_, record)| record)) {
            (0, _) => "none".to_string(),
            (_, states) => states,
        };
        let approvals =
            pending_approvals(&chats::approvals_of(self.approval_lines(), &viewer)).len();
        let baseline = self.state.turn_seen.take();
        let seen: BTreeMap<u32, Seen> = tasks
            .iter()
            .map(|(dir, record)| (record.id, Seen::of(dir, record)))
            .collect();
        let rows: Vec<String> = tasks
            .iter()
            .filter(|(_, record)| match &baseline {
                Some(old) => old.get(&record.id).map_or(record.state.is_open(), |prev| {
                    Some(prev) != seen.get(&record.id)
                }),
                None => record.state.is_open(),
            })
            .map(|(dir, record)| {
                format!(
                    "#{} {} r{}: {}",
                    record.id,
                    record.state.as_str(),
                    record.revision,
                    clip(
                        &view::title(dir, record).unwrap_or_default(),
                        SUMMARY_TITLE_CHARS
                    )
                )
            })
            .collect();
        // ^ A landed or closed task is kept for one turn after it showed, then it leaves.
        let mut seen = seen;
        seen.retain(|id, now| {
            now.state.is_open() || baseline.as_ref().is_none_or(|old| old.get(id) != Some(now))
        });
        self.state.turn_seen = Some(seen);
        let mut out = format!(
            "Ledger summary from wsx (`wsx chat ledger -p {}` has the details):\n\
             - open: {open}; approvals waiting: {approvals}\n",
            self.project
        );
        let heading = match baseline {
            Some(_) => "changed since your last turn",
            None => "open tasks",
        };
        if !rows.is_empty() {
            out.push_str(&format!("- {heading}:\n"));
            for row in rows.iter().take(SUMMARY_ROWS) {
                out.push_str(&format!("  {row}\n"));
            }
            if rows.len() > SUMMARY_ROWS {
                out.push_str(&format!("  and {} more\n", rows.len() - SUMMARY_ROWS));
            }
        }
        if let Some(deploy) = self.deploy_line() {
            out.push_str(&format!("- {deploy}\n"));
        }
        out
    }

    /// The last deploy and how far it is behind, when the project configures one.
    fn deploy_line(&self) -> Option<String> {
        let settings = load_task_config(&self.main).ok()?;
        let status = ledger::deploy_status(&self.project, &self.main, &settings).ok()?;
        let deploy = &status["deploy"];
        if deploy["configured"] != true {
            return None;
        }
        let failed = match deploy["failed_since"].as_u64().unwrap_or(0) {
            0 => String::new(),
            failed => format!(", {failed} failed since"),
        };
        Some(match deploy["commit"].as_str() {
            Some(commit) => format!(
                "deploy: {} live, {} commit(s) behind{failed}",
                &commit[..commit.len().min(7)],
                deploy["behind"]
                    .as_u64()
                    .map_or("?".into(), |n| n.to_string())
            ),
            None => format!("deploy: none yet{failed}"),
        })
    }

    fn lead_name(&self) -> String {
        let settings = load_task_config(&self.main).unwrap_or_default();
        chats::lead_name(&self.dir, settings.lead_name.as_deref())
    }

    fn send_turn(
        &mut self,
        text: &str,
        events_only: bool,
        (again, taken): (&[u64], &[Queued]),
    ) -> Result<()> {
        let mut text = text.to_string();
        let answers_only = self.answers_only();
        // ^ A conversation of an agent that may only answer starts here: it gets the notes and
        // the last exchanges with its question (`stand_in_prompt`).
        let mut fresh = false;
        let model = self.turn_model(events_only);
        // ^ Claude's prompt cache lives 1 hour: a large conversation resumed later writes its
        // whole context again, so it starts afresh with the handover.
        let idle = now_unix_ms().saturating_sub(self.state.last_reply_ms);
        // ^ A usage limit pauses the conversation, it does not end it: the turn after it
        // resumes the same session, however long the limit was.
        if self.state.agent_session.is_some()
            && self.state.limit.is_none()
            && self.state.last_reply_ms > 0
            && idle > PROMPT_CACHE_MS
            && self.state.context_tokens > IDLE_ROTATE_TOKENS
        {
            let tokens = self.state.context_tokens;
            self.rotate(
                tokens,
                Some(format!("idle over 60 min with {}k context", tokens / 1000)),
            );
        }
        // ^ A conversation of the small model that may only answer is never resumed past its
        // size limit: the check after a reply cannot stop one saved over it (`rotate_limit`).
        if answers_only
            && self.state.agent_session.is_some()
            && self.state.context_tokens > self.rotate_limit()
        {
            let tokens = self.state.context_tokens;
            self.rotate(
                tokens,
                Some(format!(
                    "{}k context, over the model's limit",
                    tokens / 1000
                )),
            );
        }
        // ^ No turn runs here: a program updated since the agent started, a goal or a name the
        // owner changed since, or a copy of the project applied or dropped, is replaced by an
        // agent that resumes the same conversation (or, when the new instructions need it, a
        // new one), through the start below.
        if self.state.agent_session.is_some() {
            let new_goal = || chats::goal(&self.dir) != self.agent_goal;
            let change = self.agent.as_ref().and_then(|agent| {
                agent
                    .replaced()
                    .or_else(|| new_goal().then(|| "starts again with the chat's new goal".into()))
                    .or_else(|| {
                        (self.lead_name() != self.agent_name)
                            .then(|| "starts again with its new name".into())
                    })
                    .or_else(|| {
                        (self.agent_in_copy && !private_copy::exists(&self.dir))
                            .then(|| "starts again with a new copy of the project".into())
                    })
            });
            if let Some(change) = change {
                self.say(&format!("agent {} {change}", self.adapter));
                self.generation += 1;
                self.agent = None;
            }
        }
        if self.agent.is_none() {
            // ^ Read before the launch: a goal or a name changed in between is seen again next turn.
            self.agent_goal = chats::goal(&self.dir);
            self.agent_name = self.lead_name();
            let had_copy = private_copy::exists(&self.dir);
            let mut launch = self.launch()?;
            let digest = instructions_digest(&launch.instructions);
            // ^ Claude keeps the system prompt a conversation began with, also on resume:
            // new instructions need a new conversation (docs/tasks.md "Chat host").
            if self.state.agent_session.is_some()
                && self.state.instructions.as_deref() != Some(&digest)
            {
                // ^ A warm small conversation takes the new instructions as a message: a
                // rotation costs a cold start. A state with no digest cannot tell what changed.
                // ^ Not for the small model that may only answer: its window is too small to
                // carry the old conversation and the new instructions, and the message would
                // follow its question.
                let warm = !answers_only
                    && self.state.instructions.is_some()
                    && self.state.context_tokens < INSTRUCTION_MESSAGE_TOKENS
                    && now_unix_ms().saturating_sub(self.state.last_reply_ms) < PROMPT_CACHE_MS;
                if warm {
                    text = format!(
                        "Your instructions changed. These replace the ones this conversation \
                         began with:\n\n{}\n\n{text}",
                        launch.instructions
                    );
                } else {
                    self.rotate(0, Some("the chat's instructions changed".into()));
                    launch = self.launch()?;
                }
            }
            let (session, resume) = match &self.state.agent_session {
                Some(session) => (session.clone(), true),
                None => (new_session_id()?, false),
            };
            if !resume {
                self.state.turn_seen = None;
                self.state.session_cost_micro_usd = 0;
                fresh = true;
                if !answers_only {
                    if self.state.handover {
                        text = self.handover() + &text;
                    }
                    text = self.notes_preamble() + &text;
                }
                self.state.handover = false;
            }
            self.agent_in_copy = private_copy::exists(&self.dir);
            if resume && self.agent_in_copy && !had_copy {
                text = format!(
                    "Your copy of the project is new: what you changed before was applied to \
                     the project or dropped.\n\n{text}"
                );
            }
            self.state.instructions = Some(digest);
            self.save();
            self.generation += 1;
            let generation = self.generation;
            let launch = Launch {
                model: model.clone(),
                ..launch
            };
            self.agent_model = model.clone();
            self.agent = Some(Agent::spawn(
                &self.adapter,
                &launch,
                &session,
                resume,
                self.state.session_cost_micro_usd,
                self.events.clone(),
                move |line| Event::Agent(generation, line),
            )?);
        }
        // ^ At the end, so a message still opens with its heading or the handover.
        let ledger = self.ledger_summary();
        text = match answers_only {
            true => {
                let (notes, recent) = match fresh {
                    true => (
                        self.notes_preamble(),
                        recent_exchanges(
                            &self.dir.read_log().unwrap_or_default(),
                            HANDOVER_ENTRIES,
                        ),
                    ),
                    false => Default::default(),
                };
                let asked: Vec<u64> = taken
                    .iter()
                    .filter(|queued| queued.from == Author::Owner)
                    .map(|queued| queued.id)
                    .collect();
                stand_in_prompt(&ledger, &notes, &recent, &text, &asked)
            }
            false => format!("{text}\n\n{ledger}"),
        };
        self.save();
        const NOT_RUNNING: &str = "the chat agent is not running";
        if self.agent_model != model {
            self.agent
                .as_mut()
                .context(NOT_RUNNING)?
                .set_model(&model)?;
            self.agent_model = model;
        }
        // ^ Before the agent has the text: a command it runs at once reads the log for the
        // running turn (`owner_said_in_turn`), and a peer's answer needs it owed.
        self.delivered(again, taken);
        self.agent
            .as_mut()
            .context(NOT_RUNNING)?
            .send(text.trim_end())?;
        self.start_turn_record();
        Ok(())
    }

    /// Start the record of the turn just sent (`stall::Turn`).
    fn start_turn_record(&mut self) {
        let adapter = &self.adapter;
        let model = &self.agent_model;
        let settings = load_task_config(&self.main).unwrap_or_default();
        let quiet_ms = stall::turn_quiet_ms(settings.check_timeout_secs);
        self.turn_record = Some(stall::Turn::start(
            &self.dir.path,
            format!("{adapter}/{model}"),
            quiet_ms,
        ));
    }

    /// End the running turn's record with `reason`.
    fn end_turn_record(&mut self, reason: &str) {
        if let Some(turn) = self.turn_record.take() {
            turn.end(&self.dir.path, reason);
        }
    }

    /// The launch of the agent that runs now; its policy is the broker's from here on.
    fn launch(&self) -> Result<Launch> {
        let launch = self.launch_for(&self.adapter, &self.model)?;
        self.policy.set(launch.boundary.policy());
        Ok(launch)
    }

    /// The lead runs inside its boundary and prompts for nothing. ref: docs/tasks.md "Permissions"
    fn launch_for(&self, adapter: &str, model: &str) -> Result<Launch> {
        let exe = std::env::current_exe().context("cannot find the wsx binary")?;
        let notes = self.dir.notes()?;
        let broker_socket = self.dir.broker_path();
        let root = config_root(&self.main)?;
        let env: Vec<(String, std::ffi::OsString)> = [
            (
                broker::BROKER_ENV.into(),
                broker_socket.clone().into_os_string(),
            ),
            (ACTOR_ENV.into(), String::from(self.actor()).into()),
            // ^ Its git reads must not take the index lock of the owner's checkout.
            ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
            // ^ Every push URL becomes one no helper serves, so `git push` fails with its name;
            // the profile also denies the programs a push runs (boundary.rs).
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            ("GIT_CONFIG_KEY_0".into(), NO_PUSH_KEY.into()),
            ("GIT_CONFIG_VALUE_0".into(), "".into()),
        ]
        .into_iter()
        .chain(account_env(root.clone()))
        .collect();
        let role = self.role();
        let private = chats::is_private(&self.dir);
        // ^ Also when the owner's entry changed or went since (the lead's agent then runs).
        if private && !wsx_core::task::local::is_local(adapter, model) {
            anyhow::bail!(
                "chat {} is private and its agent's model does not run on this Mac; it does not start",
                self.dir.name()
            );
        }
        let mut policy = agent::policy(role, adapter, model, &env);
        if private {
            policy = policy.private();
        }
        let mut boundary = Boundary::manager(&self.main, &self.dir.path, policy)?
            .adapter(adapter, root.as_deref())
            .reach(adapter, model, &env)
            .skills(root.as_deref())
            .broker(&broker_socket);
        // ^ A private chat's agent works inside its own folder, `TMPDIR` too.
        let mut env = env;
        // ^ It edits a copy of the project, made at its first turn.
        let mut copy = None;
        if private {
            copy = private_copy::ensure(&self.dir, &self.main)?.map(|(path, _)| path);
            boundary = boundary.private(&self.dir.path);
            if let Some((tmp, _)) = boundary.private_folders() {
                std::fs::create_dir_all(&tmp).context("cannot make the private chat's TMPDIR")?;
                env.push(("TMPDIR".into(), tmp.into_os_string()));
            }
        }
        let skills = skills_link(&self.dir.path, root.as_deref())?;
        let project_skills = project_skills(
            &self.dir.path,
            (&self.dir.project_id, &self.project, &self.main),
        );
        let settings = load_task_config(&self.main).unwrap_or_default();
        let note = private.then(|| private_note(&self.dir.path, &self.main, copy.as_deref()));
        let text = match policy.answers_only() {
            true => {
                let name = model.rsplit('/').next().unwrap_or(model);
                answer_instructions(name, note.as_deref())
            }
            false => {
                let text = super::instructions::instructions(
                    &self.project,
                    &notes,
                    &skills_note(skills.as_deref(), project_skills.as_deref()),
                    (&settings.workflow, policy.role),
                );
                let text = chat_preamble(
                    self.dir.named(),
                    &self.project,
                    &chats::goal(&self.dir),
                    &self.agent_name,
                ) + &text;
                match note {
                    Some(note) => format!("{note}\n\n{text}"),
                    None => text,
                }
            }
        };
        let cwd = copy.as_deref().unwrap_or(&self.main);
        let mut launch = Launch::new(cwd, boundary, &self.model, text);
        launch.effort = self.effort.clone();
        // ^ The agent's `wsx task` commands go to this host (broker.rs), which runs them as
        // the lead actor; the actor mark stays for the approval rules.
        launch.env = env;
        launch.path_prefix = exe.parent().map(Path::to_path_buf);
        Ok(launch)
    }

    fn on_agent(&mut self, line: Option<AgentLine>) {
        match line {
            // ^ The lead's size is checked after each reply: a turn grew at most 53k tokens
            // in 7 days to 2026-11-15, never past `rotateTokens`. ref: docs/tasks.md "Chat host"
            Some(AgentLine::Context(_)) => {}
            // ^ A stand-in's call is no conversation of the lead's.
            Some(AgentLine::Init(_)) if self.stand_in.is_some() => {}
            Some(AgentLine::Progress { .. }) if self.stand_in.is_some() => {}
            Some(AgentLine::Result(result)) if self.stand_in.is_some() => {
                self.stand_in_done(Some(*result))
            }
            None if self.stand_in.is_some() => self.stand_in_done(None),
            Some(AgentLine::Init(session)) => {
                if self.state.agent_session.as_deref() != Some(&session) {
                    self.state.agent_session = Some(session);
                    self.save();
                }
            }
            // ^ A sign-in failure again, during a hold for one: the chat already says so.
            Some(AgentLine::Progress { text, .. })
                if agent::auth_failed(&text)
                    && self.state.limit.as_ref().is_some_and(|hold| hold.auth) =>
            {
                self.say(&text)
            }
            Some(AgentLine::Progress { text, said }) => {
                if let Some(turn) = &mut self.turn_record {
                    turn.output(&self.dir.path);
                }
                self.say(&text);
                self.log(ChatEvent::Agent { text, said });
                if !said {
                    self.steer_waiting();
                }
            }
            Some(AgentLine::Result(result)) => self.on_result(*result),
            None => {
                self.agent = None;
                if self.turn.take().is_some() {
                    let reason = "the chat agent ended during a turn";
                    self.end_turn_record(reason);
                    self.log(ChatEvent::Stopped {
                        reason: reason.into(),
                    });
                    if self.state.limit.is_none() {
                        self.alert_failed(reason, None);
                    }
                    self.report(runtime::AgentState::Error);
                }
            }
        }
    }

    fn on_result(&mut self, mut result: TurnResult) {
        if result.answers_nothing() {
            return;
        }
        self.end_turn_record(&result.ended());
        let to = self.turn.take().unwrap_or_default();
        let (adapter, model) = (self.adapter.clone(), self.model.clone());
        let now = now_unix_ms();
        self.spend(&adapter, &model, result.usage.cost_micro_usd, now);
        // ^ A usage limit is no reply: its messages are answered once it resets.
        // ref: docs/tasks.md "Chat host"
        if let Some(reached) = &result.limit {
            let attempt = self.state.limit.as_ref().map_or(0, |hold| hold.attempt) + 1;
            let (until_ms, problem) = agent::record_limit(&adapter, &model, reached, attempt, now);
            if let Some(message) = problem {
                self.say(&message);
            }
            self.refused(until_ms, attempt, to, false, now);
            self.save();
            self.report(runtime::AgentState::Idle);
            return;
        }
        // ^ An agent's error is no reply either: the owner sees why, and the turn tries again
        // with a backoff. A conversation that keeps failing may be the cause: a fresh one
        // follows. ref: docs/tasks.md "Chat host"
        if result.is_error && result.subtype != "aborted" {
            let attempt = self.state.limit.as_ref().map_or(0, |hold| hold.attempt) + 1;
            let reason = clip(result.text.lines().next().unwrap_or_default(), 200);
            self.say(&format!("agent error, attempt {attempt}: {reason}"));
            // ^ A failed sign-in: no doubling backoff and no new conversation. Every host skips
            // the account, and its record decides where (`refused`), as for a limit; the next
            // try is a new process. The owner hears "Sign in again" once per hold.
            if agent::auth_failed(&result.text) {
                let (until_ms, problem) = agent::record_sign_in_failed(&adapter, &model, now);
                if let Some(message) = problem {
                    self.say(&message);
                }
                let was_auth = self.state.limit.as_ref().is_some_and(|hold| hold.auth);
                self.refused(until_ms, attempt, to, true, now);
                if let Some(hold) = self.state.limit.as_mut().filter(|_| !was_auth) {
                    hold.untold = Some(reason);
                }
                self.ask_sign_in();
                self.save();
                self.report(runtime::AgentState::Error);
                return;
            }
            let until_ms = limit::resume_at(None, attempt, now);
            let rotate = attempt == ERROR_ROTATE_ATTEMPTS;
            // ^ The hold is saved before the entries and the alert that announce it: whoever
            // sees the `stopped` entry finds the hold in the state.
            self.state.limit = Some(LimitHold {
                until_ms,
                attempt,
                ids: to,
                events: self.turn_events,
                switched: rotate || self.state.limit.as_ref().is_some_and(|hold| hold.switched),
                auth: false,
                untold: None,
                account: false,
            });
            self.save();
            self.log(ChatEvent::Stopped {
                reason: reason.clone(),
            });
            self.log(self.limit_entry(Some(status::resume_time(until_ms, now)), now));
            if attempt == 1 {
                self.alert_failed(&reason, Some(until_ms));
            }
            if rotate {
                self.rotate(0, Some(reason));
            }
            self.report(runtime::AgentState::Error);
            return;
        }
        self.state.limit = None;
        store::clear_sign_in_failed(&agent::account(&adapter, &model));
        // ^ The last model call's context: the summed usage counts it once per call.
        let context = result.usage.context_tokens;
        self.state.session_cost_micro_usd = result.usage.session_cost_micro_usd;
        self.state.context_tokens = context;
        self.state.last_reply_ms = now_unix_ms();
        // ^ A turn that ended on a tool call has no answer; its text is the model's planning.
        // The owner is told so, and an events turn stays quiet.
        if result.ends_on_tool {
            result.text = match (to.is_empty(), local::is_local(&adapter, &model)) {
                (true, _) => "-".into(),
                (false, true) => "the local model ended without an answer".into(),
                (false, false) => "the agent ended without an answer".into(),
            };
        }
        let in_thinking = result.answered_in_thinking();
        let first = result.text.lines().next().unwrap_or_default().to_string();
        let written = self.write_reply(&result.text, to, Some(result.usage), None);
        if let Some((id, _)) = written.first() {
            self.say(&format!("reply {id}: {first}"));
        }
        self.save();
        if context > self.rotate_limit() {
            self.rotate(context, None);
        }
        self.report(runtime::AgentState::Done);
        self.check_views();
        self.check_thought(in_thinking);
    }

    /// A turn whose words are far less than its thinking gets one follow-up, and no second one
    /// until the owner writes again: it ends the loop when the follow-up thinks just as much.
    /// ref: docs/tasks.md "Reply text"
    fn check_thought(&mut self, in_thinking: bool) {
        if in_thinking && !self.thought_asked {
            self.thought_asked = true;
            let asked = THOUGHT_ASKED.to_string();
            if let Err(error) = self.accept(Author::Recap, false, asked, Vec::new(), None, None) {
                self.say(&format!("cannot ask for the answer in thinking: {error:#}"));
            }
        }
    }

    /// Where the owner's message goes: the root of the thread it was sent from, else the thread
    /// of what it quotes. A quote of nothing the owner may answer is dropped.
    fn place(&self, quote: &mut Option<Quote>, thread: &mut Option<Thread>) {
        let sent = match *thread {
            Some(Thread::Message(id) | Thread::Reply(id)) => Some(id),
            _ => None,
        };
        let quoted = match quote {
            Some(Quote::Entry(id)) => Some(*id),
            _ => None,
        };
        let wanted: Vec<u64> = sent.into_iter().chain(quoted).collect();
        let log = self
            .dir
            .read_holding(QUOTE_READ_BYTES, &wanted)
            .unwrap_or_default();
        let entry = |id: u64| log.iter().find(|entry| entry.id() == Some(id));
        if let Some(id) = sent.filter(|id| entry(*id).is_none()) {
            self.say(&format!("no message {id}: the thread is dropped"));
            *thread = None;
        }
        if let Some(id) = quoted {
            let answerable = entry(id).is_some_and(|entry| match &entry.event {
                ChatEvent::Message { from, .. } => {
                    matches!(from, Author::Owner | Author::Peer { .. })
                }
                ChatEvent::Reply { text, .. } => !says_nothing(text),
                _ => false,
            });
            if !answerable {
                self.say(&format!("no message {id} to quote: the quote is dropped"));
                *quote = None;
            }
        }
        let sent = sent.filter(|_| thread.is_some());
        *thread = match (*thread, &*quote) {
            (Some(_), _) => {
                let root = sent.and_then(entry).and_then(ChatEntry::thread);
                root.or(*thread)
            }
            (None, Some(Quote::Entry(id))) => entry(*id).and_then(ChatEntry::thread),
            (None, Some(Quote::Task { task, .. })) => {
                wsx_core::task::chat::task_topic(&self.dir, *task)
            }
            (None, _) => None,
        };
    }

    /// Write the lead's `words`, the answer to the messages `to`, as one entry per place
    /// (`compose::compose_reply`), appended together. `usage` goes on the last: it ends the
    /// turn. Returns the entries that say something, with their places.
    fn write_reply(
        &mut self,
        words: &str,
        to: Vec<u64>,
        usage: Option<TurnUsage>,
        provisional: Option<String>,
    ) -> Vec<(u64, Option<Thread>)> {
        let mut wanted = to.clone();
        wanted.extend(compose::marked(words));
        let log = self
            .dir
            .read_holding(QUOTE_READ_BYTES, &wanted)
            .unwrap_or_default();
        let dir = self.dir.clone();
        let (mut entries, notes) = compose::compose_reply(
            words,
            &to,
            &log,
            |task| wsx_core::task::chat::task_topic(&dir, task),
            || self.next_id(),
        );
        for note in notes {
            self.say(&note);
        }
        let mut written = Vec::new();
        let count = entries.len();
        for (n, entry) in entries.iter_mut().enumerate() {
            let ChatEvent::Reply {
                id,
                text,
                usage: spent,
                provisional: stand_in,
                thread,
                ..
            } = entry
            else {
                continue;
            };
            if n + 1 == count {
                spent.clone_from(&usage);
            }
            stand_in.clone_from(&provisional);
            if !says_nothing(text) {
                written.push((*id, *thread));
            }
        }
        if provisional.is_none() && !written.is_empty() {
            self.state.last_replies.clone_from(&written);
        }
        match self.dir.append_all(entries.clone()) {
            // ^ The reply that announces a task roots its topic: the tasks made in this turn, or
            // that its events were about, are filed there.
            Ok(()) => {
                wsx_core::task::chat::file_tasks(&self.dir, &log, &to, &entries);
            }
            Err(error) => self.say(&format!("cannot append to the chat log: {error:#}")),
        }
        written
    }

    /// A hand edit of `decisions.md` or `context.md` (the records do not hold it) is said once;
    /// the next write of a record keeps the edited file as `<file>.drift` and renders again.
    /// ref: docs/tasks.md "Notes budget"
    fn check_views(&mut self) {
        let drift = super::repo::memory_store(&self.dir.project_id, &self.project, &self.main)
            .ok()
            .and_then(|store| wsx_core::memory::manage::drift(&store).ok())
            .unwrap_or_default();
        if drift.is_empty() {
            self.drift_said = false;
        } else if !self.drift_said {
            self.drift_said = true;
            for d in &drift {
                self.say(&d.notice(false));
            }
        }
    }

    /// The records of the project's memory that match an owner message (`notes::matching`).
    fn memory_matching(&self, said: &str) -> String {
        super::repo::memory_store(&self.dir.project_id, &self.project, &self.main)
            .map_or_else(|_| String::new(), |store| notes::matching(store, said))
    }

    /// End the conversation; the next turn starts a fresh one with a short handover.
    /// ^ The ledger carries the state; a fresh conversation loses nothing it needs.
    fn rotate(&mut self, tokens: u64, reason: Option<String>) {
        if let Some(agent) = self.agent.take() {
            agent.stop();
        }
        self.state.agent_session = None;
        self.state.instructions = None;
        self.state.turn_seen = None;
        self.state.handover = true;
        // ^ The fresh conversation has no context yet: a turn of it that never answers (a limit,
        // a failed sign-in) must not count as the old size, or the idle rule rotates it again.
        self.state.context_tokens = 0;
        self.save();
        self.log(ChatEvent::Rotated { tokens, reason });
    }

    /// The owner's decisions and the project context, within 10 KiB, with what is left out
    /// named: every fresh conversation starts knowing them. ref: docs/tasks.md "Notes budget"
    fn notes_preamble(&self) -> String {
        let own = self
            .dir
            .notes()
            .map_or_else(|_| String::new(), |notes| notes::preamble(&notes));
        // ^ A new chat has no notes yet: it starts from the repo's, the main chat's.
        match (own.is_empty(), self.dir.is_main()) {
            (true, false) => ChatDir::main(&self.dir.project_id)
                .ok()
                .flatten()
                .map_or(own, |main| notes::preamble(&main.path.join("notes"))),
            _ => own,
        }
    }

    /// The last exchanges of the log, so a fresh conversation knows what was just said.
    fn handover(&self) -> String {
        let log = self.dir.read_log().unwrap_or_default();
        let lines = recent_exchanges(&log, HANDOVER_ENTRIES);
        let answers = handover_answers(&log, &self.dir);
        // ^ A routine's result may not have been acted on before the rotation.
        let replied = log
            .iter()
            .rev()
            .find(|entry| matches!(entry.event, ChatEvent::Reply { usage: Some(_), .. }))
            .map_or(0, |entry| (entry.unix_ms / 1000) as i64);
        let routines = handover_routines(super::repo::finished_routine_runs(&self.main), replied);
        let routines = match routines.is_empty() {
            true => String::new(),
            false => format!(
                "\nRoutine results (each routine's newest with its failures since its last \
                 success, and its runs since your last reply):\n{}\n",
                routines.join("\n")
            ),
        };
        format!(
            "Handover (this is a new conversation; the last exchanges before it, read the \
             ledger for the state):\n{}\n{answers}{routines}\n",
            lines.join("\n")
        )
    }

    fn save(&mut self) {
        if let Err(error) = self.dir.write_state(&self.state) {
            self.say(&format!("cannot write the chat state: {error:#}"));
        }
    }

    fn log(&self, event: ChatEvent) {
        if let Err(error) = self.dir.append(event) {
            self.say(&format!("cannot append to the chat log: {error:#}"));
        }
    }

    fn say(&self, text: &str) {
        hosting::progress(self.started, text);
    }

    /// Count a turn's cost on its account and say what that did (a budget reached, a failure).
    fn spend(&self, adapter: &str, model: &str, micro_usd: u64, now_ms: u64) {
        if let Some(message) = agent::note_spend(adapter, model, micro_usd, now_ms) {
            self.say(&message);
        }
    }

    fn report(&self, state: runtime::AgentState) {
        if let Some(pane) = self.pane {
            if let Some(problem) = hosting::report_pane(pane, "manager", state, true) {
                self.say(&problem);
            }
        }
    }
}

/// Whether an events line is a routine run's event for the owner (`routine_event`): the lead
/// answers its turn with a message, not a quiet line. An output line never matches, since
/// `routine_event` holds the output in one line.
fn routine_for_owner(line: &str) -> bool {
    line.starts_with("routine ") && line.split("; ").nth(1) == Some(super::repo::FOR_OWNER)
}

/// What a fresh conversation needs of the routines, at most two lines per routine, the
/// routines in the order of their newest run: its standing (the newest run, or the newest
/// failure since its last success with how many there were), then its runs after the previous
/// conversation's last reply (`replied`, epoch seconds) when they are more than that newest run.
/// ref: docs/tasks.md "Chat host"
/// The questions this chat asked that the owner answered, newest `HANDOVER_ANSWERS` of them, oldest
/// first: an answer is a decision, and the last exchanges alone lose it once a long job has moved
/// on (docs/tasks.md "Chat host"). Built by code from the log, so it holds whether or not the agent
/// wrote a note.
fn handover_answers(log: &[ChatEntry], dir: &ChatDir) -> String {
    let approvals = store::read_approvals(&dir.project_id).unwrap_or_default();
    let answered = chat::answered_asks(log, &approvals, &dir.chat);
    // ^ Newest first until the count or the bytes run out, then shown oldest first.
    let mut lines: Vec<String> = Vec::new();
    let mut bytes = 0;
    for pair in answered.iter().rev().take(HANDOVER_ANSWERS) {
        let line = format!(
            "- You asked (reply {}): {}\n  Owner ({}): {}",
            pair.ask.id,
            one_line(&pair.question),
            named(log, pair.answer_id),
            one_line(&pair.answer)
        );
        bytes += line.len() + 1;
        if bytes > HANDOVER_ANSWER_BYTES {
            break;
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.reverse();
    format!(
        "\nThe owner's answers to your questions in this chat (oldest first; each holds unless a \
         later message changes it):\n{}\n",
        lines.join("\n")
    )
}

fn handover_routines(mut runs: Vec<RunRecord>, replied: i64) -> Vec<String> {
    runs.sort_by_key(|run| run.finished_epoch);
    let mut names: Vec<&str> = Vec::new();
    for run in runs.iter().rev() {
        if !names.contains(&run.routine.as_str()) {
            names.push(&run.routine);
        }
    }
    let mut lines = Vec::new();
    for name in names.into_iter().rev() {
        let mine: Vec<&RunRecord> = runs.iter().filter(|run| run.routine == name).collect();
        let Some(newest) = mine.last() else { continue };
        let success = mine.iter().rposition(|run| run.status.completed());
        let failed = mine.len() - success.map_or(0, |at| at + 1);
        let plural = if failed == 1 { "" } else { "s" };
        lines.push(match success {
            _ if failed == 0 => newest.result_line(),
            Some(at) => format!(
                "{}; {failed} failure{plural} since its last success at {}",
                newest.result_line(),
                clock(mine[at].finished_epoch.unwrap_or_default())
            ),
            None => format!(
                "{}; {failed} failure{plural}, never succeeded",
                newest.result_line()
            ),
        });
        let after: Vec<&&RunRecord> = mine
            .iter()
            .filter(|run| run.finished_epoch.is_some_and(|end| end > replied))
            .collect();
        if after.len() > 1 {
            let failed = after.iter().filter(|run| !run.status.completed()).count();
            lines.push(format!(
                "routine {name} ran {} times since your last reply, {failed} of them without success",
                after.len()
            ));
        }
    }
    lines
}

/// `compose::named` of the logged message `id`.
fn named(log: &[ChatEntry], id: u64) -> String {
    match log.iter().find(|entry| entry.id() == Some(id)) {
        Some(entry) => compose::named(entry, log),
        None => format!("message {id}"),
    }
}

/// What a stand-in is told about itself: who it is, who is away and until when (none known:
/// the time is left out). The small model follows these lines closely, so they are short.
fn stand_in_instructions(name: &str, lead: &str, until: Option<&str>) -> String {
    let back = until.map_or(String::new(), |until| {
        format!(" {lead} is back at {until}.")
    });
    let back_short = until.map_or(String::new(), |until| {
        format!(" and {lead} is back at {until}")
    });
    let then = format!(
        " Then say once, in one short line, that you are the stand-in ({name}){back_short}."
    );
    format!(
        "{STAND_IN}\n\nYou are {name}, a small local model, not Claude.{back} {}",
        answer_first(name, &then)
    )
}

/// What a chat whose agent may only answer is told: where it works (`note`, a private chat's),
/// who it is and the answer-first rules, not the lead's instructions it cannot act on.
fn answer_instructions(name: &str, note: Option<&str>) -> String {
    let note = note.map_or(String::new(), |note| format!("{note}\n\n"));
    format!(
        "{note}You are {name}, a small local model, not Claude. {} Write more than that only \
         when the owner asks for more. Use a tool only when the owner asks you to look at or \
         change files.",
        answer_first(name, "")
    )
}

/// The rules measured on the small model (kaos train/standin/README.md "Results"), one owner for
/// the stand-in and a chat that may only answer. `then` follows the first sentence.
fn answer_first(name: &str, then: &str) -> String {
    format!(
        "Start with the answer to the owner's question.{then} Asked which model you are, say \
         {name}. Reply in the owner's language (Korean when they write Korean), in at most 4 \
         lines. Name a task's state only as its ledger line says it, copied; for any other task \
         say you don't know."
    )
}

/// What a stand-in is asked, in the order the small model reads best: the ledger, the notes cut to
/// their first `STAND_IN_NOTES_BYTES`, the last exchanges, then the question, last.
/// `asked` are the ids of `held`, the owner's messages; several get one reply under marker lines.
fn stand_in_prompt(
    ledger: &str,
    notes: &str,
    recent: &[String],
    held: &str,
    asked: &[u64],
) -> String {
    let mut prompt = String::new();
    if !ledger.trim().is_empty() {
        prompt.push_str(&format!("{}\n\n", ledger.trim_end()));
    }
    if !notes.trim().is_empty() {
        let cut = notes.floor_char_boundary(STAND_IN_NOTES_BYTES);
        prompt.push_str(notes[..cut].trim_end());
        if cut < notes.len() {
            prompt.push_str("\nNOT SHOWN: the rest of the notes.");
        }
        prompt.push_str("\n\n");
    }
    if !recent.is_empty() {
        prompt.push_str(&format!("The last exchanges:\n{}\n\n", recent.join("\n")));
    }
    prompt.push_str(&format!(
        "Answer this question first, in its language:\n{held}"
    ));
    if asked.len() > 1 {
        let ids: Vec<String> = asked.iter().map(|id| format!("> message {id}")).collect();
        prompt.push_str(&format!(
            "Answer each message under its own line, one reply: {}\n\n",
            ids.join(", ")
        ));
    }
    prompt
}

/// The last `limit` owner messages and replies, oldest first, each on one line.
fn recent_exchanges(log: &[ChatEntry], limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = log
        .iter()
        .rev()
        // ^ A pointer says nothing of its own.
        .filter(|entry| !matches!(entry.event, ChatEvent::Reply { see: Some(_), .. }))
        .filter_map(|entry| match &entry.event {
            ChatEvent::Message {
                id,
                from: Author::Owner,
                text,
                ..
            } => Some(format!("Owner ({}): {}", named(log, *id), one_line(text))),
            ChatEvent::Reply {
                id,
                text,
                provisional: Some(name),
                ..
            } => Some(format!("Stand-in {name} (reply {id}): {}", one_line(text))),
            // ^ A post (`wsx task post`, the digest, the session news): the owner saw it, the
            // lead did not write it.
            ChatEvent::Reply {
                id,
                text,
                post: true,
                ..
            } => Some(format!("Posted (reply {id}): {}", one_line(text))),
            ChatEvent::Reply { id, text, .. } => {
                Some(format!("You (reply {id}): {}", one_line(text)))
            }
            _ => None,
        })
        .take(limit)
        .collect();
    lines.reverse();
    lines
}

/// `2026-10-28 03:00` in this machine's zone.
fn clock(secs: i64) -> String {
    wsx_core::routine::local::local_stamp(secs.max(0)).unwrap_or_else(|| secs.to_string())
}

/// An event line the chat shows as its first clause (`Short::plain`).
pub(super) fn plain_event(line: String) -> (String, Short) {
    let short = Short::plain(&line);
    (line, short)
}

/// `(n, state, k)` of a `#<n> <state> r<k>: ...` line `watch_tasks` wrote; none for a stall
/// line (`stalled` is no state) or another project's line (headed by its name).
fn event_head(line: &str) -> Option<(u32, (String, u32))> {
    let (head, _) = line.strip_prefix('#')?.split_once(':')?;
    let mut parts = head.split(' ');
    let id = parts.next()?.parse().ok()?;
    let word = parts.next()?;
    let revision = parts.next()?.strip_prefix('r')?.parse().ok()?;
    (parts.next().is_none() && word != "stalled").then(|| (id, (word.to_string(), revision)))
}

/// The end of a notes file, at most `MAX_NOTES_READ` bytes: the newest lines are last.
/// A link, a missing file or text that is not UTF-8 reads as empty.
pub(super) fn read_note(path: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(mut file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    else {
        return String::new();
    };
    let size = file.metadata().map_or(0, |meta| meta.len());
    let mut bytes = Vec::new();
    if file
        .seek(SeekFrom::Start(size.saturating_sub(MAX_NOTES_READ)))
        .is_err()
        || file.take(MAX_NOTES_READ).read_to_end(&mut bytes).is_err()
    {
        return String::new();
    }
    // ^ A cut at the start may split a character and leaves a partial line: drop that line.
    let start = match size > MAX_NOTES_READ {
        true => bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |at| at + 1),
        false => 0,
    };
    String::from_utf8(bytes.split_off(start)).unwrap_or_default()
}

/// The open tasks of `records`: how many, and "2 working, 1 ready" by state word.
fn open_counts<'a>(records: impl IntoIterator<Item = &'a TaskRecord>) -> (usize, String) {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for record in records.into_iter().filter(|record| record.state.is_open()) {
        *counts.entry(record.state.as_str()).or_default() += 1;
    }
    let states = counts
        .iter()
        .map(|(state, count)| format!("{count} {state}"))
        .collect::<Vec<_>>()
        .join(", ");
    (counts.values().sum(), states)
}

#[cfg(test)]
mod stand_in_tests {
    use super::*;

    #[test]
    fn the_stand_in_is_told_its_name_and_the_return_time() {
        let said = stand_in_instructions("LFM3 1.7B", "claude", Some("14:00"));
        assert!(said.starts_with(STAND_IN));
        assert!(said.contains(
            "You are LFM3 1.7B, a small local model, not Claude. claude is back at 14:00."
        ));
        assert!(said.contains("that you are the stand-in (LFM3 1.7B) and claude is back at 14:00."));
        assert!(said.contains("Asked which model you are, say LFM3 1.7B."));
        let unknown = stand_in_instructions("LFM3 1.7B", "claude", None);
        assert!(!unknown.contains("is back at"), "{unknown}");
        assert!(
            unknown.contains("the stand-in (LFM3 1.7B). Asked which"),
            "{unknown}"
        );
    }

    #[test]
    fn an_agent_that_may_only_answer_gets_the_short_prompt() {
        use policy::{Capability, Policy, Role, Trust};
        // ^ The floor: `may = [answer]`, private. The lead of a Claude agent reads the ledger.
        let floor = Policy::of(Trust::Untrusted, Role::Chat, Some(&[Capability::Answer])).private();
        assert!(floor.answers_only());
        assert!(!Policy::of(Trust::Trusted, Role::Lead, None).answers_only());
        assert!(!Policy::of(
            Trust::Untrusted,
            Role::Chat,
            Some(&[Capability::Read, Capability::Answer])
        )
        .private()
        .answers_only());
        // ^ A hand-written entry with any capability besides answer, recall and ask keeps the
        // lead's instructions for it, on a local model or not.
        for may in [
            [Capability::Answer, Capability::CreateTask],
            [Capability::Answer, Capability::Direct],
        ] {
            assert!(!Policy::of(Trust::Untrusted, Role::Chat, Some(&may)).answers_only());
        }
        assert!(
            Policy::of(Trust::Untrusted, Role::Chat, Some(&[Capability::Answer])).answers_only()
        );

        let note = private_note(Path::new("/chat"), Path::new("/project"), None);
        let said = answer_instructions("lfm3-coding", Some(&note));
        assert!(said.len() < 4096, "{} chars", said.len());
        assert!(said.starts_with(&note));
        assert!(said.contains(
            "You are lfm3-coding, a small local model, not Claude. Start with the answer"
        ));
        assert!(said.contains("Asked which model you are, say lfm3-coding."));
        assert!(
            !said.contains("wsx task") && !said.contains("ledger summary"),
            "{said}"
        );
        // ^ The stand-in's own words and the chat's share the rules.
        assert!(
            stand_in_instructions("lfm3-coding", "claude", None).contains(&answer_first(
                "lfm3-coding",
                " Then say once, in one short line, that you are the stand-in (lfm3-coding)."
            ))
        );

        // ^ A resumed conversation has no notes or exchanges: the ledger, then the question, last.
        let held = "Owner (message 7):\n안녕, 지금 어떤 모델이야?\n\n";
        let resumed = stand_in_prompt("Task 7: working", "", &[], held, &[7]);
        assert_eq!(
            resumed,
            format!("Task 7: working\n\nAnswer this question first, in its language:\n{held}")
        );
    }

    #[test]
    fn the_question_comes_last_after_the_ledger_and_the_cut_notes() {
        let ledger = "Task 7: working";
        let recent = vec!["Owner (message 3): hi".to_string()];
        let held = "Owner (message 5):\nwhich model?\n\n";
        let short = stand_in_prompt(ledger, "NOTES", &recent, held, &[5]);
        let at = |needle: &str| {
            short
                .find(needle)
                .unwrap_or_else(|| panic!("{needle} in {short}"))
        };
        assert!(at("Task 7: working") < at("NOTES"));
        assert!(at("NOTES") < at("The last exchanges:"));
        assert!(at("The last exchanges:") < at("Answer this question first, in its language:"));
        assert!(at("Answer this question first, in its language:") < at("which model?"));
        assert!(!short.contains("NOT SHOWN"));
        assert!(!short.contains("is away") && !short.contains("usage limit"));

        // ^ A cut falls on a char boundary: "한" is three bytes, so 4096 lands inside one.
        let notes = format!("a{}", "한".repeat(2000));
        let cut = stand_in_prompt(ledger, &notes, &recent, held, &[5]);
        assert!(cut.contains("\nNOT SHOWN: the rest of the notes.\n\nThe last exchanges:"));
        let kept = cut.split("\nNOT SHOWN").next().unwrap();
        let notes_part = kept.split("\n\n").nth(1).unwrap();
        assert!(
            notes_part.len() <= STAND_IN_NOTES_BYTES && notes_part.len() > STAND_IN_NOTES_BYTES - 3
        );

        // ^ Several held messages: one reply, the markers after the messages, the question first.
        let both = format!("{held}Owner (message 6):\nand now?\n\n");
        let batch = stand_in_prompt(ledger, "", &recent, &both, &[5, 6]);
        assert!(batch.starts_with("Task 7: working\n\nThe last exchanges:"));
        assert!(batch.find("and now?").unwrap() < batch.find("> message 5, > message 6").unwrap());
    }
}
