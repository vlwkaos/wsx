//! A scope's store: `records.jsonl` and its lock in one folder. ref: docs/memory.md "Store behavior"

use super::index::Target;
use super::record::{duplicate, fold, Kind, Line, Record, Status};
use crate::fs_util::{private_dir, write_atomic, AtomicWrite};
use crate::task::checks::{self, CheckState};
use crate::task::store::{
    open_locked, open_nofollow, parse_task_number, project_dir, project_id, read_bounded_if_exists,
    ChatDir, TaskDir,
};
use crate::task::{now_unix_ms, TaskState};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};

const LOG_FILE: &str = "records.jsonl";
const LOCK_FILE: &str = "records.lock";
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 4096;
const MAX_NAME_BYTES: usize = 64;
const MAX_URL_BYTES: usize = 2048;
const MAX_DESCRIPTION_BYTES: usize = 512;
const MAX_KEYWORDS: usize = 32;
const MAX_KEYWORD_BYTES: usize = 64;
/// A landed task's diff, as `TaskRecord.paths`.
const MAX_PATHS: usize = 500;
const MAX_PATH_BYTES: usize = 32 * 1024;

/// ref: docs/memory.md "Exit codes"
#[derive(Debug)]
pub enum Error {
    NotFound(String),
    Usage(String),
    Store(String),
}

impl Error {
    pub fn code(&self) -> i32 {
        match self {
            Self::NotFound(_) => 1,
            Self::Usage(_) => 2,
            Self::Store(_) => 3,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::NotFound(m) | Self::Usage(m) | Self::Store(m)) = self;
        f.write_str(m)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<anyhow::Error> for Error {
    fn from(error: anyhow::Error) -> Self {
        Self::Store(format!("{error:#}"))
    }
}

type Result<T> = std::result::Result<T, Error>;

pub(super) fn usage<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Usage(message.into()))
}

macro_rules! ensure {
    ($ok:expr, $($message:tt)*) => {
        if !$ok {
            return $crate::memory::store::usage(format!($($message)*));
        }
    };
}
pub(super) use ensure;

fn is_name(value: &str, also: u8) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAME_BYTES
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == also)
}

pub fn validate_scope(value: &str) -> Result<()> {
    ensure!(
        is_name(value, b'_'),
        "{value:?}: use 1 to 64 of a-z, 0-9, - and _, not first -"
    );
    Ok(())
}

fn validate_slug(value: &str) -> Result<()> {
    let dots = value.starts_with('.') || value.ends_with('.') || value.contains("..");
    ensure!(
        is_name(value, b'.') && !dots,
        "slug {value:?}: use 1 to 64 of a-z, 0-9, - and . (. inside only, not twice), not first -"
    );
    Ok(())
}

fn memory_root() -> PathBuf {
    crate::runtime::state_dir().join("memory")
}

/// `file` under `root` by their real paths: a link under the root may point out of it.
pub(super) fn inside(root: &Path, file: &str) -> Option<PathBuf> {
    let path = fs::canonicalize(root.join(file)).ok()?;
    path.starts_with(fs::canonicalize(root).ok()?)
        .then_some(path)
}

/// Append `rows` as JSON lines in one write. A last line cut by a crash gets its newline first.
pub(super) fn append_lines<T: Serialize>(path: &Path, rows: &[T]) -> Result<()> {
    let mut file = open_nofollow(
        path,
        OpenOptions::new().read(true).append(true).create(true),
    )?;
    let mut bytes = Vec::new();
    let len = file.metadata()?.len();
    if len > 0 {
        let mut last = [0];
        file.read_exact_at(&mut last, len - 1)?;
        if last != *b"\n" {
            bytes.push(b'\n');
        }
    }
    for row in rows {
        serde_json::to_writer(&mut bytes, row)?;
        bytes.push(b'\n');
    }
    file.write_all(&bytes)?;
    Ok(file.sync_data()?)
}

pub(super) fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[derive(Default)]
pub struct NewRecord {
    pub kind: Kind,
    pub slug: String,
    pub text: String,
    pub title: Option<String>,
    pub source: String,
    pub verified_by: Option<String>,
    pub commit: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
    pub paths: Vec<String>,
    pub words: Option<String>,
}

#[derive(Default)]
pub struct Patch {
    pub slug: String,
    pub text: Option<String>,
    pub source: String,
    pub verified_by: Option<String>,
    pub commit: Option<String>,
    pub description: Option<String>,
    pub keywords: Option<Vec<String>>,
    /// The lesson of `--status failed`.
    pub fail: Option<String>,
}

