//! Threads of a chat: a view over its rows, keyed by the root row's key. Each entry stores the
//! thread it is in; what a thread is (its root, state, bar) is derived here, so the web and the
//! TUI draw one rule. ref: docs/design/chat-places.md

use self::feed::{plain, title_of, LINE_CHARS};
use super::chat::{ChatRow, Last, RowKind, Speaker, TaskChip};
use super::chat_host::{first_line, Author, ChatEntry, ChatEvent, Quote, Thread, STOPPED_BY_OWNER};
use super::needs::{self, Ask, Card, TopicTask, Word};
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
    let title = rows
        .iter()
        .find(|row| row.key == key)
        .map(title_of)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| key.to_string());
    Some(Replying {
        thread: key.to_string(),
        title,
        more: places.len() - 1,
        held,
    })
}

/// How much of a thread root's first line names the thread outside its chat.
const THREAD_WORDS: usize = 32;

/// The key of a task's card row: the row of its topic's thread that stands for the task. A row
/// key, never a thread's.
pub fn card_key(task: u32) -> String {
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
/// place, which a page fills with the root's words (`quoted_id`).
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
    let (Thread::Message(id) | Thread::Reply(id)) = thread;
    let root = log
        .iter()
        .find(|entry| entry.id() == Some(id))
        .and_then(ChatEntry::text)
        .map_or_else(String::new, |text| first_words(text, THREAD_WORDS));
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
/// (docs/web-client-tasks.md "Task in its topic"). The web's `ThreadPage` reads it from the thread's
/// root and does not decide it; the TUI's thread opens at its head (`ui::chat_head`) for `Top`,
/// and at its newest line for the others, where an ask is.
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
        // ^ Line 2 is what waits on the owner, else what happened last: a task that waits or works
        // says so in it, counted; a question of the thread stands in it when no task asks; a
        // thread of tasks all done keeps the last message.
        let waits = row
            .tasks
            .iter()
            .any(|task| matches!(task.word, Word::YourTurn | Word::Stopped));
        let works = row.tasks.iter().any(|task| task.word == Word::InProgress);
        let asked = row.thread_state == Some(ThreadState::YourTurn);
        if waits || (works && !asked) {
            let unix_ms = row.last.as_ref().map_or(at, |last| last.unix_ms);
            row.last = Some(Last {
                who: None,
                line: tasks_line(&row.tasks),
                unix_ms,
            });
        }
        let asks = row.thread_state == Some(ThreadState::YourTurn);
        row.opens = Some(Opens::pick(asks, false));
        row.life = Some(if is_open(row) || row.unread {
            ThreadLife::Active
        } else if now.saturating_sub(at) < past {
            ThreadLife::Quiet
        } else {
            ThreadLife::Past
        });
    }
}

