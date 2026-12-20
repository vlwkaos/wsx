//! The one-time rewrite of a chat's logs into stored places and quote references. It holds the
//! only copy of the text matching the readers did before, frozen; nothing else calls it. An old
//! reply line has `"to":[`, and an old reply on a To check item names the item in the owner's
//! words: once no log of any chat holds either, delete this module.
//! ref: docs/design/chat-places.md "Migration"

use super::chat::named_task;
use super::chat_host::{first_line, says_nothing, Author, ChatEntry, ChatEvent, Quote, Thread};
use super::compose::{assemble, Segment};
use super::store::{self, contains_bytes, ChatDir};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// What an old reply line holds and no new one does.
const OLD: &[u8] = br#""to":["#;
/// How a message line starts its words when it may hold an old item reply.
const VERDICT: &[u8] = br#""text":"To check "#;
/// The original of a rewritten file keeps this suffix; nothing reads it.
const BACKUP: &str = ".pre-places";

/// What a sweep could not do.
#[derive(Debug, Default)]
pub struct Swept {
    pub problems: Vec<String>,
    /// A chat whose host runs older code holds an old line (or one placed at a `task-<n>` thread): sweep again once that host left.
    pub waiting: bool,
}

/// Rewrite the logs of the chat `own` and of every chat no host runs. A host that is running
/// writes its folder without the lock, so its chat waits.
pub fn sweep(own: Option<&str>) -> Swept {
    let mut swept = Swept::default();
    for dir in super::chats::machine_chats() {
        if own != Some(dir.chat.as_str()) && UnixStream::connect(dir.socket_path()).is_ok() {
            swept.waiting |= old_files(&dir).is_ok_and(|files| files.is_some())
                || super::chat_topics::holds_task_places(&dir);
            continue;
        }
        if let Err(error) = migrate(&dir) {
            let problem = format!("cannot rewrite chat {}: {error:#}", dir.chat);
            swept.problems.push(problem);
        }
        // ^ Then every task gets its topic and a task's own thread moves into it.
        if let Err(error) = super::chat_topics::migrate_topics(&dir) {
            let problem = format!(
                "cannot move the tasks of chat {} into topics: {error:#}",
                dir.chat
            );
            swept.problems.push(problem);
        }
    }
    swept
}

/// `sweep(None)` for the web server, which reads chats no host runs: once now, then on a thread
/// every `pause` while a chat waits for its older host to leave. `say` gets each problem once.
pub fn sweep_until_done(pause: Duration, mut say: impl FnMut(&str) + Send + 'static) {
    let mut said = HashSet::new();
    let mut once = move || {
        let swept = sweep(None);
        for problem in swept.problems {
            if !said.contains(&problem) {
                say(&problem);
                said.insert(problem);
            }
        }
        swept.waiting
    };
    if once() {
        std::thread::spawn(move || loop {
            std::thread::sleep(pause);
            if !once() {
                break;
            }
        });
    }
}

/// A chat's log files with their bytes.
type Files = Vec<(PathBuf, Vec<u8>)>;

/// The log files of `dir`, when one holds an old line.
fn old_files(dir: &ChatDir) -> Result<Option<Files>> {
    let mut files = Files::new();
    for path in dir.all_log_files() {
        match std::fs::read(&path) {
            Ok(bytes) => files.push((path, bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()))
            }
        }
    }
    let old = files.iter().any(|(_, bytes)| {
        contains_bytes(bytes, OLD)
            || bytes.split(|byte| *byte == b'\n').any(|line| {
                contains_bytes(line, VERDICT)
                    && serde_json::from_slice::<Value>(line)
                        .is_ok_and(|value| own_words(&value).is_some())
            })
    });
    Ok(old.then_some(files))
}

/// The owner's words of a message that an old Reply on a To check item wrote the item's id and
/// verdict ahead of. Only the id its own `check` names: the same words typed by the owner stay.
fn own_words(value: &Value) -> Option<&str> {
    if value["kind"] != "message" || value["from"] != "owner" {
        return None;
    }
    let check = value["quote"]["check"].as_str()?;
    let said = value["text"].as_str()?;
    let said = said.strip_prefix("To check ")?.strip_prefix(check)?;
    said.strip_prefix(" replied: ")
        .or_else(|| said.strip_prefix(" failed: "))
}

