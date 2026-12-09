//! The chat as rows: the log classified once, for the web's bubbles and the TUI's
//! chat, which only render them. ref: docs/tasks.md "Chat host", docs/web-client-tasks.md
//! "Project screen"

use super::chat_host::{
    quote_of, says_nothing, split_quote, ApprovalLine, Author, ChatEntry, ChatEvent, Level, Party,
    Short,
};
use super::checks::CheckItem;
use super::store::{self, contains_bytes, ChatDir, FIRST_READ_BYTES};
use super::thread::quoted_task;
use crate::routine::RunRecord;
use anyhow::{bail, Result};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Most entries the chat shows at once.
pub const CHAT_ENTRIES: usize = 200;
/// A window around a message shows this many chat entries before it, unless the asker says.
const AROUND_BEFORE: usize = 40;
/// A question older than this asks no more (docs/tasks.md "Chat host").
pub const ASKS_WITHIN_MS: u64 = 7 * 24 * 3600 * 1000;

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
        // ^ Ids grow: an entry below `id` and none at it means the message is not in the log.
        // Else enough entries before it, or the oldest file's start, end the read.
        return dir.read_around(FIRST_READ_BYTES, |log| {
            match log.iter().position(|entry| entry.id() == Some(*id)) {
                Some(at) => (log[..at].iter().filter(|e| in_chat(e)).rev())
                    .skip(before.saturating_sub(1))
                    .any(|e| e.id().is_some()),
                None => log
                    .iter()
                    .any(|entry| entry.id().is_some_and(|at| at < *id)),
            }
        });
    }
    dir.read_back(FIRST_READ_BYTES, |log| {
        let shown = match window {
            Window::Tail => log.iter().filter(|entry| in_chat(entry)).count() > CHAT_ENTRIES,
            // ^ Ids grow: an entry at or before `id` means every entry after it is read.
            Window::After(id) => log
                .iter()
                .any(|entry| entry.id().is_some_and(|at| at <= *id)),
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

/// Whether `log` reaches back past the questions that can still ask at `now`.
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
    )
}

/// The owner message a chat's reply to the turn `to` quotes, or None. `log` holds the entries
/// up to now, the reply not yet. The one place that chooses which message a reply relates to and
/// whether the quote helps (docs/tasks.md "A quote"). A quote means "this answers that message",
/// so only a message the lead answers can be quoted, and a turn with no owner message (events,
/// another chat's words) has none. A quote helps when the reply will not sit directly under what
/// it answers: the newest owner message of the turn, quoted when the turn held more than one or
/// any chat item was logged after it.
pub fn quoted_message(log: &[ChatEntry], to: &[u64]) -> Option<u64> {
    let owners: Vec<usize> = (0..log.len())
        .filter(|&at| {
            log[at].id().is_some_and(|id| to.contains(&id))
                && matches!(
                    &log[at].event,
                    ChatEvent::Message {
                        from: Author::Owner,
                        ..
                    }
                )
        })
        .collect();
    let &newest = owners.last()?;
    let apart = owners.len() > 1 || log[newest + 1..].iter().any(in_chat);
    log[newest].id().filter(|_| apart)
}

/// The entries of `window` in `log` (`read_chat`), and how many older ones were left out.
/// `names`: what the rows show, which a find matches.
pub fn chat_window<'a>(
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
            return (divider_first(log, entries), skipped);
        }
    }
    let (start, limit) = match window {
        Window::Tail => (0, CHAT_ENTRIES),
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
    (divider_first(log, entries), skipped)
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
    /// The line a quote of it carries (`quote_of`).
    pub quote: String,
    /// The reply as written.
    #[serde(skip)]
    pub text: String,
}

