//! The lead's notes as views of the records: the write path (records first, then the views),
//! the top-5 check of a new rule or fact, drift, and the sweep that deletes what is past. Old
//! notes files are not imported: a store that still holds them is refused (`refuse_unimported`).
//! ref: docs/memory.md "Notes", "Deletion"

use super::backend::{record_hit, searchable, Hit};
use super::index;
use super::record::{Kind, Record, Status};
use super::store::{usage, Error, NewRecord, Patch, Store};
use crate::workspace::{clip, day_of, read_bounded_if_exists, write_note};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const DECISIONS: &str = "decisions.md";
const CONTEXT: &str = "context.md";
/// The two files, a view each: the active rules, and the section and the memos.
const VIEWS: [&str; 2] = [DECISIONS, CONTEXT];
/// The last release that imports the old notes files (`wsx memory import`).
const IMPORTING_RELEASE: &str = "v0.43.0";
/// A hand-edited view, copied here before it is rewritten from the records.
const DRIFT_SUFFIX: &str = ".drift";
/// The hash of each view as rendered, in the store's folder.
const HASHES_FILE: &str = "views.json";
const MAX_VIEW_BYTES: u64 = 4 << 20;
/// A new rule or fact reports the records of its kind that rank in this many and score this much (docs/memory.md "Notes": measured).
const SIMILAR_KEEP: usize = 5;
const SIMILAR_MIN: f64 = 0.09;

