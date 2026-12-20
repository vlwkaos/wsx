//! A private chat's own copy of the project: made at its first turn, edited there by its agent,
//! then applied to the project or dropped by the owner. ref: docs/tasks.md "Private chats"
//!
//! The agent writes everything under the copy, its `.git` too, so git never runs with the copy's
//! config: it reads the files with a scratch git folder of wsx's own, which borrows the
//! project's objects. What the owner decides on is kept outside the chat's folder.

use crate::fs_util::{write_atomic, AtomicWrite};
use crate::task::store::{self, ChatDir};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The copy's folder inside the chat's folder.
pub const COPY_DIR: &str = "repo";

/// The most of one file's patch a screen gets.
const PATCH_BYTES: usize = 32 * 1024;

/// No link is followed on any part of a path opened with it.
#[cfg(target_vendor = "apple")]
const NO_LINKS: i32 = libc::O_NOFOLLOW_ANY;
#[cfg(not(target_vendor = "apple"))]
const NO_LINKS: i32 = libc::O_NOFOLLOW;

/// Where Apply writes and what the copy began from: `tasks/copies/<chat>.json`, which no agent
/// writes.
#[derive(Serialize, Deserialize)]
struct Record {
    main: PathBuf,
    base: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Change {
    /// `added`, `changed` or `deleted`.
    pub kind: &'static str,
    pub path: String,
    pub added: u32,
    pub removed: u32,
    /// The file's hunks against the project (`shown`), cut at `PATCH_BYTES`.
    pub patch: String,
}

/// What the copy changed and the owner has not applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Changes {
    pub files: Vec<Change>,
    /// A digest of the changed files: Apply refuses when they are no longer the ones shown.
    pub seal: String,
}

impl Changes {
    fn added(&self) -> u32 {
        self.files.iter().map(|file| file.added).sum()
    }

    fn removed(&self) -> u32 {
        self.files.iter().map(|file| file.removed).sum()
    }

    /// `3 files changed in the copy · +42 −7`
    pub fn summary(&self) -> String {
        format!(
            "{} changed in the copy · +{} −{}",
            files(self.files.len()),
            self.added(),
            self.removed()
        )
    }
}

/// `1 file`, `3 files`.
pub fn files(count: usize) -> String {
    match count {
        1 => "1 file".into(),
        count => format!("{count} files"),
    }
}

/// Apply refused because the project has its own change to these files; nothing was written.
#[derive(Debug)]
pub struct Conflict(pub Vec<String>);

impl std::fmt::Display for Conflict {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "not applied: the project changed {} since this copy was made; nothing was touched",
            self.0.join(", ")
        )
    }
}

impl std::error::Error for Conflict {}

fn copies_root() -> PathBuf {
    store::tasks_root().join("copies")
}

fn record_path(dir: &ChatDir) -> PathBuf {
    copies_root().join(format!("{}.json", dir.name()))
}

fn record(dir: &ChatDir) -> Result<Option<Record>> {
    store::read_bounded_if_exists(&record_path(dir), 8192)?
        .map(|bytes| serde_json::from_slice(&bytes).context("cannot read the copy's record"))
        .transpose()
}

/// One writer of a chat's copy at a time: the host, the web and the TUI share it.
fn locked(dir: &ChatDir) -> Result<File> {
    store::create_private_dir(&copies_root())?;
    store::open_locked(
        &copies_root().join(format!("{}.lock", dir.name())),
        OpenOptions::new().write(true).create(true),
    )
}