/// The replies that ask the owner (`asks`) and are not answered, oldest first. An owner
/// message that quotes one, or the row of the task it is about, answers it; one with no quote answers the newest open one before
/// it; one that quotes anything else answers none. A dismiss (`Answered`) answers its reply.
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
    /// The answer without its leading quote.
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
    // ^ The turn began when its messages were delivered; its reply ends it.
    let mut turn_from: Option<u64> = None;
    for entry in log {
        match &entry.event {
            ChatEvent::Delivered { .. } => turn_from = Some(entry.unix_ms),
            ChatEvent::Reply { id, text, asks, .. } => {
                let from = turn_from.take();
                if *asks && !asked_in_turn(approvals, chat, from, entry.unix_ms) {
                    let line = text.trim_end().lines().last().unwrap_or_default().trim();
                    questions.push((*id, line.to_string()));
                    open.push(OpenAsk {
                        id: *id,
                        unix_ms: entry.unix_ms,
                        quote: quote_of(text),
                        text: text.clone(),
                    });
                }
            }
            ChatEvent::Message {
                id,
                from: Author::Owner,
                text,
                quote,
                ..
            } => {
                // ^ A quote with its id answers that question; an old one, by its line.
                let (quoted, body) = split_quote(text);
                let at = match (quote, quoted) {
                    (Some(id), _) => open.iter().rposition(|ask| ask.id == *id),
                    // ^ An answer to a task's row (`#<n>: ...`) answers the question about it.
                    (None, Some(quoted)) => open
                        .iter()
                        .rposition(|ask| ask.quote == quoted.trim())
                        .or_else(|| {
                            let task = quoted_task(quoted)?;
                            open.iter()
                                .rposition(|ask| named_task(&ask.text) == Some(task))
                        }),
                    (None, None) => open.len().checked_sub(1),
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
                        answer: body.to_string(),
                    });
                }
            }
            ChatEvent::Answered { id } => open.retain(|ask| ask.id != *id),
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
pub fn asking_since(dir: &ChatDir, since: u64) -> Result<Vec<OpenAsk>> {
    // ^ Where serde writes them: `unix_ms`, `kind` and a message's `from` first, a reply's
    // `asks` after its text, near the end (`ChatEvent`). A quote in a text is escaped, so a
    // text never holds these quoted words. The marks leave out the colon: a line written with
    // a space after it (a hand-written fixture) passes too; what passes needlessly is parsed.
    let keep = |line: &[u8]| {
        let head = &line[..line.len().min(128)];
        let tail = &line[line.len().saturating_sub(256)..];
        contains_bytes(head, b"\"answered\"")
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

/// The lead's last reply to an event of task `task` since `since`; none while it gave none.
pub fn lead_replied(dir: &ChatDir, task: u32, since: u64) -> Result<Option<String>> {
    let keep = |line: &[u8]| {
        let head = &line[..line.len().min(128)];
        contains_bytes(head, b"\"reply\"")
            || (contains_bytes(head, b"\"message\"") && contains_bytes(head, b"\"events\""))
    };
    let log = dir.read_back_where(FIRST_READ_BYTES, keep, |log| reaches(log, since))?;
    let mut events = Vec::new();
    let mut words = None;
    for entry in log.iter().filter(|entry| entry.unix_ms >= since) {
        match &entry.event {
            ChatEvent::Message { id, short, .. }
                if short.iter().any(|short| short.task == Some(task)) =>
            {
                events.push(*id);
            }
            ChatEvent::Reply { to, text, .. } if to.iter().any(|id| events.contains(id)) => {
                words = Some(text.clone());
            }
            _ => {}
        }
    }
    Ok(words)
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
    dir.append(ChatEvent::Answered { id })
}

/// The owner read the thread whose root row has the key `key` (`wsx chat read-thread`).
pub fn mark_read(dir: &ChatDir, key: &str) -> Result<()> {
    dir.append(ChatEvent::ThreadRead { key: key.into() })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowKind {
    /// A message with its author: the owner's, a reply of the lead, what it sent another
    /// lead, or a message of another lead or a chat.
    Message,
    /// A muted line of wsx: an event in its short form, or the usage limit.
    Line,
    /// A quiet reply: the lead's own work, a muted line under its name.
    Quiet,
    /// A new conversation, or the lead stopped.
    Note,
    /// What the lead and another chat said to each other, folded into one line that opens to
    /// the words: `Talked to <name>`.
    Talk,
}

/// Who wrote a row: `owner`, `manager` (the chat's other side) or `peer:<key>` on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// What a muted row says as marks: one task, its new state and its checks. Built from the facts
/// of the events the row is or answers (`Short`), never read from the lead's prose, so the
/// web and the TUI draw the same marks (a `#n` link, a status chip, a check count).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Token {
    pub task: u32,
    /// The task's state in the words of `task::status` (`landed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// `status::tone` of `state`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<&'static str>,
    /// How many checks passed, of how many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<[u32; 2]>,
}

impl Token {
    fn of(short: &Short) -> Option<Self> {
        Some(Self {
            task: short.task?,
            tone: short.state.as_deref().and_then(super::status::tone),
            state: short.state.clone(),
            checks: short.checks,
        })
    }
}

/// One message of a `Talk` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Said {
    /// Who wrote it: the other chat's agent's name, or the chat's own lead's.
    pub name: String,
    /// The other chat's key (`Party::key`) when it wrote it; none for the chat's own lead, so
    /// a client reads a bare `#n` as the right project's task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<String>,
    pub text: String,
}

/// The most marks a muted reply shows.
const TOKENS: usize = 4;

/// One row of the chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatRow {
    pub kind: RowKind,
    /// Stable while rows come and go: `<entry kind>-<id>`, `-<n>` for an event line.
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<Speaker>,
    /// The author's shown name: "You", the lead's, a peer's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// "Recap", "Reply", "To <name>", "Reply to <name>".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The message's leading quote (`split_quote`); `text` is the words after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quoted: Option<String>,
    pub text: String,
    /// A quiet reply's first sentence (`view::first_sentence`) when it says more: the chats show
    /// it and a More that opens the rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_sentence: Option<String>,
    /// The line a quote of this message carries (`quote_of`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    /// The id of the message the leading quote points at: a tap goes to it at any age.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quoted_id: Option<u64>,
    /// The To check item the leading quote is the check of (`ChatEvent::Message::check`): a tap
    /// goes to its bubble, else to the To check list at it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quoted_check: Option<String>,
    /// What the row asks the owner (`thread::mark_asks`): of a task's root, its thread's row; of
    /// a row in a thread, that ask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Box<super::needs::Ask>>,
    /// The To check item the row is, of a view that draws it among the rows (`thread::open_now`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_item: Option<String>,
    /// On the row of a task that waits for the owner (`thread::mark_asks`): what lands and its
    /// title, under the `text` that says what to do and the `note` that says what to check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need: Option<String>,
    /// On a landed task's line: what changed, the first line of its result's `changed`. On a
    /// `need` row: what to check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// An event line's leading task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    /// A `Talk` row's messages, oldest first; its `text` is empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<Said>,
    /// The marks of an event line that changes a task's state, and of a muted reply to such
    /// events: the newest per task, at most `TOKENS`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tokens: Vec<Token>,
    /// A reply that asks the owner, with no owner message after it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// A reply wsx posted with no agent turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub post: bool,
    /// A post's level (`wsx task post --level warn|bad`): the chats show its word and color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    /// The pending approvals this reply carries: each goes to the reply of the turn that asked, else the newest reply before it (`carrier`; a post carries none).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<String>,
    /// A stand-in agent wrote this reply: its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provisional: Option<String>,
    /// The lead stopped.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub danger: bool,
    /// An owner message the held lead has not taken into a turn (`waiting_ids`): the chats
    /// show it as waiting, after the other rows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// The key of the row this one is a reply in (`thread::place`): the thread shows it, the
    /// main chat does not, except an open ask (docs/design/task-threads.md "Threads").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// On a thread's root: where the thread stands (`thread::set_states`); the main chat shows it
    /// in the root's bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_state: Option<super::thread::ThreadState>,
    /// On a thread's root: a lead reply the owner has not read (`thread::mark_unread`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

impl ChatRow {
    fn new(kind: RowKind, key: String, entry: &ChatEntry, text: String) -> Self {
        Self::blank(kind, key, entry.id(), entry.unix_ms, text)
    }

    /// A muted line of wsx that no log entry says: a task's root row (`thread::group_checks`).
    pub(super) fn line(key: String, unix_ms: u64, text: String) -> Self {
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
            first_sentence: None,
            quote: None,
            quoted_id: None,
            quoted_check: None,
            need: None,
            note: None,
            task: None,
            said: Vec::new(),
            tokens: Vec::new(),
            asks: false,
            post: false,
            level: None,
            approvals: Vec::new(),
            turn: None,
            check_item: None,
            provisional: None,
            danger: false,
            queued: false,
            thread: None,
            thread_state: None,
            unread: false,
        }
    }

    /// A message of `author`, its leading quote apart.
    fn said(key: String, entry: &ChatEntry, author: Speaker, name: String, text: &str) -> Self {
        let (quoted, body) = split_quote(text);
        let quote = Some(quote_of(text)).filter(|quote| !quote.is_empty());
        Self {
            author: Some(author),
            name: Some(name),
            quoted: quoted.map(str::to_string),
            quote,
            quoted_id: entry.quote_id(),
            quoted_check: entry.check_id().map(str::to_string),
            ..Self::new(RowKind::Message, key, entry, body.trim().to_string())
        }
    }
}