/// A view that was changed by hand: the lines it has and the records do not hold, and the lines
/// the records hold and it lacks.
#[derive(Debug, Clone, Serialize)]
pub struct Drift {
    pub view: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl Drift {
    /// One sentence for a notice.
    pub fn notice(&self, saved: bool) -> String {
        format!(
            "{} was edited by hand ({} line(s) the records do not hold, {} missing){}",
            self.view,
            self.added.len(),
            self.removed.len(),
            match saved {
                true => format!(
                    "; the edited file is kept as {}{DRIFT_SUFFIX} and the view is written again from the records",
                    self.view
                ),
                false => "; the next write rewrites it from the records".into(),
            }
        )
    }
}

/// A write's answer: the record, whether it was written (a duplicate is not), the active records
/// of its kind that are close to it, and the views that were edited by hand.
pub struct Added {
    pub record: Record,
    pub written: bool,
    pub similar: Vec<Hit>,
    pub drift: Vec<Drift>,
}

fn io<T>(result: anyhow::Result<T>) -> Result<T, Error> {
    result.map_err(|e| Error::Store(format!("{e:#}")))
}

fn digest(text: &str) -> String {
    hash(text)[..16].to_string()
}

/// The slug of a memo: its task and its words, so the same memo has one record.
fn memo_slug(task: u32, text: &str) -> String {
    format!("memo-{task}-{}", digest(text))
}

/// A project name as a part of a slug: `a-z`, `0-9` and `-`, at most 24.
fn slug_of(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    slug.trim_matches('-').to_string()
}

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

// ^ The views. A rule shows as its date, what was decided (its text) and the owner's words as a
// short quote when the text does not already hold them; a memo as `- #<task>: <text>`.

/// Characters of a rule's text in its line, and of the owner's words quoted after it.
const RULE_TEXT_CHARS: usize = 200;
const RULE_WORDS_CHARS: usize = 60;

fn rule_line(r: &Record) -> String {
    let day = day_of(decided(r));
    let text = one_line(&r.text);
    // A text that starts with its own date would show the date twice.
    let mut line = clip(
        text.strip_prefix(&day).map_or(&*text, str::trim_start),
        RULE_TEXT_CHARS,
    );
    if let Some(words) = r.words.as_deref().map(|w| one_line(w.trim())) {
        if !line.contains(&words) {
            line = format!("{line} — \"{}\"", clip(&words, RULE_WORDS_CHARS));
        }
    }
    match r.extra.contains_key("undated") {
        true => format!("- {line}"),
        false => format!("- {day} {line}"),
    }
}

/// When the record counts from: a rule's decision, else its last write.
pub(super) fn decided(r: &Record) -> u64 {
    r.decided.unwrap_or(r.updated)
}

fn memo_task(r: &Record) -> Option<u32> {
    r.slug
        .strip_prefix("memo-")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

fn by_age(records: &[Record], keep: impl Fn(&Record) -> bool) -> Vec<&Record> {
    let mut found: Vec<&Record> = records.iter().filter(|r| keep(r)).collect();
    found.sort_by(|a, b| decided(a).cmp(&decided(b)).then(a.slug.cmp(&b.slug)));
    found
}

/// The project's active rules decided at or after `since_ms`, oldest first, each as its
/// `decisions.md` line without the bullet: what the owner decided while a goal chat ran, which
/// its hand-back names (`chats::hand_back`). The rules live in the project's store, not in the
/// goal chat's folder. ref: docs/tasks.md "Chats"
pub fn rules_since(store: &Store, since_ms: u64) -> Result<Vec<String>, Error> {
    let records = store.records()?;
    Ok(by_age(&records, |r| {
        r.kind == Kind::Rule && r.status == Status::Active && decided(r) >= since_ms
    })
    .into_iter()
    .map(|r| rule_line(r).trim_start_matches("- ").to_string())
    .collect())
}

fn join(lines: Vec<String>) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The two views as `(file, text)`.
fn render_views(records: &[Record]) -> Vec<(&'static str, String)> {
    let decisions = by_age(records, |r| {
        r.kind == Kind::Rule && r.status == Status::Active
    })
    .into_iter()
    .map(rule_line)
    .collect();
    let section = by_age(records, |r| {
        r.kind == Kind::Fact && r.status == Status::Active && r.slug.starts_with("section-")
    })
    .into_iter()
    .map(|r| r.text.clone());
    let memos = by_age(records, |r| {
        r.kind != Kind::Rule && r.status == Status::Active && memo_task(r).is_some()
    })
    .into_iter()
    .filter_map(|r| Some(format!("- #{}: {}", memo_task(r)?, one_line(&r.text))));
    vec![
        (DECISIONS, join(decisions)),
        (CONTEXT, join(section.chain(memos).collect())),
    ]
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A view file as text. A link, a file too large and one that cannot be read are none, as the
/// lead's own reader treats them: the next render replaces them.
fn read_view(path: &Path) -> Result<Option<String>, Error> {
    Ok(read_bounded_if_exists(path, MAX_VIEW_BYTES)
        .ok()
        .flatten()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

fn read_hashes(store: &Store) -> HashMap<String, String> {
    hashes_in(store.dir())
}

fn hashes_in(dir: &Path) -> HashMap<String, String> {
    read_bounded_if_exists(&dir.join(HASHES_FILE), 1 << 16)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// A view as it is, as it should be, and whether someone else wrote it since the last render.
struct Seen {
    name: &'static str,
    wanted: String,
    now: Option<String>,
    drift: Option<Drift>,
}

fn inspect(store: &Store, notes: &Path, records: &[Record]) -> Result<Vec<Seen>, Error> {
    let hashes = read_hashes(store);
    let mut seen = Vec::new();
    for (name, wanted) in render_views(records) {
        let now = read_view(&notes.join(name))?;
        let edited = match (&now, hashes.get(name)) {
            (None, _) => false,
            (Some(now), Some(known)) => hash(now) != *known,
            // ^ Never rendered: old notes, which `refuse_unimported` keeps from any write.
            (Some(_), None) => false,
        };
        let drift = (edited && now.as_deref().is_some_and(|n| !n.trim().is_empty())).then(|| {
            let (have, want) = (lines_of(now.as_deref().unwrap_or("")), lines_of(&wanted));
            Drift {
                view: name.into(),
                added: have.iter().filter(|l| !want.contains(l)).cloned().collect(),
                removed: want.iter().filter(|l| !have.contains(l)).cloned().collect(),
            }
        });
        seen.push(Seen {
            name,
            wanted,
            now,
            drift: drift.filter(|d| !d.added.is_empty() || !d.removed.is_empty()),
        });
    }
    Ok(seen)
}

/// The views that were edited by hand since they were rendered; writes nothing.
pub fn drift(store: &Store) -> Result<Vec<Drift>, Error> {
    let Some(notes) = store.notes_dir() else {
        return Ok(Vec::new());
    };
    Ok(inspect(store, &notes, &store.records()?)?
        .into_iter()
        .filter_map(|seen| seen.drift)
        .collect())
}

/// Write the views from the records, under the store's lock. A view edited by hand is first
/// kept as `<view>.drift` and returned. Nothing happens for a scope without a chat.
fn render(store: &Store) -> Result<Vec<Drift>, Error> {
    let Some(notes) = store.notes_dir() else {
        return Ok(Vec::new());
    };
    // ^ Old notes that were never imported stay as they are.
    if unimported(store, &notes) {
        return Ok(Vec::new());
    }
    store.locked(|records| {
        io(crate::fs_util::private_dir(&notes).map_err(Into::into))?;
        let mut hashes = read_hashes(store);
        hashes.retain(|name, _| VIEWS.contains(&name.as_str()));
        let mut found = Vec::new();
        for seen in inspect(store, &notes, records)? {
            if let Some(drift) = seen.drift {
                let kept = notes.join(format!("{}{DRIFT_SUFFIX}", seen.name));
                io(write_note(&kept, seen.now.as_deref().unwrap_or("")))?;
                found.push(drift);
            }
            let missing_and_empty = seen.now.is_none() && seen.wanted.is_empty();
            if seen.now.as_deref() != Some(&seen.wanted) && !missing_and_empty {
                io(write_note(&notes.join(seen.name), &seen.wanted))?;
            }
            hashes.insert(seen.name.into(), hash(&seen.wanted));
        }
        let text = serde_json::to_string(&hashes).map_err(|e| Error::Store(e.to_string()))?;
        io(write_note(&store.dir().join(HASHES_FILE), &text))?;
        Ok(found)
    })
}

pub(crate) fn clip_to(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

// ^ The write path: the records first, then the views. A view that cannot be written is a
// notice, not a failure: the record is stored and the next write renders again.

fn views_after_write(store: &Store) -> Vec<Drift> {
    render(store).unwrap_or_else(|error| {
        eprintln!("wsx: memory: cannot write the notes views: {error}");
        Vec::new()
    })
}

/// A rule's `--words` are the owner's: `--source msg:<id>`, `--verified-by owner:<id>`, and the
/// words must stand in that message, which the owner wrote in the calling chat (message ids are
/// per chat; no chat, as for the owner or a worker, is the repo's main chat).
fn check_words(store: &Store, new: &NewRecord, words: &str) -> Result<(), Error> {
    let id = new
        .source
        .strip_prefix("msg:")
        .and_then(|id| id.parse::<u64>().ok())
        .filter(|id| new.verified_by.as_deref() == Some(&format!("owner:{id}")));
    let Some(id) = id else {
        return usage(
            "--words needs --source msg:<id> and --verified-by owner:<id> of that message",
        );
    };
    let Some((project, _)) = store.project_ids() else {
        return usage("--words needs a project scope");
    };
    let state = crate::workspace::load_workstream(project)
        .map_err(|e| Error::Store(format!("{e:#}")))?
        .ok_or_else(|| Error::Store(format!("no workstream state for {project}")))?;
    let squeeze = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = state.messages.iter().find_map(|message| {
        (message.id == id && message.author == crate::workstream::Author::Owner)
            .then(|| squeeze(&message.body))
    });
    match said {
        Some(said) if said.contains(&squeeze(words)) => Ok(()),
        Some(_) => usage(format!("those words are not in the owner's message {id}")),
        None => usage(format!("no message {id} of the owner in this project")),
    }
}

/// The active records of `kind` that rank in the top 5 for `text` with a score of at least
/// `SIMILAR_MIN`, best first: the rule or fact it may replace.
fn similar(store: &Store, kind: Kind, text: &str) -> Result<Vec<Hit>, Error> {
    let Ok(terms) = index::terms(text) else {
        return Ok(Vec::new());
    };
    let records = store.records()?;
    let pool: Vec<&Record> = records
        .iter()
        .filter(|r| r.status == Status::Active && r.kind == kind)
        .collect();
    let texts: Vec<String> = pool.iter().map(|r| searchable(r)).collect();
    let ranked = index::rank(texts.iter().map(String::as_str), &terms);
    let mut hits: Vec<(f64, u64, &Record)> = ranked
        .scored
        .into_iter()
        .map(|(raw, at)| {
            (
                (raw / ranked.bound).clamp(0.0, 1.0),
                pool[at].updated,
                pool[at],
            )
        })
        .filter(|(score, ..)| *score >= SIMILAR_MIN)
        .collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    hits.truncate(SIMILAR_KEEP);
    Ok(hits
        .into_iter()
        .map(|(score, _, r)| record_hit(store, r, score))
        .collect())
}

/// Whether a view file holds old notes: it is a file that no render has hashed.
fn unimported(store: &Store, notes: &Path) -> bool {
    let hashes = read_hashes(store);
    VIEWS.iter().any(|name| {
        // ^ A link is no old file: the notes never read one.
        fs::symlink_metadata(notes.join(name)).is_ok_and(|m| m.is_file())
            && !hashes.contains_key(*name)
    })
}

/// A write is refused while old notes wait: the first render would write the records over them.
/// A release that imports them did not run here.
fn refuse_unimported(store: &Store) -> Result<(), Error> {
    match store.notes_dir() {
        Some(notes) if unimported(store, &notes) => Err(Error::Store(format!(
            "{} holds notes from before the memory store: run `wsx memory import` with wsx {IMPORTING_RELEASE} once",
            notes.display()
        ))),
        _ => Ok(()),
    }
}

/// `Store::add`, with the checks of the notes: the owner's words
/// found in the message, the close records of the same kind named, `supersedes` replaced by the
/// new record in the same call, and the views written after.
pub fn add(store: &Store, new: NewRecord, supersedes: Option<&str>) -> Result<Added, Error> {
    // ^ An episode is no line of a rule or section: it is kept while old notes wait (`render` leaves them as they are).
    if new.kind != Kind::Episode {
        refuse_unimported(store)?;
    }
    if let Some(words) = new.words.as_deref() {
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

/// A memo is one line of at most this many characters (the line of `context.md`).
pub const MEMO_LINE_CHARS: usize = 240;

/// A finished task's memo as a record: a fact verified by the task when it landed (with the
/// landed `commit` and the `paths` of its diff, which the sweep reads at a later land), else an
/// episode with neither. The same memo is one record. ref: docs/memory.md "Capture"
///
/// `project` names the registered project that ran the task when it is not the store's own: the
/// fact is `task:<project>#<task>`, which the sweep of this scope leaves alone.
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
    let landed = store.can_verify(&by);
    let memo = clip(
        &memo.split_whitespace().collect::<Vec<_>>().join(" "),
        MEMO_LINE_CHARS,
    );
    add(
        store,
        NewRecord {
            kind: if landed { Kind::Fact } else { Kind::Episode },
            slug: match project {
                // ^ `in` is no number, so the views of the scope's own tasks skip it (`memo_task`).
                Some(project) => format!("memo-in-{}-{task}-{}", slug_of(project), digest(&memo)),
                None => memo_slug(task, &memo),
            },
            text: memo,
            title: None,
            source: by.clone(),
            verified_by: landed.then_some(by),
            commit: commit.filter(|_| landed).map(str::to_string),
            description: None,
            keywords: Vec::new(),
            paths: if landed { paths.to_vec() } else { Vec::new() },
            words: None,
        },
        None,
    )
}

/// What a conversation carried when it was dropped (a task's handoff notes), as an episode:
/// `<slug>-` and a digest of the text, so one text is one record. The sweep deletes it when
/// its task ends.
/// Text over the store's limit keeps its head and says where the whole is: `whole`.
pub fn add_episode(
    store: &Store,
    slug: &str,
    source: &str,
    text: &str,
    whole: &Path,
) -> Result<Added, Error> {
    let text = match text.len() > store.text_bytes() {
        true => {
            let note = format!(
                "\n[cut: {} bytes; the whole is in {}]",
                text.len(),
                whole.display()
            );
            let keep = store.text_bytes().saturating_sub(note.len());
            format!("{}{note}", clip_to(text, keep))
        }
        false => text.to_string(),
    };
    add(
        store,
        NewRecord {
            kind: Kind::Episode,
            slug: format!("{slug}-{}", digest(&text)),
            text,
            title: None,
            source: source.into(),
            verified_by: None,
            commit: None,
            description: None,
            keywords: Vec::new(),
            paths: Vec::new(),
            words: None,
        },
        None,
    )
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

// ^ The deletion rule: wsx deletes what is past, no lead decides. ref: docs/memory.md "Deletion"

/// The prefix of a chat handover record, which no release stores any more.
const HANDOVER: &str = "handover-";
/// Files of the project folder that no code reads any more.
/// Files of a chat's notes folder that are no view any more.
/// The longest `git ls-tree` answer read for the fact rule (the paths of one commit).
const MAX_TREE_BYTES: usize = 32 << 20;
const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// A task's land, for the fact rule: the landed commit and the paths of the fact its memo left
/// (empty when it left none).
pub struct Land<'a> {
    pub task: u32,
    pub commit: &'a str,
    pub paths: &'a [String],
}

/// What a sweep deleted: the slugs, the files, and the files it could not delete.
#[derive(Debug, Default)]
pub struct Swept {
    pub records: Vec<String>,
    pub files: Vec<std::path::PathBuf>,
    pub problems: Vec<String>,
}

/// Delete what is past, by rule: the handoff notes record of a task that ended, a replaced rule
/// (an old store's), a chat handover (no release stores one now), and at a land each fact of
/// an earlier task whose paths are all gone at the landed commit or all held by the land's own
/// fact. Then the files no code reads: the old archive views, `*.pre-memory`, `threads-placed`,
/// a chat note named with the numbers of ended tasks only, and the project's `batch-check-*.log`,
/// `trial.lock` and `grants.json`. A store with nothing past is read, not written: the task
/// host runs it at its start and each time a task ends. ref: docs/memory.md "Deletion"
pub fn sweep(store: &Store, land: Option<&Land>) -> Result<Swept, Error> {
    let project = store.project_ids().map(|(id, _)| id.to_string());
    let tree = land.and_then(|land| tree_at(store.root(), land.commit));
    let deleted = store.delete(|r| {
        r.status == Status::Superseded
            || (r.kind == Kind::Episode && r.slug.starts_with(HANDOVER))
            || land.is_some_and(|land| past_fact(r, land, tree.as_ref()))
    })?;
    let swept = Swept {
        records: deleted.into_iter().map(|r| r.slug).collect(),
        ..Swept::default()
    };
    if !swept.records.is_empty() {
        views_after_write(store);
    }
    let _ = project;
    Ok(swept)
}

/// The files of `commit` in the project, or none when git cannot say (then no fact goes).
fn tree_at(root: &Path, commit: &str) -> Option<std::collections::HashSet<String>> {
    if commit.len() < 7 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut cmd = crate::git::git_cmd(root);
    cmd.args(["ls-tree", "-r", "-z", "--name-only", commit]);
    let output =
        crate::git::output_with_timeout_limit(&mut cmd, GIT_TIMEOUT, MAX_TREE_BYTES).ok()?;
    output.status.success().then(|| {
        output
            .stdout
            .split(|b| *b == 0)
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()
    })
}

fn past_fact(r: &Record, land: &Land, tree: Option<&std::collections::HashSet<String>>) -> bool {
    let own = r
        .verified_by
        .as_deref()
        .and_then(|by| by.strip_prefix("task:"))
        .and_then(|n| n.parse::<u32>().ok());
    if r.kind != Kind::Fact || r.paths.is_empty() || own.is_none_or(|n| n == land.task) {
        return false;
    }
    let held = r.paths.iter().all(|path| land.paths.contains(path));
    let gone = tree.is_some_and(|tree| {
        r.paths.iter().all(|path| {
            !tree.contains(path) && !tree.iter().any(|file| crate::workspace::meet(path, file))
        })
    });
    held || gone
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(text: &str, words: Option<&str>) -> Record {
        serde_json::from_value(serde_json::json!({
            "slug": "r", "kind": "rule", "status": "active", "text": text, "source": "msg:1",
            "updated": 0, "decided": 0, "words": words,
        }))
        .unwrap()
    }

    #[test]
    fn a_rule_line_says_what_was_decided_and_quotes_the_owner() {
        // The bare "yes" of a decision no longer stands for it: the text leads, the words follow.
        let line = rule_line(&rule("1970-01-01 Deploy waits for green CI.", Some("yes")));
        assert_eq!(line, "- 1970-01-01 Deploy waits for green CI. — \"yes\"");
        // Words the text already quotes are not repeated.
        let line = rule_line(&rule(
            "owner (\"ship it\"): release on Fridays",
            Some("ship it"),
        ));
        assert_eq!(line, "- 1970-01-01 owner (\"ship it\"): release on Fridays");
        // A long text and long words are cut.
        let line = rule_line(&rule(&"a".repeat(500), Some(&"b".repeat(500))));
        let cut = |c: &str, n: usize| format!("{}…", c.repeat(n - 1));
        let want = format!(
            "- 1970-01-01 {} — \"{}\"",
            cut("a", RULE_TEXT_CHARS),
            cut("b", RULE_WORDS_CHARS)
        );
        assert_eq!(line, want);
    }
}
