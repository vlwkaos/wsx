//! A checkout's cargo build folder: what a task copy's clone leaves out and what goes stale.
//! ref: docs/tasks.md "Build output"

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The sources to clone into each destination: every top-level entry of `source` that `keep`
/// names (not `.git`), with `target/<profile>/incremental` left out. A copy builds with
/// `CARGO_INCREMENTAL=0` and never reads it, and once main's next build replaces it the
/// clone's blocks are the copy's own (5.4 GB for wsx).
pub(super) fn clone_groups(
    source: &Path,
    copy: &Path,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
    let mut top = entries(source, |name| name != ".git" && keep(name))?;
    let target = source.join("target");
    // ^ Only a real folder is cloned by profile; a `target` link or file is cloned as it is.
    let folder = fs::symlink_metadata(&target).is_ok_and(|metadata| metadata.is_dir());
    if folder {
        top.retain(|entry| entry != &target);
    }
    let mut groups = vec![(top, copy.to_path_buf())];
    if folder && keep("target") {
        groups.extend(target_groups(&target, &copy.join("target"))?);
    }
    groups.retain(|(sources, _)| !sources.is_empty());
    Ok(groups)
}

/// The groups that clone a build folder into `destination`, without `incremental`.
pub(super) fn target_groups(
    target: &Path,
    destination: &Path,
) -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
    if !fs::symlink_metadata(target).is_ok_and(|metadata| metadata.is_dir()) {
        return Ok(Vec::new());
    }
    let mut groups = Vec::new();
    let mut plain = Vec::new();
    for entry in entries(target, |_| true)? {
        if entry.join("incremental").is_dir() {
            let destination = destination.join(entry.file_name().unwrap_or_default());
            groups.push((entries(&entry, |name| name != "incremental")?, destination));
        } else {
            plain.push(entry);
        }
    }
    groups.push((plain, destination.to_path_buf()));
    Ok(groups)
}

/// The project's seed: `<parent>/<repo>-seed`, a clone of the copy whose checks passed last, built
/// with the tasks' settings. A new copy clones from it, not from main, so cargo finds main's
/// new tree already built (docs/design/parallel-copies.md "What keeps a clone valid").
pub fn seed_path(main: &Path) -> Option<PathBuf> {
    super::copy::working_copy_path_named(main, "seed").ok()
}

/// The file `seed()` writes first into the seed (and into the folder it builds the seed in):
/// the seed's identity. Only a folder that holds it is the seed; a project of the user's own
/// named `<repo>-seed` has none and is never read, replaced or removed.
pub(super) const SEED_MARK: &str = ".wsx-seed";

/// The seed's identity, when `<repo>-seed` is one wsx made and holds build output.
pub(super) fn seed_id(main: &Path) -> Option<String> {
    let seed = seed_path(main)?;
    seed.join("target").is_dir().then_some(())?;
    fs::read_to_string(seed.join(SEED_MARK)).ok()
}

/// The marker a copy gets when its build folder was cloned from the seed: the seed's identity.
/// A build folder not built in since holds none of its own blocks, so there is nothing to give
/// back; once a land makes another seed, the copy is the only holder of what it built.
const SEEDED: &str = ".seeded";

pub(super) fn mark_seeded(copy: &Path, seed_id: &str) {
    let target = copy.join("target");
    if target.is_dir() {
        let _ = fs::write(target.join(SEEDED), seed_id);
    }
}

fn built_since_seeded(main: &Path, target: &Path) -> bool {
    let marker = target.join(SEEDED);
    let Some(seeded) = fs::metadata(&marker).ok().and_then(|m| m.modified().ok()) else {
        return true;
    };
    if fs::read_to_string(&marker).ok() != seed_id(main) {
        return true;
    }
    fs::read_dir(target)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .any(|profile| {
            ["", "deps", ".fingerprint"].iter().any(|folder| {
                fs::metadata(profile.path().join(folder))
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .is_some_and(|at| at > seeded)
            })
        })
}

/// Give a copy's own build output back: its build folder goes and, when the project has a
/// seed, is cloned from it again, so the next build stays warm. False when it could not go.
pub fn reset_target(main: &Path, copy: &Path) -> bool {
    if !built_since_seeded(main, &copy.join("target")) {
        return false;
    }
    if fs::remove_dir_all(copy.join("target")).is_err() {
        return false;
    }
    clone_seeded_target(main, copy);
    true
}