/// A chat read for a viewer: the page and the approvals that go with it.
pub struct Reading {
    pub page: Page,
    /// The approvals this chat shows: its own requests (`chats::owner`) and their decisions.
    pub approvals: Vec<ApprovalLine>,
    /// The open To check items of the tasks this chat owns.
    pub items: Vec<CheckItem>,
    /// What this chat asks the owner (`needs::Attention::of`).
    pub asks: Vec<super::needs::Ask>,
    /// Every To check item of the viewer's tasks, decided ones too.
    pub checked: Vec<CheckItem>,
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
    let approvals = super::chats::approvals_of(super::store::read_approvals(store_id)?, &viewer);
    // ^ Every item of the viewer's tasks, decided ones too: a task's To check talk is one thread
    // (`thread::group_checks`), and the open items are the ones that still wait.
    let every = super::chats::checks_of(store_id, super::checks::read(store_id)?, &viewer);
    let items: Vec<CheckItem> = every
        .iter()
        .filter(|item| item.state == super::checks::CheckState::Open)
        .cloned()
        .collect();
    let mut page = match dir {
        Some(dir) => page(
            dir,
            window,
            &names,
            &super::chat_host::pending_approvals(&approvals),
            &every,
            super::now_unix_ms(),
            edit,
        )?,
        None => Page::default(),
    };
    note_landed(&mut page.rows, store_id);
    let asks = dir.map_or_else(Vec::new, |dir| {
        let attention = super::needs::Attention::read(store_id, settings.land_auto);
        super::thread::follow_tasks(&mut page.rows, &attention.words);
        attention.of(&dir.chat)
    });
    Ok(Reading {
        page,
        approvals,
        items,
        asks,
        checked: every,
    })
}

