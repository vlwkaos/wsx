//! The lead's words, going in and coming out. In: how a turn's text names an owner message,
//! its place and what it quotes. Out: the one writer of a reply (a turn's, a stand-in's, the
//! migration's), which cuts the words at the lead's marker lines and files each part in the
//! place of the message it answers. ref: docs/design/chat-places.md

use super::chat::quoted_message;
use super::chat_host::{
    asks_owner, says_nothing, Author, ChatEntry, ChatEvent, Quote, Thread, LINK_REF, MAIN_REF,
    QUOTE_REF, TASK_REF,
};
use super::view::clip;

/// How much of a quoted entry the turn text shows.
const OPENING_CHARS: usize = 300;

/// A place as the turn text says it.
pub fn place_words(thread: Option<Thread>) -> String {
    match thread {
        Some(thread) => format!("in thread {thread}"),
        None => "in the main chat".into(),
    }
}

/// How the turn text names an owner message: `message 7302, in thread reply-617, replying to
/// reply 7301 in thread reply-617: "…"`. `log` holds the quoted entry.
pub fn named(entry: &ChatEntry, log: &[ChatEntry]) -> String {
    let id = entry.id().unwrap_or_default();
    let mut out = format!("message {id}, {}", place_words(entry.thread()));
    let opening = |text: &str| {
        clip(
            &text.split_whitespace().collect::<Vec<_>>().join(" "),
            OPENING_CHARS,
        )
    };
    match entry.quote() {
        Some(Quote::Entry(of)) => match log.iter().find(|entry| entry.id() == Some(*of)) {
            Some(quoted) => {
                let kind = match quoted.event {
                    ChatEvent::Reply { .. } => "reply",
                    _ => "message",
                };
                out.push_str(&format!(
                    ", replying to {kind} {of} {}: \"{}\"",
                    place_words(quoted.thread()),
                    opening(quoted.text().unwrap_or_default())
                ));
            }
            None => out.push_str(&format!(", replying to message {of}")),
        },
        // ^ A quote of a log from before looks.
        Some(Quote::Check { check }) => out.push_str(&format!(", replying to To check {check}")),
        Some(Quote::Task { line, .. }) => out.push_str(&format!(", answering {line}")),
        None => {}
    }
    out
}

/// A run of the words under one group of marker lines.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Segment {
    /// The message ids its markers name, in order.
    pub ids: Vec<u64>,
    /// The task of its `> task <n>` marker.
    pub task: Option<u32>,
    /// Its `> main` marker: the words are in the main chat.
    pub main: bool,
    /// The thread of its `> link` line.
    pub about: Option<Thread>,
    pub text: String,
}

impl Segment {
    fn marked(&self) -> bool {
        !self.ids.is_empty() || self.task.is_some() || self.main
    }
}

enum Marker {
    Message(u64),
    Task(u32),
    Main,
    Link(Linked),
}

/// What a `> link` line names.
enum Linked {
    Task(u32),
    Message(u64),
}

/// What a note says of a dropped link line.
const LINK_DROPPED: &str =
    "link line dropped: it goes under the main-chat answer and names a message inside the thread";

/// A line that is only a marker, from the first column.
fn marker(line: &str) -> Option<Marker> {
    let line = line.trim_end();
    if let Some(id) = line.strip_prefix(QUOTE_REF) {
        return id.parse().ok().map(Marker::Message);
    }
    if let Some(of) = line.strip_prefix(LINK_REF) {
        let linked = match of.split_once(' ')? {
            ("task", task) => Linked::Task(task.parse().ok()?),
            ("message", id) => Linked::Message(id.parse().ok()?),
            _ => return None,
        };
        return Some(Marker::Link(linked));
    }
    if line == MAIN_REF {
        return Some(Marker::Main);
    }
    line.strip_prefix(TASK_REF)?.parse().ok().map(Marker::Task)
}

/// The ids the marker lines of `words` name: what `compose_reply`'s log must hold.
pub fn marked(words: &str) -> Vec<u64> {
    let ids = words.lines().filter_map(|line| match marker(line) {
        Some(Marker::Message(id) | Marker::Link(Linked::Message(id))) => Some(id),
        _ => None,
    });
    ids.collect()
}