/// Clone the seed's build folder into `copy`, which has none. Nothing is left of a failed clone.
fn clone_seeded_target(main: &Path, copy: &Path) {
    if let (Some(seed), Some(id)) = (seed_path(main), seed_id(main)) {
        let cloned = target_groups(&seed.join("target"), &copy.join("target"))
            .and_then(|groups| super::copy::clone_all(&groups, true));
        match cloned {
            Ok(()) => mark_seeded(copy, &id),
            Err(_) => {
                let _ = fs::remove_dir_all(copy.join("target"));
            }
        }
    }
}

/// A copy whose build folder the host removed after its last check (`BuildRemoved`) gets the
/// seed's again before it builds, as a new copy does; with no seed it builds from scratch. Does
/// nothing for a copy that has a build folder. ref: docs/tasks.md "Build output"
pub fn warm(main: &Path, copy: &Path) {
    if fs::symlink_metadata(copy.join("target")).is_err() {
        clone_seeded_target(main, copy);
    }
}

/// Remove the seed once no passing check refreshed it for `drop_after` (never when it is zero), and any
/// half-made seed of a host that ended. True when a seed went.
pub fn drop_seed(main: &Path, drop_after: Duration) -> bool {
    let Some(seed) = seed_path(main) else {
        return false;
    };
    let old = |path: &Path, age: Duration| {
        path.join(SEED_MARK).is_file()
            && fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|at| SystemTime::now().duration_since(at).ok())
                .is_some_and(|since| since >= age)
    };
    if let (Some(parent), Some(name)) = (seed.parent(), seed.file_name()) {
        let half = format!("{}-new-", name.to_string_lossy());
        for entry in entries(parent, |n| n.starts_with(&half)).unwrap_or_default() {
            if old(&entry, Duration::from_secs(3600)) {
                let _ = crate::fs_util::remove_tree(&entry);
            }
        }
    }
    !drop_after.is_zero() && old(&seed, drop_after) && crate::fs_util::remove_tree(&seed).is_ok()
}

fn entries(dir: &Path, keep: impl Fn(&str) -> bool) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("cannot list {}", dir.display()))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| keep(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    Ok(entries)
}

/// Remove the build output in `target/*/deps` that no build of this copy uses, and return
/// the bytes it took. Best effort: a file that cannot be read or removed stays.
///
/// 1. A unit (`<name>-<hash>`: its rlib, rmeta, binary, `.d` and objects) older than `since`,
///    the copy's birth, when a unit of the same name was built since: the clone's units of
///    main's other settings (main builds incrementally, so its workspace crates and test
///    binaries have other hashes). A wrong guess only costs a rebuild: cargo rebuilds a unit
///    whose output is gone.
/// 2. In a unit, the objects of all but the newest rustc session. On macOS the dev profile's
///    `split-debuginfo=unpacked` keeps a binary's `.rcgu.o` files beside it for its debug
///    info, and an incremental build names them by session and never removes the old ones
///    (about 0.2 GB per wsx rebuild). The binary refers only to its last session's objects.
pub fn prune(copy: &Path, since: SystemTime) -> u64 {
    let Ok(profiles) = fs::read_dir(copy.join("target")) else {
        return 0;
    };
    profiles
        .filter_map(|entry| entry.ok())
        .map(|entry| prune_deps(&entry.path().join("deps"), since, None))
        .sum()
}