pub struct Store {
    scope: String,
    dir: PathBuf,
    /// A project scope: its task ID and registered name.
    project: Option<(String, String)>,
    /// Where a relative `verified_by` lives: the project, else the current folder.
    root: PathBuf,
    rules: bool,
    transcripts: bool,
}

impl Store {
    pub fn project(project_id: &str, name: &str, root: &Path) -> Result<Self> {
        validate_scope(project_id)?;
        let dir = project_dir(project_id).map_err(|e| Error::Usage(e.to_string()))?;
        let project = Some((project_id.into(), name.into()));
        Ok(Self::at(project_id, dir.join("memory"), project, root))
    }

    /// `default` or another unbound name.
    pub fn named(name: &str, root: &Path) -> Result<Self> {
        validate_scope(name)?;
        Ok(Self::at(name, memory_root().join(name), None, root))
    }

    fn at(scope: &str, dir: PathBuf, project: Option<(String, String)>, root: &Path) -> Self {
        Self {
            scope: scope.into(),
            dir,
            project,
            root: root.into(),
            rules: true,
            transcripts: true,
        }
    }

    /// For an agent that cannot give the owner's word. ref: docs/memory.md "Agents"
    pub fn without_rules(mut self) -> Self {
        self.rules = false;
        self
    }

    /// For an agent of another project: its records, not what was said there.
    pub fn without_transcripts(mut self) -> Self {
        self.transcripts = false;
        self
    }

