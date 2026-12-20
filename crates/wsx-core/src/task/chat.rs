//! The chat as rows: the log classified once, for the web's bubbles and the TUI's
//! chat, which only render them. ref: docs/tasks.md "Chat host", docs/web-client-tasks.md
//! "Project screen"

use super::chat_host::{
    first_line, says_nothing, ApprovalAction, ApprovalLine, Author, ChatEntry, ChatEvent, Level,
    Party, Quote, Short, Thread, STOPPED_BY_OWNER,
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
pub fn quoted_message(log: &[ChatEntry], answers: &[u64], place: Option<Thread>) -> Option<u64> {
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
                ChatEvent::Delivered { ids } => delivered && ids.iter().any(|id| to.contains(id)),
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
    let approvals = super::chats::approvals_of(super::store::read_approvals(store_id)?, &viewer);
    let mut attention = dir.map(|_| super::needs::Attention::read(store_id, settings.land_auto));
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
        ChatEvent::Limit { until, .. } => Some(until.as_deref().map(|until| limit_time(until).0)),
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
        if open.seek(SeekFrom::Start(seen.len)).is_err() || open.read_to_end(&mut bytes).is_err() {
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
                if open.seek(SeekFrom::Start(start)).is_ok() && open.read_exact(&mut line).is_ok() {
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
            let marks: Vec<&ChatEntry> = taken.iter().flat_map(|(_, seen)| &seen.marks).collect();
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