/// Prune the main checkout's own build folder, a profile only while no cargo holds its lock, and
/// return how many `incremental/` folders went. ref: docs/tasks.md "Build output"
///
/// 1. An `incremental/<crate>-<hash>` folder that no compile wrote for `drop_after` (zero: off),
///    or for `IDLE_FOR` when `low_disk`. Each package selection, test build and toolchain has
///    its own, which rustc never removes. A wrong guess costs one compile from scratch.
/// 2. In `deps`, the objects of old rustc sessions (`prune`'s second rule), and a unit older
///    than `drop_after` with a source that changed since: cargo builds it again before any use.
///    A unit that is only old stays, since a build may still use it.
pub fn prune_main(main: &Path, drop_after: Duration, low_disk: bool) -> usize {
    let now = SystemTime::now();
    // ^ Zero is off: nothing is older than the epoch.
    let before = |age: Duration| match age.is_zero() {
        true => SystemTime::UNIX_EPOCH,
        false => now.checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH),
    };
    let since = before(drop_after);
    let unused = before(if low_disk { IDLE_FOR } else { drop_after });
    let Ok(profiles) = fs::read_dir(main.join("target")) else {
        return 0;
    };
    let mut removed = 0;
    for profile in profiles.filter_map(|entry| entry.ok()) {
        let profile = profile.path();
        let Some(_locks) = cargo_locks(&profile) else {
            continue;
        };
        prune_deps(&profile.join("deps"), since, Some(main));
        let Ok(folders) = fs::read_dir(profile.join("incremental")) else {
            continue;
        };
        removed += folders
            .filter_map(|entry| entry.ok())
            // ^ rustc adds a session folder on each compile, which moves the folder's time.
            .filter(|entry| {
                entry
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|at| at < unused)
            })
            .filter(|entry| fs::remove_dir_all(entry.path()).is_ok())
            .count();
    }
    removed
}

/// Cargo's build locks of a profile folder, held until dropped, so a cargo that starts waits.
/// `None` while a cargo holds one, and for a folder with none (no cargo profile). Cargo 1.93
/// takes `.cargo-lock`; 1.96 takes `.cargo-build-lock` too.
fn cargo_locks(profile: &Path) -> Option<Vec<fs::File>> {
    let mut held = Vec::new();
    for name in [".cargo-lock", ".cargo-build-lock"] {
        let Ok(file) = fs::File::open(profile.join(name)) else {
            continue;
        };
        if !crate::fs_util::flock(file.as_raw_fd(), true).unwrap_or(false) {
            return None;
        }
        held.push(file);
    }
    (!held.is_empty()).then_some(held)
}

/// Free disk (MiB) under which the build folders of idle copies go: the cleaner starts below
/// this and stops once it is free again. `tasks.reclaimBelowGb` is `reclaim_below_gb`;
/// `tasks.minFreeGb` (the refusal) is lower.
/// `WSX_TEST_RECLAIM_BELOW_MB` is the task scenario's: its warm-copy sections failed on a Mac
/// with 10 GB free, where the real cleaner took the copies they keep (2026-11-28).
pub fn reclaim_below_mb(reclaim_below_gb: u64) -> u64 {
    std::env::var("WSX_TEST_RECLAIM_BELOW_MB")
        .ok()
        .and_then(|mb| mb.parse().ok())
        .unwrap_or(reclaim_below_gb * 1024)
}

/// What a turn needs free: `tasks.minFreeGb` and the build its copy will still write.
/// ref: docs/tasks.md "Free disk"
pub struct DiskNeed {
    pub min_mb: u64,
    /// What a built copy of the project holds: the median of the copies that hold a build, else
    /// the last one measured. 0: none seen yet.
    pub expected_mb: u64,
    /// What this copy has built itself.
    pub held_mb: u64,
}

impl DiskNeed {
    pub fn total_mb(&self) -> u64 {
        self.min_mb + self.expected_mb.saturating_sub(self.held_mb)
    }

    /// "3.2 GB free of the 7.1 GB a task needs (3 GB minimum + 4.1 GB for its build: ...)".
    pub fn reason(&self, free_mb: u64) -> String {
        let gb = |mb: u64| mb as f64 / 1024.0;
        let mut reason = format!(
            "{:.1} GB free of the {:.0} GB a task needs",
            gb(free_mb),
            gb(self.total_mb()).ceil()
        );
        let add = self.total_mb() - self.min_mb;
        if add > 0 {
            reason.push_str(&format!(
                " ({:.0} GB minimum + {:.1} GB for its build: a built copy holds {:.1} GB, this one {:.1} GB)",
                gb(self.min_mb),
                gb(add),
                gb(self.expected_mb),
                gb(self.held_mb)
            ));
        }
        reason
    }
}