    fn may_write(&self, kind: Kind) -> Result<()> {
        ensure!(
            kind != Kind::Rule || self.rules,
            "a rule needs the owner's word, so only a chat writes one"
        );
        Ok(())
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// ref: docs/memory.md "Limits"
    pub const fn text_bytes(&self) -> usize {
        MAX_TEXT_BYTES
    }

    pub fn project_ids(&self) -> Option<(&str, &str)> {
        let (id, name) = self.project.as_ref()?;
        Some((id, name))
    }

    /// The project whose transcripts a search of this store reads.
    pub(super) fn transcripts(&self) -> Option<Target> {
        self.project_ids()
            .filter(|_| self.transcripts)
            .map(Target::of)
    }

    pub(super) fn log_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    /// Held until the file closes; none for a read of a store that does not exist yet.
    fn lock(&self, create: bool) -> Result<Option<File>> {
        if create {
            private_dir(&self.dir)?;
        } else if !self.dir.is_dir() {
            return Ok(None);
        }
        let options = &mut OpenOptions::new();
        let path = self.dir.join(LOCK_FILE);
        Ok(Some(open_locked(&path, options.write(true).create(true))?))
    }

    fn read_log(&self) -> Result<Vec<u8>> {
        Ok(read_bounded_if_exists(&self.log_path(), MAX_LOG_BYTES)?.unwrap_or_default())
    }

    /// A line that does not parse is skipped with a notice, never fatal.
    fn load(&self) -> Result<BTreeMap<String, Record>> {
        let (records, skipped) = fold(&self.read_log()?);
        if skipped > 0 {
            eprintln!(
                "wsx: memory: skipped {skipped} unreadable line(s) in {}",
                self.log_path().display()
            );
        }
        Ok(records)
    }

    fn append(&self, op: &str, record: &Record) -> Result<()> {
        let line = Line {
            op: op.into(),
            record: record.clone(),
        };
        append_lines(&self.log_path(), &[line])
    }

    /// The flag is false for a near duplicate: the old record, nothing written.
    pub fn add(&self, new: NewRecord) -> Result<(Record, bool)> {
        validate_slug(&new.slug)?;
        self.may_write(new.kind)?;
        let text = self.check_text(&new.text)?;
        check_source(&new.source)?;
        let description = new.description.as_deref().map(check_description);
        let description = description.transpose()?;
        let keywords = check_keywords(new.keywords)?;
        let paths = check_paths(new.paths)?;
        ensure!(
            new.words.is_none() || new.kind == Kind::Rule,
            "the owner's words belong to a rule"
        );
        ensure!(
            !new.title.as_deref().is_some_and(|t| t.contains('\n')),
            "the title is one line"
        );
        match &new.verified_by {
            Some(by) => self.check_verified_by(by)?,
            None => ensure!(
                new.kind == Kind::Episode,
                "a rule or fact needs --verified-by (owner:<id>, owner:transcript:<file>, a path, task:<n>, check:<id>)"
            ),
        }
        let _lock = self.lock(true)?;
        let records = self.load()?;
        if let Some(old) = duplicate(&records, new.kind, &text) {
            return Ok((old.clone(), false));
        }
        ensure!(
            !records.contains_key(&new.slug),
            "slug {} exists with other text; use update",
            new.slug
        );
        let now = now_unix_ms();
        let record = Record {
            slug: new.slug,
            kind: new.kind,
            status: Status::Active,
            text,
            title: new.title,
            source: new.source,
            updated: now,
            verified_by: new.verified_by,
            commit: new.commit,
            superseded_by: None,
            lesson: None,
            description,
            keywords,
            paths,
            decided: (new.kind == Kind::Rule).then_some(now),
            words: new.words,
            extra: Default::default(),
        };
        self.append("add", &record)?;
        Ok((record, true))
    }

    /// The old text stays in the log.
    pub fn update(&self, patch: Patch) -> Result<Record> {
        check_source(&patch.source)?;
        let text = patch.text.as_deref().map(|t| self.check_text(t));
        let text = text.transpose()?;
        let description = patch.description.as_deref().map(check_description);
        let description = description.transpose()?;
        let keywords = patch.keywords.map(check_keywords).transpose()?;
        let changes = [
            &text,
            &patch.verified_by,
            &patch.commit,
            &patch.fail,
            &description,
        ];
        ensure!(
            keywords.is_some() || changes.iter().any(|c| c.is_some()),
            "nothing to update: give --text-file, --verified-by, --commit, --description, --keywords or --status failed"
        );
        if let Some(by) = &patch.verified_by {
            self.check_verified_by(by)?;
        }
        ensure!(
            !patch.fail.as_ref().is_some_and(|l| l.trim().is_empty()),
            "--status failed needs a --lesson"
        );
        let _lock = self.lock(true)?;
        let mut record = self.find(&patch.slug)?;
        self.may_write(record.kind)?;
        ensure!(
            text.is_none() || record.status == Status::Active,
            "{} is not active; its text stays as it was",
            record.slug
        );
        record.text = text.unwrap_or(record.text);
        record.verified_by = patch.verified_by.or(record.verified_by);
        record.commit = patch.commit.or(record.commit);
        record.description = description.or(record.description);
        record.keywords = keywords.unwrap_or(record.keywords);
        record.source = patch.source;
        record.updated = now_unix_ms();
        let mut op = "update";
        if let Some(lesson) = patch.fail {
            record.status = Status::Failed;
            record.lesson = Some(lesson);
            op = "invalidate";
        }
        self.append(op, &record)?;
        Ok(record)
    }

    /// Deletes `old` at once and answers it as it was, `superseded` by `new`.
    pub fn supersede(&self, old: &str, new: &str, source: &str) -> Result<Record> {
        check_source(source)?;
        ensure!(old != new, "{old} cannot replace itself");
        let _lock = self.lock(true)?;
        let mut records = self.load()?;
        let mut record = records.remove(old).ok_or_else(|| self.missing(old))?;
        let newer = records.get(new).ok_or_else(|| self.missing(new))?;
        self.may_write(record.kind)?;
        self.may_write(newer.kind)?;
        ensure!(newer.status == Status::Active, "{new} must be active");
        self.remove(&mut |r: &Record| r.slug == old)?;
        record.status = Status::Superseded;
        record.superseded_by = Some(new.into());
        record.source = source.into();
        record.updated = now_unix_ms();
        Ok(record)
    }

    /// A store with nothing to delete is read, not written.
    pub(super) fn delete(&self, mut gone: impl FnMut(&Record) -> bool) -> Result<Vec<Record>> {
        if !self.dir.is_dir() {
            return Ok(Vec::new());
        }
        let _lock = self.lock(true)?;
        self.remove(&mut gone)
    }

    /// The one rewrite of the log: without any line of the picked slugs. Needs the lock.
    fn remove(&self, gone: &mut dyn FnMut(&Record) -> bool) -> Result<Vec<Record>> {
        #[derive(serde::Deserialize)]
        struct Slug {
            slug: String,
        }
        let bytes = self.read_log()?;
        let mut deleted: Vec<Record> = fold(&bytes).0.into_values().collect();
        deleted.retain(|r| gone(r));
        if deleted.is_empty() {
            return Ok(deleted);
        }
        let slugs: HashSet<&str> = deleted.iter().map(|r| r.slug.as_str()).collect();
        let kept: Vec<u8> = bytes
            .split_inclusive(|b| *b == b'\n')
            .filter(|line| {
                let slug = serde_json::from_slice::<Slug>(line.trim_ascii_end());
                !slug.is_ok_and(|s| slugs.contains(s.slug.as_str()))
            })
            .flatten()
            .copied()
            .collect();
        write_atomic(&self.log_path(), &kept, AtomicWrite::replace().mode(0o600))?;
        Ok(deleted)
    }

    /// Run `f` while no write can land.
    pub(super) fn locked<T>(&self, f: impl FnOnce(&[Record]) -> Result<T>) -> Result<T> {
        let _lock = self.lock(true)?;
        let records: Vec<Record> = self.load()?.into_values().collect();
        f(&records)
    }

    /// A project scope with a chat: the main chat's `notes/`.
    pub(super) fn notes_dir(&self) -> Option<PathBuf> {
        let (id, _) = self.project_ids()?;
        Some(ChatDir::main(id).ok().flatten()?.path.join("notes"))
    }

    pub fn get(&self, slug: &str) -> Result<Record> {
        let _lock = self.lock(false)?;
        self.find(slug)
    }

    fn find(&self, slug: &str) -> Result<Record> {
        self.load()?.remove(slug).ok_or_else(|| self.missing(slug))
    }

    fn missing(&self, slug: &str) -> Error {
        Error::NotFound(format!("no record {slug} in scope {}", self.scope))
    }

    pub(super) fn records(&self) -> Result<Vec<Record>> {
        let _lock = self.lock(false)?;
        Ok(self.load()?.into_values().collect())
    }

    /// Per status: active, superseded, failed.
    pub fn counts(&self) -> Result<[usize; 3]> {
        let mut counts = [0; 3];
        for record in self.records()? {
            counts[record.status as usize] += 1;
        }
        Ok(counts)
    }

    fn check_text(&self, text: &str) -> Result<String> {
        let text = text.trim_end();
        ensure!(!text.is_empty(), "the text is empty");
        ensure!(
            text.len() <= self.text_bytes(),
            "the text is {} bytes; this store keeps at most {}",
            text.len(),
            self.text_bytes()
        );
        Ok(text.into())
    }

    /// The file must exist and is not read: a date or a name alone is no proof.
    fn check_transcript(&self, reference: &str) -> Result<()> {
        let (path, line) = match reference.rsplit_once("#L") {
            Some((path, line)) => (path, Some(line)),
            None => (reference, None),
        };
        ensure!(
            line.is_none_or(|l| l.parse::<u64>().ok().is_some_and(|n| n != 0)),
            "owner:transcript:{reference}: the line is #L<number> from 1"
        );
        ensure!(
            !path.is_empty() && self.root.join(path).is_file(),
            "owner:transcript:{reference}: no such transcript file (a path, absolute or under {})",
            self.root.display()
        );
        Ok(())
    }

    /// The forms of `verified_by` (docs/memory.md "Record").
    pub(super) fn check_verified_by(&self, value: &str) -> Result<()> {
        let project = |what: &str| match self.project_ids() {
            Some((id, _)) => Ok(id.to_string()),
            None => usage(format!("{what} needs a project scope")),
        };
        if let Some(url) = value.strip_prefix("url:") {
            return check_url(url);
        }
        if let Some(reference) = value.strip_prefix("owner:transcript:") {
            return self.check_transcript(reference);
        }
        if let Some(id) = value.strip_prefix("owner:") {
            ensure!(
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()),
                "{value:?}: owner:<message id> or owner:transcript:<file>"
            );
        } else if let Some(task) = value.strip_prefix("task:") {
            // ^ `task:<project>#<n>`: a task its lead ran in another registered project.
            let (id, number) = match task.rsplit_once('#') {
                Some((name, number)) if !name.is_empty() && !number.is_empty() => {
                    let id = registered(name).ok_or_else(|| {
                        Error::Usage(format!("{value}: no registered project {name}"))
                    })?;
                    (id, number)
                }
                _ => (project("task:<n>")?, task),
            };
            let record = parse_task_number(number)
                .and_then(|n| TaskDir::open(&id, n))
                .and_then(|dir| dir.read_record())
                .map_err(|e| Error::Usage(format!("{value}: {e}")))?;
            ensure!(
                record.state == TaskState::Landed,
                "{value}: the task has not landed"
            );
        } else if let Some(id) = value.strip_prefix("check:") {
            let items = checks::read(&project("check:<id>")?)?;
            ensure!(
                items
                    .iter()
                    .any(|i| i.id == id && i.state == CheckState::Passed),
                "{value}: no passed check item {id}"
            );
        } else {
            let plain = Path::new(value)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
            ensure!(
                !value.is_empty() && plain,
                "{value:?}: use owner:<id>, owner:transcript:<file>, task:<n>, check:<id>, url:<https URL> or a relative path without .."
            );
            ensure!(
                inside(&self.root, value).is_some(),
                "{value}: no such path under {}",
                self.root.display()
            );
        }
        Ok(())
    }
}

