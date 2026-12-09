//! `memory.engine = "ir"`: the scope as markdown files that ir indexes with wsx's own config,
//! so the owner's collections never see wsx's. ref: docs/memory.md "Search backend"

use super::backend::{line_hit, record_hit, run, searchable, Hit, Query};
use super::index::{self, Doc, Target};
use super::record::{sha, Record};
use super::store::{remove_if_exists, Error, Store};
use crate::fs_util::{write_atomic, AtomicWrite};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MIN_VERSION: (u32, u32) = (0, 19);
/// An `update` of a large corpus reads every file.
const IR_TIMEOUT: Duration = Duration::from_secs(60);
const INSTALL: &str = "brew install vlwkaos/tap/ir, or cargo install ir-search";
/// There when the last `update` took the whole corpus in.
const INDEXED: &str = ".indexed";

pub struct Ir {
    config_dir: PathBuf,
}

/// What a corpus file stands for, so a hit of ir maps back to one of the contract.
enum Source {
    Record(usize),
    Line(usize),
}

struct Corpus {
    records: Vec<Record>,
    docs: Vec<Doc>,
    target: Option<Target>,
    /// By name: the truth and the file's text.
    files: HashMap<String, (Source, String)>,
}

#[derive(Deserialize)]
struct IrHit {
    path: String,
    score: f64,
}

fn unavailable(message: String) -> Error {
    Error::Store(message)
}

impl Ir {
    pub fn open() -> Result<Self, Error> {
        let ir = Self {
            config_dir: crate::runtime::state_dir().join("ir"),
        };
        let out = ir.call(&["--version"])?;
        let said = String::from_utf8_lossy(&out);
        let version = said.split_whitespace().nth(1).and_then(|v| {
            let mut parts = v.split('.').map(|n| n.parse::<u32>().ok());
            Some((parts.next()??, parts.next()??))
        });
        let version =
            version.ok_or_else(|| unavailable(format!("ir --version said {:?}", said.trim())))?;
        if version < MIN_VERSION {
            let ((major, minor), (need, need_minor)) = (version, MIN_VERSION);
            return Err(unavailable(format!(
                "ir {major}.{minor} is older than {need}.{need_minor} ({INSTALL})"
            )));
        }
        Ok(ir)
    }

    fn call(&self, args: &[&str]) -> Result<Vec<u8>, Error> {
        let mut command = std::process::Command::new("ir");
        command.args(args).env("IR_CONFIG_DIR", &self.config_dir);
        run(&mut command, "ir", IR_TIMEOUT).map_err(|error| match error {
            Error::Store(message) if message.starts_with("cannot run") => {
                unavailable(format!("memory.engine ir needs the ir command ({INSTALL})"))
            }
            other => other,
        })
    }

    fn collection(store: &Store) -> String {
        format!("wsx-{}", store.scope())
    }

    /// Bring the corpus and the index up to the truths. A file's name is its content's digest, so
    /// a changed record is a new file. One sync at a time on the machine.
    fn sync(&self, store: &Store) -> Result<Corpus, Error> {
        fs::create_dir_all(&self.config_dir)?;
        let _lock = crate::task::store::open_locked(
            &self.config_dir.join("wsx.lock"),
            fs::OpenOptions::new().write(true).create(true),
        )?;
        let corpus = gather(store)?;
        let root = store.dir().join("corpus");
        let indexed = root.join(INDEXED);
        // ^ A store without transcripts leaves `lines/` to the searches that have them.
        let owned = ["records", "lines"];
        let owned = &owned[..1 + usize::from(corpus.target.is_some())];
        let files = &corpus.files;
        let gone: Vec<PathBuf> = owned
            .iter()
            .flat_map(|dir| {
                let entries = fs::read_dir(root.join(dir)).into_iter().flatten().flatten();
                entries.filter_map(move |entry| {
                    let name = format!("{dir}/{}", entry.file_name().to_string_lossy());
                    (!files.contains_key(&name)).then(|| entry.path())
                })
            })
            .collect();
        let wanted = files
            .iter()
            .map(|(name, (_, text))| (root.join(name), text));
        let missing: Vec<_> = wanted.filter(|(path, _)| !path.exists()).collect();
        // ^ The mark goes before the first change, so a failed update is run again.
        if !gone.is_empty() || !missing.is_empty() {
            remove_if_exists(&indexed)?;
        }
        for path in gone {
            remove_if_exists(&path)?;
        }
        for (path, text) in missing {
            write(&path, text)?;
        }
        let name = Self::collection(store);
        let mut registered = self.registered(&name)?;
        // ^ An index that is gone while its name stays is built again.
        let index = self
            .config_dir
            .join("collections")
            .join(format!("{name}.sqlite"));
        if registered && !index.exists() {
            self.call(&["collection", "rm", &name])?;
            registered = false;
        }
        if !registered {
            self.configure()?;
            fs::create_dir_all(&root)?;
            let root = root.display().to_string();
            let mut args = vec!["collection", "add", &name, &root];
            if self
                .read_config()?
                .get("preprocessors")
                .and_then(|p| p.get("ko"))
                .is_some()
            {
                args.extend(["-p", "ko"]);
            }
            self.call(&args)?;
            remove_if_exists(&indexed)?;
        }
        if !indexed.exists() {
            self.call(&["update", &name])?;
            write(&indexed, "")?;
        }
        Ok(corpus)
    }