/// The disk `record`'s copy needs before a turn. `tasks.minFreeGb` 0 turns the check off.
pub fn disk_need(record: &super::TaskRecord, min_gb: u64) -> DiskNeed {
    let held = |record: &super::TaskRecord| {
        let born = SystemTime::UNIX_EPOCH + Duration::from_millis(record.created_unix_ms);
        held_bytes(&record.working_copy.join("target"), born) / (1024 * 1024)
    };
    if min_gb == 0 {
        return DiskNeed {
            min_mb: 0,
            expected_mb: 0,
            held_mb: 0,
        };
    }
    let mut built: Vec<u64> = super::view::project_tasks(&record.project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, other)| other.ok())
        .map(|other| held(&other))
        .filter(|mb| *mb > 0)
        .collect();
    built.sort();
    // ^ The last measure outlives the copies: a reclaim takes their build folders.
    let remembered = super::store::project_dir(&record.project_id)
        .map(|dir| dir.join("build-mb"))
        .ok();
    let expected_mb = match built.get(built.len() / 2) {
        Some(mb) => {
            if let Some(file) = remembered.as_ref().filter(|file| {
                fs::read_to_string(file).ok().as_deref() != Some(mb.to_string().as_str())
            }) {
                let _ = fs::write(file, mb.to_string());
            }
            *mb
        }
        None => remembered
            .and_then(|file| fs::read_to_string(file).ok())
            .and_then(|mb| mb.trim().parse().ok())
            .unwrap_or(0),
    };
    DiskNeed {
        min_mb: min_gb * 1024,
        expected_mb,
        held_mb: held(record),
    }
}

/// The bytes of the files in `dir` written at or after `since`: what a copy built itself. A clone
/// keeps its source's modification times, so what the copy was born with does not count.
fn held_bytes(dir: &Path, since: SystemTime) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => held_bytes(&entry.path(), since),
            Ok(kind) if kind.is_file() => entry
                .metadata()
                .ok()
                .filter(|metadata| metadata.modified().is_ok_and(|at| at >= since))
                .map_or(0, |metadata| metadata.len()),
            _ => 0,
        })
        .sum()
}
/// A copy whose build folder nothing touched this long counts as idle.
const IDLE_FOR: Duration = Duration::from_secs(30 * 60);

/// The newest change of a copy's build folder (the folder, each profile and its `deps`), which a
/// cargo run in it always moves.
fn built_at(target: &Path) -> Option<SystemTime> {
    let mut newest = fs::metadata(target).ok()?.modified().ok()?;
    for profile in fs::read_dir(target).ok()?.filter_map(|e| e.ok()) {
        for folder in [
            profile.path(),
            profile.path().join("deps"),
            profile.path().join(".fingerprint"),
        ] {
            if let Some(at) = fs::metadata(&folder).ok().and_then(|m| m.modified().ok()) {
                newest = newest.max(at);
            }
        }
    }
    Some(newest)
}

/// A task that waits on what runs no cargo in its copy (the owner, the plan's go, the disk, the
/// load or the check slot) or failed: the low-disk pass may take its build folder at once, not
/// only after `IDLE_FOR`. A wait on its own check-run, by hand or on the usage limit (a turn cut
/// mid-command) is not parked, and neither is a ready task, whose landing may rerun checks.
fn parked(record: &super::TaskRecord) -> bool {
    use super::{TaskState, WaitOn};
    match record.state {
        TaskState::Failed => true,
        TaskState::Waiting => record.waiting.as_ref().is_some_and(|wait| {
            matches!(
                wait.on,
                WaitOn::Owner | WaitOn::Plan | WaitOn::Disk | WaitOn::Load | WaitOn::CheckSlot
            )
        }),
        _ => false,
    }
}