fn registered(name: &str) -> Option<String> {
    let (config, _) = crate::config::global::GlobalConfig::load().ok()?;
    let project = config.projects.iter().find(|p| p.name == name)?;
    Some(project_id(&project.name, &project.path))
}

fn check_source(source: &str) -> Result<()> {
    if let Some(url) = source.strip_prefix("url:") {
        return check_url(url);
    }
    let known = ["msg:", "task:", "path:", "transcript:"].iter().any(|p| {
        let rest = source.strip_prefix(p);
        rest.is_some_and(|rest| !rest.trim().is_empty())
    });
    ensure!(
        known && !source.contains('\n'),
        "source {source:?}: use msg:<id>, task:<n>, path:<file>, url:<https URL> or transcript:<ref>"
    );
    Ok(())
}

/// Checked as text; nothing is fetched.
fn check_url(url: &str) -> Result<()> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return usage(format!("url:{url}: only http and https"));
    };
    ensure!(
        url.len() <= MAX_URL_BYTES && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "url:{url}: no spaces, no control characters, at most 2048 bytes"
    );
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let host_ok = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let port_ok =
        port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    ensure!(
        host_ok && port_ok,
        "url:{url}: no valid host (a name or an IPv4 address, no user name)"
    );
    Ok(())
}

fn check_description(text: &str) -> Result<String> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && !text.contains('\n') && text.len() <= MAX_DESCRIPTION_BYTES,
        "the description is one line of 1 to 512 bytes"
    );
    Ok(text.into())
}

