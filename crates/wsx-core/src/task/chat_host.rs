//! The project lead's conversation and state: `tasks/chats/<name>/`, the chat's own folder (the main chat's too).
//! ref: docs/tasks.md "Chat host"
//!
//! The chat host is the only writer of these files; `wsx chat read` reads the log.

use super::pictures::{self, Part};
use super::status::answered_after_stop;
use super::store::TaskDir;
use super::{TaskRecord, TaskState, TurnUsage};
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