    /// The transcript lines for `wsx chat search`, with the number of files searched.
    pub fn lines(
        &self,
        store: &Store,
        words: &str,
        limit: usize,
        only: Option<u32>,
        current: Option<&str>,
    ) -> Result<(Vec<Hit>, usize), Error> {
        let mut filters = vec!["path~lines/".to_string()];
        filters.extend(only.map(|task| format!("meta.task={task}")));
        self.rank(store, words, filters, limit, current)
    }

    pub fn search(&self, store: &Store, query: &Query) -> Result<Vec<Hit>, Error> {
        let mut filters = Vec::new();
        if !query.include_inactive {
            filters.push("meta.status=active".to_string());
        }
        filters.extend(
            query
                .kind
                .as_ref()
                .map(|k| format!("meta.kind={}", k.as_str())),
        );
        let current = store.transcripts().map(|target| target.name);
        let ranked = self.rank(
            store,
            &query.words,
            filters,
            query.limit,
            current.as_deref(),
        )?;
        Ok(ranked.0)
    }

    fn rank(
        &self,
        store: &Store,
        words: &str,
        mut filters: Vec<String>,
        limit: usize,
        current: Option<&str>,
    ) -> Result<(Vec<Hit>, usize), Error> {
        // ^ A word that starts with `-` is FTS5's NOT, a syntax error alone.
        let words: Vec<&str> = words
            .split_whitespace()
            .map(|word| word.trim_start_matches('-'))
            .filter(|word| !word.is_empty())
            .collect();
        if words.is_empty() {
            return Err(Error::Usage("the query has no words".into()));
        }
        let words = words.join(" ");
        let corpus = self.sync(store)?;
        let (name, limit) = (Self::collection(store), limit.to_string());
        if corpus.target.is_none() {
            filters.push("path~records/".to_string());
        }
        let mut args = vec![
            "search", "-c", &name, "--mode", "bm25", "--json", "-q", "-n", &limit,
        ];
        for filter in &filters {
            args.extend(["-f", filter]);
        }
        args.extend(["--", &words]);
        let found: Vec<IrHit> = serde_json::from_slice(&self.call(&args)?)
            .map_err(|e| unavailable(format!("ir's answer is no list of hits: {e}")))?;
        let hits = found.into_iter().filter(|hit| hit.score.is_finite());
        let hits = hits.filter_map(|hit| {
            let score = hit.score.clamp(0.0, 1.0);
            match &corpus.files.get(&hit.path)?.0 {
                Source::Record(at) => Some(record_hit(store, &corpus.records[*at], score)),
                Source::Line(at) => corpus.target.as_ref().map(|target| {
                    line_hit(store.scope(), target, &corpus.docs[*at], score, current)
                }),
            }
        });
        Ok((hits.collect(), corpus.files.len()))
    }

