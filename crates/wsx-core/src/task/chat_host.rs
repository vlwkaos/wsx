//! The project lead's conversation and state: `tasks/chats/<name>/`, the chat's own folder (the main chat's too).
//! ref: docs/tasks.md "Chat host"
//!
//! The chat host is the only writer of these files; `wsx chat read` reads the log.

use super::status::answered_after_stop;
use super::store::TaskDir;
use super::{TaskRecord, TaskState, TurnUsage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How urgent a post of `wsx task post` is, besides the default info (no level).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
        /// The id of the message its leading `> <line>` quotes (`resolve_quote`): a tap on the
        /// quote opens the chat there. None for a quote written before ids, or by hand.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<u64>,
        /// The To check item (`c<n>`) an owner's reply to it answers; its leading `> <line>` is the
        /// item's check (`checks::item_reply`). A tap on the quote opens the item; the search finds
        /// the message by it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<String>,
        /// The owner messages another chat's answer comes back for (`asked_for_owner`): the
        /// reply that passes it on answers them. Written with the answer; empty on any other
        /// message.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        for_owner: Vec<u64>,
        /// The key of the thread an owner wrote the message in (`take_thread`); none when
        /// written in the main chat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<String>,
    },
    /// These messages went to the agent in one turn.
    Delivered { ids: Vec<u64> },
    Reply {
        id: u64,
        to: Vec<u64>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
        /// A short reply to a turn of only events: the lead's own work, which the chat
        /// shows as a muted line, not a message (`quiet_reply`, docs/tasks.md "Chat host").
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
        /// The id of the message its leading quote points at, as on `Message`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quote: Option<u64>,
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
    /// The usage limit paused the lead (`until`: the time it resumes, "00:10") or lifted.
    /// Written by wsx; the chat shows it as a status line. ref: docs/web-client-tasks.md
    Limit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<String>,
    },
    /// The agent process ended outside a reply.
    Stopped { reason: String },
    /// The owner dismissed the question of reply `id` (`wsx chat dismiss`): it asks no more.
    /// No turn reads it. ref: docs/tasks.md "Chat host"
    Answered { id: u64 },
    /// The owner read the thread whose root row has the key `key` (`wsx chat read-thread`). No turn
    /// reads it; it is no row (`thread::mark_unread`).
    ThreadRead { key: String },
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

/// The longest line that is a quiet reply or a progress line, as long as the web's first
/// sentence (`firstSentence` in lib.js). A progress line is logged whole (`ChatEvent::Agent`).
pub const LINE_CHARS: usize = 200;

/// Whether a reply to a turn of only events is quiet: one line of at most 200 characters. A
/// longer reply (a table, a list, paragraphs) is a message even after events.
pub fn quiet_reply(text: &str) -> bool {
    let text = text.trim();
    !text.contains('\n') && text.chars().count() <= LINE_CHARS
}

/// Whether a text block of a turn, with a tool call after it, is progress and no part of the
/// reply: one line of at most 200 characters that holds no `> message <id>` marker. Anything
/// longer or in several lines is an answer, even before a tool call. The block stays in the
/// log as an `Agent` line. ref: docs/tasks.md "Reply text"
pub fn progress_line(text: &str) -> bool {
    quiet_reply(text) && !text.contains(QUOTE_REF)
}

/// Whether a reply says nothing to the owner: `-` (nothing changed) or no text. It is quiet, and
/// no chat shows it (docs/tasks.md "Chat host").
pub fn says_nothing(text: &str) -> bool {
    matches!(text.trim(), "" | "-")
}

/// Whether a reply asks the owner: its last line ends with a question mark. A reply that ends with
/// a code block ends with its fence, and one that ends with a table with a row, which does not
/// count; trailing emphasis or a closing bracket does not hide the mark.
pub fn asks_owner(text: &str) -> bool {
    let last = text.trim_end().lines().last().unwrap_or_default().trim();
    !last.starts_with('|')
        && last
            .trim_end_matches(['*', '_', '`', ')', '"', '\''])
            .ends_with(['?', '？'])
}

/// The longest quoted line, its ellipsis included.
const QUOTE_CHARS: usize = 120;
/// A reply that opens with this and a message id quotes that message.
pub const QUOTE_REF: &str = "> message ";

