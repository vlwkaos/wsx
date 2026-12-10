//! Threads of a chat: a view over its rows, keyed by the root row's key. Nothing stores a
//! thread: a row is placed by links the log already holds (an owner message's `quote` and
//! `check`, a reply's `to` and `asks`), so the web and the TUI draw one rule.
//! ref: docs/design/task-threads.md "Threads"

use super::chat::{chat_rows, named_task, ChatRow, Names, RowKind, Speaker};
use super::chat_host::{
    quote_of, split_quote, Author, ChatEntry, ChatEvent, Short, STOPPED_BY_OWNER,
};
use super::checks::{CheckItem, CheckState};
use super::needs::{self, Ask, AskKind, Word};
use super::view::clip;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Where a thread stands, derived from its rows: nothing stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    /// A row of it asks the owner.
    YourTurn,
    /// A message of the owner in it waits or was read and has no answer, or its task is still
    /// in progress.
    LeadWorking,
    /// The lead wrote last, nothing asks and its task is not in progress.
    Done,
}

impl ThreadState {
    pub fn words(self) -> &'static str {
        match self {
            Self::YourTurn => "Your turn",
            Self::LeadWorking => "Lead working",
            Self::Done => "Done",
        }
    }
}

/// Where one owner message stands, derived from the log alone (`message_states`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageState {
    /// Logged, for the next turn.
    Waiting,
    /// A turn holds it and has not answered it.
    Read,
    /// A reply names it.
    Answered,
}