/// Where the chat's copy is, with the folders above the chat's resolved: the agent can put a
/// link in place of its own folder or of the copy, and wsx follows neither.
fn path(dir: &ChatDir) -> PathBuf {
    let chats = dir.path.parent().unwrap_or(&dir.path);
    let chats = chats.canonicalize().unwrap_or_else(|_| chats.to_path_buf());
    chats.join(dir.name()).join(COPY_DIR)
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Whether the chat has a copy now.
pub fn exists(dir: &ChatDir) -> bool {
    let copy = path(dir);
    record_path(dir).exists() && copy.parent().is_some_and(is_real_dir) && is_real_dir(&copy)
}

fn remove(path: &Path) -> Result<()> {
    let removed = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => crate::fs_util::remove_tree(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn forget(dir: &ChatDir) -> Result<()> {
    // ^ A link at the chat's own folder: nothing past it is the copy's.
    if path(dir).parent().is_some_and(is_real_dir) {
        remove(&path(dir))?;
    }
    remove(&record_path(dir))
}

/// The chat's copy of the project at `main`, made when it has none, and whether it was made now.
/// None for a project with no commit to copy. A clone with no hard link: the boundary matches
/// paths, so a shared object file would be writable through the copy.
pub fn ensure(dir: &ChatDir, main: &Path) -> Result<Option<(PathBuf, bool)>> {
    let _lock = locked(dir)?;
    let copy = path(dir);
    if exists(dir) {
        return Ok(Some((copy, false)));
    }
    let Ok(base) = crate::task::copy::resolve_commit(main, "HEAD") else {
        return Ok(None);
    };
    let main = main.canonicalize().context("cannot find the project")?;
    let part = copy.with_extension("part");
    remove(&part)?;
    let cloned = crate::git::git_cmd(&main)
        .args(["clone", "--local", "--no-hardlinks", "--quiet", "--"])
        .args([&main, &part])
        .output()
        .context("cannot run git clone")?;
    if !cloned.status.success() {
        remove(&part)?;
        bail!(
            "cannot copy the project for the private chat: {}",
            String::from_utf8_lossy(&cloned.stderr).trim()
        );
    }
    remove(&copy)?;
    store::write_atomic(
        &record_path(dir),
        &serde_json::to_vec(&Record { main, base })?,
    )?;
    std::fs::rename(&part, &copy).context("cannot place the private chat's copy")?;
    Ok(Some((copy, true)))
}

/// A bare git folder of wsx's own with no config of either checkout: no hook, file monitor or
/// filter that the copy names runs.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The project and the copy as git reads them.
struct Open {
    record: Record,
    copy: PathBuf,
    scratch: Scratch,
    /// The project's object folder: what the changes are counted against is read from it alone,
    /// so no object the agent wrote can stand in for one of the project's.
    objects: PathBuf,
    /// The commit the changes are counted from.
    base: String,
}

/// A changed path and the copy's file there with whether it runs; none for a deletion.
type Found = (Entry, Option<(Vec<u8>, bool)>);

/// One path that differs from the base.
struct Entry {
    status: u8,
    /// A link or a nested repository on either side: shown, never applied.
    special: bool,
    path: String,
}

impl Open {
    fn new(dir: &ChatDir) -> Result<Option<Self>> {
        let Some(record) = record(dir)? else {
            return Ok(None);
        };
        if !exists(dir) {
            return Ok(None);
        }
        static NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let scratch = Scratch(copies_root().join(format!(
            "scratch-{}-{nonce}-{}",
            std::process::id(),
            crate::workspace::now_unix_ms()
        )));
        let made = Command::new("git")
            .args(["init", "--bare", "--quiet", "--template="])
            .arg(&scratch.0)
            .output()
            .context("cannot run git init")?;
        if !made.status.success() {
            bail!(
                "cannot read the copy: {}",
                String::from_utf8_lossy(&made.stderr).trim()
            );
        }
        let copy = path(dir);
        let objects = crate::task::copy::git_common_dir(&record.main)?.join("objects");
        let base = record.base.clone();
        let mut open = Self {
            record,
            copy,
            scratch,
            objects,
            base,
        };
        open.base = open.advanced();
        Ok(Some(open))
    }

    fn git(&self, work: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        self.git_reading(self.objects.as_os_str(), work, args, input)
    }

    fn git_reading(
        &self,
        objects: &OsStr,
        work: &Path,
        args: &[&str],
        input: &[u8],
    ) -> Result<Vec<u8>> {
        let mut command = Command::new("git");
        command
            .args(["--literal-pathspecs", "-c", "core.hooksPath=/dev/null"])
            .args(["-c", "core.fsmonitor=false", "-c", "core.bare=false"])
            .args(["-c", "core.quotePath=false", "--git-dir"])
            .arg(&self.scratch.0)
            .arg("--work-tree")
            .arg(work)
            .args(args)
            .current_dir(work)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects)
            // ^ The base's `.gitattributes`, not one the agent wrote: it cannot hide a file's
            // lines from the patch.
            .env("GIT_ATTR_SOURCE", &self.base)
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().context("cannot run git")?;
        let stdin = child.stdin.take();
        let output = std::thread::scope(|scope| {
            // ^ Fed aside: git may fill its output before it has read all of its input.
            scope.spawn(|| stdin.map(|mut stdin| stdin.write_all(input)));
            child.wait_with_output()
        })?;
        if !output.status.success() {
            bail!(
                "git {} exited {}: {}",
                args.join(" "),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(output.stdout)
    }

    /// The record's base, or the newer commit of the project that the copy has taken in since (a
    /// pull in it): the merge base of both HEADs, only ever forward.
    fn advanced(&self) -> String {
        let newer = || -> Option<String> {
            let theirs = head_of(&self.copy)?;
            let ours = crate::task::copy::resolve_commit(&self.record.main, "HEAD").ok()?;
            // ^ The copy's commits are read here only, and what they name is checked against
            // the project's own.
            let mut both = self.objects.clone().into_os_string();
            both.push(":");
            both.push(self.copy.join(".git/objects"));
            let merged = self
                .git_reading(&both, &self.copy, &["merge-base", &theirs, &ours], &[])
                .ok()?;
            let merged = String::from_utf8(merged).ok()?.trim().to_string();
            for (older, newer) in [(&self.record.base, &merged), (&merged, &ours)] {
                self.git(
                    &self.copy,
                    &["merge-base", "--is-ancestor", older, newer],
                    &[],
                )
                .ok()?;
            }
            Some(merged)
        };
        newer().unwrap_or_else(|| self.record.base.clone())
    }

    /// The paths of `work` that differ from the base, new files the project's ignore rules do
    /// not name among them.
    fn entries(&self, work: &Path, new_files: bool) -> Result<Vec<Entry>> {
        self.git(work, &["read-tree", &self.base], &[])?;
        self.git(work, &["update-index", "-q", "--refresh"], &[])?;
        // ^ A repository made inside the copy: counted and shown, never applied.
        let mut nested = Vec::new();
        if new_files {
            let exclude =
                crate::task::copy::git_common_dir(&self.record.main)?.join("info/exclude");
            let mut list = vec!["ls-files", "--others", "--exclude-standard", "-z"];
            let exclude = exclude
                .exists()
                .then(|| format!("--exclude-from={}", exclude.display()));
            list.extend(exclude.as_deref());
            let mut new = Vec::new();
            for path in self.git(work, &list, &[])?.split(|byte| *byte == 0) {
                // ^ A nested repository is listed as its folder.
                if path.ends_with(b"/") {
                    nested.push(Entry {
                        status: b'A',
                        special: true,
                        path: String::from_utf8_lossy(path).into_owned(),
                    });
                } else if !path.is_empty() {
                    new.extend(path.iter().copied().chain([0]));
                }
            }
            if !new.is_empty() {
                let add = [
                    "add",
                    "--intent-to-add",
                    "--force",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ];
                self.git(work, &add, &new)?;
            }
        }
        let raw = self.git(work, &self.diff(&["--raw", "-z"]), &[])?;
        let mut fields = raw.split(|byte| *byte == 0);
        let mut entries = Vec::new();
        while let (Some(head), Some(path)) = (fields.next(), fields.next()) {
            let head = std::str::from_utf8(head).context("cannot read git's diff")?;
            let mut words = head.trim_start_matches(':').split(' ');
            let (old, new) = (words.next(), words.next());
            let status = words
                .nth(2)
                .and_then(|word| word.bytes().next())
                .context("cannot read git's diff")?;
            entries.push(Entry {
                status,
                special: [old, new]
                    .iter()
                    .any(|mode| matches!(mode, Some("120000" | "160000"))),
                path: String::from_utf8(path.to_vec()).context("a file name is not UTF-8")?,
            });
        }
        entries.extend(nested);
        Ok(entries)
    }

    fn diff<'a>(&'a self, form: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-color",
            "--ignore-submodules=all",
        ];
        args.extend_from_slice(form);
        args.push(&self.base);
        args
    }

    /// Every changed path with the copy's file there.
    fn files(&self) -> Result<Vec<Found>> {
        self.entries(&self.copy, true)?
            .into_iter()
            .map(|entry| {
                let file = match entry.status {
                    b'D' => None,
                    _ if entry.special => None,
                    _ => read_file(&self.copy, &entry.path)?,
                };
                Ok((entry, file))
            })
            .collect()
    }

    /// A digest of the base and of the bytes themselves, which Apply writes.
    fn seal(&self, files: &[Found]) -> String {
        let mut seal = Sha256::new();
        seal.update(&self.base);
        for (entry, file) in files {
            seal.update(entry.path.as_bytes());
            seal.update([0, entry.status]);
            if let Some((bytes, runs)) = file {
                seal.update([u8::from(*runs)]);
                seal.update(Sha256::digest(bytes));
            }
        }
        seal.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The patch by path of the sealed bytes themselves, indexed in the scratch: no file of the
    /// copy is read again. No filter of the attributes either: Apply writes the bytes as they are.
    fn patches(&self, files: &[Found]) -> Result<HashMap<String, String>> {
        let scratch = &self.scratch.0;
        let mut blobs = String::new();
        for (at, (_, file)) in files.iter().enumerate() {
            if let Some((bytes, _)) = file {
                let blob = scratch.join(format!("blob-{at}"));
                std::fs::write(&blob, bytes).context("cannot read the copy")?;
                blobs.push_str(&format!("{}\n", blob.display()));
            }
        }
        let hash = ["hash-object", "-w", "--no-filters", "--stdin-paths"];
        let hashes = String::from_utf8(self.git(scratch, &hash, blobs.as_bytes())?)?;
        let mut hashes = hashes.lines();
        // ^ Removals first: a file may take the place of a folder they empty, and the other way.
        let (mut index, mut set) = (String::new(), String::new());
        for (entry, file) in files {
            match file {
                Some((_, runs)) => {
                    let mode = if *runs { "100755" } else { "100644" };
                    let hash = hashes.next().context("cannot read the copy")?;
                    set.push_str(&format!("{mode} {hash}\t{}\0", entry.path));
                }
                None if entry.status == b'D' || !entry.special => {
                    index.push_str(&format!("0 {:040}\t{}\0", 0, entry.path));
                }
                None => {}
            }
        }
        index.push_str(&set);
        self.git(scratch, &["read-tree", &self.base], &[])?;
        self.git(
            scratch,
            &["update-index", "-z", "--index-info"],
            index.as_bytes(),
        )?;
        let raw = self.git(scratch, &self.diff(&["--cached", "--raw", "-z"]), &[])?;
        let patch = self.git(scratch, &self.diff(&["--cached", "--patch"]), &[])?;
        // ^ One chunk for each path of `raw`, in its order.
        let mut chunks: Vec<String> = Vec::new();
        for line in String::from_utf8_lossy(&patch).split_inclusive('\n') {
            match chunks.last_mut() {
                Some(chunk) if !line.starts_with("diff --git ") => chunk.push_str(line),
                _ => chunks.push(line.to_string()),
            }
        }
        Ok(raw
            .split(|byte| *byte == 0)
            .skip(1)
            .step_by(2)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .zip(chunks)
            .collect())
    }

    fn changes(&self) -> Result<Changes> {
        let read = self.files()?;
        let seal = self.seal(&read);
        let mut patches = self.patches(&read)?;
        let mut files = Vec::new();
        for (entry, _) in read {
            let mut patch = if entry.special && entry.status != b'D' {
                "a link or a nested repository: Apply does not write it\n".into()
            } else {
                patches.remove(&entry.path).unwrap_or_default()
            };
            let mut hunk = false;
            let (mut added, mut removed) = (0, 0);
            for line in patch.lines() {
                hunk |= line.starts_with("@@");
                match line.bytes().next() {
                    Some(b'+') if hunk => added += 1,
                    Some(b'-') if hunk => removed += 1,
                    _ => {}
                }
            }
            patch = shown(&patch);
            if patch.len() > PATCH_BYTES {
                let at = (0..=PATCH_BYTES)
                    .rev()
                    .find(|at| patch.is_char_boundary(*at))
                    .unwrap_or_default();
                patch.truncate(at);
                patch.push_str("\n… cut\n");
            }
            files.push(Change {
                kind: match entry.status {
                    b'A' => "added",
                    b'D' => "deleted",
                    _ => "changed",
                },
                path: entry.path,
                added,
                removed,
                patch,
            });
        }
        Ok(Changes { files, seal })
    }
}

/// A patch as a screen shows it: from its first hunk, with what git's header says that the
/// file's row does not (a binary file, a mode).
fn shown(patch: &str) -> String {
    const HEADER: [&str; 6] = [
        "diff --git ",
        "index ",
        "--- ",
        "+++ ",
        // ^ A new file that runs keeps its line.
        "new file mode 100644",
        "deleted file mode",
    ];
    let mut hunk = false;
    patch
        .split_inclusive('\n')
        .filter(|line| {
            hunk |= line.starts_with("@@");
            hunk || !HEADER.iter().any(|header| line.starts_with(header))
        })
        .collect()
}

/// The commit the copy's HEAD names, read from its files: no git runs with its config.
fn head_of(copy: &Path) -> Option<String> {
    let text = |name: &str| {
        let (bytes, _) = read_file(copy, name).ok()??;
        String::from_utf8(bytes).ok()
    };
    let head = text(".git/HEAD")?;
    let commit = match head.trim().strip_prefix("ref: ") {
        None => head.trim().to_string(),
        Some(name) => match text(&format!(".git/{name}")) {
            Some(commit) => commit.trim().to_string(),
            None => text(".git/packed-refs")?.lines().find_map(|line| {
                let (commit, named) = line.split_once(' ')?;
                (named == name).then(|| commit.to_string())
            })?,
        },
    };
    (commit.len() >= 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(commit)
}

/// A regular file of `root`, read with no link followed on its path: its bytes and whether it
/// runs. None when there is no file there.
fn read_file(root: &Path, relative: &str) -> Result<Option<(Vec<u8>, bool)>> {
    let normal = Path::new(relative)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    if !normal {
        bail!("{relative} is not a file of the project");
    }
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(NO_LINKS | libc::O_NONBLOCK)
        .open(root.join(relative));
    let mut file = match opened {
        Ok(file) => file,
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(libc::ENOENT) | Some(libc::ENOTDIR)
            ) =>
        {
            return Ok(None)
        }
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => {
            bail!("{relative} is a link, or is behind one")
        }
        Err(error) => return Err(error).with_context(|| format!("cannot read {relative}")),
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .with_context(|| format!("cannot read {relative}"))?;
    Ok(Some((bytes, meta.permissions().mode() & 0o111 != 0)))
}

/// What the chat's copy changed; none with no copy or nothing changed.
pub fn changes(dir: &ChatDir) -> Result<Option<Changes>> {
    let Some(open) = Open::new(dir)? else {
        return Ok(None);
    };
    Ok(Some(open.changes()?).filter(|changes| !changes.files.is_empty()))
}

/// How many files of the copy are not applied.
pub fn pending(dir: &ChatDir) -> Result<usize> {
    let Some(open) = Open::new(dir)? else {
        return Ok(0);
    };
    Ok(open.entries(&open.copy, true)?.len())
}

/// Write the copy's changes into the project, uncommitted, and remove the copy: only the files
/// the diff names. `seen` is the `seal` of what the owner was shown. Refused with `Conflict`,
/// nothing written, when the project has its own change to one of them. A write that fails
/// keeps the copy, and the next Apply writes the rest.
pub fn apply(dir: &ChatDir, seen: Option<&str>) -> Result<usize> {
    let _lock = locked(dir)?;
    let Some(open) = Open::new(dir)? else {
        bail!("chat {} has no changes to apply", dir.name());
    };
    let wanted = open.files()?;
    if wanted.is_empty() {
        bail!("chat {} has no changes to apply", dir.name());
    }
    // ^ Of the very bytes written below: the agent may still be at work.
    if seen.is_some_and(|seen| seen != open.seal(&wanted)) {
        bail!("the changes moved since they were shown; look again, then apply");
    }
    let main = &open.record.main;
    for (entry, file) in &wanted {
        if entry.special {
            bail!(
                "not applied: {} is a link or a nested repository, which Apply does not write",
                entry.path
            );
        }
        if entry.status != b'D' && file.is_none() {
            bail!("{} is gone from the copy", entry.path);
        }
    }
    let count = wanted.len();
    let own: Vec<String> = open
        .entries(main, false)?
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    let deleted: std::collections::HashSet<&str> = wanted
        .iter()
        .filter(|(entry, _)| entry.status == b'D')
        .map(|(entry, _)| entry.path.as_str())
        .collect();
    let mut conflicts = Vec::new();
    let mut writes = Vec::new();
    for (entry, file) in &wanted {
        let have = read_file(main, &entry.path)?;
        if have == *file {
            continue;
        }
        let conflict = match entry.status {
            // ^ New in the copy: nothing may be there, nor a file where a folder goes.
            b'A' => {
                have.is_some()
                    || in_the_way(main, &entry.path, &deleted)
                    || Path::new(&entry.path)
                        .ancestors()
                        .skip(1)
                        .filter_map(Path::to_str)
                        .any(|parent| {
                            !parent.is_empty()
                                && main.join(parent).is_file()
                                && !deleted.contains(parent)
                        })
            }
            _ => have.is_none() || own.contains(&entry.path),
        };
        if conflict {
            conflicts.push(entry.path.clone());
        }
        writes.push((entry.path.as_str(), file.as_ref()));
    }
    if !conflicts.is_empty() {
        return Err(Conflict(conflicts).into());
    }
    // ^ Deletions first: a file may take the place of a folder they empty, and the other way.
    writes.sort_by_key(|(_, file)| file.is_some());
    for (path, file) in writes {
        let target = main.join(path);
        match file {
            None => {
                remove(&target)?;
                let mut parent = target.parent();
                while let Some(folder) = parent.filter(|folder| *folder != main) {
                    if std::fs::remove_dir(folder).is_err() {
                        break;
                    }
                    parent = folder.parent();
                }
            }
            Some((bytes, runs)) => write_file(&target, bytes, *runs)
                .with_context(|| format!("cannot write {path} into the project"))?,
        }
    }
    forget(dir)?;
    Ok(count)
}

/// A folder of the project where a new file goes, holding more than what the copy deleted.
fn in_the_way(main: &Path, path: &str, deleted: &std::collections::HashSet<&str>) -> bool {
    let Ok(inside) = std::fs::read_dir(main.join(path)) else {
        return false;
    };
    inside.filter_map(|entry| entry.ok()).any(|entry| {
        let child = format!("{path}/{}", entry.file_name().to_string_lossy());
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => in_the_way(main, &child, deleted),
            _ => !deleted.contains(child.as_str()),
        }
    })
}

/// `bytes` at `target` through a file next to it, runnable or not.
fn write_file(target: &Path, bytes: &[u8], runs: bool) -> Result<()> {
    let folder = target.parent().context("the path has no folder")?;
    std::fs::create_dir_all(folder)?;
    let mode = match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.is_file() => meta.permissions().mode() & 0o777,
        _ => 0o644,
    };
    let mode = if runs { mode | 0o111 } else { mode & !0o111 };
    // ^ A folder the deletions left empty.
    let _ = std::fs::remove_dir(target);
    let options = AtomicWrite {
        mode: Some(mode),
        ..AtomicWrite::replace()
    };
    Ok(write_atomic(target, bytes, options)?)
}

/// Delete the copy and its changes. Returns how many files it had changed.
pub fn discard(dir: &ChatDir) -> Result<usize> {
    let _lock = locked(dir)?;
    // ^ A copy git cannot read any more is dropped all the same.
    let count = pending(dir).unwrap_or_default();
    forget(dir)?;
    Ok(count)
}

/// Before a chat closes: its copy goes when it changed nothing; a copy with changes stays and
/// the close is refused.
pub(super) fn close(dir: &ChatDir) -> Result<()> {
    if record(dir)?.is_none() {
        return Ok(());
    }
    let _lock = locked(dir)?;
    match pending(dir)? {
        0 => forget(dir),
        count => bail!(
            "chat {} has {} not applied: apply or drop them first (`wsx chat close {} --apply` or `--drop`)",
            dir.name(),
            files(count),
            dir.name()
        ),
    }
}
