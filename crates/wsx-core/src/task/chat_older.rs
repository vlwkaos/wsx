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

use super::chat_host::{apply_moves, ChatEntry, ChatEvent, Thread};
use super::store::{contains_bytes, ChatDir};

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