/// Rewrite `dir`'s logs when one holds an old line. Returns whether it did.
pub fn migrate(dir: &ChatDir) -> Result<bool> {
    let _lock = dir.lock_log()?;
    let Some(files) = old_files(dir)? else {
        return Ok(false);
    };
    let mut state = dir.read_state()?;
    let newest = files
        .iter()
        .flat_map(|(_, bytes)| bytes.split(|byte| *byte == b'\n'))
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok()?["id"].as_u64())
        .max()
        .unwrap_or_default();
    let mut old = Old {
        next_id: state.next_id.max(newest),
        ..Old::default()
    };
    let mut rewritten = Vec::new();
    for (path, bytes) in &files {
        let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 16);
        for line in bytes.split(|byte| *byte == b'\n') {
            if !line.is_empty() {
                old.line(line, &mut out)?;
            }
        }
        if &out != bytes {
            rewritten.push((path, bytes, out));
        }
    }
    for (path, bytes, _) in &rewritten {
        let mut backup = path.as_os_str().to_owned();
        backup.push(BACKUP);
        let backup = PathBuf::from(backup);
        if !backup.exists() {
            store::write_atomic(&backup, bytes)?;
        }
    }
    // ^ The new ids are taken before any line holds them.
    state.next_id = old.next_id;
    dir.write_state(&state)?;
    for (path, _, out) in &rewritten {
        crate::workspace::replace_private_file(path, out)?;
    }
    // ^ The search index reads the logs by rising ids: it is built again.
    for repo in super::chats::repos(dir) {
        crate::memory::index::drop_digest(&repo)?;
    }
    Ok(true)
}

/// A message or reply as the old readers placed it.
struct Placed {
    owner: bool,
    /// The first line of its words, as a quote of it carried.
    words: String,
    /// The key of the thread the old readers put it in.
    place: Option<String>,
}

/// A question still open by the old rule: the reply's id, the entry that asks now and where, the
/// line a quote of the reply carried and the one task it named.
struct Question {
    old: u64,
    id: u64,
    thread: Option<Thread>,
    line: String,
    task: Option<u32>,
}

/// When the lead last wrote a bubble in a thread, and when the owner last wrote or read there.
#[derive(Default)]
struct Heard {
    lead: u64,
    owner: u64,
}

/// One entry of a reply the old readers cut into parts: its id, first line and thread.
struct Part {
    id: u64,
    words: String,
    place: Option<String>,
}

#[derive(Default)]
struct Old {
    next_id: u64,
    placed: HashMap<u64, Placed>,
    /// The one task each events message is about, by the old rule.
    events: HashMap<u64, Option<u32>>,
    /// The parts of each reply the old readers cut, by its id.
    parts: HashMap<u64, Vec<Part>>,
    /// The entry that asks, of a reply that became several.
    asking: HashMap<u64, u64>,
    open: Vec<Question>,
    heard: HashMap<Thread, Heard>,
    /// The new messages, which `assemble` reads their places from.
    log: Vec<ChatEntry>,
}

