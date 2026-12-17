//! Which of the owner's skills a workflow step uses: wsx decides, from the installed skills'
//! own text, the task's files and diff, and the flows of tasks that landed cleanly. No model
//! call; the ranker is the memory search's BM25. ref: docs/design/skill-routing/README.md

use crate::memory::index::{rank, terms, tokens};
use crate::memory::{manage, Kind, NewRecord, Patch, Status, Store};
use crate::model::workspace::WorkflowStep;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A skill needs this share of the best score its query could give, and this share of the best
/// skill's score: the second one keeps a near miss out of a step that has a clear skill.
const CUTOFF: f64 = 0.2;
const RELATIVE: f64 = 0.7;
/// Most skills a step gets.
const MAX_PICKS: usize = 3;
/// A flow skill joins a step after this many clean landings ran it there.
const FLOW_MIN: usize = 2;
/// Landings a flow record keeps.
const FLOW_LINES: usize = 5;
const FLOW_SOURCE_PREFIX: &str = "skill-flow-";

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// The extensions its description writes (`.tsx`): a path ending in one is its work.
    pub exts: Vec<String>,
    /// One of the project's own skills (`wsx_core::skill`), not the owner's.
    pub project: bool,
}

impl Skill {
    /// Same description, same skill, whatever its name is now.
    fn digest(&self) -> String {
        let mut words: Vec<String> = tokens(&self.description).into_iter().collect();
        words.sort();
        let hash = words.join(" ").bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        format!("{hash:016x}")[..8].to_string()
    }

    fn text(&self) -> String {
        format!("{} {}", self.name, self.description)
    }
}

/// The skills found under a skills folder: each `<name>/SKILL.md` with a `description`. Read at
/// every routing, so a rename or a removal is seen at once.
#[derive(Debug, Default)]
pub struct Index(Vec<Skill>);

#[derive(Deserialize)]
struct Front {
    #[serde(default)]
    description: String,
}

impl Index {
    pub fn scan(dir: &Path) -> Self {
        let mut skills: Vec<Skill> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let text = std::fs::read_to_string(entry.path().join("SKILL.md")).ok()?;
                let front = text.strip_prefix("---")?.split("\n---").next()?;
                let front: Front = yaml_serde::from_str(front).ok()?;
                let exts = front
                    .description
                    .split(|c: char| c.is_whitespace() || ",;()\"`".contains(c))
                    .filter(|word| {
                        word.len() > 1
                            && word.starts_with('.')
                            && word[1..].bytes().all(|b| b.is_ascii_alphanumeric())
                    })
                    .map(str::to_string)
                    .collect();
                Some(Skill {
                    name,
                    description: front.description,
                    exts,
                    project: false,
                })
            })
            .collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        Self(skills)
    }

    /// The skills of the project's folder joined to this index: the owner's skill of a name
    /// wins over a project skill of the same name.
    pub fn with_project(mut self, dir: &Path) -> Self {
        for mut skill in Self::scan(dir).0 {
            if self.get(&skill.name).is_none() {
                skill.project = true;
                self.0.push(skill);
            }
        }
        self.0.sort_by(|a, b| a.name.cmp(&b.name));
        self
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.0.iter().find(|skill| skill.name == name)
    }

    /// The skills of the best scores for `words`: over `CUTOFF` of the bound and of
    /// `RELATIVE` of the best, best first, with the terms each matched.
    fn ranked(&self, words: &str) -> Vec<(&Skill, String)> {
        let Ok(terms) = terms(words) else {
            return Vec::new();
        };
        let texts: Vec<String> = self.0.iter().map(Skill::text).collect();
        let ranked = rank(texts.iter().map(String::as_str), &terms);
        let best = ranked.scored.iter().map(|(s, _)| *s).fold(0.0, f64::max);
        let mut hits: Vec<(f64, usize)> = ranked
            .scored
            .into_iter()
            .filter(|(score, _)| score / ranked.bound >= CUTOFF && *score >= best * RELATIVE)
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter()
            .map(|(_, at)| {
                let have = tokens(&texts[at]);
                let matched: Vec<&str> = terms
                    .iter()
                    .filter(|term| have.contains(*term))
                    .map(String::as_str)
                    .collect();
                (&self.0[at], matched.join(", "))
            })
            .collect()
    }
}