/// A landed task's line says what changed: the first line of its result's `changed`.
fn note_landed(rows: &mut [ChatRow], store_id: &str) {
    for row in rows {
        let [token] = row.tokens.as_slice() else {
            continue;
        };
        if row.kind != RowKind::Line || token.state.as_deref() != Some("landed") {
            continue;
        }
        row.note = super::store::TaskDir::open(store_id, token.task)
            .ok()
            .and_then(|dir| super::view::read_result(&dir))
            .and_then(|result| result["result"]["changed"][0].as_str().map(str::to_string));
    }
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
/// `checks`: the To check items of the chat's tasks, decided ones too (`thread::group_checks`).
pub fn page(
    dir: &ChatDir,
    window: &Window,
    names: &Names,
    approvals: &[&ApprovalLine],
    checks: &[CheckItem],
    now: u64,
    mut edit: impl FnMut(&mut ChatEntry),
) -> Result<Page> {
    let mut log = read_chat(dir, window)?;
    // ^ A read after an id also reads the chat's newest part, where its rows are placed.
    if let Window::After(id) = window {
        let newest = read_chat(dir, &Window::Tail)?;
        if newest
            .iter()
            .any(|entry| entry.id().is_some_and(|at| at <= *id))
        {
            log = newest;
        }
    }
    let asks = asking(dir, now)?;
    let (entries, skipped) = chat_window(&log, window, names);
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
    let mut classify = |entries: Vec<&ChatEntry>, items: Option<&[CheckItem]>| {
        let mut entries: Vec<ChatEntry> = entries.into_iter().cloned().collect();
        entries.iter_mut().for_each(&mut edit);
        let refs: Vec<&ChatEntry> = entries.iter().collect();
        let mut rows = chat_rows(&refs, &approvals, &asks, &waiting, names);
        if let Some(items) = items {
            super::thread::group_checks(&mut rows, items);
        }
        (entries, rows)
    };
    // ^ A read after an id answers what is new alone, so no root is made for it: an unchanged
    // chat answers no rows.
    let after = matches!(window, Window::After(_));
    let (entries, mut rows) = classify(entries, (!after).then_some(checks));
    if after && !rows.is_empty() {
        let tail = chat_window(&log, &Window::Tail, names).0;
        rows = placed(rows, classify(tail, Some(checks)).1);
    }
    super::thread::mark_unread(&mut rows, &log);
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
/// thread and showed in the main chat.
fn placed(new: Vec<ChatRow>, newest: Vec<ChatRow>) -> Vec<ChatRow> {
    let same = |one: &ChatRow, other: &ChatRow| {
        let line = |row: &ChatRow| row.task.filter(|_| row.kind == RowKind::Line);
        one.key == other.key
            || (one.id.is_some() && one.id == other.id)
            || (line(one).is_some() && line(one) == line(other))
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

/// The owner messages in `log` the lead has not taken into a turn while it is held (a usage
/// limit, an agent error or a failed start: the newest `limit` or `stopped` entry that no
/// resume or reply followed). Else none: a message waits only moments for a free lead.
/// ref: docs/tasks.md "Chat host"
pub fn waiting_ids(log: &[ChatEntry]) -> Vec<u64> {
    let held = log.iter().rev().find_map(|entry| match &entry.event {
        ChatEvent::Limit { until } => Some(until.is_some()),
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
            ChatEvent::Reply { to, .. } => !to.iter().any(|id| later.contains(id)),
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

/// The chat window's entries (`chat_window`) as rows. `approvals`: the pending approvals
/// (`pending_approvals`); a quiet reply that carries one is a message. `asks`: the open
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
    // ^ A posted event shows once, as the reply that says it to the owner (`post`); the log keeps
    // the event for the lead (docs/tasks.md "Chat host").
    let posted: HashSet<u64> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Reply { to, post: true, .. } => Some(to.iter().copied()),
            _ => None,
        })
        .flatten()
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
            id, unix_ms: at, ..
        } = line
        else {
            continue;
        };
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
            ChatEvent::Message {
                from: Author::Events,
                id,
                ..
            } if posted.contains(id) => {}
            ChatEvent::Message {
                from: Author::Events,
                text,
                short,
                ..
            } => event_rows(&mut rows, entry, text, short),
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
    super::thread::place(&mut rows, entries);
    rows.extend(queued);
    rows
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
            ChatEvent::Reply { to, post: true, .. } => {
                to.is_empty() || !to.iter().all(|id| old.contains(id))
            }
            _ => true,
        })
        .collect()
}

/// The window `shown` of `log` in the order its rows show: a new conversation's divider goes
/// directly above the first message it answers, one logged before the rotation and delivered in
/// the first `Delivered` after it (the host rotates as it takes the waiting messages for a turn).
/// The log keeps its order. A rotation at idle, one with a stop or pause between it and that
/// message, or one whose message is outside the window keeps its place, so holds fold as before.
/// ref: docs/tasks.md "Chat host" (New conversation)
fn divider_first<'a>(log: &'a [ChatEntry], mut shown: Vec<&'a ChatEntry>) -> Vec<&'a ChatEntry> {
    let place = |list: &[&ChatEntry], entry: &ChatEntry| {
        list.iter().position(|item| std::ptr::eq(*item, entry))
    };
    for (at, rotated) in log.iter().enumerate() {
        if !matches!(rotated.event, ChatEvent::Rotated { .. }) {
            continue;
        }
        let Some(from) = place(&shown, rotated) else {
            continue;
        };
        let Some(ids) = log[at + 1..].iter().find_map(|entry| match &entry.event {
            ChatEvent::Delivered { ids } => Some(ids),
            _ => None,
        }) else {
            continue;
        };
        let first = log[..at].iter().position(
            |entry| matches!(&entry.event, ChatEvent::Message { id, .. } if ids.contains(id)),
        );
        let Some(first) = first.filter(|&first| !log[first..at].iter().any(held_kind)) else {
            continue;
        };
        if place(&shown, &log[first]).is_some() {
            let moved = shown.remove(from);
            let to = place(&shown, &log[first]).unwrap_or(from);
            shown.insert(to, moved);
        }
    }
    shown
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
fn peer_name(party: &Party) -> String {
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

/// The row of what another chat and the lead said to each other: the muted line `Talked to
/// <name>` that opens to the words (`push_row` joins a run with one chat). Empty words (`-`) show
/// nothing. ref: docs/tasks.md "Chat host"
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
        tag: Some(format!("Talked to {name}")),
        said: vec![Said {
            name: from.map_or_else(|| own.to_string(), peer_lead),
            peer: from.map(Party::key),
            text: text.to_string(),
        }],
        name: Some(name),
        ..ChatRow::new(RowKind::Talk, key, entry, String::new())
    })
}

