//! Threads of a chat: a view over its rows, keyed by the root row's key. Each entry stores the
//! thread it is in; what a thread is (its root, state, bar) is derived here, so the web and the
//! TUI draw one rule. ref: docs/design/chat-places.md

use super::chat::{ChatRow, Last, RowKind, Speaker, TaskChip};
use super::chat_host::{first_line, Author, ChatEntry, ChatEvent, Quote, Thread, STOPPED_BY_OWNER};
use super::feed::{plain, title_of, LINE_CHARS};
use super::needs::{self, Ask, Card, TaskThread, Word};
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
    let title = match key.strip_prefix("task-") {
        Some(task) => format!("#{task}"),
        None => rows
            .iter()
            .find(|row| row.key == key)
            .map(title_of)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| key.to_string()),
    };
    Some(Replying {
        thread: key.to_string(),
        title,
        more: places.len() - 1,
        held,
    })
}

/// How much of a thread root's first line names the thread outside its chat.
const THREAD_WORDS: usize = 32;

/// The thread key of a task's thread: the task's row is its root.
pub fn task_key(task: u32) -> String {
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
/// place, which a page fills with the root's words (`quoted_id`). Task threads get theirs from
/// `root_tasks`.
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
    let root = match thread {
        Thread::Task(task) => format!("#{task}"),
        Thread::Message(id) | Thread::Reply(id) => log
            .iter()
            .find(|entry| entry.id() == Some(id))
            .and_then(ChatEntry::text)
            .map_or_else(String::new, |text| first_words(text, THREAD_WORDS)),
    };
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
/// (docs/web-client-tasks.md "Task thread"). The web's `ThreadPage` reads it from the thread's
/// root and does not decide it; the TUI's task thread has no head to open at yet, so it opens at
/// its newest line whatever this says.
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
        // ^ `task_roots` marked an ended task's root `Top`.
        let asks = row.thread_state == Some(ThreadState::YourTurn);
        row.opens = Some(Opens::pick(asks, row.opens == Some(Opens::Top)));
        row.life = Some(if is_open(row) || row.unread {
            ThreadLife::Active
        } else if now.saturating_sub(at) < past {
            ThreadLife::Quiet
        } else {
            ThreadLife::Past
        });
    }
}

/// The threads of `rows`: those whose turn is the owner's (a question, a stopped task) first,
/// then every other one by its newest message, so a reply in a thread brings it up; the past
/// ones last. A reader leaves the past ones behind "Past threads".
pub fn listed(rows: &[ChatRow]) -> Vec<&ChatRow> {
    let owners = |row: &ChatRow| {
        row.word == Some(Word::Stopped) || row.thread_state == Some(ThreadState::YourTurn)
    };
    let newest = |row: &ChatRow| {
        row.last
            .as_ref()
            .map_or(0, |last| last.unix_ms)
            .max(row.unix_ms)
    };
    let mut list: Vec<&ChatRow> = rows
        .iter()
        .filter(|row| row.life.is_some() && !row.in_topic)
        .collect();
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
    rows.iter()
        .filter(|row| is_open(row) && !row.in_topic)
        .count()
}

fn is_open(row: &ChatRow) -> bool {
    matches!(
        row.thread_state,
        Some(ThreadState::YourTurn | ThreadState::LeadWorking)
    )
}

/// A task's thread has the task's row as its root (key `task-<n>`), so the main chat shows the
/// task once and no answer or look as a row of its own. The task's event line is the root (its key
/// becomes `task-<n>`, so it stays one thread as the line changes); a task with no line in the
/// window gets one. Nothing is stored.
pub fn root_tasks(rows: &mut Vec<ChatRow>) {
    let mut tasks: HashMap<u32, u64> = HashMap::new();
    for row in rows.iter() {
        if let Some(Ok(Thread::Task(task))) = row.thread.as_deref().map(str::parse) {
            tasks.entry(task).or_insert(row.unix_ms);
        }
    }
    for (task, first) in tasks {
        match rows
            .iter()
            .position(|row| row.kind == RowKind::Line && row.task == Some(task))
        {
            Some(at) => {
                rows[at].key = task_key(task);
                rows[at].thread_state = None;
            }
            None => {
                let at = rows.partition_point(|row| row.unix_ms <= first);
                let mut root = ChatRow::line(task_key(task), first, format!("#{task}"));
                root.task = Some(task);
                root.unnamed = Some(String::new());
                rows.insert(at, root);
            }
        }
        let at = rows
            .iter()
            .position(|row| row.key == task_key(task))
            .unwrap_or_default();
        rows[at].thread = None;
    }
    set_states_but_asking(rows);
}