/// What a step is for. Its name decides, else the words of its prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Context,
    Plan,
    Build,
    Review,
    Memo,
    Other,
}

impl Stage {
    pub fn of(step: &WorkflowStep) -> Self {
        let named = |words: &str| {
            let name = step.name.to_lowercase();
            words.split(' ').any(|word| name == word)
        };
        let said = tokens(&step.prompt);
        let says = |words: &str| words.split(' ').any(|word| said.contains(word));
        // ^ The words of a prompt decide in this order: "implement the plan" is a build.
        for (stage, words) in Self::WORDS {
            if named(words) {
                return stage;
            }
        }
        for (stage, words) in Self::WORDS {
            if says(words) {
                return stage;
            }
        }
        Self::Other
    }

    const WORDS: [(Stage, &'static str); 5] = [
        (Stage::Review, "review vet"),
        (Stage::Memo, "memo"),
        (Stage::Context, "context recall"),
        (Stage::Build, "build implement"),
        (Stage::Plan, "plan"),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Plan => "plan",
            Self::Build => "build",
            Self::Review => "review",
            Self::Memo => "memo",
            Self::Other => "other",
        }
    }

    /// What the stage asks of a skill, in the words skill descriptions use; none for an
    /// unknown stage, whose own prompt is the query.
    fn words(self) -> Option<&'static str> {
        Some(match self {
            Self::Context => "load project context knowledge recall prior decisions",
            Self::Plan => "implementation job code plan",
            Self::Build => "implementation job code",
            Self::Review => "review finished change diff",
            Self::Memo => "save durable knowledge decisions",
            Self::Other => return None,
        })
    }

    /// Only a step that changes or checks the work takes the skills of its kind.
    fn takes_kinds(self) -> bool {
        matches!(self, Self::Build | Self::Review)
    }
}

/// The kinds of work the `paths` (globs of `--files`, or the diff) are, `ui` before `test`: the
/// cap of picks drops the later one.
pub fn kinds(paths: &[String]) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = Vec::new();
    for path in paths.iter().filter(|path| !path.starts_with("docs/")) {
        let parts: Vec<&str> = path.split('/').collect();
        let file = parts.last().copied().unwrap_or_default();
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        let dirs = &parts[..parts.len().saturating_sub(1)];
        let in_dir = |names: &[&str]| dirs.iter().any(|dir| names.contains(dir));
        // ^ Words a person reads also live in files named for them (`status.rs`, `strings.json`).
        if in_dir(&[
            "ui",
            "web",
            "views",
            "components",
            "pages",
            "tui",
            "i18n",
            "locales",
        ]) || ["tsx", "jsx", "vue", "svelte", "css", "scss", "html"].contains(&ext)
            || ["status", "messages", "strings", "labels", "words"].contains(&stem)
        {
            found.push("ui");
        }
        if in_dir(&["tests", "test", "__tests__"])
            || stem == "tests"
            || ["_test", "_tests", ".test", ".spec"]
                .iter()
                .any(|end| stem.ends_with(end))
        {
            found.push("test");
        }
    }
    found.sort_by_key(|kind| *kind != "ui");
    found.dedup();
    found
}

fn kind_words(kind: &str) -> &'static str {
    match kind {
        "ui" => "ui view layout screen",
        _ => "tests verification regression scenarios",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub skill: String,
    pub why: String,
    /// The step's own skill (named by it, or of its stage), not one of its kind of work or of
    /// a flow: what the review proof asks of a read at any step.
    #[serde(default)]
    pub own: bool,
    /// A skill of the project, in its own folder (`note`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project: bool,
}

/// What a task's step got and what its worker read, kept in the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepSkills {
    pub step: String,
    pub picked: Vec<Pick>,
    /// The kinds of work the step was routed for: the key of its flow, as saved and as read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
}

/// `TaskRecord.skills` as stored: a record from before skill routing holds the old
/// `task new --skills` names (removed in 5ed4bda7) under the same key, which say nothing now
/// and are dropped, so the record still reads.
pub fn read_steps<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<StepSkills>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Step(StepSkills),
        Name(#[allow(dead_code)] String),
    }
    Ok(Vec::<Stored>::deserialize(deserializer)?
        .into_iter()
        .filter_map(|stored| match stored {
            Stored::Step(step) => Some(step),
            Stored::Name(_) => None,
        })
        .collect())
}

