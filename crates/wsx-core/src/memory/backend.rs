//! What answers a search: the engine that ranks a scope (the built-in BM25 over its records and
//! transcripts, or `ir`) and an external program that adds hits. Some engine always answers.
//! ref: docs/memory.md "Search backend"

use super::index::{self, Doc, Kind, Target};
use super::ir::Ir;
use super::record::{self, Record, Status, EXCERPT_CHARS};
use super::store::{Error, Store};
use crate::config::global::{GlobalConfig, MemoryConfig, MemoryEngine};
use crate::process::{run_bounded, Bound, Options, Stderr};
use crate::task::chat_host::QUOTE_REF;
use crate::task::text::first_line;
use anyhow::bail;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::str::FromStr;
use std::time::Duration;

const BACKEND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ANSWER_BYTES: usize = 4 << 20;
const RECALL_POOL: usize = 20;
const RECALL_KEEP: usize = 5;

/// A hit of the contract and of `wsx chat search` (docs/memory.md "Hit").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub slug: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub path: String,
    pub kind: String,
    #[serde(default = "active")]
    pub status: String,
    pub score: f64,
    #[serde(default)]
    pub excerpt: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn active() -> String {
    Status::Active.as_str().into()
}

/// A record kind or a transcript kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindFilter(String);

impl FromStr for KindFilter {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, String> {
        let records = record::Kind::ALL.iter().map(|kind| kind.as_str());
        let lines = Kind::ALL.iter().map(|kind| kind.as_str());
        let kinds: Vec<&str> = records.chain(lines).collect();
        match kinds.contains(&value) {
            true => Ok(Self(value.into())),
            false => Err(format!("kind {value:?}: use {}", kinds.join(", "))),
        }
    }
}

impl KindFilter {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub struct Query {
    pub words: String,
    pub limit: usize,
    pub include_inactive: bool,
    pub kind: Option<KindFilter>,
}

impl Query {
    fn takes(&self, kind: &str, status: &str) -> bool {
        (self.include_inactive || status == Status::Active.as_str())
            && self.kind.as_ref().is_none_or(|k| k.0 == kind)
    }
}

/// What a backend declares in `status`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flags {
    pub network: bool,
    pub model: bool,
}

pub struct Engines {
    engine: Engine,
    /// The external program; empty is none.
    backend: Vec<String>,
}

enum Engine {
    Builtin,
    Ir(Ir),
    /// `ir` is configured and cannot run: why.
    Missing(String),
}

impl Engines {
    pub fn configured() -> Self {
        let config = GlobalConfig::load().map_or_else(
            |error| {
                eprintln!("wsx: cannot read the config ({error:#}); the built-in index answers");
                MemoryConfig::default()
            },
            |(config, _)| config.memory,
        );
        let engine = match config.engine {
            MemoryEngine::Builtin => Engine::Builtin,
            MemoryEngine::Ir => {
                Ir::open().map_or_else(|e| Engine::Missing(e.to_string()), Engine::Ir)
            }
        };
        Self {
            engine,
            backend: config.backend,
        }
    }

    /// ir's answer, or the notice, if any, with which the built-in must answer. A usage error
    /// is the caller's.
    fn ir<T>(
        &self,
        run: impl FnOnce(&Ir) -> Result<T, Error>,
    ) -> Result<Result<T, Option<String>>, Error> {
        let why = match &self.engine {
            Engine::Builtin => return Ok(Err(None)),
            Engine::Missing(why) => why.clone(),
            Engine::Ir(ir) => match run(ir) {
                Ok(done) => return Ok(Ok(done)),
                Err(error @ Error::Usage(_)) => return Err(error),
                Err(error) => error.to_string(),
            },
        };
        Ok(Err(Some(format!(
            "memory engine ir unavailable ({why}); the built-in answered"
        ))))
    }
}