/// `words` cut at their marker lines (outside code fences), which are dropped. Words before the
/// first marker join the first segment; markers with no words between them share the next
/// words. A message marker `answerable` refuses is dropped and noted, and so is a link to a
/// message `thread_at` does not find: no message, or one that roots no thread. A link line opens
/// no segment: it is of the words around it.
fn segments(
    words: &str,
    answerable: impl Fn(u64) -> bool,
    thread_at: impl Fn(u64) -> Option<Option<Thread>>,
    topic_of: impl Fn(u32) -> Option<Thread>,
) -> (Vec<Segment>, Vec<String>) {
    let mut found: Vec<Segment> = Vec::new();
    let mut notes = Vec::new();
    let mut open = Segment::default();
    let mut lines: Vec<&str> = Vec::new();
    let mut fenced = false;
    for line in words.split('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let Some(marker) = (!fenced).then(|| marker(line)).flatten() else {
            lines.push(line);
            continue;
        };
        if let Marker::Link(linked) = marker {
            match linked {
                Linked::Task(task) => match topic_of(task) {
                    Some(thread) => open.about = Some(thread),
                    None => {
                        notes.push(format!("task {task} is in no thread to link: line dropped"))
                    }
                },
                Linked::Message(id) => match thread_at(id) {
                    Some(Some(thread)) => open.about = Some(thread),
                    Some(None) => {
                        notes.push(format!("message {id} roots no thread: {LINK_DROPPED}"))
                    }
                    None => notes.push(format!("no message {id} to link: line dropped")),
                },
            }
            continue;
        }
        if let Marker::Message(id) = marker {
            if !answerable(id) {
                notes.push(format!(
                    "no owner or chat message {id} to answer: line dropped"
                ));
                continue;
            }
        }
        let text = lines.join("\n").trim().to_string();
        if open.marked() && !text.is_empty() {
            found.push(Segment {
                text,
                ..std::mem::take(&mut open)
            });
            lines.clear();
        }
        match marker {
            Marker::Message(id) => open.ids.push(id),
            Marker::Task(task) => (open.task, open.main) = (Some(task), false),
            Marker::Main => (open.task, open.main) = (None, true),
            Marker::Link(_) => {}
        }
    }
    open.text = lines.join("\n").trim().to_string();
    match found.last_mut() {
        // ^ Markers with no words after them share the part before, which keeps its place: the
        // last of a segment's ids decides it, so theirs go ahead.
        Some(last) if open.text.is_empty() => {
            if last.task.is_none() && !last.main {
                last.ids.splice(0..0, open.ids);
            }
            last.about = open.about.or(last.about);
        }
        Some(last) if !open.marked() => {
            last.about = open.about.or(last.about);
            last.text = format!("{}\n\n{}", last.text, open.text);
        }
        _ => found.push(open),
    }
    (found, notes)
}

struct Said<'a> {
    from: &'a Author,
    thread: Option<Thread>,
    /// The one task all lines of an events message name.
    task: Option<u32>,
}

fn said(log: &[ChatEntry], id: u64) -> Option<Said<'_>> {
    log.iter().find_map(|entry| match &entry.event {
        ChatEvent::Message {
            id: of,
            from,
            short,
            thread,
            ..
        } if *of == id => {
            let task = short.first().and_then(|line| line.task);
            Some(Said {
                from,
                thread: *thread,
                task: task.filter(|_| short.iter().all(|line| line.task == task)),
            })
        }
        _ => None,
    })
}

/// The reply entries of `words`, the answer to the turn's messages `to`: one per segment, each
/// in the place of the message it answers, then a pointer in every place that holds an owner or
/// chat message no segment is in. `log` holds `to` and every message the markers name. A `> task`
/// part is in the task's topic (`topic_of`; a task not filed yet is in the main chat, where the
/// reply roots its topic). The caller sets `usage` on the last entry and what else is the turn's.
/// Returns the entries and what to note about dropped lines.
pub fn compose_reply(
    words: &str,
    to: &[u64],
    log: &[ChatEntry],
    topic_of: impl Fn(u32) -> Option<Thread>,
    next_id: impl FnMut() -> u64,
) -> (Vec<ChatEvent>, Vec<String>) {
    let answerable = |id| {
        said(log, id).is_some_and(|said| matches!(said.from, Author::Owner | Author::Peer { .. }))
    };
    // ^ None: no such message. Else the thread it is in, or the one it roots when something is
    // in it; none when it roots no thread.
    let thread_at = |id| {
        let entry = log.iter().find(|entry| entry.id() == Some(id))?;
        let root = match entry.event {
            ChatEvent::Message { .. } => Thread::Message(id),
            ChatEvent::Reply { .. } => Thread::Reply(id),
            _ => return None,
        };
        Some(
            entry
                .thread()
                .or_else(|| log.iter().any(|e| e.thread() == Some(root)).then_some(root)),
        )
    };
    let (segments, mut notes) = segments(words, answerable, thread_at, &topic_of);
    let swallowing = segments
        .iter()
        .any(|segment| segment.ids.is_empty() && segment.task.is_some());
    let linked: Vec<bool> = segments.iter().map(|s| s.about.is_some()).collect();
    let entries = assemble(segments, to, log, false, topic_of, next_id);
    // ^ A link kept on no entry was said from a thread: only a main-chat answer points into one.
    for (entry, linked) in entries.iter().zip(linked) {
        if let ChatEvent::Reply { about: None, .. } = entry {
            if linked {
                notes.push(format!("a link said from a thread: {LINK_DROPPED}"));
            }
        }
    }
    // ^ A `> task` part with no message of its own filed the turn's words in the task: the
    // messages left with a pointer are answered by no words of theirs.
    for entry in entries.iter().filter(|_| swallowing) {
        if let ChatEvent::Reply {
            answers,
            see: Some(_),
            ..
        } = entry
        {
            let ids: Vec<String> = answers.iter().map(u64::to_string).collect();
            notes.push(format!(
                "message {} got only a pointer: your words under `> task` are filed in that task. Put the words to a message under its own `> message <id>`, or under `> main` for the main chat",
                ids.join(", ")
            ));
        }
    }
    (entries, notes)
}