/// A look that still waits for the owner: the newest look of a task (`Short::look`) with no owner message
/// in the task's thread, and no owner quote of the task, after it. Nothing is stored; a task
/// that ended asks nothing (the caller reads open tasks only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub task: u32,
    pub unix_ms: u64,
    /// The worker's words.
    pub say: String,
}

/// The looks of `log` that wait, one at most for each task (the newest), oldest first. The owner
/// answers by writing in the task's thread, or by quoting the task.
pub fn waiting_looks(log: &[ChatEntry]) -> Vec<Look> {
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
                let task = match (entry.thread(), entry.quote()) {
                    (Some(Thread::Task(task)), _) => Some(task),
                    (_, Some(Quote::Task { task, .. })) => Some(*task),
                    _ => None,
                };
                waiting.retain(|waits| Some(waits.task) != task);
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
            root.turn = Some(Box::new(turn.clone()));
        }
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
                    let said =
                        |row: &ChatRow| ask.ask.is_some() && row.id == ask.ask && in_thread(row);
                    if let Some(reply) = rows.iter_mut().find(|row| said(row)) {
                        // ^ Also the root of a question of no task: its thread draws the buttons.
                        // A task's root says its need instead.
                        if reply.thread.is_some() || task.is_none() {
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

/// A landed or closed task's thread says so, where its button was.
fn ended_rows(rows: &mut Vec<ChatRow>, tasks: &[TaskThread]) {
    for task in tasks {
        let key = task_key(task.id);
        let Some(ended) = task.ended else { continue };
        if rows.iter().all(|row| row.key != key) {
            continue;
        }
        let mut row = ChatRow::line(
            format!("{DONE_KEY}{key}"),
            task.since_unix_ms,
            format!("{ended} #{}", task.id),
        );
        row.thread = Some(key);
        let at = rows.partition_point(|other| other.unix_ms <= task.since_unix_ms);
        rows.insert(at, row);
    }
}

/// A task's decided approval stays in its thread, where its ask was.
fn decided_rows(rows: &mut Vec<ChatRow>, approvals: &[Asked]) {
    for asked in approvals.iter().filter(|asked| asked.done.is_some()) {
        let Some(key) = asked.task.map(task_key) else {
            continue;
        };
        let there = rows.iter().any(|row| {
            row.thread.as_ref() == Some(&key) && row.approvals.contains(&asked.approval)
        });
        // ^ A task with no thread here is old: its approval is too.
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

/// Give each of the chat's tasks its thread: its root says the task's word, and an open task
/// with no row in the window gets one that only the list shows. ref: docs/design/approve-feedback
fn task_roots(rows: &mut Vec<ChatRow>, tasks: &[TaskThread]) {
    for task in tasks {
        let key = task_key(task.id);
        let open = matches!(task.word, Word::YourTurn | Word::InProgress | Word::Stopped);
        // ^ A root that is there already stays the root, also with a newer post of the task.
        let found = rows.iter().position(|row| row.key == key).or_else(|| {
            rows.iter().rposition(|row| {
                row.task == Some(task.id) && (row.kind == RowKind::Line || row.post)
            })
        });
        // ^ A live task with no row here is old: search and the story have it.
        let at = match found {
            Some(at) => at,
            None if open => {
                let at = rows.partition_point(|row| row.unix_ms <= task.since_unix_ms);
                let mut root = ChatRow::line(key.clone(), task.since_unix_ms, task.name());
                root.listed_only = true;
                rows.insert(at, root);
                at
            }
            None => continue,
        };
        let root = &mut rows[at];
        root.key = key;
        root.task = Some(task.id);
        root.thread = None;
        root.word = Some(task.word);
        root.opens = Some(Opens::pick(false, task.ended.is_some()));
        if root.thread_state != Some(ThreadState::YourTurn) {
            root.thread_state = Some(match task.word {
                Word::YourTurn | Word::Stopped => ThreadState::YourTurn,
                Word::InProgress => ThreadState::LeadWorking,
                Word::Live | Word::Closed => ThreadState::Done,
            });
        }
    }
}

/// The rows as the chats list them: each ask marked on its thread (`mark_asks`), each task a
/// thread (`task_roots`) and each thread's life (`set_life`). The web and the TUI draw this.
pub fn arrange(
    rows: &mut Vec<ChatRow>,
    asks: &[Ask],
    approvals: &[Asked],
    tasks: &[TaskThread],
    now: u64,
    past_days: u32,
) {
    mark_asks(rows, asks);
    task_roots(rows, tasks);
    decided_rows(rows, approvals);
    ended_rows(rows, tasks);
    for row in rows.iter_mut().filter(|row| !row.approvals.is_empty()) {
        let own = approvals
            .iter()
            .filter(|asked| row.approvals.contains(&asked.approval));
        row.asked = own.cloned().collect();
    }
    set_life(rows, now, past_days);
    name_tasks(rows, tasks);
}

/// Each task's thread in the Threads list is two lines: what it is about (`#<n> <title>`, as the
/// root's `quote`, which the lists and the feed draw before its `text`) and where it stands. A
/// task that waits for the owner stands at its ask's words, without the `#<n>: ` the name line
/// has; any other, at its newest message (`last`). A root that is a message keeps its `quote`: a
/// reply to it quotes that.
fn name_tasks(rows: &mut [ChatRow], tasks: &[TaskThread]) {
    for task in tasks {
        let key = task_key(task.id);
        let Some(root) = rows.iter_mut().find(|row| row.key == key) else {
            continue;
        };
        if root.kind == RowKind::Line {
            root.quote = Some(task.name());
        }
        if let Some(turn) = &root.turn {
            let own = format!("#{}: ", task.id);
            let line = turn.line.strip_prefix(&own).unwrap_or(&turn.line);
            root.last = Some(Last {
                who: None,
                line: line.to_string(),
                unix_ms: turn.since_unix_ms,
            });
        }
    }
    topics(rows, tasks);
}

/// A task that belongs to a thread (`TaskThread::topic`) is a chip on that thread's row, not a row
/// of the Threads list: the thread's `tasks` hold them, the owner's turn first (a task that asks
/// or stopped), then working, then the rest newest first, and the thread stands at the most
/// urgent one (`YourTurn`, active while any task is open). A topic that is not among the rows
/// leaves its tasks as rows of their own.
fn topics(rows: &mut [ChatRow], tasks: &[TaskThread]) {
    let mut by_topic: HashMap<&str, Vec<&TaskThread>> = HashMap::new();
    for task in tasks.iter().filter(|task| task.word != Word::Closed) {
        if let Some(topic) = task.topic.as_deref() {
            by_topic.entry(topic).or_default().push(task);
        }
    }
    for (topic, mut group) in by_topic {
        let Some(root) = rows.iter().position(|row| row.key == topic) else {
            continue;
        };
        let rank = |task: &TaskThread| match task.word {
            Word::YourTurn | Word::Stopped => 0,
            Word::InProgress => 1,
            _ => 2,
        };
        group.sort_by_key(|task| (rank(task), std::cmp::Reverse(task.since_unix_ms)));
        for task in &group {
            let key = task_key(task.id);
            if let Some(own) = rows.iter_mut().find(|row| row.key == key) {
                own.in_topic = true;
            }
        }
        let row = &mut rows[root];
        let open = group.iter().any(|task| rank(task) < 2);
        if rank(group[0]) == 0 {
            row.thread_state = Some(ThreadState::YourTurn);
        } else if open && row.thread_state != Some(ThreadState::YourTurn) {
            row.thread_state = Some(ThreadState::LeadWorking);
        }
        // ^ A thread with tasks and no replies is listed too.
        row.thread_state.get_or_insert(ThreadState::Done);
        row.opens.get_or_insert(Opens::End);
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
/// replaces this with each read: the rows to lay over its own (a task's thread, an ask in its
/// thread, a thread that asks) and the Threads list. `rows`: the chat's
/// newest window, arranged (`arrange`). A mark has the
/// `kind` it is drawn as (`Need`, `Ask`). A task's root carries its `task` and no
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
        // asks draws as a card (a task's root) or in its thread (an ask).
        .map(|row| ChatRow {
            last: None,
            kind: match (&row.turn, &row.thread, row.task) {
                (Some(_), Some(_), _) => RowKind::Ask,
                (Some(_), None, Some(_)) => RowKind::Need,
                _ => row.kind,
            },
            ..row
        })
        .collect();
    (marks, threads)
}

/// Rows follow their tasks, the one place a task's word reaches them (the read, `chat::read_for`,
/// and the feed's, both before `arrange`): a task's thread is in progress while its task is, not
/// when the lead wrote last; a task's card and a root no log entry wrote say its `#<n> <title>`
/// unless it asks (`mark_asks` words it); a card of its thread
/// says its title.
pub fn follow_tasks(rows: &mut [ChatRow], words: &HashMap<u32, Word>, tasks: &[TaskThread]) {
    for row in rows.iter_mut() {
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
        let named = tasks.iter().find(|task| row.task == Some(task.id));
        if let (Some(task), Some(unnamed), None) = (named, &row.unnamed, &row.turn) {
            row.text = format!("{}{unnamed}", task.name());
        }
    }
    for about in rows.iter_mut().filter_map(|row| row.about.as_mut()) {
        let task = tasks.iter().find(|task| task_key(task.id) == about.thread);
        if let Some(task) = task {
            about.words = Some(task.title.clone());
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
/// (the keys of the rows the chat draws). A task's root stays as the record of
/// the task, also once it needs nothing; only the cards for the owner's turn come and go. A thread
/// that asks shows as its root's bar, where the root is.
pub fn in_main(row: &ChatRow, shown: &HashSet<&str>) -> bool {
    !row.listed_only
        && row
            .thread
            .as_deref()
            .is_none_or(|root| !shown.contains(root))
}

/// The root of the thread that `key` names: the key of a root, of a row in it, of a task of it
/// (a chip of the root, `ChatRow::tasks`), or of a row in a task's own thread, which is in the
/// task's thread. Where a message written in that thread goes, and what its page shows.
pub fn root_key<'a>(rows: &'a [ChatRow], key: &'a str) -> &'a str {
    match rows
        .iter()
        .find(|row| row.key == key)
        .and_then(|row| row.thread.as_deref())
    {
        Some(above) => root_key(rows, above),
        None => rows
            .iter()
            .find(|row| row.tasks.iter().any(|task| task_key(task.id) == key))
            .map_or(key, |root| root.key.as_str()),
    }
}

/// The rows of the thread that `key` names: its root's key, the key of a row in it, or of a task
/// of it. The root first, then its replies in time order; a task of the thread is in it, its root
/// row `task-<n>` and what is written in its own thread (the web's `thread-rows.js`).
pub fn rows_of<'a>(rows: &'a [ChatRow], key: &str) -> Vec<&'a ChatRow> {
    let root = root_key(rows, key);
    let tasks: Vec<String> = rows
        .iter()
        .find(|row| row.key == root)
        .map(|row| row.tasks.iter().map(|task| task_key(task.id)).collect())
        .unwrap_or_default();
    let in_tasks = |key: &str| tasks.iter().any(|task| task == key);
    let mut shown: Vec<&ChatRow> = rows
        .iter()
        .filter(|row| {
            row.key == root
                || row.thread.as_deref() == Some(root)
                || in_tasks(&row.key)
                || row.thread.as_deref().is_some_and(in_tasks)
        })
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