/// The state of each owner message of `log`: `Delivered` makes it read, a reply that names it
/// (not a stand-in's) answered, and a turn that ends with no reply leaves it waiting. None for
/// a message moved to another chat, and for one a stop or a later turn passed by: no turn
/// takes it again (`chat_runner::restore`). ref: docs/tasks.md "Chat host"
pub fn message_states<'a>(
    log: impl IntoIterator<Item = &'a ChatEntry>,
) -> HashMap<u64, MessageState> {
    let mut states = HashMap::new();
    let (mut taken, mut routed) = (HashSet::new(), Vec::new());
    for entry in log {
        match &entry.event {
            ChatEvent::Message {
                id,
                from: Author::Owner,
                ..
            } => {
                states.insert(*id, MessageState::Waiting);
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
                to,
                usage,
                provisional: None,
                ..
            } => {
                for id in to {
                    if let Some(state) = states.get_mut(id) {
                        *state = MessageState::Answered;
                    }
                }
                // ^ A turn's own reply (it has a usage; a post has none).
                if usage.is_some() {
                    states.retain(|id, state| {
                        *state == MessageState::Answered || !taken.contains(id)
                    });
                }
            }
            ChatEvent::Stopped { reason } if reason == STOPPED_BY_OWNER => {
                states.retain(|id, state| *state == MessageState::Answered || !taken.contains(id));
            }
            ChatEvent::Stopped { .. } | ChatEvent::Limit { until: Some(_) } => {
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
        states.remove(&id);
    }
    states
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
    let mut places: Vec<Option<&str>> = rows
        .iter()
        .filter(|row| row.message_state == Some(MessageState::Read))
        .map(|row| row.thread.as_deref())
        .collect();
    places.sort_unstable();
    places.dedup();
    places
}

/// How much of a thread root's first line names the thread outside its chat.
const THREAD_WORDS: usize = 32;

/// The thread key of a To check item: the web draws the item as a row of this key.
pub fn check_key(id: &str) -> String {
    format!("check-{id}")
}

/// The thread key of a task's To check talk: the task's row is its root.
pub fn task_key(task: u32) -> String {
    format!("task-{task}")
}

/// The task a quoted `#<n>: <what to do>` names (`needs::Ask::line`).
pub(super) fn quoted_task(words: &str) -> Option<u32> {
    let (task, _) = words.strip_prefix('#')?.split_once(':')?;
    task.parse().ok()
}

/// Place `rows` (time order, of `entries`) in threads (`ChatRow::thread`):
/// - a post about a task folds into one row, its newest;
/// - an owner message is where it was written: in the thread it was sent from (the log's
///   `thread`: Reply on a message sends its thread's key), of the To check item it answers or of
///   the thread row it quotes; a quote with no thread of a row of the main chat (an older log, no
///   Reply writes one now) stays in the main chat;
/// - the lead's reply to events about one task, and its question to the owner about one task that
///   answers events, are in that task's thread;
/// - a lead reply is where the owner messages it answers (`to`) are; one that answers messages
///   in several places is split at its `> <message's first line>` quotes into one row per
///   message, each in that message's place (`split_reply`); an answer with no such quote stays
///   in the main chat;
/// - a thread's open ask stays in its thread; the main chat shows the thread once, as its root's
///   bar with the thread's state (`ChatRow::thread_state`).
pub(super) fn place(rows: &mut Vec<ChatRow>, entries: &[&ChatEntry]) {
    fold_tasks(rows);
    // ^ A reply's `to`, and the one task its question to the owner is about.
    let replies: HashMap<u64, (&[u64], Option<u32>)> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Reply {
                id, to, text, asks, ..
            } => {
                let about = asks.then(|| named_task(text)).flatten();
                Some((*id, (to.as_slice(), about)))
            }
            _ => None,
        })
        .collect();
    // ^ Each events message: the one task all its lines are about (a check-in or a routine
    // result names it in its words).
    let note = |line: &str| line.starts_with("check-in: ") || line.starts_with("routine ");
    let events: HashMap<u64, Option<u32>> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Message {
                id,
                from: Author::Events,
                text,
                short,
                ..
            } => {
                let named = named_task(text);
                let of = |line: &Short| line.task.or(named.filter(|_| note(&line.text)));
                let about = short.first().and_then(of);
                let about = about.filter(|_| short.iter().all(|line| of(line) == about));
                Some((*id, about))
            }
            _ => None,
        })
        .collect();
    // ^ The thread each owner message was sent from.
    let written: HashMap<u64, &str> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Message {
                id,
                thread: Some(thread),
                ..
            } => Some((*id, thread.as_str())),
            _ => None,
        })
        .collect();
    // ^ The rows a quote can name, by id.
    let mut at: HashMap<u64, usize> = HashMap::new();
    let mut splits: Vec<(usize, Vec<ChatRow>)> = Vec::new();
    // ^ A split reply's parts, by id: each part's first line and the thread it is in, where a
    // later quote of the reply lands.
    let mut parts_of: HashMap<u64, Vec<(String, Option<String>)>> = HashMap::new();
    for index in 0..rows.len() {
        let row = &rows[index];
        let Some(id) = row.id else { continue };
        let thread = match (&row.author, &row.kind) {
            (Some(Speaker::Owner), RowKind::Message) => {
                // ^ Sent from a row's thread: that row's own thread when it is in one.
                let sent = written.get(&id).map(|key| {
                    let root = rows.iter().find(|row| row.key == *key);
                    let of = root.and_then(|root| root.thread.clone());
                    of.unwrap_or_else(|| key.to_string())
                });
                match (&row.quoted_check, sent, row.quoted_id, &row.quoted) {
                    (Some(check), ..) => Some(check_key(check)),
                    (None, Some(thread), ..) => Some(thread),
                    (None, None, Some(quoted), words) => match parts_of.get(&quoted) {
                        // ^ The part the quote's words are of, else the last one.
                        Some(parts) => parts
                            .iter()
                            .find(|(first, _)| words.as_deref() == Some(first))
                            .or(parts.last())
                            .and_then(|(_, place)| place.clone()),
                        None => at.get(&quoted).and_then(|&of| rows[of].thread.clone()),
                    },
                    (None, None, None, None) => None,
                    // ^ An answer to a task's row quotes its line (`#<n>: <what to do>`).
                    (None, None, None, Some(words)) => quoted_task(words).map(task_key),
                }
            }
            (Some(Speaker::Agent), RowKind::Message | RowKind::Quiet) => {
                let (to, about) = replies.get(&id).copied().unwrap_or_default();
                let places: HashSet<Option<String>> = to
                    .iter()
                    .filter_map(|id| at.get(id))
                    .filter(|&&answered| rows[answered].author == Some(Speaker::Owner))
                    .map(|&answered| rows[answered].thread.clone())
                    .collect();
                if places.len() > 1 {
                    let answered: Vec<usize> =
                        to.iter().filter_map(|id| at.get(id).copied()).collect();
                    if let Some(parts) = split_reply(&rows[index], &answered, rows) {
                        let places = parts.iter().map(|part| {
                            (part.quote.clone().unwrap_or_default(), part.thread.clone())
                        });
                        parts_of.insert(id, places.collect());
                        splits.push((index, parts));
                        continue;
                    }
                }
                match places.len() {
                    1 => places.into_iter().next().flatten(),
                    0 if !to.is_empty() && to.iter().all(|id| events.contains_key(id)) => {
                        let one = events[&to[0]]
                            .filter(|task| to.iter().all(|id| events[id] == Some(*task)));
                        one.or(about).map(task_key)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if matches!(row.kind, RowKind::Message | RowKind::Quiet) {
            at.entry(id).or_insert(index);
        }
        rows[index].thread = thread;
    }
    for (index, parts) in splits.into_iter().rev() {
        rows.splice(index..=index, parts);
    }
    add_roots(rows);
    set_states(rows);
}

/// A thread whose root is older than the rows read still has its way in: a line in the root's
/// place, with the words its first message quotes. Task and To check threads get theirs from
/// their items (`group_checks`).
fn add_roots(rows: &mut Vec<ChatRow>) {
    let keys: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    let mut missing: Vec<ChatRow> = Vec::new();
    for row in rows.iter() {
        let older = row.thread.as_deref().filter(|key| {
            (key.starts_with("reply-") || key.starts_with("message-")) && !keys.contains(key)
        });
        if let Some(key) = older.filter(|key| missing.iter().all(|root| root.key != *key)) {
            let words = row.quoted.clone();
            let words = words.unwrap_or_else(|| "An earlier message".into());
            missing.push(ChatRow::line(key.to_string(), row.unix_ms, words));
        }
    }
    for root in missing {
        let at = rows.partition_point(|row| row.unix_ms < root.unix_ms);
        rows.insert(at, root);
    }
}

/// The thread reply `id` of `log` is in, as its key and the first words of its root; none for a
/// reply the main chat shows. The one rule of every place that names a reply outside its chat.
/// `checks`: the project's To check items, so a reply about one is in its task's thread.
pub fn thread_of(log: &[ChatEntry], id: u64, checks: &[CheckItem]) -> Option<(String, String)> {
    let entries: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&entries, &[], &[], &[], &Names { own: "" });
    group_checks(&mut rows, checks);
    let key = rows
        .iter()
        .find(|row| row.id == Some(id) && row.thread.is_some())?
        .thread
        .clone()?;
    let root = match key.strip_prefix("task-") {
        Some(task) => format!("#{task}"),
        None => rows
            .iter()
            .find(|row| row.key == key)
            .map_or_else(String::new, |row| first_words(&row.text, THREAD_WORDS)),
    };
    Some((key, root))
}

/// The key of the thread that holds reply `id`: the one it is placed in, else the one it roots.
pub fn of_reply(log: &[ChatEntry], id: u64, checks: &[CheckItem]) -> String {
    thread_of(log, id, checks).map_or_else(|| format!("reply-{id}"), |(key, _)| key)
}

fn first_words(text: &str, chars: usize) -> String {
    let line = split_quote(text)
        .1
        .trim()
        .lines()
        .next()
        .unwrap_or_default();
    clip(line, chars)
}

/// A reply as one line outside its chat (Home's row and its news): its first words, and for one
/// in a thread (`thread_of`), `in thread: <root>` ahead of them and the key a tap opens.
pub fn preview(
    log: &[ChatEntry],
    id: u64,
    text: &str,
    checks: &[CheckItem],
    chars: usize,
) -> (String, Option<String>) {
    let words = first_words(text, chars);
    match thread_of(log, id, checks) {
        Some((key, root)) => {
            let said = format!("in thread: {root} · {words}");
            (clip(&said, chars), Some(key))
        }
        None => (words, None),
    }
}

/// A reply that answers owner messages in several places, as one row per answered message: the
/// reply's text is cut at each line `> <first line of a message>` (the quote the host wrote
/// for its `> message <id>` marker), and each part, with that quote as its own, is in the place
/// of the message it answers. Words before the first quote join the first part. `None` when
/// fewer than two of the messages are quoted in the text: the reply stays whole. Nothing is
/// stored for it: an old log splits the same way.
fn split_reply(row: &ChatRow, answered: &[usize], rows: &[ChatRow]) -> Option<Vec<ChatRow>> {
    let whole = match &row.quoted {
        Some(quoted) => format!("> {quoted}\n\n{}", row.text),
        None => row.text.clone(),
    };
    let lines: Vec<&str> = whole.split('\n').collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for &message in answered {
        let Some(quote) = rows[message].quote.as_deref() else {
            continue;
        };
        let marker = format!("> {quote}");
        let at = (0..lines.len()).find(|at| {
            lines[*at].trim_end() == marker && !found.iter().any(|(line, _)| line == at)
        });
        if let Some(at) = at {
            found.push((at, message));
        }
    }
    found.sort_unstable();
    let places: HashSet<&Option<String>> = found.iter().map(|(_, m)| &rows[*m].thread).collect();
    if found.len() < 2 || places.len() < 2 {
        return None;
    }
    let preamble = lines[..found[0].0].join("\n").trim().to_string();
    let last = found.len() - 1;
    Some(
        found
            .iter()
            .enumerate()
            .map(|(n, &(from, message))| {
                let to = found.get(n + 1).map_or(lines.len(), |next| next.0);
                let mut text = lines[from + 1..to].join("\n").trim().to_string();
                if n == 0 && !preamble.is_empty() {
                    text = format!("{preamble}\n\n{text}");
                }
                ChatRow {
                    key: if n == 0 {
                        row.key.clone()
                    } else {
                        format!("{}-{n}", row.key)
                    },
                    quoted: rows[message].quote.clone(),
                    quoted_id: rows[message].id,
                    quoted_check: None,
                    // ^ A Reply on a part quotes the part's words: its later messages find it.
                    quote: Some(quote_of(&text)).filter(|quote| !quote.is_empty()),
                    text,
                    thread: rows[message].thread.clone(),
                    asks: row.asks && n == last,
                    approvals: if n == last {
                        row.approvals.clone()
                    } else {
                        Vec::new()
                    },
                    ..row.clone()
                }
            })
            .collect(),
    )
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
        let state = if group.iter().any(|row| row.asks) {
            ThreadState::YourTurn
        } else if group.iter().any(unanswered) {
            ThreadState::LeadWorking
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
        // ^ A muted line (a check-in, the reply to it) is nothing to read.
        let lead = members()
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

/// Whether the owner read the thread `key` at or after `unix_ms` (`chat::mark_read`).
pub fn read_since(log: &[ChatEntry], key: &str, unix_ms: u64) -> bool {
    log.iter().any(|entry| {
        entry.unix_ms >= unix_ms
            && matches!(&entry.event, ChatEvent::ThreadRead { key: of } if of == key)
    })
}

/// The threads to list: roots that ask the owner, wait for the lead or have an unread reply,
/// asking first, then unread, then working, the newest first.
pub fn listed(rows: &[ChatRow]) -> Vec<&ChatRow> {
    let rank = |row: &ChatRow| match row.thread_state {
        Some(ThreadState::YourTurn) => 0,
        _ if row.unread => 1,
        _ => 2,
    };
    let mut list: Vec<&ChatRow> = rows
        .iter()
        .filter(|row| {
            row.unread
                || matches!(
                    row.thread_state,
                    Some(ThreadState::YourTurn | ThreadState::LeadWorking)
                )
        })
        .collect();
    list.sort_by_key(|row| (rank(row), std::cmp::Reverse(row.unix_ms)));
    list
}

/// The open threads of `rows`: the owner's turn or the lead's. The Threads pill counts them.
pub fn open_count(rows: &[ChatRow]) -> usize {
    rows.iter()
        .filter(|row| {
            matches!(
                row.thread_state,
                Some(ThreadState::YourTurn | ThreadState::LeadWorking)
            )
        })
        .count()
}

/// A task's To check items, the owner's answers to them and the lead's replies are one thread:
/// the task's row is its root (key `task-<n>`), so the main chat shows the task once, saying how
/// many items wait, and no item or answer as a row of its own. `items` are the chat's tasks'
/// items, decided ones too; an answer whose item is not among them stays where `place` put it. The
/// task's event line is the root (its key becomes `task-<n>`, so it stays one thread as the line
/// changes); a task with no line in the window gets one. Nothing is stored.
/// ref: docs/design/task-asks/README.md "A task's To check items are one thread"
pub fn group_checks(rows: &mut Vec<ChatRow>, items: &[CheckItem]) {
    let task_of: HashMap<&str, u32> = items
        .iter()
        .map(|item| (item.id.as_str(), item.task))
        .collect();
    let mut tasks: HashMap<u32, (u64, usize)> = HashMap::new();
    for row in rows.iter_mut() {
        let id = row
            .quoted_check
            .as_deref()
            .or_else(|| row.thread.as_deref()?.strip_prefix("check-"));
        let answered = || row.thread.as_deref()?.strip_prefix("task-")?.parse().ok();
        let Some(task) = id.and_then(|id| task_of.get(id).copied()).or_else(answered) else {
            continue;
        };
        row.thread = Some(task_key(task));
        tasks.entry(task).or_insert((row.unix_ms, 0));
    }
    for item in items.iter().filter(|item| item.state == CheckState::Open) {
        let entry = tasks.entry(item.task).or_insert((item.added_unix_ms, 0));
        entry.0 = entry.0.min(item.added_unix_ms);
        entry.1 += 1;
    }
    for (task, (first, open)) in tasks {
        // ^ A task with no item has a thread of the owner's answers: its row keeps its words.
        let checked = items.iter().any(|item| item.task == task);
        let words = match (checked, open) {
            (false, _) => String::new(),
            (true, 0) => " · all checked".into(),
            (true, open) => format!(" · {open} to check"),
        };
        match rows
            .iter()
            .position(|row| row.kind == RowKind::Line && row.task == Some(task))
        {
            Some(at) => {
                rows[at].key = task_key(task);
                rows[at].text = format!("{}{words}", rows[at].text);
                rows[at].thread_state = None;
            }
            None => {
                let at = rows.partition_point(|row| row.unix_ms <= first);
                let mut root = ChatRow::line(task_key(task), first, format!("#{task}{words}"));
                root.task = Some(task);
                rows.insert(at, root);
            }
        }
        let at = rows
            .iter()
            .position(|row| row.key == task_key(task))
            .unwrap_or_default();
        rows[at].thread = None;
        rows[at].thread_state = checked.then_some(if open > 0 {
            ThreadState::YourTurn
        } else {
            ThreadState::Done
        });
    }
    set_states_but_asking(rows);
}

/// A thread that asks the owner says so on its root, and holds its asks whole. A task's root is
/// one row saying what to do; another thread's is the message that asked. `rows`: the chat's
/// newest window; `asks`: the chat's (`needs::Attention::of`).
pub fn mark_asks(rows: &mut Vec<ChatRow>, asks: &[Ask]) {
    for turn in needs::rows(asks) {
        let key = turn.thread.clone();
        let task = key.strip_prefix("task-").and_then(|task| task.parse().ok());
        let about = |row: &ChatRow| {
            row.key == key
                || (task.is_some() && row.task == task && (row.kind == RowKind::Line || row.post))
        };
        let at = rows.iter().rposition(about).unwrap_or_else(|| {
            let at = rows.partition_point(|row| row.unix_ms <= turn.since_unix_ms);
            let root = ChatRow::line(key.clone(), turn.since_unix_ms, turn.line.clone());
            rows.insert(at, root);
            at
        });
        let root = &mut rows[at];
        root.thread = None;
        root.thread_state = Some(ThreadState::YourTurn);
        // ^ A message that asked stays as written.
        if task.is_some() {
            root.kind = RowKind::Line;
            root.key = key.clone();
            root.task = task;
            root.text = turn.line.clone();
            root.note = Some(turn.check.clone()).filter(|check| !check.is_empty());
            root.need = Some(match turn.lands.as_str() {
                "" => turn.title.clone(),
                lands => format!("{lands} · {}", turn.title),
            });
            root.tokens.clear();
            root.turn = Some(Box::new(turn.clone()));
        }
        // ^ A To check item is a row of the thread already.
        let own = asks
            .iter()
            .filter(|ask| ask.chat == turn.chat && ask.thread == key && ask.kind != AskKind::Check);
        for (nth, ask) in own.enumerate() {
            // ^ The reply that asks is there already: no second copy of its words.
            let said = |row: &ChatRow| {
                ask.ask.is_some()
                    && row.id == ask.ask
                    && (row.key == key || row.thread.as_deref() == Some(&key))
            };
            if let Some(reply) = rows.iter_mut().find(|row| said(row)) {
                if reply.thread.is_some() {
                    reply.turn = Some(Box::new(ask.clone()));
                }
                continue;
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
            // ^ A land is asked above the task's To check items, which the host adds just before it.
            let items = asks.iter().filter(|other| {
                ask.kind == AskKind::Land && other.thread == key && other.kind == AskKind::Check
            });
            let asked_at = items
                .map(|item| item.since_unix_ms.saturating_sub(1))
                .fold(ask.since_unix_ms, u64::min);
            let mut row = ChatRow::line(
                format!("ask-{key}-{nth}"),
                asked_at,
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

/// What is open in a chat now, placed, for a view that holds the rows of earlier reads and
/// replaces this with each read: the rows to lay over its own (a task's row that asks, an ask in
/// its thread, a thread that asks, each To check item) and the Threads list. `rows`: the chat's
/// newest window; `items`: every To check item of its tasks.
pub fn open_now(
    mut rows: Vec<ChatRow>,
    asks: &[Ask],
    items: &[CheckItem],
) -> (Vec<ChatRow>, Vec<ChatRow>) {
    mark_asks(&mut rows, asks);
    let threads = listed(&rows).into_iter().cloned().collect();
    let mut marks: Vec<ChatRow> = rows
        .into_iter()
        .filter(|row| {
            row.turn.is_some()
                || (row.thread.is_none() && row.thread_state == Some(ThreadState::YourTurn))
        })
        .collect();
    marks.extend(items.iter().map(|item| {
        let mut row = ChatRow::line(check_key(&item.id), item.added_unix_ms, String::new());
        row.thread = Some(task_key(item.task));
        row.check_item = Some(item.id.clone());
        row
    }));
    (marks, threads)
}

/// A task's thread follows its task, not who wrote last: while the task is in progress the lead
/// is working, whatever it wrote.
pub fn follow_tasks(rows: &mut [ChatRow], words: &HashMap<u32, Word>) {
    for row in rows {
        let task = row
            .key
            .strip_prefix("task-")
            .and_then(|task| task.parse().ok());
        let task = task.or_else(|| row.task.filter(|_| row.kind == RowKind::Line));
        if row.thread_state == Some(ThreadState::Done)
            && task.is_some_and(|task| words.get(&task) == Some(&Word::InProgress))
        {
            row.thread_state = Some(ThreadState::LeadWorking);
        }
    }
}

/// `set_states` for the threads that have replies, keeping `Asks` on a task's root that has open items.
fn set_states_but_asking(rows: &mut [ChatRow]) {
    let asking: HashSet<String> = rows
        .iter()
        .filter(|row| row.thread_state == Some(ThreadState::YourTurn))
        .map(|row| row.key.clone())
        .collect();
    set_states(rows);
    for row in rows.iter_mut().filter(|row| asking.contains(&row.key)) {
        row.thread_state = Some(ThreadState::YourTurn);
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
/// (the keys of the rows and To check items the chat draws). A task's root stays as the record of
/// the task, also once it needs nothing; only the cards for the owner's turn come and go. A thread
/// that asks shows as its root's bar, where the root is.
pub fn in_main(row: &ChatRow, shown: &HashSet<&str>) -> bool {
    row.thread
        .as_deref()
        .is_none_or(|root| !shown.contains(root))
}

/// The rows of the thread that `key` names: its root's key, or the key of a row in it. The
/// root first, then its replies in time order.
pub fn rows_of<'a>(rows: &'a [ChatRow], key: &str) -> Vec<&'a ChatRow> {
    let root = rows
        .iter()
        .find(|row| row.key == key)
        .and_then(|row| row.thread.as_deref())
        .unwrap_or(key);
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