/// One clean landing of a kind of work: the skills its worker read at a stage, each as
/// `name@digest` of its description.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowLine(Vec<(String, String)>);

fn slug(kinds: &[&str], stage: Stage) -> String {
    let kinds = match kinds.is_empty() {
        true => "plain".to_string(),
        false => kinds.join("-"),
    };
    format!("{FLOW_SOURCE_PREFIX}{kinds}-{}", stage.as_str())
}

fn parse_flow(text: &str) -> Vec<FlowLine> {
    text.lines()
        .map(|line| {
            FlowLine(
                line.split_whitespace()
                    .skip(1)
                    .filter_map(|word| word.split_once('@'))
                    .map(|(name, digest)| (name.to_string(), digest.to_string()))
                    .collect(),
            )
        })
        .collect()
}

/// The clean landings of this kind of work at this stage; none without a store or a record.
pub fn flows(store: Option<&Store>, kinds: &[&str], stage: Stage) -> Vec<FlowLine> {
    store
        .and_then(|store| store.get(&slug(kinds, stage)).ok())
        .filter(|record| record.status == Status::Active)
        .map_or_else(Vec::new, |record| parse_flow(&record.text))
}

/// The step's skills and the lines to tell the log: a skill that is gone.
#[derive(Debug, Default, PartialEq)]
pub struct Routed {
    pub picks: Vec<Pick>,
    pub notices: Vec<String>,
}

/// The skills of `step` for a task whose work is `paths`: the ones the step names, else the
/// stage's; at build and review also the skills of the work's kinds and of its extensions;
/// then those that clean landings ran there. At most `MAX_PICKS`, each with its reason.
pub fn route(index: &Index, step: &WorkflowStep, paths: &[String], flows: &[FlowLine]) -> Routed {
    let stage = Stage::of(step);
    let mut routed = Routed::default();
    let add = |picks: &mut Vec<Pick>, skill: &str, why: String, own: bool| {
        if !picks.iter().any(|pick| pick.skill == skill) {
            picks.push(Pick {
                skill: skill.to_string(),
                why,
                own,
                project: index.get(skill).is_some_and(|s| s.project),
            });
        }
    };
    for name in step.skills() {
        match index.get(name) {
            Some(_) => add(&mut routed.picks, name, "the step names it".into(), true),
            None => routed.notices.push(format!(
                "step {:?} names /{name}, which is not installed: left out",
                step.name
            )),
        }
    }
    if routed.picks.is_empty() {
        let words = match stage.words() {
            Some(words) => words.to_string(),
            None => step.prompt.replace("owner:", ""),
        };
        for (skill, matched) in index.ranked(&words) {
            add(
                &mut routed.picks,
                &skill.name,
                format!("{} step: {matched}", stage.as_str()),
                true,
            );
        }
    }
    if stage.takes_kinds() {
        for kind in kinds(paths) {
            for (skill, matched) in index.ranked(kind_words(kind)) {
                add(
                    &mut routed.picks,
                    &skill.name,
                    format!("{kind} work: {matched}"),
                    false,
                );
            }
        }
        for skill in &index.0 {
            if let Some(path) = paths
                .iter()
                .find(|path| skill.exts.iter().any(|ext| path.ends_with(ext.as_str())))
            {
                add(
                    &mut routed.picks,
                    &skill.name,
                    format!("its description names the extension of {path}"),
                    false,
                );
            }
        }
    }
    let mut ran: Vec<(String, usize)> = Vec::new();
    for line in flows {
        for (name, digest) in &line.0 {
            match index
                .0
                .iter()
                .find(|s| &s.name == name && &s.digest() == digest)
            {
                Some(skill) => bump(&mut ran, &skill.name),
                None => match index.0.iter().find(|skill| &skill.digest() == digest) {
                    // ^ A skill renamed with its description kept.
                    Some(skill) => bump(&mut ran, &skill.name),
                    None if index.get(name).is_some() => bump(&mut ran, name),
                    None => {
                        let note = format!("skill /{name} is gone: left out of the flows");
                        if !routed.notices.contains(&note) {
                            routed.notices.push(note);
                        }
                    }
                },
            }
        }
    }
    ran.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (name, count) in ran.into_iter().filter(|(_, count)| *count >= FLOW_MIN) {
        add(
            &mut routed.picks,
            &name,
            format!("it ran here in {count} clean landings"),
            false,
        );
    }
    // ^ A skill that is an entry to another picked one (its description names it) is left out.
    let picked: Vec<String> = routed.picks.iter().map(|p| p.skill.clone()).collect();
    routed.picks.retain(|pick| {
        let have = tokens(
            &index
                .get(&pick.skill)
                .map_or_else(String::new, |s| s.description.clone()),
        );
        !picked
            .iter()
            .any(|other| other != &pick.skill && have.contains(other))
    });
    routed.picks.truncate(MAX_PICKS);
    routed
}