/// What an owner's message answers: a chat message by its id, or a To check item by its `c<n>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answers {
    Message(u64),
    Check(String),
    /// A task's row, by its line `#<n>: <what to do>` (`needs::Ask::line`).
    Line(String),
}

/// Ahead of the owner's message, the thread it was written in: `> thread <row key>`.
const THREAD_REF: &str = "> thread ";

/// `text` as written in the thread `key`, if in one.
pub fn written_in(text: String, key: Option<&str>) -> String {
    match key {
        Some(key) => format!("{THREAD_REF}{key}\n{text}"),
        None => text,
    }
}

/// A message split into the thread it was written in (`written_in`) and the rest. Only a row's
/// key is one: a quoted line that begins with the word is the message's own.
pub fn take_thread(text: String) -> (Option<String>, String) {
    let key = |key: &str| {
        let kinds = ["reply-", "message-", "task-", "check-"];
        kinds.iter().any(|kind| key.starts_with(kind))
            && key.len() <= 40
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    match text
        .strip_prefix(THREAD_REF)
        .and_then(|rest| rest.split_once('\n'))
    {
        Some((thread, rest)) if key(thread) => (Some(thread.to_string()), rest.to_string()),
        _ => (None, text),
    }
}

/// `text` with the quote of what it answers ahead of it, the one form the host reads
/// (`QUOTE_REF`, `checks::QUOTE_REF`): the web's say route, the TUI's composer and a reply's
/// own quote build it here.
pub fn answering(text: &str, answers: Option<&Answers>) -> String {
    match answers {
        None => text.to_string(),
        Some(Answers::Message(id)) => format!("{QUOTE_REF}{id}\n\n{text}"),
        Some(Answers::Check(id)) => format!("{}{id}\n\n{text}", super::checks::QUOTE_REF),
        Some(Answers::Line(line)) => format!("> {line}\n\n{text}"),
    }
}

/// The id a reply quotes with `> message <id>` on its first line.
pub fn quoted_id(text: &str) -> Option<u64> {
    let line = text.trim_start().strip_prefix(QUOTE_REF)?;
    line.lines().next()?.trim().parse().ok()
}

/// A message split into its leading owner-format quote (`> <line>` and an empty line) and the
/// words after it. The web's composer writes this format (`withQuote` in web/reply.js).
pub fn split_quote(text: &str) -> (Option<&str>, &str) {
    let Some((line, rest)) = text.strip_prefix("> ").and_then(|t| t.split_once('\n')) else {
        return (None, text);
    };
    (Some(line), rest.strip_prefix('\n').unwrap_or(rest))
}

/// A message's first line without its own quote, cut to 120 characters: the line a quote of it
/// carries, and the only cut of it (the web reads `quote` of a chat row).
pub fn quote_of(text: &str) -> String {
    let line = split_quote(text)
        .1
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    super::view::clip(line, QUOTE_CHARS)
}

/// A message that opens with `> message <id>` quotes that message in the owner's format
/// (`> <its first line>` and an empty line) and keeps the id, so the chat needs no second format
/// and a tap finds the message at any age. A chat's quote means "this answers that message",
/// so it names only the owner's or another chat's message (`by_owner` false): its own replies and
/// events drop the line like a bad or unknown id. The owner's Reply (`by_owner`) may also name a
/// reply that says something. The message still stands, and the note says why. A later line that
/// is only `> message <id>` (a reply that answers several messages) becomes that message's quote
/// line, or goes the same way (`marker_ids`; task 572). Returns the text, the quoted id and the note.
pub fn resolve_quote(
    text: &str,
    log: &[ChatEntry],
    by_owner: bool,
) -> (String, Option<u64>, Option<String>) {
    let quote = |id: u64| {
        log.iter()
            .find_map(|entry| match &entry.event {
                ChatEvent::Message {
                    id: found,
                    from: Author::Owner | Author::Peer { .. },
                    text,
                    ..
                } if *found == id => Some(text),
                ChatEvent::Reply {
                    id: found,
                    text,
                    quiet: false,
                    ..
                } if by_owner && *found == id && !says_nothing(text) => Some(text),
                _ => None,
            })
            .map(|said| quote_of(said))
            .filter(|quote| !quote.is_empty())
    };
    let text = text.trim_start();
    let Some(line) = text.strip_prefix(QUOTE_REF) else {
        return (inline_quotes(text, &quote), None, None);
    };
    let (line, rest) = line.split_once('\n').unwrap_or((line, ""));
    let rest = inline_quotes(rest.trim_start_matches('\n'), &quote);
    let id = quoted_id(text);
    match id.and_then(&quote) {
        Some(quote) => (format!("> {quote}\n\n{rest}"), id, None),
        None => (
            rest,
            None,
            Some(format!(
                "no owner or chat message {} to quote: line dropped",
                line.trim()
            )),
        ),
    }
}

/// The ids of the lines of `text` that are only `> message <id>`, from the first column and
/// outside a code fence: the leading one and any later.
pub fn marker_ids(text: &str) -> Vec<u64> {
    markers(text).filter_map(|(_, id)| id).collect()
}

/// Each line of `text` split on `\n`, with its id when it is a marker (`marker_ids`).
fn markers(text: &str) -> impl Iterator<Item = (&str, Option<u64>)> {
    let mut fenced = false;
    text.split('\n').map(move |line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let id = (!fenced)
            .then(|| line.trim_end().strip_prefix(QUOTE_REF)?.parse().ok())
            .flatten();
        (line, id)
    })
}

