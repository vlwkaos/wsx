//! The built-in index: what can be searched and how it scores. One digest per project keeps the
//! words of its chats and tasks, caught up on read; the lead's notes are read as they are.
//! ref: docs/tasks.md "Search", docs/memory.md "Search"

use super::manage::{self, clip_to, VIEWS};
use super::store::{append_lines, remove_if_exists};
use crate::task::chat_host::{says_nothing, split_quote, Author, ChatEntry, ChatEvent};
use crate::task::store::{
    self, contains_bytes, ChatDir, TaskDir, FIRST_READ_BYTES, LOG_FILE, RECORD_FILE, RESULT_FILE,
};
use crate::task::{chats, history, view};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const DIGEST_FILE: &str = "search.jsonl";
const LOCK_FILE: &str = "search.lock";
/// What the digest keeps of a text; the logs keep the rest.
const MAX_TEXT_BYTES: usize = 4096;
const MAX_HISTORY_BYTES: usize = 1024;
const MAX_NOTES_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DIGEST_BYTES: u64 = 1 << 30;
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Message,
    Reply,
    /// A task's title and prompt.
    Task,
    Result,
    /// A line of a task's story (`history::line`).
    History,
    /// A line of `notes/decisions.md`; read from the file, never kept.
    Decision,
    /// A line of `notes/context.md`.
    Memo,
    /// The newest id a catch-up scanned, so the next one stops there.
    #[default]
    Mark,
}

impl Kind {
    /// What a search can return.
    pub const ALL: [Kind; 7] = [
        Self::Message,
        Self::Reply,
        Self::Task,
        Self::Result,
        Self::History,
        Self::Decision,
        Self::Memo,
    ];

    pub fn as_str(self) -> &'static str {
        const NAMES: [&str; 8] = [
            "message", "reply", "task", "result", "history", "decision", "memo", "mark",
        ];
        NAMES[self as usize]
    }
}

/// One line of the digest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Doc {
    pub kind: Kind,
    /// Empty is the lead's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// A `History` line: where it ends in the task's log, where the next catch-up starts.
    #[serde(default, skip_serializing_if = "crate::task::chat_host::is_zero")]
    pub end: u64,
}

/// A project to search.
#[derive(Debug, Clone)]
pub struct Target {
    pub name: String,
    pub project_id: String,
}

impl Target {
    pub(super) fn of((project_id, name): (&str, &str)) -> Self {
        Self {
            name: name.into(),
            project_id: project_id.into(),
        }
    }
}

/// The distinct lowercase words of a query.
pub(super) fn terms(words: &str) -> Result<Vec<String>> {
    let words = words.to_lowercase();
    let mut terms: Vec<String> = Vec::new();
    each_token(&words, |token| {
        if !terms.iter().any(|t| t == token) {
            terms.push(token.to_string())
        }
    });
    if terms.is_empty() {
        bail!("search needs some words");
    }
    Ok(terms)
}

pub(super) fn tokens(text: &str) -> HashSet<String> {
    let mut tokens = HashSet::new();
    each_token(&text.to_lowercase(), |token| {
        tokens.insert(token.to_string());
    });
    tokens
}

/// The BM25 `(score, position)` of every text with a term, unsorted, and the most a text could
/// score for these terms in this corpus.
pub(super) fn rank<'a>(
    texts: impl Iterator<Item = &'a str>,
    terms: &[String],
) -> (Vec<(f64, usize)>, f64) {
    let index: HashMap<&str, usize> = terms.iter().map(String::as_str).zip(0..).collect();
    let (mut seen, mut df) = (Vec::new(), vec![0u32; terms.len()]);
    let (mut total, mut all) = (0usize, 0usize);
    for (at, text) in texts.enumerate() {
        all += 1;
        let mut counts = vec![0u32; terms.len()];
        let mut length = 0usize;
        each_token(&text.to_lowercase(), |token| {
            length += 1;
            if let Some(&term) = index.get(token) {
                counts[term] += 1;
            }
        });
        total += length;
        if counts.iter().any(|count| *count > 0) {
            for (df, count) in df.iter_mut().zip(&counts) {
                *df += u32::from(*count > 0);
            }
            seen.push((at, length, counts));
        }
    }
    let count = all as f64;
    let average = (total as f64 / count.max(1.0)).max(1.0);
    let idf = |df: u32| (1.0 + (count - f64::from(df) + 0.5) / (f64::from(df) + 0.5)).ln();
    let scored = seen.iter().map(|(at, length, counts)| {
        let norm = BM25_K1 * (1.0 - BM25_B + BM25_B * *length as f64 / average);
        let found = counts.iter().zip(&df).filter(|(tf, _)| **tf > 0);
        let score = found.map(|(tf, df)| {
            let tf = f64::from(*tf);
            idf(*df) * tf * (BM25_K1 + 1.0) / (tf + norm)
        });
        (score.sum(), *at)
    });
    let bound = df.iter().map(|df| idf(*df) * (BM25_K1 + 1.0)).sum();
    (scored.collect(), bound)
}

