//! The write path (records first, then the notes views), the close records of a new one, drift,
//! and the sweep that deletes what is past. ref: docs/memory.md "Notes", "Deletion"

use super::backend::{best, record_hit, searchable, Hit};
use super::index;
use super::record::{sha, squeeze, Kind, Record, Status};
use super::store::{ensure, usage, Error, NewRecord, Patch, Store};
use crate::fs_util::private_dir;
use crate::task::chat::{read_chat, Window};
use crate::task::chat_host::{Author, ChatEvent};
use crate::task::chats;
use crate::task::store::{project_dir, read_bounded_if_exists, write_note, ChatDir, TaskDir};
use crate::task::text::day_of;
use crate::task::view::{clip, meet};
use crate::task::{Actor, LogEvent, TaskRecord, TaskState};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const VIEWS: [&str; 2] = ["decisions.md", "context.md"];
/// The last release that imports the old notes files.
const IMPORTING_RELEASE: &str = "v0.43.0";
const DRIFT_SUFFIX: &str = ".drift";
/// The hash of each view as rendered, in the store's folder.
const HASHES_FILE: &str = "views.json";
const MAX_VIEW_BYTES: u64 = 4 << 20;
const SIMILAR_KEEP: usize = 5;
/// Measured (docs/memory.md "Notes").
const SIMILAR_MIN: f64 = 0.09;
const MEMO_LINE_CHARS: usize = 240;
const MAX_TREE_BYTES: usize = 32 << 20;
const GIT_TIMEOUT: Duration = Duration::from_secs(10);

