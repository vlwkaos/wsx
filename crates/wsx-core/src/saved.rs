//! What wsx saves, one row per file: the owner's folder it lives in, its name there, how the
//! current code writes one (`sample`, every field and every enum variant filled), and how the
//! owner's own reader opens one (`open`). A change to a saved format may never stop the code from
//! opening a file an older wsx wrote (docs/saved-formats.md).
//!
//! - A saved file is written through its row (`Saved::write`), never by `write_atomic` directly.
//!   Two files are not: a log is appended, and wsxd's `state.json` goes through `state_store`,
//!   which keeps a backup.
//! - A sample holds every field and every variant of every type its file stores. A variant that
//!   one value of a field can hold only once goes into `more`, one more sample of the file for
//!   each value (`spread`), so removing or renaming a variant changes a sample.
//! - `tests/saved/current/<owner>/<file>` of each crate holds every `sample()` as committed;
//!   `golden` fails when one differs. `tests/saved/<short commit of main>/` and `legacy/` hold the
//!   shapes of older code. An owner's test opens every folder with `stage` and `open`, after its
//!   migration, so each shape ever saved still opens.

use crate::fs_util::{write_atomic, AtomicWrite, Publish};
use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Path, PathBuf};

/// What `open` fails with: an owner crate without `anyhow` names it here.
pub use anyhow::Error;

/// A saved file of one owner.
pub struct Saved {
    /// The folder of the owner's files in a fixture folder (`chat`, `task`).
    pub owner: &'static str,
    /// The file's name in the owner's folder.
    pub file: &'static str,
    /// The file as the current code writes it, every field and every enum variant filled.
    pub sample: fn() -> Vec<u8>,
    /// Open the owner's folder with the owner's reader: an error when this file does not open.
    /// A reader that falls back to a default on a bad file has a strict twin for this.
    pub open: fn(&Path) -> Result<()>,
    /// How it is written.
    pub write: AtomicWrite,
    /// More samples of the file, `<file>.v<n>` in the corpus: what the main one holds only once
    /// (`spread`). Each opens like the file does.
    pub more: fn() -> Vec<Vec<u8>>,
}

/// A row with no more samples than its main one.
pub fn no_more() -> Vec<Vec<u8>> {
    Vec::new()
}

/// Every variant of the unit variants of an enum, as an array. It does not compile when the list
/// misses a variant of the enum or names one it no longer has, so a sample built from it holds
/// all of them: `every_variant!(TaskState: Working, Waiting, ...)`.
#[macro_export]
macro_rules! every_variant {
    ($ty:ident: $($variant:ident),+ $(,)?) => {{
        #[allow(dead_code)]
        fn complete(value: $ty) {
            match value {
                $($ty::$variant => {}),+
            }
        }
        [$($ty::$variant),+]
    }};
}

/// `base` once for each value of the longest list of `edits`: copy `i` holds, at each JSON
/// pointer, value `i` (counted round) of that pointer's list. A sample holds a field that can
/// have one value at a time once; the copies hold the others.
pub fn spread(
    base: &serde_json::Value,
    edits: &[(&str, Vec<serde_json::Value>)],
) -> Vec<serde_json::Value> {
    let count = edits
        .iter()
        .map(|(_, values)| values.len())
        .max()
        .unwrap_or(0);
    (0..count)
        .map(|n| {
            let mut copy = base.clone();
            for (pointer, values) in edits {
                *copy
                    .pointer_mut(pointer)
                    .unwrap_or_else(|| panic!("the sample has no {pointer}")) =
                    values[n % values.len()].clone();
            }
            copy
        })
        .collect()
}

/// `value` as the TOML file it is the JSON of.
pub fn toml_bytes(value: &serde_json::Value) -> Vec<u8> {
    toml::to_string_pretty(&toml::Value::try_from(value).expect("a sample is TOML"))
        .expect("a sample serializes")
        .into_bytes()
}

/// A unit variant as the JSON value it saves as.
pub fn variants<T: serde::Serialize>(all: impl IntoIterator<Item = T>) -> Vec<serde_json::Value> {
    all.into_iter()
        .map(|variant| serde_json::to_value(variant).expect("a variant serializes"))
        .collect()
}