/// `row` after the rows shown, a `Talk` joined to the `Talk` with the same chat before it: one
/// line for a run of messages, which keeps its first key and takes the last time.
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

/// The lines of an events message, one row each unless the line repeats: a task's line is a repeat
/// when it has the text of that task's latest line since the last message bubble (any time later);
/// a line with no task, when it has the text of the row before it.
fn event_rows(rows: &mut Vec<ChatRow>, entry: &ChatEntry, text: &str, short: &[Short]) {
    // ^ A line logged before `short` shows its first clause.
    let lines: Vec<Short> = match short.is_empty() {
        false => short.to_vec(),
        true => text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(Short::plain)
            .collect(),
    };
    for (nth, line) in lines.into_iter().enumerate() {
        // ^ A task's lines fold into its newest (`thread::place`); another line shows once in a run.
        let repeat = line.task.is_none()
            && rows
                .last()
                .is_some_and(|row| row.kind == RowKind::Line && row.text == line.text);
        if !repeat {
            rows.push(ChatRow {
                task: line.task,
                tokens: line.state.iter().filter_map(|_| Token::of(&line)).collect(),
                ..ChatRow::new(
                    RowKind::Line,
                    format!("{}-{nth}", row_key(entry, "message")),
                    entry,
                    line.text,
                )
            });
        }
    }
}

