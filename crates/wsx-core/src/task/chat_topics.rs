//! The one-time move of every task into a topic thread, and of what was written in a task's own
//! thread (`task-<n>`) into that topic. A task is data inside one thread of its chat, never a
//! thread of its own (docs/tasks.md "Chat host"). It holds the only copy of the `task-<n>` key's
//! reading, frozen; nothing else parses one. Once no log or state of any chat holds `task-<n>` as a place and
//! no task record lacks the topic its chat could give it, delete this module.

use super::chat::{announcing, owned_tasks};
use super::chat_host::{ChatEntry, ChatEvent, Thread};
use super::store::{self, contains_bytes, ChatDir, ChatFileKind};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;

/// The original of a rewritten log keeps this suffix; nothing reads it.
const BACKUP: &str = ".pre-topics";
/// The fields of a log line that held a thread's key: where an entry is, what a reply is about,
/// where a move goes and which thread a read mark is of.
const PLACES: [&str; 4] = ["thread", "about", "to", "key"];

/// `line` with each place that names a task's thread (`"thread":"task-12"`) read as that task's
/// topic from `topics`, or dropped (the main chat) when it has none. Returns the new line and the
/// task of its `thread` place. Written as serde wrote the line, so nothing else of it moves.
fn replaced(line: &str, topics: &HashMap<u32, Thread>) -> (String, Option<u32>) {
    let mut out = line.to_string();
    let mut thread_of = None;
    for field in PLACES {
        // ^ Only a move's `to` is a thread: a message to another chat has one too.
        if field == "to" && !line.contains("\"kind\":\"moved\"") {
            continue;
        }
        let head = format!("\"{field}\":\"task-");
        while let Some(at) = out.find(&head) {
            let digits = &out[at + head.len()..];
            let end = digits.find('"').unwrap_or(0);
            let Ok(task) = digits[..end].parse::<u32>() else {
                break;
            };
            let place = at..at + head.len() + end + 1;
            if field == "thread" {
                thread_of = Some(task);
            }
            let new = match topics.get(&task) {
                Some(topic) => format!("\"{field}\":\"{topic}\""),
                None => String::new(),
            };
            // ^ A dropped place takes its comma: every place follows another field.
            let from = if new.is_empty() && out[..place.start].ends_with(',') {
                place.start - 1
            } else {
                place.start
            };
            out.replace_range(from..place.end, &new);
        }
    }
    (out, thread_of)
}

/// Every file of `dir`'s folder that exists, with its kind and bytes: the one list its owner names
/// (`ChatDir::files`), so no file of the chat is skipped by a hand list.
fn files_of(dir: &ChatDir) -> Result<Vec<(PathBuf, ChatFileKind, Vec<u8>)>> {
    let mut files = Vec::new();
    for (path, kind) in dir.files() {
        match std::fs::read(&path) {
            Ok(bytes) => files.push((path, kind, bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()))
            }
        }
    }
    Ok(files)
}

/// Whether a file holds a place at a `task-<n>` thread. The `match` names every kind of file of a
/// chat folder: a new kind must say here and in `rewritten` that it holds none.
fn holds_places(kind: ChatFileKind, bytes: &[u8]) -> bool {
    match kind {
        ChatFileKind::Log => contains_bytes(bytes, b"\":\"task-"),
        ChatFileKind::State => state_rewritten(bytes, |_, _| None).is_ok_and(|out| out.is_some()),
        // ^ A chat's agent, repos and title, and a turn's times, hold no thread.
        ChatFileKind::Config | ChatFileKind::Turn => false,
    }
}