/// `rank`'s scores over its bound, so in 0..1 whatever else is stored.
pub(super) fn unit((mut scored, bound): (Vec<(f64, usize)>, f64)) -> Vec<(f64, usize)> {
    for (score, _) in &mut scored {
        *score = (*score / bound).clamp(0.0, 1.0);
    }
    scored
}

/// The file a doc was read from; empty when its folder is gone.
pub(super) fn source_path(project_id: &str, doc: &Doc) -> String {
    let path = match (doc.kind, doc.task) {
        (Kind::Message | Kind::Reply, _) => ChatDir::existing(&doc.chat)
            .ok()
            .flatten()
            .map(|dir| dir.path.join(LOG_FILE)),
        (Kind::Decision | Kind::Memo, _) => ChatDir::main(project_id).ok().flatten().map(|dir| {
            let view = VIEWS[usize::from(doc.kind == Kind::Memo)];
            dir.path.join("notes").join(view)
        }),
        (kind, Some(task)) => TaskDir::open(project_id, task).ok().map(|dir| {
            dir.file(match kind {
                Kind::Task => RECORD_FILE,
                Kind::Result => RESULT_FILE,
                _ => LOG_FILE,
            })
        }),
        _ => None,
    };
    path.map_or_else(String::new, |p| p.display().to_string())
}

pub(super) fn outcome(target: &Target, task: u32) -> Option<String> {
    let dir = TaskDir::open(&target.project_id, task).ok()?;
    Some(history::outcome(&dir, &dir.read_record().ok()?))
}

/// A run of letters and digits is one word. Han, Kana and Hangul have no spaces and carry
/// particles, so a run of them gives each pair of neighbours (a lone character itself).
fn each_token<'a>(text: &'a str, mut f: impl FnMut(&'a str)) {
    let mut word: Option<usize> = None;
    // ^ The current CJK run: whether it is one character yet, and where its last one starts.
    let mut run: Option<(bool, usize)> = None;
    for (at, c) in text.char_indices() {
        let cjk = is_cjk(c);
        if cjk || !c.is_alphanumeric() {
            if let Some(start) = word.take() {
                f(&text[start..at]);
            }
        }
        if cjk {
            run = Some(match run {
                None => (true, at),
                Some((_, last)) => {
                    f(&text[last..at + c.len_utf8()]);
                    (false, at)
                }
            });
        } else {
            if let Some((true, start)) = run.take() {
                f(&text[start..at]);
            }
            if c.is_alphanumeric() {
                word.get_or_insert(at);
            }
        }
    }
    if let Some((true, start)) = run {
        f(&text[start..]);
    }
    if let Some(start) = word {
        f(&text[start..]);
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x3040..=0x30FF | 0x3130..=0x318F | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
}

/// Every doc of the project. `reindex` drops the digest first. `records_apart` leaves out a notes
/// file that is a view of the records, as the caller ranks those itself.
pub(super) fn gather(target: &Target, reindex: bool, records_apart: bool) -> Result<Vec<Doc>> {
    let id = &target.project_id;
    let dir = store::project_dir(id)?;
    if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        return Ok(Vec::new());
    }
    // ^ One catch-up at a time per project.
    let _lock = store::open_locked(
        &dir.join(LOCK_FILE),
        OpenOptions::new().write(true).create(true),
    )?;
    let path = dir.join(DIGEST_FILE);
    if reindex {
        remove_if_exists(&path).with_context(|| format!("cannot remove {}", path.display()))?;
    }
    let mut docs = load(&path)?;
    let mut fresh = Vec::new();
    catch_up_chats(id, &docs, &mut fresh)?;
    catch_up_tasks(id, &docs, &mut fresh)?;
    if !fresh.is_empty() {
        append_lines(&path, &fresh)
            .with_context(|| format!("cannot append to {}", path.display()))?;
        docs.extend(fresh);
        supersede(&mut docs);
    }
    docs.retain(|doc| doc.kind != Kind::Mark);
    docs.extend(notes(id, records_apart));
    Ok(docs)
}

