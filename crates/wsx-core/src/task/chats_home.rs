//! Which open chats Home lists (the web's Home, the TUI's chat section). The owner dismisses a
//! chat's row with `dismissed` in its directory, the time of the dismissal in ms; the chat, its
//! repo and its tasks go on. The row is listed again when a message the owner would read comes
//! after that time, or when the chat is opened again (`clear`). The owner also puts a chat in one
//! folder of Home with `folder` beside it (`set_folder`, `sections`). ref: docs/tasks.md "Chats"

use super::chat_host::{Author, ChatEntry, ChatEvent, Short};
use super::chats::{self, CHAT_FILE};
use super::store::{self, ChatDir};
use super::{chat, thread, view};
use anyhow::{bail, Result};
use std::io::ErrorKind;

pub const DISMISSED_FILE: &str = "dismissed";
pub const FOLDER_FILE: &str = "folder";
const MAX_FOLDER_CHARS: usize = 24;
const TAIL_BYTES: u64 = 64 * 1024;

/// Whether the owner would read this entry as a message: their own, a reply that is not quiet, a
/// `say` of another chat, or events that wake the chat. A rotation, a hold, a ping, a recap and
/// the events that start no turn (`Short::wakes` false) are not.
fn is_message(entry: &ChatEntry) -> bool {
    match &entry.event {
        ChatEvent::Message { from, short, .. } => match from {
            Author::Owner | Author::Peer { .. } => true,
            Author::Events => Short::any_wakes(short),
            Author::Recap => false,
        },
        ChatEvent::Reply { quiet, .. } => !quiet,
        _ => false,
    }
}

/// The newest message of `tail` (`is_message`): the one entry Home's row is about.
fn newest_message(tail: &[ChatEntry]) -> Option<&ChatEntry> {
    tail.iter().rev().find(|entry| is_message(entry))
}

/// What a Home row says of its chat's newest message, and where a tap opens it. One entry gives
/// both, so the words and the place cannot name different messages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RowMessage {
    /// Its first words, headed by who wrote it when that is not the lead (`You: `, a chat's
    /// name), and by `in thread: <root> · ` when it is in a thread (`thread::preview`).
    pub text: String,
    /// The key of its thread: what the row opens; none when it is in the main chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

/// The newest message of `tail` as Home's row shows and opens it: none when the log has none.
/// `last_message_ms` stamps the same entry.
pub fn row_message(tail: &[ChatEntry]) -> Option<RowMessage> {
    let entry = newest_message(tail)?;
    let (words, thread) = thread::preview(tail, entry, chats::LAST_REPLY_CHARS);
    let who = match &entry.event {
        ChatEvent::Message {
            from: Author::Owner,
            ..
        } => Some("You".to_string()),
        ChatEvent::Message {
            from: Author::Peer { from, .. },
            ..
        } => Some(chat::peer_name(from)),
        _ => None,
    };
    let text = match who {
        Some(who) => view::clip(&format!("{who}: {words}"), chats::LAST_REPLY_CHARS),
        None => words,
    };
    Some(RowMessage { text, thread })
}

/// When the chat last had a message (`is_message`), else when it was opened. The one time Home
/// sorts and shows, and dismisses by.
pub fn last_message_ms(dir: &ChatDir) -> u64 {
    dir.read_tail(TAIL_BYTES)
        .ok()
        .and_then(|entries| newest_message(&entries).map(|entry| entry.unix_ms))
        .unwrap_or_else(|| {
            std::fs::metadata(dir.path.join(CHAT_FILE))
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(crate::fs_util::unix_ms)
                .unwrap_or(0)
        })
}

/// Whether the chat's row is on Home: not dismissed, or a message after the dismissal.
pub fn listed(dir: &ChatDir) -> bool {
    listed_at(dir, || last_message_ms(dir))
}

/// `listed` for a caller that has `last_message_ms` already, or reads it only when a mark exists.
pub fn listed_at(dir: &ChatDir, last: impl FnOnce() -> u64) -> bool {
    let at = std::fs::read_to_string(dir.path.join(DISMISSED_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok());
    at.is_none_or(|at| last() > at)
}

/// The owner dismisses an open chat's row at `now` (ms). An unknown or a closed name is refused.
pub fn dismiss(name: &str, now: u64) -> Result<()> {
    let dir = chats::open_chat(name)?;
    store::write_atomic(&dir.path.join(DISMISSED_FILE), now.to_string().as_bytes())
}

/// The Home folder the owner put the chat in, if any. A folder exists only while a chat is in it.
pub fn folder(dir: &ChatDir) -> Option<String> {
    let text = std::fs::read_to_string(dir.path.join(FOLDER_FILE)).ok()?;
    Some(text.trim().to_string()).filter(|name| !name.is_empty())
}

/// A folder's name: one line of 1 to `MAX_FOLDER_CHARS` characters, trimmed.
fn checked_folder(name: &str) -> Result<&str> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_FOLDER_CHARS || name.chars().any(char::is_control) {
        bail!("a folder's name is one line of 1 to {MAX_FOLDER_CHARS} characters: {name:?}");
    }
    Ok(name)
}

/// The owner puts an open chat in a folder, or in none (`None`: "No folder"). An unknown or a
/// closed name is refused. No registry: a folder is its chats' `folder` files, so it is gone with
/// its last chat.
pub fn set_folder(name: &str, folder: Option<&str>) -> Result<()> {
    let dir = chats::open_chat(name)?;
    let path = dir.path.join(FOLDER_FILE);
    match folder {
        Some(folder) => store::write_atomic(&path, checked_folder(folder)?.as_bytes()),
        None => match std::fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        },
    }
}

/// One section of Home: the chats of a folder, or those of none (`name` None).
pub struct Section<T> {
    pub name: Option<String>,
    pub items: Vec<T>,
}

/// Home's sections of the chats `ordered` as Home lists them: a folder where its first chat is,
/// so folders go by their newest chat, each keeps its chats in that order; the chats of no folder
/// come last. Nothing here sorts.
pub fn sections<T>(ordered: Vec<T>, folder_of: impl Fn(&T) -> Option<String>) -> Vec<Section<T>> {
    let mut out: Vec<Section<T>> = Vec::new();
    let mut none = Vec::new();
    for item in ordered {
        let Some(name) = folder_of(&item) else {
            none.push(item);
            continue;
        };
        match out
            .iter_mut()
            .find(|found| found.name.as_deref() == Some(&name))
        {
            Some(found) => found.items.push(item),
            None => out.push(Section {
                name: Some(name),
                items: vec![item],
            }),
        }
    }
    if !none.is_empty() {
        out.push(Section {
            name: None,
            items: none,
        });
    }
    out
}

/// The chat is opened again: its row is listed from now on.
pub fn clear(dir: &ChatDir) -> Result<()> {
    match std::fs::remove_file(dir.path.join(DISMISSED_FILE)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
