//! The skill store of one project: `tasks/<project-id>/skills/`. ref: docs/skills.md "Store"
//!
//! ```text
//! skills.jsonl            one line per op: the whole record after it
//! uses.jsonl              one line per pick, read or failed use
//! versions/<name>/v<N>.md every version's SKILL.md text, never rewritten
//! current/<name>/SKILL.md the served skills (active and stale), written only by `serve`
//! ```

use super::check::{self, Context};
use super::record::{fold, Folded, Line, Skill, State};
use super::uses::{rollup, Event, Usage, Use};
use crate::config::global::SkillsConfig;
use crate::fs_util::{private_dir, write_atomic, AtomicWrite};
use crate::jsonl_log::JsonlLog;
use crate::memory::{self, Error, Kind, Status};
use crate::workspace::now_unix_ms;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Error>;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const MAX_NAME_BYTES: usize = 64;
const MAX_LINE_BYTES: usize = 300;
const MAX_QUERY_BYTES: usize = 120;
/// A body line this long that memory also holds is a copy of knowledge.
const COPY_MIN_CHARS: usize = 40;

fn usage<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Usage(message.into()))
}

/// What a lead (or the retrospect routine) proposes.
#[derive(Debug, Clone)]
pub struct Draft {
    pub name: String,
    pub description: String,
    pub body: String,
    /// `wsx memory search` queries the procedure needs, by words, never by a copy of the records.
    pub memory: Vec<String>,
    pub sources: Vec<String>,
    pub reason: String,
}

