//! Threads of a chat: a view over its rows, keyed by the root row's key. Nothing stores a
//! thread: a row is placed by links the log already holds (an owner message's `quote` and
//! `check`, a reply's `to` and `asks`), so the web and the TUI draw one rule.
//! ref: docs/design/task-threads.md "Threads"

use super::chat::{ChatRow, RowKind, Speaker};
use super::chat_host::{ChatEntry, ChatEvent};
use std::collections::{HashMap, HashSet};

/// The thread key of a To check item: the web draws the item as a row of this key.
pub fn check_key(id: &str) -> String {
    format!("check-{id}")
}

/// Place `rows` (time order, of `entries`) in threads (`ChatRow::thread`):
/// - a task's event lines fold into one row, its newest;
/// - an owner message is in the thread of the row it quotes (that row is then a root), of the
///   To check item it answers, or, with no quote, of the newest open ask before it (the rule of
///   `open_asks`); else in the main chat;
/// - a lead reply is where the owner messages it answers (`to`) are, when they are in one
///   place; else in the main chat;
/// - a thread's open ask is moved to the chat's end, where the main chat shows it.
pub(super) fn place(rows: &mut Vec<ChatRow>, entries: &[&ChatEntry]) {
    fold_tasks(rows);
    // ^ A reply's `to`, and whether it asks the owner: a question, or a post with a level.
    let replies: HashMap<u64, (&[u64], bool)> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Reply {
                id,
                to,
                asks,
                post,
                level,
                ..
            } => Some((*id, (to.as_slice(), *asks || (*post && level.is_some())))),
            _ => None,
        })
        .collect();
    // ^ A dismissed question (`Answered`) is answered from then on.
    let dismissed: HashMap<u64, u64> = entries
        .iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Answered { id } => Some((*id, entry.unix_ms)),
            _ => None,
        })
        .collect();
    let key_of = |row: &ChatRow| row.thread.clone().unwrap_or_else(|| row.key.clone());
    // ^ The rows a quote can root a thread on, by id; and the open asks, oldest first.
    let mut at: HashMap<u64, usize> = HashMap::new();
    let mut open: Vec<(u64, usize)> = Vec::new();
    for index in 0..rows.len() {
        let row = &rows[index];
        let Some(id) = row.id else { continue };
        let thread = match (&row.author, &row.kind) {
            (Some(Speaker::Owner), RowKind::Message) => {
                open.retain(|(ask, _)| dismissed.get(ask).is_none_or(|at| *at > row.unix_ms));
                let answered = match (row.quoted_id, &row.quoted) {
                    (Some(quoted), _) => open.iter().rposition(|(ask, _)| *ask == quoted),
                    (None, None) => open.len().checked_sub(1),
                    (None, Some(_)) => None,
                };
                let thread = match (&row.quoted_check, row.quoted_id) {
                    (Some(check), _) => Some(check_key(check)),
                    (None, Some(quoted)) => at.get(&quoted).map(|&root| key_of(&rows[root])),
                    (None, None) => answered.map(|ask| key_of(&rows[open[ask].1])),
                };
                if let Some(ask) = answered {
                    open.remove(ask);
                }
                thread
            }
            (Some(Speaker::Agent), RowKind::Message | RowKind::Quiet) => {
                let (to, asks) = replies.get(&id).copied().unwrap_or_default();
                let places: HashSet<Option<String>> = to
                    .iter()
                    .filter_map(|id| at.get(id))
                    .filter(|&&answered| rows[answered].author == Some(Speaker::Owner))
                    .map(|&answered| rows[answered].thread.clone())
                    .collect();
                if asks {
                    open.push((id, index));
                }
                match places.len() {
                    1 => places.into_iter().next().flatten(),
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
    let (asking, mut rest): (Vec<ChatRow>, Vec<ChatRow>) = std::mem::take(rows)
        .into_iter()
        .partition(|row| row.thread.is_some() && row.asks);
    rest.extend(asking);
    *rows = rest;
}

/// Keep only the newest event line of each task: the task row, which opens the task.
fn fold_tasks(rows: &mut Vec<ChatRow>) {
    let mut seen = HashSet::new();
    let mut keep: Vec<bool> = rows
        .iter()
        .rev()
        .map(|row| row.kind != RowKind::Line || row.task.is_none_or(|task| seen.insert(task)))
        .collect();
    keep.reverse();
    let mut keep = keep.into_iter();
    rows.retain(|_| keep.next().unwrap_or(true));
}

/// Whether `row` shows in the main chat: it is in no thread, it is a thread's open ask, or its
/// root is not among `shown` (the keys of the rows and To check items the chat draws).
pub fn in_main(row: &ChatRow, shown: &HashSet<&str>) -> bool {
    row.thread
        .as_deref()
        .is_none_or(|root| row.asks || !shown.contains(root))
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
        });
        bar.replies += 1;
        if row.unix_ms >= bar.newest.unix_ms {
            bar.newest = row;
        }
    }
    bars
}