/// BM25 over the records and transcripts, each score over the most the query could score.
fn builtin(store: &Store, query: &Query) -> Result<Vec<Hit>, Error> {
    let terms =
        index::terms(&query.words).map_err(|_| Error::Usage("the query has no words".into()))?;
    let records = store.records()?;
    let target = store.transcripts();
    let docs = target.as_ref().map_or_else(Vec::new, |target| {
        index::gather(target, false, true).unwrap_or_else(|error| {
            eprintln!(
                "wsx: memory: transcripts of {} not searched: {error:#}",
                target.name
            );
            Vec::new()
        })
    });
    let texts: Vec<String> = records.iter().map(searchable).collect();
    let texts = texts.iter().map(String::as_str);
    let lines = docs.iter().map(|d| d.text.as_str());
    let doc = |at: usize| &docs[at - records.len()];
    // ^ Filters apply after the ranking: an inactive record still counts in the word statistics.
    let mut scored = index::unit(index::rank(texts.chain(lines), &terms));
    scored.retain(|(_, at)| match records.get(*at) {
        Some(r) => query.takes(r.kind.as_str(), r.status.as_str()),
        None => query.takes(doc(*at).kind.as_str(), Status::Active.as_str()),
    });
    let newest = |at: usize| records.get(at).map_or_else(|| doc(at).at, |r| r.updated);
    Ok(best(scored, newest, query.limit)
        .into_iter()
        .filter_map(|(score, at)| match records.get(at) {
            Some(r) => Some(record_hit(store, r, score)),
            None => target
                .as_ref()
                .map(|target| line_hit(store.scope(), target, doc(at), score, Some(&target.name))),
        })
        .collect())
}

pub(super) fn searchable(r: &Record) -> String {
    format!(
        "{} {} {} {} {}",
        r.slug,
        r.title.as_deref().unwrap_or(""),
        r.description.as_deref().unwrap_or(""),
        r.keywords.join(" "),
        r.text
    )
}

/// The keys of a hit that hold something.
fn present(value: Value) -> Map<String, Value> {
    let mut map: Map<String, Value> = serde_json::from_value(value).unwrap_or_default();
    map.retain(|_, v| !v.is_null());
    map
}

fn excerpt(text: &str) -> String {
    text.chars().take(EXCERPT_CHARS).collect()
}

pub(super) fn record_hit(store: &Store, r: &Record, score: f64) -> Hit {
    Hit {
        slug: r.slug.clone(),
        scope: store.scope().into(),
        path: store.log_path().display().to_string(),
        kind: r.kind.as_str().into(),
        status: r.status.as_str().into(),
        score,
        excerpt: excerpt(&r.text),
        extra: present(json!({
            "description": r.description,
            "keywords": (!r.keywords.is_empty()).then_some(&r.keywords),
        })),
    }
}

/// A transcript line as a hit. `current` is the asker's project, whose main chat it can quote.
pub(super) fn line_hit(
    scope: &str,
    target: &Target,
    doc: &Doc,
    score: f64,
    current: Option<&str>,
) -> Hit {
    let project = target.name.as_str();
    // ^ The main chat's hits carry no chat name.
    let main = crate::task::store::main_chat(&target.project_id);
    let chat = Some(doc.chat.as_str()).filter(|c| !c.is_empty() && main.as_deref() != Some(c));
    let said = doc
        .id
        .filter(|_| matches!(doc.kind, Kind::Message | Kind::Reply));
    let reference = match (said, doc.kind, doc.task) {
        (Some(id), ..) => match chat {
            Some(chat) => format!("{project}:{chat}:{id}"),
            None => format!("{project}:{id}"),
        },
        (_, Kind::Decision, _) => format!("{project}:notes/decisions.md"),
        (_, Kind::Memo, _) => format!("{project}:notes/context.md"),
        (_, _, Some(task)) => format!("{project}#{task}"),
        _ => project.to_string(),
    };
    let quote = said.filter(|_| chat.is_none() && current == Some(project));
    Hit {
        extra: present(json!({
            "project": project,
            "chat": chat,
            "id": doc.id,
            "task": doc.task,
            "outcome": doc.task.and_then(|task| index::outcome(target, task)),
            "unix_ms": doc.at,
            "by": doc.by,
            "line": first_line(&doc.text),
            "reference": reference,
            "quote": quote.map(|id| format!("{QUOTE_REF}{id}")),
        })),
        slug: reference,
        scope: scope.into(),
        path: index::source_path(&target.project_id, doc),
        kind: doc.kind.as_str().into(),
        status: active(),
        score,
        excerpt: excerpt(&doc.text),
    }
}