/// Owner-only, replaced whole.
pub const PRIVATE: AtomicWrite = AtomicWrite::replace().mode(0o600);

impl Saved {
    pub fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.write_io(path, bytes)
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Like `write`, with the error as the file system gave it.
    pub fn write_io(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        write_atomic(path, bytes, self.write)
    }

    /// For a store that makes its own folder (the config and the cache): the folder first, and
    /// `durable` says whether the file and its folder are synced.
    pub fn write_in_home(&self, path: &Path, bytes: &[u8], durable: bool) -> std::io::Result<()> {
        self.put(path, bytes, Publish::Replace, durable)
    }

    /// `write_in_home` that fails when the file is there already.
    pub fn create_in_home(&self, path: &Path, bytes: &[u8], durable: bool) -> std::io::Result<()> {
        self.put(path, bytes, Publish::Create, durable)
    }

    fn put(
        &self,
        path: &Path,
        bytes: &[u8],
        publish: Publish,
        durable: bool,
    ) -> std::io::Result<()> {
        let parent = path.parent().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no parent")
        })?;
        fs::create_dir_all(parent)?;
        let options = AtomicWrite {
            publish,
            ..self.write.durable(durable)
        };
        write_atomic(path, bytes, options)
    }

    /// The main sample and the `more` of this row, each with the name it has in a corpus folder.
    fn samples(&self) -> Vec<(String, Vec<u8>)> {
        let mut samples = vec![(self.file.to_string(), (self.sample)())];
        for (n, bytes) in (self.more)().into_iter().enumerate() {
            samples.push((format!("{}.v{}", self.file, n + 1), bytes));
        }
        samples
    }
}

/// The folders of a corpus: `current`, one per older shape, `legacy`; sorted.
pub fn folders(corpus: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = fs::read_dir(corpus)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders
}

/// Every `sample()` of `rows` is `corpus/current/<owner>/<file>`, and nothing else is there.
/// With `SAVED_WRITE` set it writes `current` again instead (`scripts/saved-shape.sh`).
pub fn golden(rows: &[&Saved], corpus: &Path) -> Result<()> {
    let current = corpus.join("current");
    if std::env::var_os("SAVED_WRITE").is_some() {
        let _ = fs::remove_dir_all(&current);
        for row in rows {
            for (name, bytes) in row.samples() {
                let path = current.join(row.owner).join(name);
                fs::create_dir_all(path.parent().expect("a row has an owner folder"))?;
                fs::write(&path, bytes)?;
            }
        }
        return Ok(());
    }
    let mut named = Vec::new();
    for row in rows {
        for (name, bytes) in row.samples() {
            let path = current.join(row.owner).join(name);
            if fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
                bail!(
                    "the saved shape of {} changed: move tests/saved/current to \
                     tests/saved/<short commit of main>/ and write current again \
                     (scripts/saved-shape.sh)",
                    path.strip_prefix(&current)?.display()
                );
            }
            named.push(path);
        }
    }
    for owner in fs::read_dir(&current)?.flatten() {
        for file in fs::read_dir(owner.path())?.flatten() {
            if !named.contains(&file.path()) {
                bail!("{} is saved by no row", file.path().display());
            }
        }
    }
    Ok(())
}