/// `text` with each marker line (`marker_ids`) made that message's quote line
/// (`> <its first line>`), or dropped when `quote` finds none. Any other line stays.
fn inline_quotes(text: &str, quote: &impl Fn(u64) -> Option<String>) -> String {
    if marker_ids(text).is_empty() {
        return text.to_string();
    }
    markers(text)
        .filter_map(|(line, id)| match id {
            None => Some(line.to_string()),
            Some(id) => quote(id).map(|quote| format!("> {quote}")),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl ChatEntry {
    /// An entry as read from the log: a reply stored as quiet before the length rule keeps its
    /// flag only when it is short, and one that `says_nothing` is quiet.
    pub(super) fn read(line: &[u8]) -> Option<Self> {
        let mut entry: Self = serde_json::from_slice(line).ok()?;
        if let ChatEvent::Reply { text, quiet, .. } = &mut entry.event {
            *quiet = (*quiet && quiet_reply(text)) || says_nothing(text);
        }
        Some(entry)
    }

    /// The id of the message this message or reply quotes (`ChatEvent::Message::quote`).
    pub fn quote_id(&self) -> Option<u64> {
        match &self.event {
            ChatEvent::Message { quote, .. } | ChatEvent::Reply { quote, .. } => *quote,
            _ => None,
        }
    }

    /// The To check item an owner's message answers (`ChatEvent::Message::check`).
    pub fn check_id(&self) -> Option<&str> {
        match &self.event {
            ChatEvent::Message { check, .. } => check.as_deref(),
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

/// The entries since the lead's last reply that are its own steps and lines, newest first.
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
    /// The id of the lead's newest reply that says something: the turn text names it, since
    /// a reply quotes a message by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reply: Option<u64>,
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
    /// The `unix_ms` of the newest bare Fail of a To check item seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_seen_ms: Option<u64>,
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
    /// The `unix_ms` of the newest process-stop record (`LogEvent::ProcessesStopped`) of each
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
pub struct RunSpec {
    pub argv: Vec<String>,
    pub cwd: String,
    /// Why the agent asks, shown with the command.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// One line of `approvals.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Whether the owner's message `id` is in the lead's running turn: the last delivered
/// turn has no reply yet and holds that message from the owner. ref: docs/tasks.md "Approvals"
pub fn owner_said_in_turn(log: &[ChatEntry], id: u64) -> Result<(), String> {
    let turn = log.iter().rev().find_map(|entry| match &entry.event {
        ChatEvent::Reply { .. } => Some(None),
        ChatEvent::Delivered { ids } => Some(Some(ids)),
        _ => None,
    });
    let Some(Some(ids)) = turn else {
        return Err("no chat turn runs".into());
    };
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

/// The reason of the `stopped` entry that `wsx project stop` logs: it drops the running turn.
pub const STOPPED_BY_OWNER: &str = "the owner stopped the project";

/// The owner messages an answer of `peer` comes back for: those of the turn that sent `peer`
/// the newest question in `log`, and those that turn's own answers from chats came back for,
/// so a follow-up question keeps them. None for a question of a turn with only events or other
/// chats' words. A failed turn goes on in its retry; a post is no turn. Not
/// `owner_said_in_turn`, which grants authority from the last delivery alone.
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
            ChatEvent::Reply { post: true, to, .. } => posted.extend(to),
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