/// Give back the build output of the project's idle or parked task copies, the longest idle
/// first, while `free_mb` stays under `goal_mb`; return the copies cleaned. A cleaned copy
/// is cloned from the seed again, or builds from scratch without one. `except` is the copy that asks. ref: docs/tasks.md "Build output"
pub fn reclaim(
    project_id: &str,
    except: Option<&Path>,
    goal_mb: u64,
    free_mb: impl Fn() -> Option<u64>,
) -> Vec<PathBuf> {
    let now = SystemTime::now();
    let mut idle: Vec<(SystemTime, PathBuf, PathBuf)> = super::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        .filter(|record| Some(record.working_copy.as_path()) != except)
        .filter_map(|record| {
            let at = built_at(&record.working_copy.join("target"))?;
            let idle = now.duration_since(at).unwrap_or_default() >= IDLE_FOR;
            (idle || parked(&record)).then_some((at, record.project_path, record.working_copy))
        })
        .collect();
    idle.sort();
    let mut cleaned = Vec::new();
    for (_, main, copy) in idle {
        if free_mb().is_none_or(|free| free >= goal_mb) {
            break;
        }
        if reset_target(&main, &copy) {
            cleaned.push(copy);
        }
    }
    cleaned
}

/// Keep at most `warm` of the project's task copies with a build folder, and none idle for
/// `drop_after` or longer (none when it is zero): remove the build folder of the others, the
/// longest idle first, at any free disk; return the copies cleaned. A copy built within
/// `IDLE_FOR` is never cleaned, so a running build keeps its folder. `reclaim` is the low-disk
/// pass. ref: docs/tasks.md "Build output"
pub fn trim(project_id: &str, warm: usize, drop_after: Duration) -> Vec<PathBuf> {
    let now = SystemTime::now();
    let mut built: Vec<(SystemTime, PathBuf, PathBuf)> = super::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        // ^ A copy whose worker or checks run keeps its build folder, however long they take.
        .filter(|record| {
            !matches!(
                record.state,
                super::TaskState::Working | super::TaskState::Checking
            )
        })
        .filter_map(|record| {
            let at = built_at(&record.working_copy.join("target"))?;
            Some((at, record.project_path, record.working_copy))
        })
        .collect();
    // ^ Newest first: the first `warm` stay; any older copy goes once it is idle.
    built.sort_by_key(|b| std::cmp::Reverse(b.0));
    let mut cleaned = Vec::new();
    for (rank, (at, main, copy)) in built.into_iter().enumerate() {
        let idle = now.duration_since(at).unwrap_or_default();
        let stale = !drop_after.is_zero() && idle >= drop_after;
        if idle >= IDLE_FOR && (rank >= warm || stale) && reset_target(&main, &copy) {
            cleaned.push(copy);
        }
    }
    cleaned
}

struct File {
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
    /// The rustc session of an incremental object (`<unit>.<cgu>.<session>.rcgu.o`); empty
    /// for any other file.
    session: String,
}

/// One `deps`: units older than `since` and the objects of old rustc sessions. Which old unit
/// goes: of a task copy (`main` `None`) one whose name was built since, of the main checkout
/// one that is `outdated`.
fn prune_deps(deps: &Path, since: SystemTime, main: Option<&Path>) -> u64 {
    let Ok(read) = fs::read_dir(deps) else {
        return 0;
    };
    // ^ name -> hash -> files
    let mut units: BTreeMap<String, BTreeMap<String, Vec<File>>> = BTreeMap::new();
    for entry in read.filter_map(|entry| entry.ok()) {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Some((name, hash, session)) = unit_of(&file_name) else {
            continue;
        };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        units
            .entry(name)
            .or_default()
            .entry(hash)
            .or_default()
            .push(File {
                path: entry.path(),
                bytes: metadata.len(),
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                session,
            });
    }
    let newest = |files: &[File]| files.iter().map(|file| file.modified).max();
    let mut stale = Vec::new();
    for hashes in units.into_values() {
        let rebuilt = hashes
            .values()
            .any(|files| newest(files).is_some_and(|time| time >= since));
        for files in hashes.into_values() {
            let gone =
                newest(&files)
                    .filter(|time| *time < since)
                    .is_some_and(|built| match main {
                        Some(main) => outdated(&files, main, built),
                        None => rebuilt,
                    });
            if gone {
                stale.extend(files);
                continue;
            }
            // ^ A session reuses the unchanged objects of the one before with their times, so
            // two sessions can end at the same time: both stay.
            let mut ends: BTreeMap<&str, SystemTime> = BTreeMap::new();
            for file in files.iter().filter(|file| !file.session.is_empty()) {
                let end = ends.entry(&file.session).or_insert(file.modified);
                *end = (*end).max(file.modified);
            }
            let last = ends.values().max().copied();
            let old: Vec<String> = ends
                .iter()
                .filter(|(_, end)| Some(**end) != last)
                .map(|(session, _)| session.to_string())
                .collect();
            stale.extend(files.into_iter().filter(|file| old.contains(&file.session)));
        }
    }
    stale
        .into_iter()
        .filter(|file| fs::remove_file(&file.path).is_ok())
        .map(|file| file.bytes)
        .sum()
}

