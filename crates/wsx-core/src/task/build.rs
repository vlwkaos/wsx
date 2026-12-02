//! A working copy's cargo build folder: what the clone leaves out and what goes stale.
//! ref: docs/tasks.md "Build output"

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The sources to clone into each destination: every top-level entry of `main` but `.git`,
/// with `target/<profile>/incremental` left out. A copy builds with `CARGO_INCREMENTAL=0`
/// and never reads it, and once main's next build replaces it the clone's blocks are the
/// copy's own (5.4 GB for wsx).
pub(super) fn clone_groups(main: &Path, copy: &Path) -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
    let mut top = entries(main, |name| name != ".git")?;
    let target = main.join("target");
    if !fs::symlink_metadata(&target).is_ok_and(|metadata| metadata.is_dir()) {
        return Ok(vec![(top, copy.to_path_buf())]);
    }
    top.retain(|entry| entry != &target);
    let mut groups = vec![(top, copy.to_path_buf())];
    let mut plain = Vec::new();
    for entry in entries(&target, |_| true)? {
        if entry.join("incremental").is_dir() {
            let destination = copy
                .join("target")
                .join(entry.file_name().unwrap_or_default());
            groups.push((entries(&entry, |name| name != "incremental")?, destination));
        } else {
            plain.push(entry);
        }
    }
    groups.push((plain, copy.join("target")));
    groups.retain(|(sources, _)| !sources.is_empty());
    Ok(groups)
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
        .map(|entry| prune_deps(&entry.path().join("deps"), since))
        .sum()
}

/// Free disk (MiB) under which the build folders of idle copies go: the cleaner starts below
/// this and stops once it is free again. `tasks.minFreeGb` (the refusal) is lower.
/// `WSX_TEST_RECLAIM_BELOW_MB` is the task scenario's: its warm-copy sections failed on a Mac
/// with 10 GB free, where the real cleaner took the copies they keep (2026-11-28).
pub fn reclaim_below_mb() -> u64 {
    std::env::var("WSX_TEST_RECLAIM_BELOW_MB")
        .ok()
        .and_then(|mb| mb.parse().ok())
        .unwrap_or(15 * 1024)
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

/// Remove the build folder of the project's idle or parked task copies, the longest idle first,
/// while `free_mb` stays under `goal_mb`; return the copies cleaned. A cleaned copy builds again
/// in its next check. `except` is the copy that asks. ref: docs/tasks.md "Build output"
pub fn reclaim(
    project_id: &str,
    except: Option<&Path>,
    goal_mb: u64,
    free_mb: impl Fn() -> Option<u64>,
) -> Vec<PathBuf> {
    let now = SystemTime::now();
    let mut idle: Vec<(SystemTime, PathBuf)> = super::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        .filter(|record| Some(record.working_copy.as_path()) != except)
        .filter_map(|record| {
            let at = built_at(&record.working_copy.join("target"))?;
            let idle = now.duration_since(at).unwrap_or_default() >= IDLE_FOR;
            (idle || parked(&record)).then_some((at, record.working_copy))
        })
        .collect();
    idle.sort();
    let mut cleaned = Vec::new();
    for (_, copy) in idle {
        if free_mb().is_none_or(|free| free >= goal_mb) {
            break;
        }
        if fs::remove_dir_all(copy.join("target")).is_ok() {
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
    let mut built: Vec<(SystemTime, PathBuf)> = super::view::project_tasks(project_id)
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
        .map(|record| record.working_copy)
        .filter_map(|copy| Some((built_at(&copy.join("target"))?, copy)))
        .collect();
    // ^ Newest first: the first `warm` stay; any older copy goes once it is idle.
    built.sort_by_key(|b| std::cmp::Reverse(b.0));
    let mut cleaned = Vec::new();
    for (rank, (at, copy)) in built.into_iter().enumerate() {
        let idle = now.duration_since(at).unwrap_or_default();
        let stale = !drop_after.is_zero() && idle >= drop_after;
        if idle >= IDLE_FOR
            && (rank >= warm || stale)
            && fs::remove_dir_all(copy.join("target")).is_ok()
        {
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

fn prune_deps(deps: &Path, since: SystemTime) -> u64 {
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
            if rebuilt && newest(&files).is_some_and(|time| time < since) {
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
    use super::parked;
    use serde_json::json;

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
}