/// Copy the files of `owner` in `folder` into the new folder `into`, to be migrated and opened;
/// false when the folder holds none of that owner.
pub fn stage(folder: &Path, owner: &str, into: &Path) -> Result<bool> {
    let from = folder.join(owner);
    if !from.is_dir() {
        return Ok(false);
    }
    fs::create_dir_all(into)?;
    for file in fs::read_dir(&from)?.flatten() {
        let to = into.join(file.file_name());
        fs::copy(file.path(), &to)?;
        // ^ A store that checks its file's owner and mode (wsxd's state) takes only this.
        fs::set_permissions(&to, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    }
    Ok(true)
}

/// Open every file of `owner`'s rows that `dir` holds, and each `<file>.v<n>` of one in its
/// place; the first that does not open is the error. `dir` is a scratch copy (`stage`).
pub fn open_all(rows: &[&Saved], owner: &str, dir: &Path) -> Result<()> {
    for row in rows.iter().filter(|row| row.owner == owner) {
        let file = dir.join(row.file);
        if file.exists() {
            (row.open)(dir).with_context(|| format!("{}/{} does not open", owner, row.file))?;
        }
        let prefix = format!("{}.v", row.file);
        let mut more: Vec<PathBuf> = fs::read_dir(dir)?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
            })
            .collect();
        more.sort();
        for variant in more {
            fs::copy(&variant, &file)?;
            (row.open)(dir)
                .with_context(|| format!("{owner}/{} does not open", variant.display()))?;
        }
    }
    Ok(())
}

/// The rows of wsx-core's owners; wsxd and the web server keep their own.
pub fn core_rows() -> Vec<&'static Saved> {
    let mut rows = crate::task::chat_saved::ROWS.to_vec();
    rows.extend(crate::task::task_saved::ROWS);
    rows.extend(crate::cache::saved::ROWS);
    rows.extend(crate::routine::saved::ROWS);
    rows.extend(crate::config::global::saved::ROWS);
    rows
}

/// `text` of a TOML file as a `T`, read as `tolerant` reads JSON: a top-level key that does not
/// parse (a type that changed, a key that was removed under `deny_unknown_fields`) is dropped, and
/// the notes say which and why. A key in `retired` is dropped without a note, one a release
/// removed on purpose. `strict` keys fail the read.
pub fn tolerant_toml<T: DeserializeOwned>(
    text: &str,
    strict: &[&str],
    retired: &[&str],
) -> std::result::Result<(T, Vec<String>), String> {
    let first = match toml::from_str(text) {
        Ok(value) => return Ok((value, Vec::new())),
        Err(error) => error,
    };
    let Ok(mut fields) = toml::from_str::<toml::Table>(text) else {
        return Err(first.to_string());
    };
    let mut notes = Vec::new();
    let keys: Vec<String> = fields.keys().cloned().collect();
    for key in keys.iter().filter(|key| !strict.contains(&key.as_str())) {
        let alone = toml::Table::from_iter([(key.clone(), fields[key].clone())]);
        if let Err(error) = alone.try_into::<T>() {
            if !error.to_string().contains("missing field") {
                fields.remove(key);
                if !retired.contains(&key.as_str()) {
                    notes.push(format!("dropped {key}: {}", error.message()));
                }
            }
        }
    }
    fields
        .try_into()
        .map(|value| (value, notes))
        .map_err(|_| first.to_string())
}

/// `bytes` of the JSON file `what` as a `T`. One field of its top level that no longer parses is
/// dropped for its default, with a note on stderr, so a change to one field's type stops no
/// owner; `strict` names the fields whose loss does harm (an id that would repeat, a record's
/// identity): those fail the read as they always did. `T` must have a default for what is dropped.
pub fn tolerant<T: DeserializeOwned>(bytes: &[u8], what: &Path, strict: &[&str]) -> Result<T> {
    let first = match serde_json::from_slice(bytes) {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    let context = || format!("cannot parse {}", what.display());
    let Ok(serde_json::Value::Object(mut fields)) = serde_json::from_slice(bytes) else {
        return Err(first).with_context(context);
    };
    let keys: Vec<String> = fields.keys().cloned().collect();
    for key in keys.iter().filter(|key| !strict.contains(&key.as_str())) {
        let alone = serde_json::Map::from_iter([(key.clone(), fields[key].clone())]);
        if let Err(error) = serde_json::from_value::<T>(alone.into()) {
            // ^ A field alone fails for a missing sibling too: only a field's own error drops it.
            if !error.to_string().starts_with("missing field") {
                eprintln!("note: {}: dropped {key}: {error}", what.display());
                fields.remove(key);
            }
        }
    }
    serde_json::from_value(fields.into())
        .map_err(|_| first)
        .with_context(context)
}