/// The row of a chat reply. `approvals`: the ids of the pending approvals it carries. `said`:
/// the messages of the window, which tell what the reply answers.
///
/// The one rule of what reaches the owner as a bubble: a reply is a bubble when it answers an
/// owner message, a chat's answer to the owner's question (`Message::for_owner`) or a recap (or
/// none the window knows), asks, carries an approval or is a post. Any other reply, one to
/// events or to another chat, is a muted line (`Quiet`) with the marks of the events it answers;
/// its words open under it. A reply that says nothing (`-`) has no row.
/// ref: docs/tasks.md "Chat host"
fn reply_row(
    entry: &ChatEntry,
    approvals: Vec<String>,
    recaps: &HashSet<u64>,
    asks: &[OpenAsk],
    names: &Names,
    said: &HashMap<u64, &ChatEvent>,
) -> Option<ChatRow> {
    let ChatEvent::Reply {
        to,
        text,
        quiet,
        id,
        provisional,
        post,
        level,
        ..
    } = &entry.event
    else {
        return None;
    };
    let asking = asks.iter().any(|ask| ask.id == *id);
    // ^ A reply to events keeps the rule of `quiet`: a long one, or one for the owner, is a
    // message. A reply only to another chat's words is its own work, unless they answer a
    // question asked for the owner.
    let to_peers = !to.is_empty()
        && to.iter().all(|id| {
            matches!(
                said.get(id),
                Some(ChatEvent::Message {
                    from: Author::Peer { .. },
                    for_owner,
                    ..
                }) if for_owner.is_empty()
            )
        });
    // ^ A quiet reply stays a muted line unless it carries an approval; a posted line is quiet.
    let keeps = !approvals.is_empty() || (!*quiet && (asking || *post || level.is_some()));
    if says_nothing(text) && !keeps {
        return None;
    }
    if !keeps && (*quiet || to_peers) {
        let text = text.trim();
        let first = super::view::first_sentence(text);
        let mut tokens: Vec<Token> = Vec::new();
        for token in to.iter().filter_map(|id| match said.get(id) {
            Some(ChatEvent::Message { short, .. }) => Some(short),
            _ => None,
        }) {
            for token in token.iter().filter_map(Token::of) {
                tokens.retain(|kept| kept.task != token.task);
                tokens.push(token);
            }
        }
        tokens.drain(..tokens.len().saturating_sub(TOKENS));
        return Some(ChatRow {
            author: Some(Speaker::Agent),
            name: Some(names.own.to_string()),
            first_sentence: (first != text).then_some(first),
            tokens,
            ..ChatRow::new(
                RowKind::Quiet,
                row_key(entry, "reply"),
                entry,
                text.to_string(),
            )
        });
    }
    // ^ A pushed need is about the task whose event it answers: its row is that task's again.
    let task = post
        .then(|| {
            to.iter()
                .rev()
                .find_map(|id| match said.get(id) {
                    Some(ChatEvent::Message { short, .. }) => short
                        .iter()
                        .rev()
                        .find_map(Token::of)
                        .map(|token| token.task),
                    _ => None,
                })
                .or_else(|| waiting_task(text))
        })
        .flatten();
    Some(ChatRow {
        tag: to
            .iter()
            .any(|id| recaps.contains(id))
            .then(|| "Recap".into()),
        task,
        asks: asking,
        post: *post,
        level: *level,
        approvals,
        provisional: provisional.clone(),
        ..ChatRow::said(
            row_key(entry, "reply"),
            entry,
            Speaker::Agent,
            names.own.to_string(),
            text,
        )
    })
}