fn bump(ran: &mut Vec<(String, usize)>, name: &str) {
    match ran.iter_mut().find(|(have, _)| have == name) {
        Some((_, count)) => *count += 1,
        None => ran.push((name.to_string(), 1)),
    }
}

/// Add a clean landing to the flow of `kinds` at `stage`: the skills read at its steps of that
/// stage, as the index knows them. Nothing when none was read. The record keeps the last
/// `FLOW_LINES` landings.
pub fn record_flow(
    store: &Store,
    index: &Index,
    task: u32,
    kinds: &[&str],
    stage: Stage,
    read: &[String],
) -> Result<(), crate::memory::Error> {
    // ^ A skill read in two steps of the stage is one run of it: a landing counts once.
    let mut known: Vec<String> = read
        .iter()
        .filter_map(|name| index.get(name))
        .map(|skill| format!("{}@{}", skill.name, skill.digest()))
        .collect();
    let mut seen = std::collections::HashSet::new();
    known.retain(|word| seen.insert(word.clone()));
    if known.is_empty() {
        return Ok(());
    }
    let line = format!("t{task} {}", known.join(" "));
    let slug = slug(kinds, stage);
    let source = format!("task:{task}");
    match store.get(&slug) {
        Ok(old) => {
            let mut lines: Vec<&str> = old
                .text
                .lines()
                .filter(|l| l.split(' ').next() != line.split(' ').next())
                .collect();
            lines.push(&line);
            let skip = lines.len().saturating_sub(FLOW_LINES);
            manage::update(
                store,
                Patch {
                    slug,
                    text: Some(lines[skip..].join("\n")),
                    source,
                    ..Patch::default()
                },
            )?;
        }
        Err(_) => {
            manage::add(
                store,
                NewRecord {
                    kind: Kind::Fact,
                    slug,
                    text: line,
                    title: Some(format!(
                        "skills that ran in {} work at {}",
                        kinds.join(" "),
                        stage.as_str()
                    )),
                    source,
                    verified_by: Some(format!("task:{task}")),
                    commit: None,
                    description: None,
                    keywords: Vec::new(),
                    paths: Vec::new(),
                    words: None,
                },
                None,
            )?;
        }
    }
    Ok(())
}

/// The sentence a step's turn gets: the picked skills' files and why. `dir` holds the owner's
/// skills, `project_dir` the project's.
pub fn note(dir: &Path, project_dir: &Path, picks: &[Pick]) -> Option<String> {
    (!picks.is_empty()).then(|| {
        let files: Vec<String> = picks
            .iter()
            .map(|pick| {
                let from = if pick.project { project_dir } else { dir };
                format!(
                    "`{}/SKILL.md` ({})",
                    from.join(&pick.skill).display(),
                    pick.why
                )
            })
            .collect();
        format!(
            "Skills for this step, chosen by wsx: read each before you start: {}.",
            files.join("; ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Record {
        #[serde(default, deserialize_with = "read_steps")]
        skills: Vec<StepSkills>,
    }

    /// A record written before skill routing (`"skills": ["<name>"]`) still reads; a routed
    /// step reads whole.
    #[test]
    fn old_skill_names_read_as_no_steps() {
        let old: Record = serde_json::from_str(r#"{"skills":["ui-view-standards"]}"#).unwrap();
        assert!(old.skills.is_empty());
        let new: Record = serde_json::from_str(
            r#"{"skills":[{"step":"review","picked":[{"skill":"vet","why":"named"}],"read":["vet"]}]}"#,
        )
        .unwrap();
        assert_eq!(new.skills[0].step, "review");
        assert_eq!(new.skills[0].read, ["vet"]);
    }
}