/// Trimmed, empty ones dropped, no repeats, each passing `check`.
fn distinct(items: Vec<String>, check: impl Fn(&str) -> Result<()>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for item in items.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
        check(item)?;
        if !out.iter().any(|o| o == item) {
            out.push(item.into());
        }
    }
    Ok(out)
}

fn check_keywords(words: Vec<String>) -> Result<Vec<String>> {
    let out = distinct(words, |word| {
        ensure!(
            word.len() <= MAX_KEYWORD_BYTES && !word.contains('\n'),
            "a keyword is one line of at most 64 bytes"
        );
        Ok(())
    })?;
    ensure!(out.len() <= MAX_KEYWORDS, "at most 32 keywords");
    Ok(out)
}

/// Nothing git would read as an option or a pathspec magic (`-`, `:`).
fn check_paths(paths: Vec<String>) -> Result<Vec<String>> {
    let out = distinct(paths, |path| {
        let bad = path.starts_with(['/', '-', ':'])
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| part == "..");
        ensure!(
            !bad,
            "path {path:?}: relative to the project, no .., not starting with - or :"
        );
        Ok(())
    })?;
    ensure!(
        out.len() <= MAX_PATHS && out.iter().map(String::len).sum::<usize>() <= MAX_PATH_BYTES,
        "at most {MAX_PATHS} paths and {MAX_PATH_BYTES} bytes of them"
    );
    Ok(out)
}

/// `(scope, store folder)` of `default`, each project and each unbound name with a folder.
pub fn known_scopes(project_ids: &[String]) -> Vec<(String, PathBuf)> {
    let root = memory_root();
    let mut named: Vec<String> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| validate_scope(n).is_ok() && n != "default" && !project_ids.contains(n))
        .collect();
    named.sort();
    let unbound = |name: String| (name.clone(), root.join(name));
    let projects = project_ids
        .iter()
        .filter_map(|id| Some((id.clone(), project_dir(id).ok()?.join("memory"))));
    std::iter::once(unbound("default".into()))
        .chain(projects)
        .chain(named.into_iter().map(unbound))
        .collect()
}