/// The one task `text` is about: every `#<n>` in it names the same one. Quoted lines are not
/// read.
pub(super) fn named_task(text: &str) -> Option<u32> {
    let mut named = None;
    for line in text.lines().filter(|line| !line.starts_with('>')) {
        for part in line.split('#').skip(1) {
            let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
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
        ChatEvent::Limit { until } => Some(ChatRow::new(
            RowKind::Line,
            row_key(entry, "limit"),
            entry,
            match until {
                Some(until) => format!("{} paused: usage limit, resumes at {until}", names.own),
                None => format!("{} resumed", names.own),
            },
        )),
        ChatEvent::Rotated { tokens, reason } => Some(ChatRow::new(
            RowKind::Note,
            row_key(entry, "rotated"),
            entry,
            match reason {
                Some(reason) => {
                    format!("New conversation: {reason}; the ledger carries the state.")
                }
                None => format!(
                    "New conversation after {} tokens; the ledger carries the state.",
                    grouped(*tokens)
                ),
            },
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
        ChatEvent::MoveFailed { to, reason, .. } => Some(ChatRow::new(
            RowKind::Note,
            row_key(entry, &format!("move-failed-{to}")),
            entry,
            format!("\u{2442} Not forked to {to}: {reason}; say it again"),
        )),
        _ => None,
    }
}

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

/// One segment of `hold_rows`: `reason` is the stop's, none for a run of limits alone.
fn fold_segment(
    rows: &mut Vec<ChatRow>,
    segment: &[&ChatEntry],
    reason: Option<&str>,
    names: &Names,
) {
    let count =
        |counts: fn(&ChatEvent) -> bool| segment.iter().filter(|e| counts(&e.event)).count();
    let stops = count(|event| matches!(event, ChatEvent::Stopped { .. }));
    let pauses = count(|event| matches!(event, ChatEvent::Limit { until: Some(_) }));
    let (Some(first), Some(last)) = (segment.first(), segment.last()) else {
        return;
    };
    let times = if reason.is_some() { stops } else { pauses };
    if times < 2 {
        rows.extend(segment.iter().filter_map(|entry| note_row(entry, names)));
        return;
    }
    // ^ How the run ended: paused until a time, resumed, or neither (a stop with no pause).
    let end = segment.iter().rev().find_map(|entry| match &entry.event {
        ChatEvent::Limit { until } => Some(until.as_deref()),
        ChatEvent::Stopped { .. } => Some(None),
        _ => None,
    });
    let own = names.own;
    let (text, kind) = match (reason, end) {
        (Some(reason), Some(Some(until))) => (
            format!("{own} stopped {times} times: {reason}; next try {until}"),
            RowKind::Note,
        ),
        (Some(reason), _) => (
            format!("{own} stopped {times} times: {reason}"),
            RowKind::Note,
        ),
        (None, Some(Some(until))) => (
            format!("{own} paused {times} times: usage limit, resumes at {until}"),
            RowKind::Line,
        ),
        (None, _) => (
            format!("{own} paused {times} times: usage limit"),
            RowKind::Line,
        ),
    };
    // ^ The first entry keys the row, the last gives its time: a run that grows keeps its row.
    rows.push(ChatRow {
        danger: reason.is_some(),
        unix_ms: last.unix_ms,
        ..ChatRow::new(kind, row_key(first, "held"), first, text)
    });
}

/// `n` with a comma between each group of three digits: `152,000`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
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
            entry(serde_json::json!({"kind": "message", "id": id, "from": "owner", "text": "m"}))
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
}