/// `compose_reply` of segments already cut (the migration cuts old replies its own way).
/// `keep_marked`: a segment with marker lines quotes its message whatever follows it (an old
/// log's marker was an explicit quote).
pub(super) fn assemble(
    segments: Vec<Segment>,
    to: &[u64],
    log: &[ChatEntry],
    keep_marked: bool,
    topic_of: impl Fn(u32) -> Option<Thread>,
    mut next_id: impl FnMut() -> u64,
) -> Vec<ChatEvent> {
    let owner = |id: &u64| said(log, *id).is_some_and(|said| *said.from == Author::Owner);
    // ^ A turn with no owner or chat message: the one task all its events name.
    let events_task = || {
        let tasks: Vec<Option<u32>> = to
            .iter()
            .map(|id| match said(log, *id) {
                Some(said) if *said.from == Author::Events => said.task,
                _ => None,
            })
            .collect();
        let first = tasks.first().copied().flatten();
        first.filter(|_| tasks.iter().all(|task| *task == first))
    };
    let newest = to.iter().copied().filter(owner).max();
    let mut places: Vec<Option<Thread>> = Vec::new();
    let mut answers: Vec<Vec<u64>> = Vec::new();
    for segment in &segments {
        let place = match (segment.ids.last(), segment.task, segment.main, newest) {
            (Some(id), ..) => said(log, *id).and_then(|said| said.thread),
            (None, Some(task), ..) => topic_of(task),
            (None, None, true, _) => None,
            (None, None, false, Some(id)) => said(log, id).and_then(|said| said.thread),
            (None, None, false, None) => events_task().and_then(&topic_of),
        };
        let mut here: Vec<u64> = Vec::new();
        for &id in &segment.ids {
            if said(log, id).is_some_and(|said| said.thread == place) && !here.contains(&id) {
                here.push(id);
            }
        }
        places.push(place);
        answers.push(here);
    }
    // ^ The turn's ids, and a marker's own, that no segment in their place holds.
    let marked = segments.iter().flat_map(|segment| segment.ids.iter());
    let mut rest: Vec<u64> = Vec::new();
    for &id in to.iter().chain(marked) {
        if !answers.iter().any(|here| here.contains(&id)) && !rest.contains(&id) {
            rest.push(id);
        }
    }
    let mut pointers: Vec<(Option<Thread>, Vec<u64>)> = Vec::new();
    for id in rest {
        let at = match said(log, id) {
            Some(said) if matches!(said.from, Author::Owner | Author::Peer { .. }) => {
                match places.iter().position(|place| *place == said.thread) {
                    Some(at) => at,
                    None => {
                        match pointers.iter_mut().find(|(place, _)| *place == said.thread) {
                            Some((_, ids)) => ids.push(id),
                            None => pointers.push((said.thread, vec![id])),
                        }
                        continue;
                    }
                }
            }
            Some(said) if *said.from == Author::Events => said
                .task
                .and_then(|task| {
                    let topic = topic_of(task)?;
                    places.iter().position(|place| *place == Some(topic))
                })
                .unwrap_or(0),
            _ => 0,
        };
        answers[at].push(id);
    }
    let ids: Vec<u64> = segments.iter().map(|_| next_id()).collect();
    let mut entries: Vec<ChatEvent> = Vec::new();
    for ((segment, id), (place, answers)) in segments
        .into_iter()
        .zip(&ids)
        .zip(places.into_iter().zip(answers))
    {
        let kept = segment.ids.iter().find(|id| answers.contains(id)).copied();
        let quote = kept
            .filter(|_| keep_marked)
            .or_else(|| quoted_message(log, &answers, place));
        let quiet = says_nothing(&segment.text);
        entries.push(ChatEvent::Reply {
            id: *id,
            answers,
            asks: !quiet && asks_owner(&segment.text),
            quiet,
            text: segment.text,
            usage: None,
            provisional: None,
            level: None,
            post: false,
            quote: quote.map(Quote::Entry),
            thread: place,
            see: None,
            // ^ A link points from a main-chat answer into a thread, from no other place.
            about: segment.about.filter(|_| place.is_none()),
        });
    }
    for (place, answers) in pointers {
        entries.push(ChatEvent::Reply {
            id: next_id(),
            answers,
            text: String::new(),
            usage: None,
            quiet: false,
            asks: false,
            provisional: None,
            level: None,
            post: false,
            quote: None,
            thread: place,
            see: ids.first().copied(),
            about: None,
        });
    }
    entries
}