/// A new version of a skill. `description` and `memory` keep the current ones when `None`.
#[derive(Debug, Clone)]
pub struct Revision {
    pub description: Option<String>,
    pub body: String,
    pub memory: Option<Vec<String>>,
    pub sources: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Swept {
    pub stale: Vec<String>,
    pub retired: Vec<String>,
    /// Served skills that failed the check or differ from their version: taken out of the index.
    pub refused: Vec<(String, String)>,
}

pub struct SkillStore {
    dir: PathBuf,
    log: JsonlLog,
    uses: JsonlLog,
    project_id: String,
    memory: memory::Store,
    context: Context,
    settings: SkillsConfig,
    /// Names the owner's own skills hold: a project skill never takes one.
    reserved: Vec<String>,
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn valid_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    match ok {
        true => Ok(()),
        false => usage(format!(
            "skill name {name:?}: a-z, 0-9 and -, at most {MAX_NAME_BYTES}, not starting with -"
        )),
    }
}

fn one_line(what: &str, text: &str, max: usize) -> Result<()> {
    match text.trim().is_empty() || text.contains('\n') || text.len() > max {
        true => usage(format!("{what}: one line of 1 to {max} bytes")),
        false => Ok(()),
    }
}

fn render(name: &str, description: &str, body: &str, memory: &[String]) -> String {
    let quoted = serde_json::to_string(description).unwrap_or_default();
    let mut text = format!(
        "---\nname: {name}\ndescription: {quoted}\n---\n\n{}\n",
        body.trim()
    );
    if !memory.is_empty() {
        text.push_str(
            "\n## Memory\n\nThis procedure relies on what the project's memory holds. Search it \
             before you act:\n\n",
        );
        for query in memory {
            text.push_str(&format!("- `wsx memory search \"{query}\"`\n"));
        }
    }
    text
}

fn normalized(line: &str) -> String {
    let line = line
        .trim()
        .trim_start_matches(|c: char| "-*>#. \t".contains(c) || c.is_ascii_digit());
    line.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl SkillStore {
    /// The store of the project `project_id` (registered as `name`, at `root`). `reserved` are
    /// the names of the owner's own skills.
    pub fn open(
        project_id: &str,
        name: &str,
        root: &Path,
        settings: SkillsConfig,
        reserved: Vec<String>,
    ) -> Result<Self> {
        let dir = crate::workspace::project_data_dir(project_id)
            .map_err(|e| Error::Usage(e.to_string()))?
            .join("skills");
        Ok(Self {
            log: JsonlLog::new(&dir, "skills.jsonl", "skills.lock"),
            uses: JsonlLog::new(&dir, "uses.jsonl", "skills.lock"),
            dir,
            project_id: project_id.into(),
            memory: memory::Store::project(project_id, name, root)?,
            context: Context::detect(root),
            settings,
            reserved,
        })
    }

    /// Where the served skills are: one folder per skill with its `SKILL.md`.
    pub fn current_dir(&self) -> PathBuf {
        self.dir.join("current")
    }

    fn version_file(&self, name: &str, version: u32) -> PathBuf {
        self.dir
            .join("versions")
            .join(name)
            .join(format!("v{version}.md"))
    }

    fn lock(&self) -> Result<File> {
        self.log
            .lock(true)?
            .ok_or_else(|| Error::Store("no skill store folder".into()))
    }

    fn load(&self) -> Result<Folded> {
        let folded = fold(&self.log.read()?);
        if folded.skipped > 0 {
            eprintln!(
                "wsx: skill: skipped {} unreadable line(s) in {}",
                folded.skipped,
                self.log.path().display()
            );
        }
        Ok(folded)
    }

    fn append(&self, op: &str, skill: &Skill) -> Result<()> {
        let line = Line {
            op: op.into(),
            skill: skill.clone(),
        };
        let bytes = serde_json::to_vec(&line).map_err(|e| Error::Store(e.to_string()))?;
        Ok(self.log.append(&[bytes])?)
    }

    // ---- reads

    pub fn get(&self, name: &str) -> Result<Skill> {
        self.load()?
            .skills
            .remove(name)
            .ok_or_else(|| Error::NotFound(format!("no skill {name}")))
    }

    pub fn list(&self, state: Option<State>) -> Result<Vec<Skill>> {
        Ok(self
            .load()?
            .skills
            .into_values()
            .filter(|s| state.is_none_or(|want| s.state == want))
            .collect())
    }

    /// Every recorded state of `name`, oldest first.
    pub fn history(&self, name: &str) -> Result<Vec<Skill>> {
        let lines: Vec<Skill> = self
            .load()?
            .lines
            .into_iter()
            .filter(|s| s.name == name)
            .collect();
        match lines.is_empty() {
            true => Err(Error::NotFound(format!("no skill {name}"))),
            false => Ok(lines),
        }
    }

    /// The text of one version, as served.
    pub fn text(&self, name: &str, version: u32) -> Result<String> {
        fs::read_to_string(self.version_file(name, version))
            .map_err(|_| Error::NotFound(format!("no version {version} of skill {name}")))
    }

    /// The runs of commands that `skills.evidence_sources` landed tasks of the project ran alike.
    pub fn evidence(&self) -> Vec<super::evidence::Candidate> {
        super::evidence::find(&self.project_id, self.settings.evidence_sources)
    }

    pub fn usage(&self) -> Result<BTreeMap<String, Usage>> {
        Ok(rollup(&self.uses.read()?))
    }

    // ---- the content check

    /// What a text of this skill breaks, as one refusal: the check of docs/skills.md plus the
    /// memory copy. `Ok` renders the file.
    pub fn check_content(
        &self,
        name: &str,
        description: &str,
        body: &str,
        memory: &[String],
        reason: &str,
    ) -> Result<String> {
        valid_name(name)?;
        one_line("description", description, MAX_LINE_BYTES)?;
        one_line("reason", reason, MAX_LINE_BYTES)?;
        if body.trim().is_empty() {
            return usage("the body is empty");
        }
        for query in memory {
            one_line("memory query", query, MAX_QUERY_BYTES)?;
            if query.contains(['"', '`']) {
                return usage("a memory query has no quote or backtick");
            }
        }
        let mut found = check::check("name", name, 0, &self.context);
        found.extend(check::check("description", description, 0, &self.context));
        found.extend(check::check("reason", reason, 0, &self.context));
        found.extend(check::check(
            "body",
            body,
            self.settings.body_bytes,
            &self.context,
        ));
        for query in memory {
            found.extend(check::check("memory", query, 0, &self.context));
        }
        if !found.is_empty() {
            let said: Vec<String> = found.iter().take(8).map(ToString::to_string).collect();
            return usage(format!("refused: {}", said.join("; ")));
        }
        if let Some(slug) = self.copied_memory(body)? {
            return usage(format!(
                "body line copies memory record {slug}: name its search in --memory instead"
            ));
        }
        Ok(render(name, description, body, memory))
    }

    /// The slug of an active memory record that holds a long line of `body` as its own.
    fn copied_memory(&self, body: &str) -> Result<Option<String>> {
        let lines: HashSet<String> = body
            .lines()
            .map(normalized)
            .filter(|l| l.chars().count() >= COPY_MIN_CHARS)
            .collect();
        if lines.is_empty() {
            return Ok(None);
        }
        for record in self.memory.records()? {
            if record.status != Status::Active || !matches!(record.kind, Kind::Rule | Kind::Fact) {
                continue;
            }
            let whole = std::iter::once(normalized(&record.text));
            let held = whole.chain(record.text.lines().map(normalized));
            if held.into_iter().any(|l| lines.contains(&l)) {
                return Ok(Some(record.slug));
            }
        }
        Ok(None)
    }

    /// Each source is `task:<n>` of a task of this project or `msg:<id>`; `min` distinct ones.
    fn check_sources(&self, sources: &[String], min: usize) -> Result<()> {
        for source in sources {
            if let Some(n) = source.strip_prefix("task:") {
                let number = crate::workspace::parse_task_number(n)
                    .map_err(|e| Error::Usage(format!("{source}: {e}")))?;
                let exists = crate::workspace::proposal_exists(&self.project_id, number)
                    .map_err(|e| Error::Usage(format!("{source}: {e:#}")))?;
                if !exists {
                    return usage(format!(
                        "{source}: no proposal of this project has that number"
                    ));
                }
            } else if !source
                .strip_prefix("msg:")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            {
                return usage(format!("source {source:?}: task:<n> or msg:<id>"));
            }
        }
        let distinct: BTreeSet<&String> = sources.iter().collect();
        match distinct.len() >= min {
            true => Ok(()),
            false => usage(format!(
                "{} distinct source(s); a repeated workflow needs {min} (tasks or lead turns)",
                distinct.len()
            )),
        }
    }

    /// `owner:<message id>`, or `rule:<slug>` of an active memory rule that names skills.
    fn check_activation(&self, by: &str) -> Result<()> {
        if let Some(id) = by.strip_prefix("owner:") {
            return match !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
                true => Ok(()),
                false => usage(format!("{by:?}: owner:<message id>")),
            };
        }
        let Some(slug) = by.strip_prefix("rule:") else {
            return usage(format!("{by:?}: owner:<message id> or rule:<slug>"));
        };
        let rule = self
            .memory
            .get(slug)
            .map_err(|_| Error::Usage(format!("{by}: no such rule in this project's memory")))?;
        match rule.kind == Kind::Rule
            && rule.status == Status::Active
            && rule.text.to_lowercase().contains("skill")
        {
            true => Ok(()),
            false => usage(format!("{by}: an active rule that names skills is needed")),
        }
    }

    // ---- lifecycle

    pub fn propose(&self, draft: Draft) -> Result<Skill> {
        valid_name(&draft.name)?;
        if self.reserved.contains(&draft.name) {
            return usage(format!(
                "{}: the owner has a skill of that name; a project skill takes another",
                draft.name
            ));
        }
        self.check_sources(&draft.sources, self.settings.evidence_sources.max(1))?;
        let text = self.check_content(
            &draft.name,
            &draft.description,
            &draft.body,
            &draft.memory,
            &draft.reason,
        )?;
        let _lock = self.lock()?;
        let folded = self.load()?;
        if folded.skills.contains_key(&draft.name) {
            return usage(format!("skill {} exists; use revise", draft.name));
        }
        let now = now_unix_ms();
        let skill = Skill {
            name: draft.name,
            state: State::Draft,
            version: 1,
            description: draft.description,
            memory: draft.memory,
            sources: draft.sources,
            reason: draft.reason,
            replaced_by: None,
            activated_by: None,
            digest: digest(&text),
            updated: now,
            since: now,
        };
        self.write_version(&skill.name, 1, &text)?;
        self.append("propose", &skill)?;
        Ok(skill)
    }

    /// A draft becomes active on the owner's word or a rule of theirs.
    pub fn activate(&self, name: &str, by: &str) -> Result<Skill> {
        self.check_activation(by)?;
        let _lock = self.lock()?;
        let folded = self.load()?;
        let mut skill = self.of(&folded, name)?;
        if skill.state != State::Draft {
            return usage(format!(
                "{name} is {}: only a draft is activated",
                skill.state.as_str()
            ));
        }
        self.sound(&skill)?;
        let now = now_unix_ms();
        (skill.state, skill.activated_by, skill.updated, skill.since) =
            (State::Active, Some(by.into()), now, now);
        self.append("activate", &skill)?;
        self.serve_in(&self.load()?)?;
        Ok(skill)
    }

    pub fn revise(&self, name: &str, revision: Revision) -> Result<Skill> {
        self.check_sources(&revision.sources, 1)?;
        let _lock = self.lock()?;
        let folded = self.load()?;
        let mut skill = self.of(&folded, name)?;
        if skill.state == State::Retired {
            return usage(format!("{name} is retired: restore it first"));
        }
        let description = revision
            .description
            .unwrap_or_else(|| skill.description.clone());
        let memory = revision.memory.unwrap_or_else(|| skill.memory.clone());
        let text = self.check_content(
            name,
            &description,
            &revision.body,
            &memory,
            &revision.reason,
        )?;
        let now = now_unix_ms();
        skill.version += 1;
        match skill.state {
            State::Stale => (skill.state, skill.since) = (State::Active, now),
            // ^ A revised draft is worked on: its idle time starts again.
            State::Draft => skill.since = now,
            State::Active | State::Retired => {}
        }
        (skill.description, skill.memory, skill.sources) = (description, memory, revision.sources);
        (skill.reason, skill.digest, skill.updated) = (revision.reason, digest(&text), now);
        self.write_version(name, skill.version, &text)?;
        self.append("revise", &skill)?;
        self.serve_in(&self.load()?)?;
        Ok(skill)
    }

    pub fn retire(&self, name: &str, reason: &str, replaced_by: Option<&str>) -> Result<Skill> {
        one_line("reason", reason, MAX_LINE_BYTES)?;
        let _lock = self.lock()?;
        let folded = self.load()?;
        let mut skill = self.of(&folded, name)?;
        if skill.state == State::Retired {
            return usage(format!("{name} is retired already"));
        }
        if let Some(other) = replaced_by {
            if other == name || !folded.skills.contains_key(other) {
                return usage(format!(
                    "replaced-by {other}: another skill of this project"
                ));
            }
        }
        let now = now_unix_ms();
        (skill.state, skill.reason, skill.updated, skill.since) =
            (State::Retired, reason.into(), now, now);
        skill.replaced_by = replaced_by.map(Into::into);
        self.append("retire", &skill)?;
        self.serve_in(&self.load()?)?;
        Ok(skill)
    }

    /// A retired skill returns: active when it was ever activated, else a draft.
    pub fn restore(&self, name: &str, reason: &str) -> Result<Skill> {
        one_line("reason", reason, MAX_LINE_BYTES)?;
        let _lock = self.lock()?;
        let folded = self.load()?;
        let mut skill = self.of(&folded, name)?;
        if skill.state != State::Retired {
            return usage(format!(
                "{name} is {}: only a retired skill is restored",
                skill.state.as_str()
            ));
        }
        self.sound(&skill)?;
        let now = now_unix_ms();
        skill.state = if skill.activated_by.is_some() {
            State::Active
        } else {
            State::Draft
        };
        (skill.reason, skill.replaced_by, skill.updated, skill.since) =
            (reason.into(), None, now, now);
        self.append("restore", &skill)?;
        self.serve_in(&self.load()?)?;
        Ok(skill)
    }

    /// Count a use of a served skill; a read brings a stale one back. Other names (the owner's
    /// own skills) and skills out of the index are not counted: `false`.
    pub fn note_use(&self, now: u64, kind: Use, name: &str, task: u32, step: &str) -> Result<bool> {
        let _lock = self.lock()?;
        let folded = self.load()?;
        let Some(mut skill) = folded
            .skills
            .get(name)
            .filter(|s| s.state.served())
            .cloned()
        else {
            return Ok(false);
        };
        let event = Event {
            ms: now,
            name: name.into(),
            version: skill.version,
            kind,
            task,
            step: step.into(),
        };
        let bytes = serde_json::to_vec(&event).map_err(|e| Error::Store(e.to_string()))?;
        self.uses.append(&[bytes])?;
        if kind == Use::Read && skill.state == State::Stale {
            (skill.state, skill.updated, skill.since) = (State::Active, now, now);
            self.append("revive", &skill)?;
        }
        Ok(true)
    }

    /// Stale what no one picked or read for `stale_days`, retire what stayed stale as long again
    /// and a draft no one activated; then make the index what the store holds. `now` is unix ms.
    pub fn sweep(&self, now: u64) -> Result<Swept> {
        let _lock = self.lock()?;
        let folded = self.load()?;
        let usage = rollup(&self.uses.read()?);
        let limit = u64::from(self.settings.stale_days) * DAY_MS;
        let mut swept = Swept::default();
        for skill in folded.skills.values() {
            let used = usage.get(&skill.name).map_or(0, Usage::last_used);
            let idle = now.saturating_sub(skill.since.max(used));
            if limit == 0 || idle <= limit {
                continue;
            }
            let mut next = skill.clone();
            let (op, why) = match skill.state {
                State::Active => {
                    swept.stale.push(skill.name.clone());
                    next.state = State::Stale;
                    (
                        "stale",
                        format!("no pick or read for {} days", self.settings.stale_days),
                    )
                }
                State::Stale | State::Draft => {
                    swept.retired.push(skill.name.clone());
                    next.state = State::Retired;
                    (
                        "retire",
                        format!("idle for {} more days", self.settings.stale_days),
                    )
                }
                State::Retired => continue,
            };
            (next.reason, next.updated, next.since) = (why, now, now);
            self.append(op, &next)?;
        }
        swept.refused = self.serve_in(&self.load()?)?;
        Ok(swept)
    }

    /// Make `current/` the skills that are served and sound; the refused ones, with why.
    pub fn serve(&self) -> Result<Vec<(String, String)>> {
        let _lock = self.lock()?;
        self.serve_in(&self.load()?)
    }

    // ---- files

    fn of(&self, folded: &Folded, name: &str) -> Result<Skill> {
        folded
            .skills
            .get(name)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("no skill {name}")))
    }

    fn write_version(&self, name: &str, version: u32, text: &str) -> Result<()> {
        let file = self.version_file(name, version);
        if let Some(parent) = file.parent() {
            private_dir(parent)?;
        }
        write_atomic(&file, text.as_bytes(), AtomicWrite::replace().mode(0o600))?;
        Ok(())
    }

    /// The current version's text when it is still what was checked and passes the check now.
    fn sound(&self, skill: &Skill) -> Result<String> {
        let text = self.text(&skill.name, skill.version)?;
        if digest(&text) != skill.digest {
            return usage(format!(
                "{}: its file differs from the version that was checked",
                skill.name
            ));
        }
        let found = check::check("skill", &text, 0, &self.context);
        match found.is_empty() {
            true => Ok(text),
            false => {
                let said: Vec<String> = found.iter().take(4).map(ToString::to_string).collect();
                usage(format!("{}: {}", skill.name, said.join("; ")))
            }
        }
    }

    fn serve_in(&self, folded: &Folded) -> Result<Vec<(String, String)>> {
        let current = self.current_dir();
        private_dir(&current)?;
        let mut keep = BTreeSet::new();
        let mut refused = Vec::new();
        for skill in folded.skills.values().filter(|s| s.state.served()) {
            match self.sound(skill) {
                Ok(text) => {
                    let file = current.join(&skill.name).join("SKILL.md");
                    if fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
                        private_dir(&current.join(&skill.name))?;
                        write_atomic(&file, text.as_bytes(), AtomicWrite::replace().mode(0o600))?;
                    }
                    keep.insert(skill.name.clone());
                }
                Err(why) => refused.push((skill.name.clone(), why.to_string())),
            }
        }
        for entry in fs::read_dir(&current)?.flatten() {
            if !keep.contains(entry.file_name().to_string_lossy().as_ref()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        Ok(refused)
    }
}