impl Old {
    /// Append what `line` becomes to `out`; a line of no concern stays as written.
    fn line(&mut self, line: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let Ok(mut value) = serde_json::from_slice::<Value>(line) else {
            return keep(line, out);
        };
        match value["kind"].as_str() {
            Some("message") => {
                let old = (
                    value["quote"].as_u64(),
                    value["text"].as_str().unwrap_or_default().to_string(),
                );
                self.message(&mut value);
                if let Some(words) = own_words(&value).map(str::to_string) {
                    value["text"] = words.into();
                }
                let written = serde_json::to_vec(&value)?;
                keep(&written, out)?;
                let entry = ChatEntry::read(&written);
                let Some(entry) = entry else {
                    return Ok(());
                };
                if let Some(thread) = entry.thread() {
                    self.heard.entry(thread).or_default().owner = entry.unix_ms;
                }
                if let Some(dismissed) = self.closes(&entry, old.0, &old.1) {
                    keep(&serde_json::to_vec(&dismissed)?, out)?;
                }
                self.log.push(entry);
                Ok(())
            }
            Some("reply") if value.get("answers").is_none() => {
                let id = value["id"].as_u64().unwrap_or_default();
                let entries = self.reply(&value);
                let muted = value["quiet"].as_bool().unwrap_or_default();
                for entry in &entries {
                    keep(&serde_json::to_vec(entry)?, out)?;
                    if let Some(read) = self.hear(entry, muted) {
                        keep(&serde_json::to_vec(&read)?, out)?;
                    }
                }
                self.ask(id, value["text"].as_str().unwrap_or_default(), &entries);
                Ok(())
            }
            Some("thread_read") => {
                let at = value["unix_ms"].as_u64().unwrap_or_default();
                let key = value["key"].as_str();
                if let Some(thread) = key.and_then(|key| self.thread(Some(key))) {
                    self.heard.entry(thread).or_default().owner = at;
                }
                if let Some(Thread::Reply(id)) =
                    value["key"].as_str().and_then(|key| self.part(key))
                {
                    value["key"] = Thread::Reply(id).to_string().into();
                    return keep(&serde_json::to_vec(&value)?, out);
                }
                keep(line, out)
            }
            Some("answered") => {
                self.open
                    .retain(|question| Some(question.old) != value["id"].as_u64());
                if let Some(&asking) = value["id"].as_u64().and_then(|id| self.asking.get(&id)) {
                    value["id"] = asking.into();
                    return keep(&serde_json::to_vec(&value)?, out);
                }
                keep(line, out)
            }
            _ => keep(line, out),
        }
    }

    /// A reply entry in a thread that stops being a muted line (`muted`) turns into a bubble the
    /// owner never saw as news: where the thread was read, the mark stays.
    fn hear(&mut self, entry: &ChatEntry, muted: bool) -> Option<ChatEntry> {
        let ChatEvent::Reply { quiet: false, .. } = entry.event else {
            return None;
        };
        let thread = entry.thread()?;
        let heard = self.heard.entry(thread).or_default();
        if !muted {
            heard.lead = entry.unix_ms;
            return None;
        }
        if heard.lead > heard.owner {
            return None;
        }
        heard.owner = entry.unix_ms;
        Some(ChatEntry {
            unix_ms: entry.unix_ms,
            event: ChatEvent::ThreadRead {
                key: thread.to_string(),
            },
        })
    }

    /// Keep the question of old reply `id`, now asked by one of `entries`.
    fn ask(&mut self, id: u64, text: &str, entries: &[ChatEntry]) {
        let asking = entries.iter().find_map(|entry| match entry.event {
            ChatEvent::Reply {
                id,
                asks: true,
                thread,
                ..
            } => Some((id, thread)),
            _ => None,
        });
        if let Some((asking, thread)) = asking {
            self.open.push(Question {
                old: id,
                id: asking,
                thread,
                line: first_line(split_quote(text).1),
                task: named_task(text),
            });
        }
    }

    /// The question the old rule closed with the owner's message `entry`, which quoted `quote`
    /// and read `text`: an `answered` line for it when the rule of the new fields would not.
    fn closes(&mut self, entry: &ChatEntry, quote: Option<u64>, text: &str) -> Option<ChatEntry> {
        if !matches!(
            entry.event,
            ChatEvent::Message {
                from: Author::Owner,
                ..
            }
        ) {
            return None;
        }
        let at = match (quote, split_quote(text).0) {
            (Some(id), _) => self.open.iter().rposition(|question| question.old == id),
            (None, Some(line)) => self
                .open
                .iter()
                .rposition(|question| question.line == line.trim())
                .or_else(|| {
                    let task = quoted_task(line)?;
                    self.open
                        .iter()
                        .rposition(|question| question.task == Some(task))
                }),
            (None, None) => self.open.len().checked_sub(1),
        }?;
        let question = self.open.remove(at);
        let thread = entry.thread();
        let stays = match entry.quote() {
            Some(Quote::Entry(of)) => *of != question.id,
            Some(Quote::Check { .. }) => true,
            None | Some(Quote::Task { .. }) => {
                thread != question.thread && thread != Some(Thread::Reply(question.id))
            }
        };
        stays.then_some(ChatEntry {
            unix_ms: entry.unix_ms,
            event: ChatEvent::Answered {
                id: question.id,
                dismissed: false,
            },
        })
    }