    fn registered(&self, name: &str) -> Result<bool, Error> {
        let config = self.read_config()?;
        let list = config
            .get("collections")
            .and_then(|list| list.as_sequence());
        Ok(list.is_some_and(|list| {
            let mut names = list.iter().map(|c| c.get("name").and_then(|n| n.as_str()));
            names.any(|n| n == Some(name))
        }))
    }

    fn read_config(&self) -> Result<yaml_serde::Value, Error> {
        match fs::read_to_string(self.config_dir.join("config.yml")) {
            Ok(text) => yaml_serde::from_str(&text)
                .map_err(|e| unavailable(format!("wsx's ir config.yml: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(yaml_serde::Value::Null),
            Err(e) => Err(e.into()),
        }
    }

    /// wsx's first ir config: with the owner's `ko` preprocessor, so Korean splits as theirs does.
    fn configure(&self) -> Result<(), Error> {
        let path = self.config_dir.join("config.yml");
        if path.exists() {
            return Ok(());
        }
        let config = owner_ko().map_or(json!({}), |ko| json!({"preprocessors": {"ko": ko}}));
        let text = yaml_serde::to_string(&config)
            .map_err(|e| unavailable(format!("wsx's ir config.yml: {e}")))?;
        write(&path, &text)
    }

    /// Drops the corpus and the index, then builds both again.
    pub fn reindex(&self, store: &Store) -> Result<(), Error> {
        let name = Self::collection(store);
        if self.registered(&name)? {
            self.call(&["collection", "rm", &name])?;
        }
        match fs::remove_dir_all(store.dir().join("corpus")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => self.sync(store).map(drop),
        }
    }
}

fn gather(store: &Store) -> Result<Corpus, Error> {
    let records = store.records()?;
    let target = store.transcripts();
    let docs = match &target {
        Some(target) => index::gather(target, false, true)?,
        None => Vec::new(),
    };
    let named = |dir: &str, text: String, source: Source| {
        (format!("{dir}/{}.md", &sha(&text)[..24]), (source, text))
    };
    let own = records.iter().enumerate();
    let own = own.map(|(at, r)| named("records", record_file(r), Source::Record(at)));
    let said = docs.iter().enumerate();
    let said = said.map(|(at, doc)| named("lines", line_file(doc), Source::Line(at)));
    let files = own.chain(said).collect();
    Ok(Corpus {
        records,
        docs,
        target,
        files,
    })
}

/// `kind` and `status` in the frontmatter are what the filters read.
fn record_file(record: &Record) -> String {
    format!(
        "---\nkind: {}\nstatus: {}\nslug: {:?}\n---\n{}\n",
        record.kind.as_str(),
        record.status.as_str(),
        record.slug,
        searchable(record)
    )
}

/// The identity rides in the frontmatter, so equal texts of two messages stay two files.
fn line_file(doc: &Doc) -> String {
    format!(
        "---\nkind: {}\nstatus: active\nchat: {}\nid: {}\ntask: {}\nat: {}\nend: {}\n---\n{}\n",
        doc.kind.as_str(),
        serde_json::Value::from(doc.chat.as_str()),
        doc.id.map_or(String::new(), |id| id.to_string()),
        doc.task.map_or(String::new(), |task| task.to_string()),
        doc.at,
        doc.end,
        doc.text
    )
}

/// Renamed into place, so ir never reads half a file.
fn write(path: &Path, text: &str) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let options = AtomicWrite::replace().durable(false);
    Ok(write_atomic(path, text.as_bytes(), options)?)
}

/// The `ko` command of the owner's ir config, with `$IR_DIR` spelled out.
fn owner_ko() -> Option<String> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let dir = set("IR_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| set("XDG_CONFIG_HOME").map(|v| PathBuf::from(v).join("ir")))
        .or_else(|| dirs::home_dir().map(|home| home.join(".config/ir")))?;
    let text = fs::read_to_string(dir.join("config.yml")).ok()?;
    let config: yaml_serde::Value = yaml_serde::from_str(&text).ok()?;
    let ko = config.get("preprocessors")?.get("ko")?.as_str()?;
    Some(ko.replace("$IR_DIR", &dir.display().to_string()))
}
