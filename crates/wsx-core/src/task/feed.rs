//! The activity feed: what was last said to the owner in each place of a chat (the main chat or
//! one thread). Read from the stored chat rows alone, so nothing keeps a second copy of them; Home
//! reads every chat's, a chat its own. ref: docs/web-client-tasks.md "Activity"
use super::chat::{ChatRow, RowKind, Speaker, Window};
use super::needs::TaskThread;
use super::store::ChatDir;
use super::thread::{first_words, task_key, ThreadLife};
use super::view::clip;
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
pub fn of_chat(rows: &[ChatRow], tasks: &[TaskThread]) -> Vec<Event> {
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
    newest
        .retain(|place, _| root_of(*place).is_none_or(|root| root.life != Some(ThreadLife::Past)));
    let mut events: Vec<Event> = newest
        .into_iter()
        .map(|(place, (row, said))| {
            let root = root_of(place);
            let task = place.and_then(|key| tasks.iter().find(|task| task_key(task.id) == key));
            let title = match (place, task) {
                (None, _) => "main".into(),
                (Some(_), Some(task)) => clip(&task.name(), TITLE_CHARS),
                (Some(key), None) => root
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
    let mut read = super::chat::read_for(dir, ids, settings, &Window::Tail, |_| {})?;
    let asked = super::owner::asked(&read.approvals);
    let (now, past) = (super::now_unix_ms(), settings.chats_thread_past_days);
    let rows = &mut read.page.rows;
    super::thread::arrange(rows, &read.asks, &asked, &read.tasks, now, past);
    Ok(of_chat(rows, &read.tasks))
}