/// The best `limit` of `(score, position)`; equal scores go to the newer.
pub(super) fn best(
    mut scored: Vec<(f64, usize)>,
    newest: impl Fn(usize) -> u64,
    limit: usize,
) -> Vec<(f64, usize)> {
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(newest(b.1).cmp(&newest(a.1))));
    scored.truncate(limit);
    scored
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// Records searched and the projects they came from.
    pub docs: usize,
    pub projects: usize,
    /// A project that could not be read; the others are searched.
    pub problems: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
}

/// `wsx chat search`: the transcript hits in `targets`, ranked by ir (each project's collection
/// apart), else by the built-in's raw BM25 over all together. `only` keeps one task's lines.
/// ref: docs/tasks.md "Search"
pub fn lines(
    engines: &Engines,
    targets: &[Target],
    current: Option<&str>,
    words: &str,
    limit: usize,
    reindex: bool,
    only: Option<u32>,
) -> anyhow::Result<Found> {
    let ranked = engines.ir(|ir| {
        let mut found = Found::default();
        for target in targets {
            let store = Store::project(&target.project_id, &target.name, Path::new("/"))?;
            if reindex {
                index::gather(target, true, true)?;
                ir.reindex(&store)?;
            }
            let (hits, docs) = ir.lines(&store, words, limit, only, current)?;
            found.projects += 1;
            found.docs += docs;
            found.hits.extend(hits);
        }
        found.hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        found.hits.truncate(limit);
        Ok(found)
    })?;
    let why = match ranked {
        Ok(found) => return Ok(found),
        Err(why) => why,
    };
    let terms = index::terms(words)?;
    let mut found = Found::default();
    let mut docs: Vec<(&Target, Doc)> = Vec::new();
    for target in targets {
        match index::gather(target, reindex, false) {
            Ok(mut list) => {
                found.projects += 1;
                list.retain(|doc| only.is_none_or(|task| doc.task == Some(task)));
                docs.extend(list.into_iter().map(|doc| (target, doc)));
            }
            Err(error) => found.problems.push(format!("{}: {error:#}", target.name)),
        }
    }
    // ^ A search that could read no project at all failed; with several, the rest answer.
    if found.projects == 0 && !found.problems.is_empty() {
        bail!("{}", found.problems.join("; "));
    }
    found.docs = docs.len();
    let (scored, _) = index::rank(docs.iter().map(|(_, doc)| doc.text.as_str()), &terms);
    found.hits = best(scored, |at| docs[at].1.at, limit)
        .into_iter()
        .map(|(score, at)| {
            let (target, doc) = &docs[at];
            line_hit(&target.project_id, target, doc, score, current)
        })
        .collect();
    found.notices.extend(why);
    Ok(found)
}

/// Run `command` with no input; its output on exit 0, else why the store is unavailable.
pub(super) fn run(
    command: &mut std::process::Command,
    program: &str,
    timeout: Duration,
) -> Result<Vec<u8>, Error> {
    command.stdin(Stdio::null());
    let options = Options {
        timeout,
        stdout: Bound::Limit(MAX_ANSWER_BYTES),
        stderr: Stderr::Own(Bound::Tail(300)),
        reap: true,
    };
    let run = run_bounded(command, &options)
        .map_err(|e| Error::Store(format!("cannot run {program}: {e}")))?;
    if run.timed_out {
        let seconds = timeout.as_secs();
        return Err(Error::Store(format!("no answer in {seconds} s")));
    }
    let ended = match run.status.code() {
        Some(0) => return Ok(run.stdout),
        Some(code) => format!("exit {code}"),
        None => "ended by a signal".into(),
    };
    let said = String::from_utf8_lossy(&run.stderr);
    Err(Error::Store(format!("{ended}: {}", said.trim())))
}

/// The external program, run as `<argv> <command> --scope S ...`.
fn call(argv: &[String], args: &[&str]) -> Result<Vec<u8>, Error> {
    let mut command = std::process::Command::new(&argv[0]);
    command.args(&argv[1..]).args(args);
    run(&mut command, &argv[0], BACKEND_TIMEOUT)
}