    /// The thread of the part key `reply-<id>-<n>`.
    fn part(&self, key: &str) -> Option<Thread> {
        let (id, nth) = key.strip_prefix("reply-")?.split_once('-')?;
        let part = self
            .parts
            .get(&id.parse().ok()?)?
            .get(nth.parse::<usize>().ok()?)?;
        Some(Thread::Reply(part.id))
    }

    fn thread(&self, place: Option<&str>) -> Option<Thread> {
        let place = place?;
        // ^ A `check-<id>` thread of a log from before looks is the main chat.
        if place.starts_with("check-") {
            return None;
        }
        self.part(place).or_else(|| place.parse().ok())
    }

    /// Give an owner message its stored thread and quote, and drop its quote line.
    fn message(&mut self, value: &mut Value) {
        let Some(id) = value["id"].as_u64() else {
            return;
        };
        let text = value["text"].as_str().unwrap_or_default().to_string();
        let (quoted, body) = split_quote(&text);
        let words = first_line(body);
        match value["from"].as_str() {
            Some("events") => {
                self.events.insert(id, events_task(value, &text));
                return;
            }
            Some("owner") => {}
            _ => {
                self.placed.insert(
                    id,
                    Placed {
                        owner: false,
                        words,
                        place: None,
                    },
                );
                return;
            }
        }
        // ^ A run that stopped between files left this line rewritten: its quote stays.
        if value["quote"].is_object() {
            let place = value["thread"].as_str().map(str::to_string);
            self.placed.insert(
                id,
                Placed {
                    owner: true,
                    words,
                    place,
                },
            );
            return;
        }
        let check = value["check"].as_str().map(str::to_string);
        let quote = value["quote"].as_u64();
        let sent = value["thread"].as_str().map(str::to_string);
        // ^ The part of the quoted reply the message names: its thread's key, else its words.
        let named = sent.as_deref().and_then(|key| self.part(key));
        let parts = quote.and_then(|quote| self.parts.get(&quote));
        let matched = parts.and_then(|parts| {
            parts
                .iter()
                .find(|part| named == Some(Thread::Reply(part.id)))
                .or_else(|| {
                    parts
                        .iter()
                        .find(|part| quoted == Some(part.words.as_str()))
                })
        });
        let place = if let Some(check) = &check {
            Some(format!("check-{check}"))
        } else if let Some(sent) = &sent {
            let of = key_id(sent).and_then(|id| self.placed.get(&id));
            let of = of.and_then(|root| root.place.clone());
            let part = named.and(matched).and_then(|part| part.place.clone());
            part.or(of).or_else(|| Some(sent.clone()))
        } else if let Some(quote) = quote {
            match parts {
                Some(parts) => matched.or(parts.last()).and_then(|part| part.place.clone()),
                None => self.placed.get(&quote).and_then(|of| of.place.clone()),
            }
        } else {
            quoted
                .and_then(quoted_task)
                .map(|task| format!("task-{task}"))
        };
        let reference = if let Some(check) = &check {
            Some(Quote::Check {
                check: check.clone(),
            })
        } else if let Some(quote) = quote {
            Some(Quote::Entry(matched.map_or(quote, |part| part.id)))
        } else {
            quoted.and_then(|line| {
                Some(Quote::Task {
                    task: quoted_task(line)?,
                    line: line.to_string(),
                })
            })
        };
        let thread = self.thread(place.as_deref());
        if let Some(map) = value.as_object_mut() {
            map.remove("check");
            map.remove("thread");
            map.remove("quote");
            // ^ A quote line with nothing behind it is the owner's own text.
            if let Some(reference) = reference {
                map.insert("text".into(), body.into());
                map.insert("quote".into(), serde_json::json!(reference));
            }
            if let Some(thread) = thread {
                map.insert("thread".into(), thread.to_string().into());
            }
        }
        self.placed.insert(
            id,
            Placed {
                owner: true,
                words,
                place,
            },
        );
    }