/// `state.json` (`ChatState`) with each `task-<n>` place of `last_replies`, its one field that holds
/// a thread, read by `place(reply id, n)`: none when it holds no such place. An older host wrote
/// one there, and a host refuses a state it cannot parse, so its chat took no message.
fn state_rewritten(
    bytes: &[u8],
    place: impl Fn(u64, u32) -> Option<Thread>,
) -> Result<Option<Vec<u8>>> {
    let mut state: serde_json::Value =
        serde_json::from_slice(bytes).context("cannot parse the chat's state")?;
    let Some(replies) = state
        .get_mut("last_replies")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return Ok(None);
    };
    let mut changed = false;
    for pair in replies {
        let id = pair.get(0).and_then(serde_json::Value::as_u64);
        let task = pair
            .get(1)
            .and_then(serde_json::Value::as_str)
            .and_then(|key| key.strip_prefix("task-")?.parse::<u32>().ok());
        let (Some(id), Some(task)) = (id, task) else {
            continue;
        };
        pair[1] = place(id, task).map_or(serde_json::Value::Null, |topic| topic.to_string().into());
        changed = true;
    }
    Ok(changed
        .then(|| serde_json::to_vec_pretty(&state))
        .transpose()?)
}

/// Whether a file of `dir` still holds a line or reply placed at a `task-<n>` thread. Such a line parses as no thread, so a reader drops it until `migrate_topics` has
/// run: a chat whose older host still writes its folder waits for that (`chat_migrate::sweep`).
pub fn holds_task_places(dir: &ChatDir) -> bool {
    files_of(dir).is_ok_and(|files| {
        files
            .iter()
            .any(|(_, kind, bytes)| holds_places(*kind, bytes))
    })
}