/// What a topic's tasks come to, in the words of its Threads line: "1 task needs your answer
/// (#718)", "3 tasks, all put into main", "3 tasks: 1 needs your answer, 2 put into main". The count first,
/// the numbers while they are few. The one place these words are made: the web and the TUI draw
/// the line as it is.
pub fn tasks_line(tasks: &[TaskChip]) -> String {
    let count = |words: &[Word]| {
        tasks
            .iter()
            .filter(|task| words.contains(&task.word))
            .count()
    };
    let asks = count(&[Word::YourTurn]);
    let stopped = count(&[Word::Stopped]);
    let working = count(&[Word::InProgress]);
    let live = count(&[Word::Live]);
    let total = tasks.len();
    let noun = |n: usize| if n == 1 { "task" } else { "tasks" };
    let verb = |n: usize, one: &str, many: &str| {
        if n == 1 {
            one.to_string()
        } else {
            many.to_string()
        }
    };
    let parts: Vec<(usize, String)> = [
        (asks, verb(asks, "needs your answer", "need your answer")),
        (stopped, verb(stopped, "is stopped", "are stopped")),
        (working, "in progress".to_string()),
        (live, "put into main".to_string()),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .collect();
    let numbers = || {
        let ids: Vec<String> = tasks.iter().map(|task| format!("#{}", task.id)).collect();
        format!(" ({})", ids.join(", "))
    };
    match parts.as_slice() {
        [(_, what)] if live == total && total > 1 => format!("{total} tasks, all {what}"),
        [(_, what)] if live == total => format!("{total} task, {what}"),
        [(_, what)] if total <= 3 => format!("{total} {} {what}{}", noun(total), numbers()),
        [(_, what)] => format!("{total} tasks {what}"),
        parts => {
            let said: Vec<String> = parts
                .iter()
                .map(|(n, what)| format!("{n} {what}"))
                .collect();
            format!("{total} tasks: {}", said.join(", "))
        }
    }
}

/// The threads of `rows`: those whose turn is the owner's (a question, a stopped task) first,
/// then every other one by its newest message, so a reply in a thread brings it up; the past
/// ones last. A reader leaves the past ones behind "Past threads".
pub fn listed(rows: &[ChatRow]) -> Vec<&ChatRow> {
    let owners = |row: &ChatRow| row.thread_state == Some(ThreadState::YourTurn);
    let newest = |row: &ChatRow| {
        row.last
            .as_ref()
            .map_or(0, |last| last.unix_ms)
            .max(row.unix_ms)
    };
    let mut list: Vec<&ChatRow> = rows.iter().filter(|row| row.life.is_some()).collect();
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
    rows.iter().filter(|row| is_open(row)).count()
}

fn is_open(row: &ChatRow) -> bool {
    matches!(
        row.thread_state,
        Some(ThreadState::YourTurn | ThreadState::LeadWorking)
    )
}

/// A look that still waits for the owner: the newest look of a task (`Short::look`) with no owner message
/// in the task's topic, and no owner quote of the task, after it. Nothing is stored; a task
/// that ended asks nothing (the caller reads open tasks only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub task: u32,
    pub unix_ms: u64,
    /// The worker's words.
    pub say: String,
}