    /// The entries an old reply line becomes.
    fn reply(&mut self, value: &Value) -> Vec<ChatEntry> {
        let id = value["id"].as_u64().unwrap_or_default();
        let unix_ms = value["unix_ms"].as_u64().unwrap_or_default();
        let to: Vec<u64> = value["to"]
            .as_array()
            .map(|to| to.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let text = value["text"].as_str().unwrap_or_default();
        let (_, body) = split_quote(text);
        let asks = value["asks"].as_bool().unwrap_or_default();
        let post = value["post"].as_bool().unwrap_or_default();
        // ^ Quiet by the length rule goes; a quiet host post and a reply that says nothing stay.
        let quiet = post && value["quiet"].as_bool().unwrap_or_default() || says_nothing(body);
        let usage = serde_json::from_value(value["usage"].clone()).ok();
        let provisional = value["provisional"].as_str().map(str::to_string);
        let level = serde_json::from_value(value["level"].clone()).ok();
        let owners = || {
            to.iter()
                .filter_map(|id| Some((*id, self.placed.get(id).filter(|of| of.owner)?)))
        };
        let places: HashSet<&Option<String>> = owners().map(|(_, of)| &of.place).collect();

        if places.len() <= 1 {
            let place = match places.into_iter().next() {
                Some(place) => place.clone(),
                None if !to.is_empty() && to.iter().all(|id| self.events.contains_key(id)) => {
                    let one = self.events[&to[0]]
                        .filter(|task| to.iter().all(|id| self.events[id] == Some(*task)));
                    one.or_else(|| asks.then(|| named_task(text)).flatten())
                        .map(|task| format!("task-{task}"))
                }
                None => None,
            };
            let quote = value["quote"].as_u64();
            let words = if quote.is_some() { body } else { text };
            let thread = self.thread(place.as_deref());
            self.placed.insert(
                id,
                Placed {
                    owner: false,
                    words: first_line(words),
                    place,
                },
            );
            return vec![ChatEntry {
                unix_ms,
                event: ChatEvent::Reply {
                    id,
                    answers: to,
                    text: words.to_string(),
                    usage,
                    quiet,
                    asks,
                    provisional,
                    level,
                    post,
                    quote: quote.map(Quote::Entry),
                    thread,
                    see: None,
                    about: None,
                },
            }];
        }

        // ^ Over several places: cut at the lines that quote a message's first line.
        let lines: Vec<&str> = text.split('\n').collect();
        let mut found: Vec<(usize, u64)> = Vec::new();
        for (message, of) in owners() {
            let marker = format!("> {}", of.words);
            let at = (0..lines.len()).find(|at| {
                lines[*at].trim_end() == marker && !found.iter().any(|(line, _)| line == at)
            });
            if let Some(at) = at {
                found.push((at, message));
            }
        }
        found.sort_unstable();
        let cut_places: HashSet<&Option<String>> = found
            .iter()
            .filter_map(|(_, message)| Some(&self.placed.get(message)?.place))
            .collect();
        let was_cut = found.len() >= 2 && cut_places.len() >= 2;
        let mut segments: Vec<Segment> = Vec::new();
        let mut waiting: Vec<u64> = Vec::new();
        for (n, &(from, message)) in found.iter().enumerate() {
            let end = found.get(n + 1).map_or(lines.len(), |next| next.0);
            let mut words = lines[from + 1..end].join("\n").trim().to_string();
            if segments.is_empty() {
                let preamble = lines[..found[0].0].join("\n");
                if !preamble.trim().is_empty() {
                    words = format!("{}\n\n{words}", preamble.trim());
                }
            }
            waiting.push(message);
            if !words.is_empty() || n + 1 == found.len() {
                segments.push(Segment {
                    ids: std::mem::take(&mut waiting),
                    task: None,
                    main: false,
                    about: None,
                    text: words,
                });
            }
        }
        // ^ No line of it quotes a message: one entry, with the quote it had.
        let kept = value["quote"].as_u64();
        if segments.is_empty() {
            let words = if kept.is_some() { body } else { text };
            segments.push(Segment {
                text: words.to_string(),
                ..Segment::default()
            });
        }
        let mut first = Some(id);
        let next_id = &mut self.next_id;
        // ^ A task's thread no longer exists: an old log's `task-<n>` place reads as the main chat
        // (`Self::thread`), and a reply to events of a task stays there too.
        let mut events = assemble(
            segments,
            &to,
            &self.log,
            true,
            |_| None,
            || {
                first.take().unwrap_or_else(|| {
                    *next_id += 1;
                    *next_id
                })
            },
        );
        let count = events.len();
        // ^ One question stays one: the last entry that ends with it, else the last with words.
        let question = events
            .iter()
            .rposition(|event| matches!(event, ChatEvent::Reply { asks: true, .. }))
            .or_else(|| {
                events
                    .iter()
                    .rposition(|event| matches!(event, ChatEvent::Reply { see: None, .. }))
            });
        let mut parts = Vec::new();
        for (n, event) in events.iter_mut().enumerate() {
            let ChatEvent::Reply {
                id: part,
                text: words,
                usage: spent,
                quiet,
                asks: asking,
                provisional: stand_in,
                level: at_level,
                post: posted,
                quote,
                thread,
                see,
                ..
            } = event
            else {
                continue;
            };
            *asking = asks && see.is_none() && question == Some(n);
            if *asking {
                self.asking.insert(id, *part);
            }
            if found.is_empty() {
                *quote = kept.filter(|_| n == 0).map(Quote::Entry);
            }
            if n + 1 == count {
                spent.clone_from(&usage);
            }
            *quiet |= post && value["quiet"].as_bool().unwrap_or_default();
            stand_in.clone_from(&provisional);
            *at_level = level;
            *posted = post;
            parts.push(Part {
                id: *part,
                words: first_line(words),
                place: thread.map(|thread| thread.to_string()),
            });
        }
        self.placed.insert(
            id,
            Placed {
                owner: false,
                words: first_line(body),
                place: None,
            },
        );
        if was_cut {
            self.parts.insert(id, parts);
        }
        events
            .into_iter()
            .map(|event| ChatEntry { unix_ms, event })
            .collect()
    }
}

fn keep(line: &[u8], out: &mut Vec<u8>) -> Result<()> {
    out.extend_from_slice(line);
    out.push(b'\n');
    Ok(())
}

/// The id in `reply-<id>` or `message-<id>`.
fn key_id(key: &str) -> Option<u64> {
    match key.parse() {
        Ok(Thread::Reply(id) | Thread::Message(id)) => Some(id),
        _ => None,
    }
}

// ^ The old readers' text rules, frozen.

/// A message split into its leading quote (`> <line>` and an empty line) and the words after it.
fn split_quote(text: &str) -> (Option<&str>, &str) {
    let Some((line, rest)) = text.strip_prefix("> ").and_then(|t| t.split_once('\n')) else {
        return (None, text);
    };
    (Some(line), rest.strip_prefix('\n').unwrap_or(rest))
}

/// The task a quoted `#<n>: <what to do>` names.
fn quoted_task(words: &str) -> Option<u32> {
    let (task, _) = words.strip_prefix('#')?.split_once(':')?;
    task.parse().ok()
}

/// The one task all lines of an events message are about: a check-in or a routine result named
/// it in its words.
fn events_task(value: &Value, text: &str) -> Option<u32> {
    let note = |line: &str| line.starts_with("check-in: ") || line.starts_with("routine ");
    let named = named_task(text);
    let of = |line: &Value| {
        let task = line["task"]
            .as_u64()
            .and_then(|task| u32::try_from(task).ok());
        task.or(named.filter(|_| note(line["text"].as_str().unwrap_or_default())))
    };
    let short = value["short"].as_array()?;
    let about = short.first().and_then(of);
    about.filter(|_| short.iter().all(|line| of(line) == about))
}