/// Put every task of `dir`'s chat in a topic and move what its `task-<n>` thread held into it.
/// A task with no topic gets the one its creating turn names (`view::topic_of_turn`: the
/// owner's messages, else the one task its events are about); a turn that answered messages in
/// several threads takes the newest; a turn with none is filed under the lead's reply that
/// announces it (`chat::announcing`), and a task no reply announces stays unfiled until the
/// chat's next reply (`chat::file_tasks`). Then each log line that names a task's thread names its
/// topic. Returns whether it changed anything; a second run finds nothing to do.
pub fn migrate_topics(dir: &ChatDir) -> Result<bool> {
    let _lock = dir.lock_log()?;
    let owned = owned_tasks(dir);
    let unfiled = owned.iter().any(|(_, record)| record.topic.is_none());
    let files = files_of(dir)?;
    let legacy = files
        .iter()
        .any(|(_, kind, bytes)| holds_places(*kind, bytes));
    if !legacy && !unfiled {
        return Ok(false);
    }
    // ^ The topic of each task of this chat's own project that it owns: a `task-<n>` place of its
    // log is one of these. A number of another project or chat is not (numbers repeat; a moved
    // task's topic is in its new chat's log), and its place reads as the main chat.
    let mut topics: HashMap<u32, Thread> = owned
        .iter()
        .filter(|(_, record)| record.project_id == dir.project_id)
        .filter_map(|(_, record)| Some((record.id, record.topic?)))
        .collect();
    let mut log: Vec<ChatEntry> = Vec::new();
    let mut thread_of: HashMap<u64, u32> = HashMap::new();
    for (_, _, bytes) in files.iter().filter(|file| file.1 == ChatFileKind::Log) {
        for line in String::from_utf8_lossy(bytes).lines() {
            let (line, task) = replaced(line, &topics);
            let Some(entry) = ChatEntry::read(line.as_bytes()) else {
                continue;
            };
            if let (Some(id), Some(task)) = (entry.id(), task) {
                thread_of.insert(id, task);
            }
            log.push(entry);
        }
    }
    let mut changed = false;
    // ^ The replies that root a topic they announce: they stay where they are, in no thread.
    let mut roots: Vec<u64> = Vec::new();
    let mut order: Vec<_> = owned
        .iter()
        .filter(|(_, record)| record.topic.is_none())
        .collect();
    order.sort_by_key(|(_, record)| record.id);
    for (task, record) in order {
        let upto = log
            .iter()
            .position(|entry| entry.unix_ms > record.created_unix_ms)
            .unwrap_or(log.len());
        let places = super::view::turn_places(&log[..upto]);
        let from_events = || match super::chat_host::event_tasks_of_turn(&log[..upto]).as_slice() {
            [other] => topics.get(other).copied(),
            _ => None,
        };
        let topic = places
            .last()
            .copied()
            .or_else(from_events)
            .or_else(|| {
                let replies: Vec<&ChatEvent> = log[upto..]
                    .iter()
                    .map(|entry| &entry.event)
                    .filter(|event| matches!(event, ChatEvent::Reply { .. }))
                    .collect();
                let event_of = |id: u64| {
                    log.iter().any(|entry| match &entry.event {
                        ChatEvent::Message {
                            id: of,
                            from: super::chat_host::Author::Events,
                            short,
                            ..
                        } => *of == id && short.iter().any(|line| line.task == Some(record.id)),
                        _ => false,
                    })
                };
                announcing(record.id, &replies, event_of, true)
            })
            // ^ A task the owner made by hand, in a log with no reply for it: where the owner wrote
            // newest by then.
            .or_else(|| {
                (record.created_by == super::Actor::Owner)
                    .then(|| super::view::home_topic(&log[..upto]))
                    .flatten()
            });
        let Some(topic) = topic else { continue };
        let (Thread::Reply(root) | Thread::Message(root)) = topic;
        let same = record.project_id == dir.project_id;
        if same && thread_of.get(&root) == Some(&record.id) {
            roots.push(root);
        }
        // ^ Only `topic` is set, on a fresh read: a host that wrote the record since keeps its
        // state, revision and wait.
        let mut fresh = task.read_record()?;
        if fresh.topic.is_none() {
            fresh.topic = Some(topic);
            task.write_record(&fresh)?;
            changed = true;
        }
        if same {
            topics.insert(record.id, topic);
        }
        for entry in &mut log {
            let moved = entry.id().is_some_and(|id| {
                same && thread_of.get(&id) == Some(&record.id) && !roots.contains(&id)
            });
            if let (true, ChatEvent::Message { thread, .. } | ChatEvent::Reply { thread, .. }) =
                (moved, &mut entry.event)
            {
                *thread = Some(topic);
            }
        }
    }
    // ^ A topic's root reply stays in no thread, in the log and in the state's replies alike.
    let nowhere = HashMap::new();
    let rewritten: Vec<_> = files
        .iter()
        .filter_map(|(path, kind, bytes)| {
            let out = match kind {
                ChatFileKind::Log if holds_places(*kind, bytes) => {
                    let mut out = String::with_capacity(bytes.len());
                    for line in String::from_utf8_lossy(bytes).lines() {
                        let root = roots
                            .iter()
                            .any(|id| line.contains(&format!("\"id\":{id},")));
                        let line = replaced(line, if root { &nowhere } else { &topics }).0;
                        // ^ A read mark of a thread that has no topic has no key left: it goes.
                        if line.contains("\"kind\":\"thread_read\"") && !line.contains("\"key\"") {
                            continue;
                        }
                        out.push_str(&line);
                        out.push('\n');
                    }
                    Ok(Some(out.into_bytes()))
                }
                ChatFileKind::State => state_rewritten(bytes, |id, task| {
                    (!roots.contains(&id))
                        .then(|| topics.get(&task).copied())
                        .flatten()
                }),
                ChatFileKind::Log | ChatFileKind::Config | ChatFileKind::Turn => Ok(None),
            };
            out.transpose()
                .map(|out| out.map(|out| (path, *kind, bytes, out)))
        })
        .collect::<Result<_>>()?;
    for (path, _, bytes, _) in &rewritten {
        let mut backup = path.as_os_str().to_owned();
        backup.push(BACKUP);
        let backup = PathBuf::from(backup);
        if !backup.exists() {
            store::write_atomic(&backup, bytes)?;
        }
    }
    for (path, kind, _, out) in &rewritten {
        super::chat_saved::row(*kind).write(path, out)?;
        changed = true;
    }
    Ok(changed)
}