/// Whether a source that the unit's dep-info lists (a `<path>:` line, relative to the workspace
/// root) changed after the unit was built. A registry dependency's never does.
fn outdated(files: &[File], main: &Path, built: SystemTime) -> bool {
    files
        .iter()
        .filter(|file| file.path.extension().is_some_and(|e| e == "d"))
        .filter_map(|file| fs::read_to_string(&file.path).ok())
        .any(|dep_info| {
            dep_info
                .lines()
                .filter_map(|line| line.strip_suffix(':'))
                .any(|source| {
                    fs::metadata(main.join(source.replace("\\ ", " ")))
                        .and_then(|metadata| metadata.modified())
                        .is_ok_and(|changed| changed > built)
                })
        })
}

/// `(name, hash, session)` of a file in `deps`: `lib<name>-<hash>.rlib`, `<name>-<hash>`,
/// `<name>-<hash>.d`, `<name>-<hash>.<cgu>.<session>.rcgu.o` (incremental) or
/// `<name>-<hash>.<crate>.<cgu>-cgu.<n>.rcgu.o`.
fn unit_of(file_name: &str) -> Option<(String, String, String)> {
    let (stem, rest) = file_name.split_once('.').unwrap_or((file_name, ""));
    let (name, hash) = stem.rsplit_once('-')?;
    if hash.len() != 16 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let name = match rest {
        "rlib" | "rmeta" | "dylib" | "so" | "a" => name.strip_prefix("lib").unwrap_or(name),
        _ => name,
    };
    let session = rest
        .strip_suffix(".rcgu.o")
        .and_then(|object| object.split_once('.'))
        .filter(|(_, session)| !session.contains('.') && !session.contains("-cgu"))
        .map(|(_, session)| session.to_string())
        .unwrap_or_default();
    Some((name.to_string(), hash.to_string(), session))
}

#[cfg(test)]
mod tests {
    use super::{held_bytes, parked, prune_main, DiskNeed};
    use serde_json::json;
    use std::fs::{self, File};
    use std::os::fd::AsRawFd;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    fn record(state: &str, on: Option<&str>) -> crate::task::TaskRecord {
        let mut record = json!({
            "id": 1, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
            "default_branch": "main", "base": "abc", "branch": "wsx/t1",
            "working_copy": "/p-t1", "pane_id": null, "adapter": "claude", "model": "m",
            "checks": [], "agent_session": null, "state": state, "revision": 0,
            "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
        });
        if let Some(on) = on {
            record["waiting"] = json!({ "on": on, "reason": "because" });
        }
        serde_json::from_value(record).unwrap()
    }

    // ^ The low-disk pass takes a parked copy's build at once; a copy that may run cargo keeps it
    // until it is idle (2026-12-02: a disk-waiting task's 16 GB stayed while every task waited).
    #[test]
    fn only_a_copy_that_runs_no_cargo_is_parked() {
        for on in ["owner", "plan", "disk", "load", "check_slot"] {
            assert!(parked(&record("waiting", Some(on))), "{on}");
        }
        assert!(parked(&record("failed", None)));
        for on in ["hand", "check_run", "limit"] {
            assert!(!parked(&record("waiting", Some(on))), "{on}");
        }
        for state in ["working", "checking", "ready", "landed", "closed"] {
            assert!(!parked(&record(state, None)), "{state}");
        }
    }