/// The looks of `log` that wait, one at most for each task (the newest), oldest first. The owner
/// answers by writing in the task's topic (`topic_of`), or by quoting the task.
pub fn waiting_looks(log: &[ChatEntry], topic_of: impl Fn(u32) -> Option<Thread>) -> Vec<Look> {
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
                let quoted = match entry.quote() {
                    Some(Quote::Task { task, .. }) => Some(*task),
                    _ => None,
                };
                let thread = entry.thread();
                waiting.retain(|waits| {
                    Some(waits.task) != quoted
                        && (thread.is_none() || topic_of(waits.task) != thread)
                });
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
    // ^ A task asks in its topic: its card row (`task_cards`) says what it needs, and the topic's
    // root says it is the owner's turn.
    for ask in asks.iter().filter(|ask| ask.task.is_some()) {
        let Some(task) = ask.task else { continue };
        if matches!(ask.kind.card(), Card::Look) {
            continue;
        }
        let at = rows
            .iter()
            .rposition(|row| row.task == Some(task) && (row.kind == RowKind::Line || row.post))
            .unwrap_or_else(|| {
                let at = rows.partition_point(|row| row.unix_ms <= ask.since_unix_ms);
                rows.insert(
                    at,
                    ChatRow::line(card_key(task), ask.since_unix_ms, ask.line.clone()),
                );
                at
            });
        let card = &mut rows[at];
        card.kind = RowKind::Line;
        card.key = card_key(task);
        card.thread = Some(ask.thread.clone());
        card.task = Some(task);
        card.text = ask.line.clone();
        card.note = Some(ask.check.clone()).filter(|check| !check.is_empty());
        card.need = Some(match ask.lands.as_str() {
            "" => ask.title.clone(),
            lands => format!("{lands} · {}", ask.title),
        });
        card.turn = Some(Box::new(ask.clone()));
    }
    for turn in needs::rows(asks) {
        let key = turn.thread.clone();
        let at = rows
            .iter()
            .rposition(|row| row.key == key)
            .unwrap_or_else(|| {
                let at = rows.partition_point(|row| row.unix_ms <= turn.since_unix_ms);
                let root = ChatRow::line(key.clone(), turn.since_unix_ms, turn.line.clone());
                rows.insert(at, root);
                at
            });
        let root = &mut rows[at];
        root.thread = None;
        root.thread_state = Some(ThreadState::YourTurn);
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
                        // A task's card says its need instead.
                        if reply.thread.is_some() || ask.task.is_none() {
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

/// A landed or closed task's card says so in its topic, where its button was.
fn ended_rows(rows: &mut Vec<ChatRow>, tasks: &[TopicTask]) {
    for task in tasks {
        let key = card_key(task.id);
        let Some(ended) = task.ended else { continue };
        if rows.iter().all(|row| row.key != key) {
            continue;
        }
        let mut row = ChatRow::line(
            format!("{DONE_KEY}{key}"),
            task.since_unix_ms,
            format!("{ended} #{}", task.id),
        );
        row.thread = Some(task.topic.to_string());
        let at = rows.partition_point(|other| other.unix_ms <= task.since_unix_ms);
        rows.insert(at, row);
    }
}

/// A task's decided approval stays in its thread, where its ask was.
fn decided_rows(rows: &mut Vec<ChatRow>, approvals: &[Asked], tasks: &[TopicTask]) {
    for asked in approvals.iter().filter(|asked| asked.done.is_some()) {
        let Some(key) = asked
            .task
            .and_then(|task| tasks.iter().find(|of| of.id == task))
            .map(|task| task.topic.to_string())
        else {
            continue;
        };
        let there = rows.iter().any(|row| {
            row.thread.as_ref() == Some(&key) && row.approvals.contains(&asked.approval)
        });
        // ^ A task whose topic is not among the rows is old: its approval is too.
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

/// A task's own rows (its looks and its state lines) are rows of its topic's thread, never of the
/// main chat. The one place a row gets its task's topic: `chat::read_for` calls it on every read, so
/// no client draws a row of a task unplaced, and `arrange` again for rows that came by another way.
pub fn place_tasks(rows: &mut [ChatRow], tasks: &[TopicTask]) {
    for task in tasks {
        for row in rows.iter_mut().filter(|row| {
            row.task == Some(task.id)
                && row.thread.is_none()
                && matches!(row.kind, RowKind::Message | RowKind::Line)
        }) {
            row.thread = Some(task.topic.to_string());
        }
    }
}

/// Give each of the chat's tasks its card: the task's newest line (or post) is the row that stands
/// for it in its topic's thread, saying the task's word, and its looks are rows of that thread.
/// A task with no line in the window has no card here: its topic's chip says it.
fn task_cards(rows: &mut [ChatRow], tasks: &[TopicTask]) {
    place_tasks(rows, tasks);
    for task in tasks {
        let topic = task.topic.to_string();
        let Some(at) = rows
            .iter()
            .rposition(|row| row.task == Some(task.id) && (row.kind == RowKind::Line || row.post))
        else {
            continue;
        };
        let card = &mut rows[at];
        card.key = card_key(task.id);
        card.thread = Some(topic);
        card.word = Some(task.word);
        card.opens = Some(Opens::pick(false, task.ended.is_some()));
    }
}

/// The rows as the chats list them: each ask marked on its thread (`mark_asks`), each task a
/// card in its topic (`task_cards`) and each thread's life (`set_life`). The web and the TUI draw this.
pub fn arrange(
    rows: &mut Vec<ChatRow>,
    asks: &[Ask],
    approvals: &[Asked],
    tasks: &[TopicTask],
    now: u64,
    past_days: u32,
) {
    mark_asks(rows, asks);
    task_cards(rows, tasks);
    decided_rows(rows, approvals, tasks);
    ended_rows(rows, tasks);
    for row in rows.iter_mut().filter(|row| !row.approvals.is_empty()) {
        let own = approvals
            .iter()
            .filter(|asked| row.approvals.contains(&asked.approval));
        row.asked = own.cloned().collect();
    }
    topics(rows, tasks);
    set_life(rows, now, past_days);
    name_tasks(rows, tasks);
}

/// A task's card says what it is about (`#<n> <title>`, as its `quote`, which the lists and the
/// feed draw before its `text`); one that waits for the owner stands at its ask's words, without
/// the `#<n>: ` the name line has (`last`).
fn name_tasks(rows: &mut [ChatRow], tasks: &[TopicTask]) {
    for task in tasks {
        let key = card_key(task.id);
        let Some(card) = rows.iter_mut().find(|row| row.key == key) else {
            continue;
        };
        if card.kind == RowKind::Line {
            card.quote = Some(task.name());
        }
        if let Some(turn) = &card.turn {
            let own = format!("#{}: ", task.id);
            let line = turn.line.strip_prefix(&own).unwrap_or(&turn.line);
            card.last = Some(Last {
                who: None,
                line: line.to_string(),
                unix_ms: turn.since_unix_ms,
            });
        }
    }
}

/// A task is a chip on its topic's row of the Threads list: the thread's `tasks` hold them, the
/// owner's turn first (a task that asks or stopped), then working, then the rest newest first, and
/// the thread stands at the most urgent one (`YourTurn`, active while any task is open). A topic
/// that is not among the rows has no chips here (`chat::read_for` reads every topic's root).
fn topics(rows: &mut [ChatRow], tasks: &[TopicTask]) {
    let mut by_topic: HashMap<String, Vec<&TopicTask>> = HashMap::new();
    for task in tasks.iter().filter(|task| task.word != Word::Closed) {
        by_topic
            .entry(task.topic.to_string())
            .or_default()
            .push(task);
    }
    for (topic, mut group) in by_topic {
        let Some(root) = rows.iter().position(|row| row.key == topic) else {
            continue;
        };
        let rank = |task: &TopicTask| match task.word {
            Word::YourTurn | Word::Stopped => 0,
            Word::InProgress => 1,
            _ => 2,
        };
        group.sort_by_key(|task| (rank(task), std::cmp::Reverse(task.since_unix_ms)));
        let row = &mut rows[root];
        let open = group.iter().any(|task| rank(task) < 2);
        if rank(group[0]) == 0 {
            row.thread_state = Some(ThreadState::YourTurn);
        } else if open && row.thread_state != Some(ThreadState::YourTurn) {
            row.thread_state = Some(ThreadState::LeadWorking);
        }
        // ^ A thread with tasks and no replies is listed too.
        row.thread_state.get_or_insert(ThreadState::Done);
        row.opens = Some(Opens::pick(
            row.thread_state == Some(ThreadState::YourTurn),
            false,
        ));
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
/// replaces this with each read: the rows to lay over its own (a task's card, an ask in its
/// thread, a thread that asks) and the Threads list. `rows`: the chat's
/// newest window, arranged (`arrange`). A mark has the
/// `kind` it is drawn as (`Need`, `Ask`). A task's card carries its `task` and its topic as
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
        // asks draws as a card (a task's card) or in its thread (an ask).
        .map(|row| ChatRow {
            last: None,
            kind: match (&row.turn, &row.thread, row.task) {
                (Some(_), _, Some(_)) if row.kind == RowKind::Line => RowKind::Need,
                (Some(_), Some(_), _) => RowKind::Ask,
                _ => row.kind,
            },
            ..row
        })
        .collect();
    (marks, threads)
}

/// Rows follow their tasks, the one place a task's word reaches them (the read, `chat::read_for`,
/// and the feed's, both before `arrange`): a topic is in progress while one of its tasks is, not
/// when the lead wrote last; a task's card and a root no log entry wrote say its `#<n> <title>`
/// unless it asks (`mark_asks` words it); a card of its topic
/// says its title.
pub fn follow_tasks(rows: &mut [ChatRow], words: &HashMap<u32, Word>, tasks: &[TopicTask]) {
    for row in rows.iter_mut() {
        let task = row.task.filter(|_| row.kind == RowKind::Line);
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
    row.thread
        .as_deref()
        .is_none_or(|root| !shown.contains(root))
}

/// The root of the thread that `key` names: the key of a root, of a row in it, or of a task of it
/// (its card, a row of its topic; else its chip on the root, `ChatRow::tasks`, for a task with no
/// line in the window). Where a message written in that thread goes, and what its page shows.
pub fn root_key<'a>(rows: &'a [ChatRow], key: &'a str) -> &'a str {
    match rows
        .iter()
        .find(|row| row.key == key)
        .and_then(|row| row.thread.as_deref())
    {
        Some(above) => root_key(rows, above),
        None => rows
            .iter()
            .find(|row| row.tasks.iter().any(|task| card_key(task.id) == key))
            .map_or(key, |root| root.key.as_str()),
    }
}

/// The rows of the thread that `key` names: its root's key, or the key of a row in it. The root
/// first, then its rows in time order, a task's card among them.
pub fn rows_of<'a>(rows: &'a [ChatRow], key: &str) -> Vec<&'a ChatRow> {
    let root = root_key(rows, key);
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

#[allow(dead_code)]
mod feed {
    //! The activity feed: what was last said to the owner in each place of a chat (the main chat or
    //! one thread). Read from the stored chat rows alone, so nothing keeps a second copy of them; Home
    //! reads every chat's, a chat its own. ref: docs/web-client-tasks.md "Activity"
    use crate::task::chat::{ChatRow, RowKind, Speaker, Window};
    use crate::task::store::ChatDir;
    use crate::task::thread::{first_words, ThreadLife};
    use serde::Serialize;
    use std::collections::HashMap;

    /// One place's newest line.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Event {
        /// The thread's key; none for the main chat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub thread: Option<String>,
        /// The thread's first words, a task's `#n title`, else "main".
        pub title: String,
        pub who: String,
        pub line: String,
        pub unix_ms: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub unread: bool,
    }

    /// The most places a feed holds.
    const EVENTS: usize = 30;
    pub(super) const LINE_CHARS: usize = 90;
    const TITLE_CHARS: usize = 40;

    /// The first line of `text` without its markdown marks.
    pub(super) fn plain(text: &str, chars: usize) -> String {
        first_words(&text.replace(['*', '`'], ""), chars)
    }

    /// A thread's name outside it: the first words of its root.
    pub(super) fn title_of(root: &ChatRow) -> String {
        plain(root.quote.as_deref().unwrap_or(&root.text), TITLE_CHARS)
    }

    /// The feed of a chat from its arranged rows (`thread::arrange`), the newest first: replies, posts
    /// and asks; not the owner's own messages, quiet lines or pointers to an answer elsewhere, and
    /// nothing of a past thread (`ThreadLife`).
    pub fn of_chat(rows: &[ChatRow]) -> Vec<Event> {
        let mut newest: HashMap<Option<&str>, (&ChatRow, &str)> = HashMap::new();
        for row in rows {
            let said = match &row.turn {
                Some(turn) if row.kind == RowKind::Line => turn.line.as_str(),
                _ if row.kind == RowKind::Message && row.author != Some(Speaker::Owner) => {
                    row.text.as_str()
                }
                _ => continue,
            };
            if said.trim().is_empty() || row.pointer || row.queued {
                continue;
            }
            // ^ A thread's root that asks is in its own thread.
            let own = row.turn.is_some().then_some(row.key.as_str());
            let place = row.thread.as_deref().or(own);
            let entry = newest.entry(place).or_insert((row, said));
            if row.unix_ms >= entry.0.unix_ms {
                *entry = (row, said);
            }
        }
        let root_of =
            |place: Option<&str>| place.and_then(|key| rows.iter().find(|row| row.key == key));
        newest.retain(|place, _| {
            root_of(*place).is_none_or(|root| root.life != Some(ThreadLife::Past))
        });
        let mut events: Vec<Event> = newest
            .into_iter()
            .map(|(place, (row, said))| {
                let root = root_of(place);
                let title = match place {
                    None => "main".into(),
                    Some(key) => root
                        .map(title_of)
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| key.to_string()),
                };
                Event {
                    thread: place.map(str::to_string),
                    title,
                    who: row.name.clone().unwrap_or_default(),
                    line: plain(said, LINE_CHARS),
                    unix_ms: row.unix_ms,
                    unread: root.is_some_and(|root| root.unread),
                }
            })
            .collect();
        events.sort_by(|a, b| b.unix_ms.cmp(&a.unix_ms).then(a.thread.cmp(&b.thread)));
        events.truncate(EVENTS);
        events
    }

    /// The feed of the chat `dir` (none: the lead's, not made yet) of project `ids` (name, store id),
    /// read as its chat view reads it.
    pub fn read(
        dir: Option<&ChatDir>,
        ids: (&str, &str),
        settings: &crate::model::workspace::TaskConfig,
    ) -> anyhow::Result<Vec<Event>> {
        let mut read = crate::task::chat::read_for(dir, ids, settings, &Window::Tail, |_| {})?;
        let asked = crate::task::owner::asked(&read.approvals);
        let (now, past) = (crate::task::now_unix_ms(), settings.chats_thread_past_days);
        let rows = &mut read.page.rows;
        crate::task::thread::arrange(rows, &read.asks, &asked, &read.tasks, now, past);
        Ok(of_chat(rows))
    }
}