/// A view changed by hand: lines the records do not hold, and lines it lacks.
#[derive(Debug, Clone, Serialize)]
pub struct Drift {
    pub view: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl Drift {
    pub fn notice(&self, saved: bool) -> String {
        let (view, added, removed) = (&self.view, self.added.len(), self.removed.len());
        let then = match saved {
            true => format!(
                "; the edited file is kept as {view}{DRIFT_SUFFIX} and the view is written again from the records"
            ),
            false => "; the next write rewrites it from the records".into(),
        };
        format!("{view} was edited by hand ({added} line(s) the records do not hold, {removed} missing){then}")
    }
}

pub struct Added {
    pub record: Record,
    /// False for a duplicate.
    pub written: bool,
    pub similar: Vec<Hit>,
    pub drift: Vec<Drift>,
}

fn digest(text: &str) -> String {
    sha(text)[..16].to_string()
}

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

pub(super) fn decided(r: &Record) -> u64 {
    r.decided.unwrap_or(r.updated)
}

/// The active records that `keep` picks, oldest decision first.
pub(super) fn by_age(records: &[Record], keep: impl Fn(&Record) -> bool) -> Vec<&Record> {
    let active = records.iter().filter(|r| r.status == Status::Active);
    let mut found: Vec<&Record> = active.filter(|r| keep(r)).collect();
    found.sort_by(|a, b| decided(a).cmp(&decided(b)).then(a.slug.cmp(&b.slug)));
    found
}

/// A rule as `decisions.md` shows it, without the bullet.
fn rule_line(r: &Record) -> String {
    let words = one_line(r.words.as_deref().unwrap_or(&r.text));
    match r.extra.contains_key("undated") {
        true => words,
        false => format!("{} {words}", day_of(decided(r))),
    }
}

/// What the owner decided since `since_ms`, which a goal chat's hand-back names.
pub fn rules_since(store: &Store, since_ms: u64) -> Result<Vec<String>, Error> {
    let records = store.records()?;
    let rules = by_age(&records, |r| r.kind == Kind::Rule && decided(r) >= since_ms);
    Ok(rules.into_iter().map(rule_line).collect())
}

/// The two views as `(file, text)`.
fn views(records: &[Record]) -> [(&'static str, String); 2] {
    let rules = by_age(records, |r| r.kind == Kind::Rule).into_iter();
    let rules = rules.map(|r| format!("- {}\n", rule_line(r))).collect();
    let section = by_age(records, |r| {
        r.kind == Kind::Fact && r.slug.starts_with("section-")
    });
    let section = section.into_iter().map(|r| format!("{}\n", r.text));
    let memos = by_age(records, |r| r.kind != Kind::Rule).into_iter();
    let memos = memos.filter_map(|r| {
        // ^ `memo-<task>-<hash>`.
        let task: u32 = r
            .slug
            .strip_prefix("memo-")?
            .split('-')
            .next()?
            .parse()
            .ok()?;
        Some(format!("- #{task}: {}\n", one_line(&r.text)))
    });
    [
        (VIEWS[0], rules),
        (VIEWS[1], section.chain(memos).collect()),
    ]
}

fn hashes_in(dir: &Path) -> HashMap<String, String> {
    read_bounded_if_exists(&dir.join(HASHES_FILE), 1 << 16)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// A view as it is and as it should be, with the edit someone else made since the last render.
struct Seen {
    name: &'static str,
    wanted: String,
    now: Option<String>,
    drift: Option<Drift>,
}

fn inspect(store: &Store, notes: &Path, records: &[Record]) -> [Seen; 2] {
    let hashes = hashes_in(store.dir());
    views(records).map(|(name, wanted)| {
        // ^ A link, or a file too large or unreadable, is none: the next render replaces it.
        let now = read_bounded_if_exists(&notes.join(name), MAX_VIEW_BYTES);
        let now = now.ok().flatten();
        let now = now.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        // ^ A file no render hashed is old notes, not an edit (`refuse_unimported`).
        let edited = now.as_deref().filter(|now| {
            let known = hashes.get(name);
            !now.trim().is_empty() && known.is_some_and(|known| sha(now) != *known)
        });
        let drift = edited.and_then(|now| {
            let lines = |text: &str| {
                let trimmed = text.lines().map(str::trim).filter(|l| !l.is_empty());
                trimmed.map(str::to_string).collect::<Vec<_>>()
            };
            let (have, want) = (lines(now), lines(&wanted));
            let only = |a: &[String], b: &[String]| {
                let missing = a.iter().filter(|l| !b.contains(l));
                missing.cloned().collect::<Vec<_>>()
            };
            let (added, removed) = (only(&have, &want), only(&want, &have));
            (!added.is_empty() || !removed.is_empty()).then(|| Drift {
                view: name.into(),
                added,
                removed,
            })
        });
        Seen {
            name,
            wanted,
            now,
            drift,
        }
    })
}

/// The notes files that are views: the index ranks their records instead.
pub(super) fn rendered_names(project_id: &str) -> Vec<String> {
    project_dir(project_id)
        .map(|dir| hashes_in(&dir.join("memory")).into_keys().collect())
        .unwrap_or_default()
}

/// The hand edits since the last render; writes nothing.
pub fn drift(store: &Store) -> Result<Vec<Drift>, Error> {
    let Some(notes) = store.notes_dir() else {
        return Ok(Vec::new());
    };
    let seen = inspect(store, &notes, &store.records()?);
    Ok(seen.into_iter().filter_map(|seen| seen.drift).collect())
}

/// A view file that no render has hashed holds old notes.
fn unimported(store: &Store, notes: &Path) -> bool {
    let hashes = hashes_in(store.dir());
    VIEWS.iter().any(|name| {
        // ^ A link is no old file: the notes never read one.
        let file = fs::symlink_metadata(notes.join(name)).is_ok_and(|m| m.is_file());
        file && !hashes.contains_key(*name)
    })
}

/// The first render would write the records over old notes.
fn refuse_unimported(store: &Store) -> Result<(), Error> {
    match store.notes_dir() {
        Some(notes) if unimported(store, &notes) => Err(Error::Store(format!(
            "{} holds notes from before the memory store: run `wsx memory import` with wsx {IMPORTING_RELEASE} once",
            notes.display()
        ))),
        _ => Ok(()),
    }
}

/// Write the views under the store's lock, keeping a hand-edited one as `<view>.drift`.
fn render(store: &Store) -> Result<Vec<Drift>, Error> {
    let Some(notes) = store.notes_dir().filter(|notes| !unimported(store, notes)) else {
        return Ok(Vec::new());
    };
    store.locked(|records| {
        private_dir(&notes)?;
        let (mut hashes, mut found) = (HashMap::new(), Vec::new());
        for seen in inspect(store, &notes, records) {
            if let Some(drift) = seen.drift {
                let kept = notes.join(format!("{}{DRIFT_SUFFIX}", seen.name));
                write_note(&kept, seen.now.as_deref().unwrap_or(""))?;
                found.push(drift);
            }
            let missing_and_empty = seen.now.is_none() && seen.wanted.is_empty();
            if seen.now.as_deref() != Some(&seen.wanted) && !missing_and_empty {
                write_note(&notes.join(seen.name), &seen.wanted)?;
            }
            hashes.insert(seen.name, sha(&seen.wanted));
        }
        let text = serde_json::to_string(&hashes)?;
        write_note(&store.dir().join(HASHES_FILE), &text)?;
        Ok(found)
    })
}

/// A view that cannot be written is a notice: the record is stored.
fn views_after_write(store: &Store) -> Vec<Drift> {
    render(store).unwrap_or_else(|error| {
        eprintln!("wsx: memory: cannot write the notes views: {error}");
        Vec::new()
    })
}

pub(crate) fn clip_to(text: &str, max: usize) -> String {
    text[..text.floor_char_boundary(max)].to_string()
}

pub fn landed_commit(dir: &TaskDir, record: &TaskRecord) -> Option<String> {
    if record.state != TaskState::Landed {
        return None;
    }
    dir.last_event(|event| match event {
        LogEvent::Landed { commit } => Some(commit.clone()),
        _ => None,
    })
    .ok()
    .flatten()
}

/// A rule's `--words` must stand in the message of `--source msg:<id>`, which the owner wrote in
/// the calling chat (ids are per chat; no chat is the repo's main chat).
fn check_words(store: &Store, new: &NewRecord, words: &str) -> Result<(), Error> {
    let id = new
        .source
        .strip_prefix("msg:")
        .and_then(|id| id.parse::<u64>().ok())
        .filter(|id| new.verified_by == Some(format!("owner:{id}")));
    let Some(id) = id else {
        return usage(
            "--words needs --source msg:<id> and --verified-by owner:<id> of that message",
        );
    };
    let Some((project, _)) = store.project_ids() else {
        return usage("--words needs a project scope");
    };
    let actor = Actor::from_env();
    let mut entries = Vec::new();
    if let Some(dir) = ChatDir::existing_in(project, actor.chat())? {
        if let Some(chat) = actor.chat() {
            ensure!(
                chats::repos(&dir).iter().any(|repo| repo == project),
                "chat {chat} is not part of project {project}"
            );
        }
        entries = read_chat(&dir, &Window::new(None, None, Some(id)))?;
    }
    let said = entries.iter().find_map(|entry| match &entry.event {
        ChatEvent::Message {
            id: at,
            from: Author::Owner,
            text,
            ..
        } if *at == id => Some(squeeze(text)),
        _ => None,
    });
    let Some(said) = said else {
        return usage(format!("no message {id} of the owner in this chat"));
    };
    ensure!(
        said.contains(&squeeze(words)),
        "those words are not in the owner's message {id}"
    );
    Ok(())
}

/// The active records of `kind` that a new `text` may replace.
fn similar(store: &Store, kind: Kind, text: &str) -> Result<Vec<Hit>, Error> {
    let Ok(terms) = index::terms(text) else {
        return Ok(Vec::new());
    };
    let mut pool = store.records()?;
    pool.retain(|r| r.status == Status::Active && r.kind == kind);
    let texts: Vec<String> = pool.iter().map(searchable).collect();
    let texts = texts.iter().map(String::as_str);
    let mut scored = index::unit(index::rank(texts, &terms));
    scored.retain(|(score, _)| *score >= SIMILAR_MIN);
    let close = best(scored, |at| pool[at].updated, SIMILAR_KEEP).into_iter();
    Ok(close
        .map(|(score, at)| record_hit(store, &pool[at], score))
        .collect())
}

/// `Store::add` with the checks of the notes; `supersedes` is replaced in the same call.
pub fn add(store: &Store, new: NewRecord, supersedes: Option<&str>) -> Result<Added, Error> {
    // ^ An episode is no line of a rule or section: it is kept while old notes wait.
    if new.kind != Kind::Episode {
        refuse_unimported(store)?;
    }
    if let Some(words) = &new.words {
        check_words(store, &new, words)?;
    }
    if let Some(old) = supersedes {
        store.get(old)?;
    }
    let similar = match new.kind {
        Kind::Rule | Kind::Fact => similar(store, new.kind, &new.text)?,
        Kind::Episode => Vec::new(),
    };
    let (record, written) = store.add(new)?;
    let mut drift = Vec::new();
    if written {
        if let Some(old) = supersedes.filter(|old| *old != record.slug) {
            store.supersede(old, &record.slug, &record.source)?;
        }
        drift = views_after_write(store);
    }
    Ok(Added {
        record,
        written,
        similar,
        drift,
    })
}

/// A task's memo: a fact verified by the task when it landed, else an episode. `project` is the
/// one that ran the task when it is not the store's. ref: docs/memory.md "Capture"
pub fn capture(
    store: &Store,
    project: Option<&str>,
    task: u32,
    memo: &str,
    commit: Option<&str>,
    paths: &[String],
) -> Result<Added, Error> {
    let by = match project {
        Some(project) => format!("task:{project}#{task}"),
        None => format!("task:{task}"),
    };
    let text = clip(&squeeze(memo), MEMO_LINE_CHARS);
    // ^ `in` is no number, so the views of the scope's own tasks skip it.
    let head = project.map_or_else(
        || task.to_string(),
        |name| {
            let part = name
                .chars()
                .take(24)
                .map(|c| match c.is_ascii_alphanumeric() {
                    true => c.to_ascii_lowercase(),
                    false => '-',
                });
            format!("in-{}-{task}", part.collect::<String>().trim_matches('-'))
        },
    );
    let mut new = NewRecord {
        slug: format!("memo-{head}-{}", digest(&text)),
        text,
        source: by.clone(),
        ..NewRecord::default()
    };
    if store.check_verified_by(&by).is_ok() {
        new.kind = Kind::Fact;
        new.verified_by = Some(by);
        new.commit = commit.map(str::to_string);
        new.paths = paths.to_vec();
    }
    add(store, new, None)
}

/// A dropped conversation's notes. Over the text limit they keep their head and name `whole`.
pub fn add_episode(
    store: &Store,
    slug: &str,
    source: &str,
    text: &str,
    whole: &Path,
) -> Result<Added, Error> {
    let mut text = text.to_string();
    if text.len() > store.text_bytes() {
        let (len, whole) = (text.len(), whole.display());
        let note = format!("\n[cut: {len} bytes; the whole is in {whole}]");
        text = clip_to(&text, store.text_bytes().saturating_sub(note.len())) + &note;
    }
    let new = NewRecord {
        slug: format!("{slug}-{}", digest(&text)),
        text,
        source: source.into(),
        ..NewRecord::default()
    };
    add(store, new, None)
}

pub fn update(store: &Store, patch: Patch) -> Result<(Record, Vec<Drift>), Error> {
    refuse_unimported(store)?;
    let record = store.update(patch)?;
    Ok((record, views_after_write(store)))
}

pub fn supersede(
    store: &Store,
    old: &str,
    new: &str,
    source: &str,
) -> Result<(Record, Vec<Drift>), Error> {
    refuse_unimported(store)?;
    let record = store.supersede(old, new, source)?;
    Ok((record, views_after_write(store)))
}

/// A task's land: its commit and the paths of the fact its memo left.
pub struct Land<'a> {
    pub task: u32,
    pub commit: &'a str,
    pub paths: &'a [String],
}

#[derive(Debug, Default)]
pub struct Swept {
    pub records: Vec<String>,
    pub files: Vec<PathBuf>,
    pub problems: Vec<String>,
}

/// Whether a task of a project has ended; none when it cannot be read.
type Ended<'a> = dyn FnMut(&str, u32) -> Option<bool> + 'a;

/// Delete what is past, by the rules of docs/memory.md "Deletion".
pub fn sweep(store: &Store, land: Option<&Land>) -> Result<Swept, Error> {
    let project = store.project_ids().map(|(id, _)| id);
    let mut read = HashMap::new();
    let mut ended = |project: &str, task: u32| {
        *read.entry((project.to_string(), task)).or_insert_with(|| {
            let record = TaskDir::open(project, task).and_then(|dir| dir.read_record());
            record.ok().map(|record| !record.state.is_open())
        })
    };
    let tree = land.and_then(|land| tree_at(store.root(), land.commit));
    let deleted = store.delete(|r| {
        let episode = r.kind == Kind::Episode;
        // ^ `rotation-<task>-…`: handoff notes. `handover-…`: no release stores one now.
        let notes_of = r.slug.strip_prefix("rotation-");
        let notes_of = notes_of.and_then(|rest| rest.split('-').next()?.parse().ok());
        r.status == Status::Superseded
            || episode && r.slug.starts_with("handover-")
            || episode && project.zip(notes_of).and_then(|(p, n)| ended(p, n)) == Some(true)
            || land.is_some_and(|land| past_fact(r, land, tree.as_ref()))
    })?;
    let mut swept = Swept {
        records: deleted.into_iter().map(|r| r.slug).collect(),
        ..Swept::default()
    };
    if !swept.records.is_empty() {
        views_after_write(store);
    }
    if let Some(project) = project {
        sweep_files(project, &mut ended, &mut swept);
    }
    Ok(swept)
}

/// The files of `commit`; none when git cannot say, and then no fact goes.
fn tree_at(root: &Path, commit: &str) -> Option<HashSet<String>> {
    if commit.len() < 7 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut cmd = crate::git::git_cmd(root);
    cmd.args(["ls-tree", "-r", "-z", "--name-only", commit]);
    let output =
        crate::git::output_with_timeout_limit(&mut cmd, GIT_TIMEOUT, MAX_TREE_BYTES).ok()?;
    let names = output.stdout.split(|b| *b == 0).filter(|n| !n.is_empty());
    output.status.success().then(|| {
        names
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()
    })
}

/// A fact of an earlier task whose paths are all gone, or all held by the land's own fact.
fn past_fact(r: &Record, land: &Land, tree: Option<&HashSet<String>>) -> bool {
    let task = r
        .verified_by
        .as_deref()
        .and_then(|by| by.strip_prefix("task:"));
    let task = task.and_then(|n| n.parse::<u32>().ok());
    if r.kind != Kind::Fact || r.paths.is_empty() || task.is_none_or(|n| n == land.task) {
        return false;
    }
    let held = r.paths.iter().all(|path| land.paths.contains(path));
    held || tree.is_some_and(|tree| {
        r.paths
            .iter()
            .all(|path| !tree.contains(path) && !tree.iter().any(|file| meet(path, file)))
    })
}

/// The files no code reads, in the project folder and in its chats'.
fn sweep_files(project: &str, ended: &mut Ended, swept: &mut Swept) {
    let mut remove = |path: PathBuf| match fs::remove_file(&path) {
        Ok(()) => swept.files.push(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => swept.problems.push(format!("{}: {error}", path.display())),
    };
    if let Ok(dir) = project_dir(project) {
        for name in files_in(&dir) {
            let batch_log = name.starts_with("batch-check-") && name.ends_with(".log");
            if batch_log || name == "trial.lock" || name == "grants.json" {
                remove(dir.join(name));
            }
        }
    }
    for chat in chats::all(project) {
        remove(chat.path.join("threads-placed"));
        let repos = chats::repos(&chat);
        let notes = chat.path.join("notes");
        for name in files_in(&notes) {
            let past = name == "decisions-archive.md"
                || name == "context-archive.md"
                || name.ends_with(".pre-memory")
                || !VIEWS.contains(&name.as_str())
                    && !name.ends_with(DRIFT_SUFFIX)
                    && names_ended_tasks(&name, &repos, ended);
            if past {
                remove(notes.join(name));
            }
        }
    }
}

/// The plain files of a folder (no link, no folder), by name.
fn files_in(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// Whether `name` holds numbers of tasks of `repos`, and every such task has ended. A number is
/// 2 to 4 digits; a `YYYY-MM-DD` date is none.
fn names_ended_tasks(mut name: &str, repos: &[String], ended: &mut Ended) -> bool {
    let mut states = Vec::new();
    while let Some(start) = name.find(|c: char| c.is_ascii_digit()) {
        name = &name[start..];
        let end = name
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(name.len());
        let date = name.get(..10).is_some_and(|date| {
            date.bytes().enumerate().all(|(at, b)| match at {
                4 | 7 => b == b'-',
                _ => b.is_ascii_digit(),
            })
        });
        if date {
            name = &name[10..];
            continue;
        }
        let number = name[..end].parse::<u32>().ok();
        if let Some(number) = number.filter(|_| (2..=4).contains(&end)) {
            states.extend(repos.iter().filter_map(|repo| ended(repo, number)));
        }
        name = &name[end..];
    }
    !states.is_empty() && states.into_iter().all(|done| done)
}