fn external(argv: &[String], store: &Store, query: &Query) -> Result<Vec<Hit>, Error> {
    let limit = query.limit.to_string();
    let mut args = vec!["search", "--scope", store.scope(), "--limit", &limit];
    if query.include_inactive {
        args.push("--include-inactive");
    }
    if let Some(KindFilter(kind)) = &query.kind {
        args.extend(["--kind", kind]);
    }
    // ^ After `--` a query that starts with `-` is still a query.
    args.extend(["--json", "--", &query.words]);
    let mut hits: Vec<Hit> = serde_json::from_slice(&call(argv, &args)?)
        .map_err(|e| Error::Store(format!("the answer is no list of hits: {e}")))?;
    // ^ A backend may ignore the filters and the bounds.
    hits.retain(|hit| hit.score.is_finite() && query.takes(&hit.kind, &hit.status));
    for hit in &mut hits {
        if hit.scope.is_empty() {
            hit.scope = store.scope().into();
        }
        hit.score = hit.score.clamp(0.0, 1.0);
        hit.excerpt = excerpt(&hit.excerpt);
    }
    Ok(hits)
}

pub struct Answer {
    pub hits: Vec<Hit>,
    pub notices: Vec<String>,
}

/// One hit per `(scope, slug)` with the higher score. A failed backend costs a notice.
pub fn search(stores: &[Store], engines: &Engines, query: &Query) -> Result<Answer, Error> {
    let (mut hits, mut notices) = (Vec::new(), Vec::new());
    for store in stores {
        match engines.ir(|ir| ir.search(store, query))? {
            Ok(found) => hits.extend(found),
            Err(why) => {
                notices.extend(why);
                hits.extend(builtin(store, query)?);
            }
        }
        if !engines.backend.is_empty() {
            match external(&engines.backend, store, query) {
                Ok(more) => hits.extend(more),
                Err(error) => notices.push(format!(
                    "memory backend {} unavailable ({error}); the built-in answered",
                    engines.backend.join(" ")
                )),
            }
        }
    }
    // ^ A stable sort: equal scores keep the order they came in (the built-in first).
    hits.sort_by(|a: &Hit, b| b.score.total_cmp(&a.score));
    let mut seen = HashSet::new();
    hits.retain(|hit| seen.insert((hit.scope.clone(), hit.slug.clone())));
    hits.truncate(query.limit);
    notices.dedup();
    Ok(Answer { hits, notices })
}

pub fn recall(stores: &[Store], engines: &Engines, question: &str) -> Result<Answer, Error> {
    let query = Query {
        words: question.into(),
        limit: RECALL_POOL,
        include_inactive: false,
        kind: None,
    };
    let mut answer = search(stores, engines, &query)?;
    answer.hits.truncate(RECALL_KEEP);
    Ok(answer)
}

/// For `status`: the backend's name, its flags, and why it cannot be reached.
pub fn describe(store: &Store, engines: &Engines) -> (String, Flags, Option<String>) {
    if !engines.backend.is_empty() {
        let flags = call(
            &engines.backend,
            &["status", "--scope", store.scope(), "--json"],
        )
        .and_then(|out| {
            serde_json::from_slice::<Value>(&out)
                .map_err(|e| Error::Store(format!("the status is no JSON: {e}")))
        })
        .map(|status| Flags::deserialize(&status["search"]).unwrap_or_default());
        let error = flags.as_ref().err().map(Error::to_string);
        return (engines.backend.join(" "), flags.unwrap_or_default(), error);
    }
    let (name, error) = match &engines.engine {
        Engine::Builtin => ("builtin", None),
        Engine::Ir(_) => ("ir", None),
        Engine::Missing(why) => ("ir", Some(why.clone())),
    };
    (name.into(), Flags::default(), error)
}

/// The digest first (ir's corpus reads it), then ir, then the external program.
pub fn reindex(store: &Store, engines: &Engines) -> Result<(), Error> {
    store.counts()?;
    if let Some(target) = store.project_ids().map(Target::of) {
        index::gather(&target, true, true)?;
    }
    match &engines.engine {
        Engine::Ir(ir) => ir.reindex(store)?,
        Engine::Missing(why) => return Err(Error::Store(format!("memory engine ir: {why}"))),
        Engine::Builtin => {}
    }
    if !engines.backend.is_empty() {
        call(
            &engines.backend,
            &["reindex", "--scope", store.scope(), "--json"],
        )?;
    }
    Ok(())
}