    // ^ A clone keeps its source's times: only what a copy wrote itself is what it built, and a
    // copy that built as much as a built copy holds adds nothing.
    #[test]
    fn a_copy_holds_what_it_wrote_since_its_birth_and_adds_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let deps = tmp.path().join("debug/deps");
        fs::create_dir_all(&deps).unwrap();
        let born = SystemTime::now() - Duration::from_secs(60);
        for (name, age) in [("cloned", 3600), ("built", 10)] {
            let file = File::create(deps.join(name)).unwrap();
            file.set_len(3 * 1024 * 1024).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
        }
        assert_eq!(held_bytes(tmp.path(), born), 3 * 1024 * 1024);
        let need = |held_mb| DiskNeed {
            min_mb: 3072,
            expected_mb: 2048,
            held_mb,
        };
        assert_eq!(need(0).total_mb(), 5120);
        assert_eq!(need(512).total_mb(), 4608);
        assert_eq!(need(4096).total_mb(), 3072);
    }

    const HOUR: Duration = Duration::from_secs(60 * 60);

    fn aged(path: &Path, age: Duration) {
        File::open(path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    // ^ The main checkout's target/ grew until someone deleted it (5.5 GB of incremental,
    // 2026-12-10).
    #[test]
    fn main_loses_old_build_output_and_keeps_what_builds_use() {
        let _tmp_main = tempfile::tempdir().unwrap();
        let main = _tmp_main.path().to_path_buf();
        let profile = main.join("target/debug");
        let deps = profile.join("deps");
        let incremental = profile.join("incremental");
        fs::create_dir_all(&deps).unwrap();
        let folders = [("app-old", 48), ("app-today", 2), ("app-now", 0)];
        for (folder, hours) in folders {
            fs::create_dir_all(incremental.join(folder).join("s-1")).unwrap();
            aged(&incremental.join(folder), hours * HOUR);
        }
        let unit = |name: &str, hours: u32| {
            let path = deps.join(name);
            fs::write(&path, "x").unwrap();
            aged(&path, hours * HOUR);
        };
        // ^ A source changed a day ago: a unit built before it is built again before any use, and
        // the one built since has the objects of two sessions. A dependency never changes.
        fs::write(main.join("lib.rs"), "x").unwrap();
        aged(&main.join("lib.rs"), 36 * HOUR);
        let dep_info = |name: &str, source: &str, hours: u32| {
            let path = deps.join(name);
            fs::write(&path, format!("x.d: {source}\n\n{source}:\n")).unwrap();
            aged(&path, hours * HOUR);
        };
        dep_info("app-1111111111111111.d", "lib.rs", 48);
        unit("libapp-1111111111111111.rlib", 48);
        dep_info("app-2222222222222222.d", "lib.rs", 30);
        unit("app-2222222222222222.cgu.s1.rcgu.o", 31);
        unit("app-2222222222222222.cgu.s2.rcgu.o", 30);
        dep_info("dep-3333333333333333.d", "/nowhere/dep.rs", 48);
        unit("libdep-3333333333333333.rlib", 48);
        unit("libdep-4444444444444444.rlib", 0);
        let kept = |folder: &Path| {
            let mut names: Vec<String> = fs::read_dir(folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };

        // ^ No cargo lock: not a profile cargo made.
        assert_eq!(prune_main(&main, 24 * HOUR, true), 0);
        let lock = profile.join(".cargo-lock");
        let build = File::create(&lock).unwrap();
        assert!(crate::fs_util::flock(build.as_raw_fd(), true).unwrap());
        assert_eq!(prune_main(&main, 24 * HOUR, true), 0, "cargo builds");
        assert_eq!(kept(&deps).len(), 8);
        drop(build);

        assert_eq!(prune_main(&main, Duration::ZERO, false), 0);
        assert_eq!(kept(&incremental), ["app-now", "app-old", "app-today"]);
        assert_eq!(prune_main(&main, 24 * HOUR, false), 1);
        assert_eq!(kept(&incremental), ["app-now", "app-today"]);
        assert_eq!(
            kept(&deps),
            [
                "app-2222222222222222.cgu.s2.rcgu.o",
                "app-2222222222222222.d",
                "dep-3333333333333333.d",
                "libdep-3333333333333333.rlib",
                "libdep-4444444444444444.rlib",
            ]
        );
        assert_eq!(prune_main(&main, 24 * HOUR, true), 1, "low disk");
        assert_eq!(kept(&incremental), ["app-now"]);
    }
}