fn load(path: &Path) -> Result<Vec<Doc>> {
    let bytes = store::read_bounded_if_exists(path, MAX_DIGEST_BYTES).context(
        "cannot read the search digest (too large? `wsx chat search --reindex` builds it again)",
    )?;
    let mut docs: Vec<Doc> = bytes
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    supersede(&mut docs);
    Ok(docs)
}

/// A task's newest title and result replace the older ones.
fn supersede(docs: &mut Vec<Doc>) {
    let mut seen = HashSet::new();
    docs.reverse();
    docs.retain(|doc| match (doc.kind, doc.task) {
        (Kind::Task | Kind::Result, Some(task)) => seen.insert((doc.kind, task)),
        _ => true,
    });
    docs.reverse();
}

/// What each chat's log holds past the newest id the digest has.
fn catch_up_chats(project_id: &str, docs: &[Doc], fresh: &mut Vec<Doc>) -> Result<()> {
    // ^ A private chat is no doc: every agent reads the index (docs/tasks.md "Private chats").
    let open = chats::all(project_id)
        .into_iter()
        .filter(|dir| !chats::is_private(dir));
    for dir in open {
        let ids = docs.iter().filter(|doc| doc.chat == dir.chat);
        let seen = ids.filter_map(|doc| doc.id).max();
        let log = dir.read_back_where(
            FIRST_READ_BYTES,
            |line| {
                contains_bytes(line, br#""kind":"message""#)
                    || contains_bytes(line, br#""kind":"reply""#)
            },
            |log| {
                seen.is_some()
                    && log
                        .iter()
                        .any(|e| e.id().is_some_and(|id| Some(id) <= seen))
            },
        )?;
        let mut top = seen;
        for entry in log.iter().filter(|e| e.id() > seen) {
            top = top.max(entry.id());
            fresh.extend(chat_doc(entry, &dir.chat));
        }
        let kept = fresh
            .last()
            .is_some_and(|d| d.chat == dir.chat && d.id == top);
        if top != seen && !kept {
            fresh.push(Doc {
                chat: dir.chat.clone(),
                id: top,
                ..Doc::default()
            });
        }
    }
    Ok(())
}

/// What was said: wsx's events, recaps and quiet replies are not conversation.
fn chat_doc(entry: &ChatEntry, chat: &str) -> Option<Doc> {
    let (kind, id, by, text, check) = match &entry.event {
        ChatEvent::Message {
            id,
            from,
            text,
            check,
            ..
        } => {
            let by = match from {
                Author::Owner => "owner".to_string(),
                Author::Peer { from, .. } => from.label(false),
                Author::Events | Author::Recap => return None,
            };
            (Kind::Message, *id, by, text, check.as_deref())
        }
        ChatEvent::Reply {
            id,
            text,
            quiet: false,
            ..
        } if !says_nothing(text) => {
            let by = if chat.is_empty() { "manager" } else { chat };
            (Kind::Reply, *id, by.to_string(), text, None)
        }
        _ => return None,
    };
    // ^ A quoted line is another message's. The item a reply answers is part of what it says.
    let body = split_quote(text).1.trim();
    if body.is_empty() {
        return None;
    }
    let text = check.map_or_else(|| body.to_string(), |item| format!("{body} ({item})"));
    Some(Doc {
        kind,
        chat: chat.to_string(),
        id: Some(id),
        at: entry.unix_ms,
        by,
        text: clip_to(&text, MAX_TEXT_BYTES),
        ..Doc::default()
    })
}

/// Each task's title once, its story as the log grows, and its result when the file is newer.
fn catch_up_tasks(project_id: &str, docs: &[Doc], fresh: &mut Vec<Doc>) -> Result<()> {
    // ^ The last of each kind and task: for `History`, the one that ends furthest in the log.
    let kept: HashMap<(Kind, u32), &Doc> = docs
        .iter()
        .filter_map(|doc| Some(((doc.kind, doc.task?), doc)))
        .collect();
    for task in store::task_numbers(project_id)? {
        let Ok(dir) = TaskDir::open(project_id, task) else {
            continue;
        };
        let from = kept.get(&(Kind::History, task)).map_or(0, |doc| doc.end);
        catch_up_history(&dir, task, from, fresh);
        let own = |kind, at, text| Doc {
            kind,
            task: Some(task),
            at,
            by: "task".into(),
            text,
            ..Doc::default()
        };
        if !kept.contains_key(&(Kind::Task, task)) {
            if let Ok(record) = dir.read_record() {
                let title = view::title(&dir, &record).unwrap_or_default();
                let prompt = dir.prompt().ok().flatten().unwrap_or_default();
                let text = clip_to(&format!("{title}\n{prompt}"), MAX_TEXT_BYTES);
                fresh.push(own(Kind::Task, record.created_unix_ms, text));
            }
        }
        let Ok(meta) = std::fs::metadata(dir.file(RESULT_FILE)) else {
            continue;
        };
        let at = (meta.mtime() as u64) * 1000 + (meta.mtime_nsec() as u64) / 1_000_000;
        let old = kept.get(&(Kind::Result, task));
        if old.is_some_and(|old| old.at >= at) {
            continue;
        }
        let result = view::read_result(&dir);
        let text = result.map(|value| result_text(&value)).unwrap_or_default();
        if !text.is_empty() && old.is_none_or(|old| old.text != text) {
            fresh.push(own(Kind::Result, at, text));
        }
    }
    Ok(())
}

fn catch_up_history(dir: &TaskDir, task: u32, from: u64, fresh: &mut Vec<Doc>) {
    const KINDS: [&[u8]; 9] = [
        br#""kind":"created""#,
        br#""kind":"message""#,
        br#""kind":"result""#,
        br#""kind":"revision""#,
        br#""kind":"checks""#,
        br#""kind":"landed""#,
        br#""kind":"closed""#,
        br#""kind":"stopped""#,
        br#""kind":"land_stopped""#,
    ];
    let Ok(entries) = dir.read_log_since(from, |line| {
        // ^ The kind is in the first bytes, so a long progress line is not scanned.
        let head = &line[..line.len().min(64)];
        KINDS.iter().any(|kind| contains_bytes(head, kind))
    }) else {
        return;
    };
    fresh.extend(entries.into_iter().filter_map(|(end, entry)| {
        // ^ The prompt is in the task's own doc.
        let (label, text) = history::line(&entry.event).filter(|(label, _)| *label != "prompt")?;
        Some(Doc {
            kind: Kind::History,
            task: Some(task),
            at: entry.unix_ms,
            by: label.into(),
            text: clip_to(&text, MAX_HISTORY_BYTES),
            end,
            ..Doc::default()
        })
    }));
}

/// The summary, memo, decisions and open points of a `result.json`.
fn result_text(value: &Value) -> String {
    let result = value.get("result").unwrap_or(value);
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |key| result[key].as_array().into_iter().flatten();
    let mut lines = vec![text(&result["summary"]), text(&result["memo"])];
    lines.extend(list("decisions").map(|d| {
        let (choice, reason) = (text(&d["choice"]), text(&d["reason"]));
        format!("{choice}: {reason}")
    }));
    lines.extend(list("left_open").map(text));
    lines.retain(|line| !matches!(line.trim(), "" | ":"));
    clip_to(&lines.join("\n"), MAX_TEXT_BYTES)
}

/// The bullets of the notes as they are now, so a line the lead fixed is not found as it was.
fn notes(project_id: &str, records_apart: bool) -> Vec<Doc> {
    let Ok(Some(dir)) = ChatDir::main(project_id) else {
        return Vec::new();
    };
    let views = match records_apart {
        true => manage::rendered_names(project_id),
        false => Vec::new(),
    };
    let mut docs = Vec::new();
    for (name, kind) in VIEWS.into_iter().zip([Kind::Decision, Kind::Memo]) {
        if views.iter().any(|view| view == name) {
            continue;
        }
        let path = dir.path.join("notes").join(name);
        let Ok(Some(bytes)) = store::read_bounded_if_exists(&path, MAX_NOTES_BYTES) else {
            continue;
        };
        let modified = std::fs::metadata(&path).map_or(0, |meta| meta.mtime() as u64 * 1000);
        let text = String::from_utf8_lossy(&bytes);
        let bullets = text.lines().filter_map(|line| line.strip_prefix("- "));
        for text in bullets.map(str::trim).filter(|t| !t.is_empty()) {
            let task = text.strip_prefix('#').and_then(|rest| rest.split_once(':'));
            docs.push(Doc {
                kind,
                task: task.and_then(|(n, _)| n.parse().ok()),
                at: text.split(' ').next().and_then(day_ms).unwrap_or(modified),
                by: "notes".into(),
                text: clip_to(text, MAX_TEXT_BYTES),
                ..Doc::default()
            });
        }
    }
    docs
}

/// `YYYY-MM-DD` as the unix ms of that day's start (UTC).
fn day_ms(date: &str) -> Option<u64> {
    let mut parts = date.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // ^ Days from the civil date (Howard Hinnant's algorithm).
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_year = year - era * 400;
    let of_day = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_era = of_year * 365 + of_year / 4 - of_year / 100 + of_day;
    u64::try_from((era * 146_097 + of_era - 719_468) * 86_400_000).ok()
}
