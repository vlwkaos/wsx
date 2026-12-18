//! A task's working copy: its own git worktree holding a copy-on-write clone
//! of the main checkout's files, so builds start warm.
//! ref: docs/tasks.md "Working copy"

use super::view::short_commit;
use super::{now_unix_ms, Dropped, TaskRecord, TaskState};
use crate::config::project::load_task_config;
use crate::git::{git_cmd, run_clearing_stale_lock, worktree::list_worktrees, LockCleared};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

/// The scratch folder of a checkout (the owner's convention for temp and generated files).
pub const SCRATCH_DIR: &str = ".work";

#[derive(Debug, Clone)]
pub struct WorkingCopy {
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
}

fn branch_name(id: u32) -> String {
    format!("wsx/t{id}")
}

/// `<parent>/<repo>-t<n>`: the main checkout's volume, so the clone shares blocks.
fn working_copy_path(main: &Path, id: u32) -> Result<PathBuf> {
    working_copy_path_named(main, &format!("t{id}"))
}

/// `<parent>/<repo>-<suffix>` beside the main checkout.
pub fn working_copy_path_named(main: &Path, suffix: &str) -> Result<PathBuf> {
    let parent = main
        .parent()
        .context("the main checkout has no parent folder")?;
    let name = main
        .file_name()
        .context("the main checkout has no name")?
        .to_string_lossy();
    Ok(parent.join(format!("{name}-{suffix}")))
}

/// The main repository's git folder, as `git rev-parse --git-common-dir` names it.
pub fn git_common_dir(repo: &Path) -> Result<PathBuf> {
    let text = git(
        repo,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    Ok(PathBuf::from(text.trim()))
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = git_cmd(repo)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    finished(args, output)
}

/// How long a read-only git call of the ledger and the land check waits.
pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// `git` that reads and gives up after `READ_TIMEOUT`: a git that hangs is an error (an
/// `io::Error` of kind `TimedOut` at the root), not a caller that waits for ever.
pub fn read(repo: &Path, args: &[&str]) -> Result<String> {
    let output = crate::git::output_with_timeout(git_cmd(repo).args(args), READ_TIMEOUT)
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    finished(args, output)
}

/// `git` for a step that takes the checkout's index lock; a stale one is cleared and the
/// step runs again. ref: docs/tasks.md "Landing"
fn git_clearing_lock(repo: &Path, args: &[&str]) -> Result<(String, Option<LockCleared>)> {
    let (output, cleared) = run_clearing_stale_lock(repo, args)
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    let text = finished(args, output).map_err(|error| match &cleared {
        // ^ The caller never sees `cleared` of a step that failed: say it here.
        Some(lock) => anyhow::anyhow!(
            "{error:#}; wsx had removed the stale {} ({} s old) first",
            lock.path.display(),
            lock.age_s
        ),
        None => error,
    })?;
    Ok((text, cleared))
}

fn finished(args: &[&str], output: std::process::Output) -> Result<String> {
    if !output.status.success() {
        bail!(
            "git {} exited {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn resolve_commit(repo: &Path, revision: &str) -> Result<String> {
    git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{revision}^{{commit}}"),
        ],
    )
    .with_context(|| format!("{revision} is not a commit in {}", repo.display()))
}

pub fn tree(repo: &Path, revision: &str) -> Result<String> {
    git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{revision}^{{tree}}"),
        ],
    )
    .with_context(|| format!("{revision} has no tree in {}", repo.display()))
}

/// HEAD's tree when the checkout has no change, untracked files included; otherwise `None`.
pub fn clean_tree(checkout: &Path) -> Result<Option<String>> {
    if !git(
        checkout,
        &["status", "--porcelain", "--untracked-files=all"],
    )?
    .is_empty()
    {
        return Ok(None);
    }
    tree(checkout, "HEAD").map(Some)
}

/// Create the working copy. On failure nothing is left: no folder, worktree or branch.
pub fn create(main: &Path, base_revision: &str, id: u32) -> Result<WorkingCopy> {
    let path = working_copy_path(main, id)?;
    let branch = branch_name(id);
    if crate::git::worktree::branch_exists(main, &branch) {
        bail!(
            "branch {branch} already exists in {}; delete it first",
            main.display()
        );
    }
    let base = make(main, base_revision, &path, Some(&branch))?;
    Ok(WorkingCopy { path, branch, base })
}

/// A working copy at `path` with no branch, for a run on one commit (a deploy, a release, a
/// commit's checks). It gets none of the main checkout's `.work`, so what its own holds is the
/// run's. Returns the commit.
pub fn create_detached(main: &Path, revision: &str, path: &Path) -> Result<String> {
    make(main, revision, path, None)
}

/// Make the worktree at `path` and fill it. On failure nothing is left: no folder,
/// worktree or branch.
fn make(main: &Path, revision: &str, path: &Path, branch: Option<&str>) -> Result<String> {
    if main.join(".gitmodules").exists() {
        bail!(
            "{} has submodules; task working copies do not support them yet",
            main.display()
        );
    }
    let base = resolve_commit(main, revision)?;
    if fs::symlink_metadata(path).is_ok() {
        bail!(
            "{} already exists; remove it or close its task first",
            path.display()
        );
    }
    let path_text = path.to_string_lossy().to_string();
    git(
        main,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "--detach",
            &path_text,
            &base,
        ],
    )?;
    if let Err(error) = fill(main, path, &base, branch) {
        return match remove(main, path, branch) {
            Ok(()) => Err(error.context("nothing was left behind")),
            Err(cleanup) => Err(error.context(format!(
                "cleanup also failed, remove {} by hand: {cleanup:#}",
                path.display()
            ))),
        };
    }
    Ok(base)
}

fn fill(main: &Path, path: &Path, base: &str, branch: Option<&str>) -> Result<()> {
    // ^ Best effort: a copy never fails for it; the land refuses a committed copy of a look picture anyway.
    let _ = exclude_scratch(main);
    let seed = super::build::seed_path(main).zip(super::build::seed_id(main));
    let groups_of = |source: &Path| -> Result<Vec<(Vec<PathBuf>, PathBuf)>> {
        let mut groups = if source == main {
            super::build::clone_groups(main, path, |_| true)?
        } else {
            // ^ The seed has the landed copy's files and build output; what git ignores comes
            // from main (a `.env`, an installed `node_modules`).
            let ignored = ignored_entries(main);
            let mut groups = super::build::clone_groups(source, path, |name| {
                name != super::build::SEED_MARK && !ignored.iter().any(|i| i == name)
            })?;
            let mut from_main: Vec<PathBuf> = ignored.iter().map(|name| main.join(name)).collect();
            from_main.push(main.join(SCRATCH_DIR));
            groups.push((from_main, path.to_path_buf()));
            groups
        };
        if branch.is_none() {
            let scratch = main.join(SCRATCH_DIR);
            for (sources, _) in &mut groups {
                sources.retain(|source| *source != scratch);
            }
        }
        for (sources, _) in &mut groups {
            sources.retain(|source| fs::symlink_metadata(source).is_ok());
        }
        groups.retain(|(sources, _)| !sources.is_empty());
        Ok(groups)
    };
    // ^ The seed first, then main, each by clone; a volume that cannot clone copies main plainly.
    let from_seed = seed.as_ref().map(|(seed, _)| (seed.as_path(), true));
    let attempts = from_seed.into_iter().chain([(main, true), (main, false)]);
    let mut filled = Err(anyhow::anyhow!("nothing to copy"));
    for (source, copy_on_write) in attempts {
        filled = groups_of(source).and_then(|groups| clone_all(&groups, copy_on_write));
        if filled.is_ok() {
            if let Some((_, id)) = seed.as_ref().filter(|_| source != main) {
                super::build::mark_seeded(path, id);
            }
            break;
        }
        clear_except_git(path)?;
    }
    filled?;
    // ^ A worktree nested in the main checkout keeps a `.git` file pointing at
    // the main repository's admin folder. Its copy must not exist here.
    for nested in list_worktrees(main)? {
        if let Ok(relative) = nested.path.strip_prefix(main) {
            if !relative.as_os_str().is_empty() {
                let _ = crate::fs_util::remove_tree(&path.join(relative));
            }
        }
    }
    // ^ Fill the empty index first: `reset --hard` on it rewrites every file with a new
    // mtime, and cargo then rebuilds every workspace crate instead of reusing the clone.
    git(path, &["reset", "--quiet", base])?;
    git(path, &["reset", "--hard", "--quiet", base])?;
    git(path, &["clean", "-fdq"])?;
    if let Some(branch) = branch {
        git(path, &["switch", "--quiet", "-c", branch])?;
    }
    Ok(())
}

/// Clone each group's entries into its destination.
pub(super) fn clone_all(groups: &[(Vec<PathBuf>, PathBuf)], copy_on_write: bool) -> Result<()> {
    groups
        .iter()
        .try_for_each(|(sources, destination)| clone_entries(sources, destination, copy_on_write))
}

/// The top-level entries of `main` that git ignores whole, but its build folder and scratch
/// folder: what a copy takes from main, not from the seed.
fn ignored_entries(main: &Path) -> Vec<String> {
    let listed = read(
        main,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )
    .unwrap_or_default();
    listed
        .lines()
        .map(|line| line.trim_end_matches('/'))
        .filter(|name| !name.contains('/') && *name != "target" && *name != SCRATCH_DIR)
        .map(str::to_string)
        .collect()
}

/// Make the seed of `main`'s project from `landed`, a copy that just landed: its files and the
/// build output its checks made with the tasks' settings, without `.work`. A host that cannot
/// clone copy-on-write makes none. The old seed goes after the new one is whole. A copy whose
/// build folder is gone (`LogEvent::BuildRemoved`) leaves the seed as it is: one without build
/// output would take the place of a warm one.
pub fn seed(main: &Path, landed: &Path) -> Result<()> {
    use super::build::SEED_MARK;
    if fs::symlink_metadata(landed.join("target")).is_err() {
        return Ok(());
    }
    let seed = super::build::seed_path(main).context("no place for the seed")?;
    let next = working_copy_path_named(main, &format!("seed-new-{}", std::process::id()))?;
    // ^ A folder of these names without the mark is not wsx's: it stays and there is no seed.
    for folder in [&seed, &next] {
        if folder.symlink_metadata().is_ok() && !folder.join(SEED_MARK).is_file() {
            bail!("{} is not a seed, it stays", folder.display());
        }
    }
    let _ = crate::fs_util::remove_tree(&next);
    // ^ The identity goes in first, so a half-made seed is still known as one.
    let id = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |at| at.as_nanos())
    );
    let built = fs::create_dir_all(&next)
        .and_then(|()| fs::write(next.join(SEED_MARK), &id))
        .map_err(anyhow::Error::from)
        .and_then(|()| super::build::clone_groups(landed, &next, |name| name != SCRATCH_DIR))
        .and_then(|groups| clone_all(&groups, true));
    if let Err(error) = built {
        let _ = crate::fs_util::remove_tree(&next);
        return Err(error.context("the seed was not made"));
    }
    let _ = crate::fs_util::remove_tree(&seed);
    // ^ Two hosts whose last checks pass at once both get here: the later rename meets the
    // other's seed, and its own half-made one goes rather than wait for `drop_seed`'s hour.
    fs::rename(&next, &seed).or_else(|error| {
        let _ = crate::fs_util::remove_tree(&next);
        Err(error).context("cannot put the seed in place")
    })
}

fn clone_entries(entries: &[PathBuf], destination: &Path, copy_on_write: bool) -> Result<()> {
    fs::create_dir_all(destination)
        .with_context(|| format!("cannot make {}", destination.display()))?;
    let mut command = Command::new("cp");
    if copy_on_write {
        command.arg(if cfg!(target_os = "macos") {
            "-c"
        } else {
            "--reflink=always"
        });
    }
    // ^ `-p` keeps the folders' mtimes: a build script that watches a folder reruns when it moves.
    let output = command
        .arg("-R")
        .arg("-p")
        .args(entries)
        .arg(destination)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("cannot run cp")?;
    if !output.status.success() {
        bail!(
            "cp exited {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn clear_except_git(path: &Path) -> Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            crate::fs_util::remove_tree(&entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Remove the worktree at `path` and its branch, if it has one.
pub fn remove(main: &Path, path: &Path, branch: Option<&str>) -> Result<()> {
    remove_folder(main, path)?;
    branch.map_or(Ok(()), |branch| delete_branch(main, branch))
}

/// Remove a run copy ([`create_detached`]). With `keep`, for a run that failed or was killed,
/// what it left in `.work` (a scenario's diagnostics) first moves to
/// `<main>/.work/<copy's name>`, with `-<unix ms>` added when that is taken, which the scratch
/// sweep bounds; returns that folder.
/// ref: docs/tasks.md "Deploy and release"
pub fn remove_run(main: &Path, path: &Path, keep: bool) -> Result<Option<PathBuf>> {
    let scratch = path.join(SCRATCH_DIR);
    let left = keep && fs::read_dir(&scratch).is_ok_and(|mut entries| entries.next().is_some());
    let kept = match path.file_name() {
        Some(name) if left => {
            let mut kept = main.join(SCRATCH_DIR).join(name);
            // ^ A copy's name ends in a process id, which gets reused: an earlier run's folder
            // may still have it.
            if fs::symlink_metadata(&kept).is_ok() {
                kept.as_mut_os_string().push(format!("-{}", now_unix_ms()));
            }
            fs::create_dir_all(main.join(SCRATCH_DIR))
                .and_then(|()| fs::rename(&scratch, &kept))
                .with_context(|| {
                    format!("cannot move {} to {}", scratch.display(), kept.display())
                })?;
            Some(kept)
        }
        _ => None,
    };
    remove_folder(main, path)?;
    Ok(kept)
}

/// Remove the worktree's folder, then let git forget it (`git worktree prune`): git forgets a
/// copy only once its folder is gone, so a folder that cannot go (a process wrote into it) stays
/// in `git worktree list` and the call fails. ref: docs/tasks.md "Close"
pub fn remove_folder(main: &Path, path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok() {
        crate::fs_util::remove_tree(path)
            .with_context(|| format!("cannot remove {}", path.display()))?;
    }
    crate::stale::crash_point("files");
    git(main, &["worktree", "prune"])?;
    Ok(())
}

/// Delete `branch` when it exists.
pub fn delete_branch(main: &Path, branch: &str) -> Result<()> {
    if crate::git::worktree::branch_exists(main, branch) {
        git(main, &["branch", "-D", branch])?;
    }
    Ok(())
}

/// Most paths a record keeps, and most bytes they may take together.
const MAX_PATHS: usize = 500;
const MAX_PATH_BYTES: usize = 32 * 1024;

/// Paths changed between two commits: the first ones that fit the caps, and the full count.
pub fn changed_paths(repo: &Path, from: &str, to: &str) -> Result<(Vec<String>, u32)> {
    let output = crate::git::output_with_timeout_limit(
        git_cmd(repo).args(["diff", "--name-only", "-z", "--no-renames", from, to]),
        std::time::Duration::from_secs(60),
        4 * 1024 * 1024,
    )
    .context("cannot run git diff")?;
    if !output.status.success() {
        bail!(
            "git diff {from} {to} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut paths = Vec::new();
    let (mut total, mut bytes) = (0u32, 0usize);
    for path in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        total += 1;
        bytes += path.len();
        if paths.len() < MAX_PATHS && bytes <= MAX_PATH_BYTES {
            paths.push(String::from_utf8_lossy(path).into_owned());
        }
    }
    Ok((paths, total))
}

/// Whether the change of commit `head` since it left `default_branch` touches each scenario that
/// declares `paths`: a changed path a scenario's glob names touches it. A changed path that no
/// scenario and no `scenarioFree` glob names, or a list past the caps, touches every one. A
/// scenario without `paths` is not in the map: it runs only by name.
/// ref: docs/tasks.md "Scenarios"
pub fn touched_scenarios(
    repo: &Path,
    head: &str,
    default_branch: &str,
    config: &crate::model::workspace::TaskConfig,
) -> Result<std::collections::BTreeMap<String, bool>> {
    if config.scenarios.values().all(|s| s.paths.is_empty()) {
        return Ok(Default::default());
    }
    let base = fork_point(repo, head, default_branch)?;
    touched_since(repo, &base, head, config)
}

/// `touched_scenarios` for the change from `since` to `head`. A `since` git does not know (a
/// rewritten history) touches every scenario with paths.
pub fn touched_since(
    repo: &Path,
    since: &str,
    head: &str,
    config: &crate::model::workspace::TaskConfig,
) -> Result<std::collections::BTreeMap<String, bool>> {
    if resolve_commit(repo, &format!("{since}^{{commit}}")).is_err() {
        return Ok(config
            .scenarios
            .iter()
            .filter(|(_, scenario)| !scenario.paths.is_empty())
            .map(|(name, _)| (name.clone(), true))
            .collect());
    }
    let (paths, total) = changed_paths(repo, since, head)?;
    let names =
        |globs: &[String], path: &str| globs.iter().any(|glob| super::view::meet(glob, path));
    let scenarios = config.scenarios.iter().filter(|(_, s)| !s.paths.is_empty());
    let unknown = paths.len() < total as usize
        || paths.iter().any(|path| {
            !names(&config.scenario_free, path)
                && !config.scenarios.values().any(|s| names(&s.paths, path))
        });
    Ok(scenarios
        .map(|(name, scenario)| {
            let touched = unknown || paths.iter().any(|path| names(&scenario.paths, path));
            (name.clone(), touched)
        })
        .collect())
}

/// What the change of `head` since it left `default_branch` does to the files `globs` name:
/// `changed`, the ones where a line went or changed (a binary file counts); `stricter`, the ones
/// that only gained lines. Both empty with no glob. ref: docs/tasks.md "Contracts"
pub fn contract_change(
    repo: &Path,
    head: &str,
    default_branch: &str,
    globs: &[String],
) -> Result<(Vec<String>, Vec<String>)> {
    if globs.is_empty() {
        return Ok(Default::default());
    }
    let base = fork_point(repo, head, default_branch)?;
    // ^ `-z`: paths as they are, not quoted (a non-ASCII name would not meet its glob).
    let text = read(
        repo,
        &["diff", "--numstat", "--no-renames", "-z", &base, head],
    )?;
    let (mut changed, mut stricter) = (Vec::new(), Vec::new());
    for line in text.split('\0').filter(|line| !line.is_empty()) {
        let mut fields = line.splitn(3, '\t');
        let (Some(_added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !globs.iter().any(|glob| super::view::meet(glob, path)) {
            continue;
        }
        match deleted {
            "0" => stricter.push(path.to_string()),
            _ => changed.push(path.to_string()),
        }
    }
    Ok((changed, stricter))
}

/// The files that any commit of `fork..head` adds, even one a later commit deletes, whose bytes
/// are one of `sent` (the pictures wsx sent the owner for the task: `pictures::files`), under
/// any name or path. Compared by git's own blob id, so no blob is read. Sorted.
/// ref: docs/tasks.md "Looks"
pub fn sent_pictures_added(
    repo: &Path,
    head: &str,
    default_branch: &str,
    sent: &[PathBuf],
) -> Result<Vec<String>> {
    if sent.is_empty() {
        return Ok(Vec::new());
    }
    let files: Vec<&str> = sent.iter().filter_map(|file| file.to_str()).collect();
    let mut args = vec!["hash-object", "--no-filters", "--"];
    args.extend(&files);
    let ids = read(repo, &args)?;
    let ids: Vec<&str> = ids.lines().collect();
    let range = format!("{}..{head}", fork_point(repo, head, default_branch)?);
    let text = read(
        repo,
        &[
            "log",
            "--no-renames",
            "--diff-filter=A",
            "--raw",
            "--no-abbrev",
            "-z",
            "--format=",
            &range,
        ],
    )?;
    // ^ `-z --raw`: `:<modes> <old id> <new id> A` then the path, each ended by NUL.
    let mut found = Vec::new();
    let mut fields = text.split('\0').map(|field| field.trim_matches('\n'));
    while let Some(meta) = fields.next() {
        let Some(path) = fields.next() else { break };
        if meta.split(' ').nth(3).is_some_and(|id| ids.contains(&id)) {
            found.push(path.to_string());
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

/// The folders where an agent keeps skills in a repository: a project's skills are wsx's own
/// data (`wsx_core::skill`), never the repository's.
const SKILL_FOLDERS: [&str; 2] = [".claude/skills/", ".agents/skills/"];

/// The files that any commit of `fork..head` adds under `SKILL_FOLDERS`, even one a later commit
/// deletes: a skill written there would go out with the code, around the skill store's content
/// check. Sorted. ref: docs/skills.md "Store"
pub fn project_skills_added(repo: &Path, head: &str, default_branch: &str) -> Result<Vec<String>> {
    let range = format!("{}..{head}", fork_point(repo, head, default_branch)?);
    let text = read(
        repo,
        &[
            "log",
            "--no-renames",
            "--diff-filter=A",
            "--name-only",
            "-z",
            "--format=",
            &range,
        ],
    )?;
    let mut found: Vec<String> = text
        .split('\0')
        .map(|path| path.trim_matches('\n'))
        .filter(|path| SKILL_FOLDERS.iter().any(|folder| path.starts_with(folder)))
        .map(str::to_string)
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// Keep `.work` out of git in every copy and the main checkout (the common `info/exclude`), so
/// a worker's look pictures there are never committed or shown as changes. Idempotent.
fn exclude_scratch(main: &Path) -> Result<()> {
    let file = git_common_dir(main)?.join("info/exclude");
    let line = format!("/{SCRATCH_DIR}/");
    let text = fs::read_to_string(&file).unwrap_or_default();
    if text.lines().any(|have| have == line) {
        return Ok(());
    }
    let sep = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    fs::create_dir_all(file.parent().context("info/exclude has no folder")?)?;
    fs::write(&file, format!("{text}{sep}{line}\n"))
        .with_context(|| format!("cannot write {}", file.display()))
}

/// The commit where `head` left `target`.
fn merge_base(repo: &Path, head: &str, target: &str) -> Result<String> {
    git(repo, &["merge-base", head, target])
}

/// Where `head` (a task's branch or commit) leaves its default branch now: `fork..head` is the
/// task's own work. A record's stored `base` is this as of its last revision or move.
pub fn fork_point(repo: &Path, head: &str, default_branch: &str) -> Result<String> {
    merge_base(repo, head, &format!("refs/heads/{default_branch}"))
}

pub fn is_ancestor(repo: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
    let status = git_cmd(repo)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("cannot run git merge-base")?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => bail!("git merge-base --is-ancestor {ancestor} {descendant} failed"),
    }
}

/// Tracked files with changes in a checkout (untracked files are left to git's own checks).
pub fn tracked_changes(checkout: &Path) -> Result<Vec<String>> {
    // ^ Paths only: porcelain status columns would be cut by the helper's trim.
    let changed = git(checkout, &["diff", "--name-only", "--no-renames", "HEAD"])?;
    Ok(changed
        .lines()
        .take(MAX_LISTED_CHANGES)
        .map(str::to_string)
        .collect())
}

const MAX_LISTED_CHANGES: usize = 50;

pub enum Rebase {
    Done,
    /// The rebase was aborted; these paths conflicted.
    Conflict(Vec<String>),
}

/// Rebase the checked-out branch of `working_copy` onto `onto`. A conflict is aborted,
/// so the branch is left as it was.
pub fn rebase(working_copy: &Path, onto: &str) -> Result<Rebase> {
    let output = git_cmd(working_copy)
        .args(["rebase", "--quiet", onto])
        .env("GIT_EDITOR", "true")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("cannot run git rebase")?;
    if output.status.success() {
        return Ok(Rebase::Done);
    }
    let conflicted =
        git(working_copy, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    git(working_copy, &["rebase", "--abort"])
        .context("git rebase failed and could not be aborted; finish it by hand")?;
    if conflicted.is_empty() {
        bail!(
            "git rebase onto {onto} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(Rebase::Conflict(
        conflicted
            .lines()
            .take(MAX_LISTED_CHANGES)
            .map(str::to_string)
            .collect(),
    ))
}

/// The worktree that has `branch` checked out, if one has.
fn checkout_of(main: &Path, branch: &str) -> Result<Option<PathBuf>> {
    Ok(list_worktrees(main)?
        .into_iter()
        .find(|worktree| worktree.branch == branch)
        .map(|worktree| worktree.path))
}

/// The files `checkout` has changed: tracked ones that differ from its HEAD, then new ones
/// git does not ignore, as paths from its top. ref: docs/tasks.md "Landing", "Lead"
pub fn uncommitted(checkout: &Path) -> Result<Vec<String>> {
    let tracked = read(checkout, &["diff", "--name-only", "--no-renames", "HEAD"])?;
    let new = read(
        checkout,
        &["ls-files", "--others", "--exclude-standard", "--full-name"],
    )?;
    Ok(tracked
        .lines()
        .chain(new.lines())
        .map(str::to_string)
        .collect())
}

/// Files `checkout` has changed (tracked or new) that `landing` (a `git diff` range from its
/// HEAD) changes too, as (those the move would overwrite, those that already have `commit`'s
/// content). Other changes stay as they are. ref: docs/tasks.md "Landing"
fn overlapping_changes(
    checkout: &Path,
    landing: &str,
    commit: &str,
) -> Result<(Vec<String>, Vec<String>)> {
    let landing = read(checkout, &["diff", "--name-only", "--no-renames", landing])?;
    let landing: std::collections::HashSet<&str> = landing.lines().collect();
    let (mut blocked, mut same) = (Vec::new(), Vec::new());
    for path in uncommitted(checkout)?
        .iter()
        .filter(|p| landing.contains(p.as_str()))
    {
        let list = if same_as_commit(checkout, commit, path)? {
            &mut same
        } else {
            &mut blocked
        };
        if list.len() < MAX_LISTED_CHANGES {
            list.push(path.to_string());
        }
    }
    Ok((blocked, same))
}

/// Whether `path` in `checkout` has the content it has in `commit` (both absent counts).
fn same_as_commit(checkout: &Path, commit: &str, path: &str) -> Result<bool> {
    let spec = format!("{commit}:{path}");
    let committed = read(checkout, &["rev-parse", "--verify", "--quiet", &spec]).ok();
    let on_disk = match checkout.join(path).is_file() {
        true => Some(read(checkout, &["hash-object", "--", path])?),
        false => None,
    };
    Ok(committed == on_disk)
}

/// What would stop `commit` from landing on `default_branch`: the checkout's changed files
/// it overlaps, or none when the branch is not checked out. ref: docs/tasks.md "Ledger"
pub fn land_blockers(main: &Path, default_branch: &str, commit: &str) -> Result<Vec<String>> {
    match checkout_of(main, default_branch)? {
        // ^ Three dots: from where `commit` left HEAD, so a task that still needs its rebase
        // shows the files its own commits change.
        Some(checkout) => overlapping_changes(&checkout, &format!("HEAD...{commit}"), commit)
            .map(|(blocked, _)| blocked),
        None => Ok(Vec::new()),
    }
}

/// Refuse to move `branch` to `commit` (a `what`: land, push or sync) when its checkout has
/// changed files that differ between its HEAD and `commit`: the move would overwrite them.
/// Other changes stay, and so do files that already have `commit`'s content. Nothing to check
/// when the branch is not checked out.
pub fn check_move(main: &Path, branch: &str, commit: &str, what: &str) -> Result<()> {
    checked_move(main, branch, commit, what).map(drop)
}

/// `check_move`, and the checkout with the files that already have `commit`'s content.
fn checked_move(
    main: &Path,
    branch: &str,
    commit: &str,
    what: &str,
) -> Result<Option<(PathBuf, Vec<String>)>> {
    let Some(checkout) = checkout_of(main, branch)? else {
        return Ok(None);
    };
    let (blocked, same) = overlapping_changes(&checkout, &format!("HEAD..{commit}"), commit)?;
    if !blocked.is_empty() {
        // ^ Words first: a path at the start of the line lost its `/` when the owner
        // copied the message from the page (2026-10-25).
        bail!(
            "{branch} has uncommitted changes in {} that this {what} changes too; commit or stash them in {}, then {what} again",
            blocked.join(", "),
            checkout.display(),
        );
    }
    Ok(Some((checkout, same)))
}

/// Move `branch` from `old_tip` to `commit`: a fast-forward, or any commit with `force` (a
/// push that rewrites the default branch). Where the branch is checked out, its changed
/// files that the move also changes refuse it (`check_move`); other changes stay (`git merge
/// --ff-only` and `git reset --keep` keep them), and a file that has `commit`'s content is
/// staged first, which both steps need. Elsewhere the ref moves with `old_tip` as
/// guard, so a branch that moved meanwhile is never overwritten. Nothing stashes or commits
/// the owner's files. Gives back the stale index lock it cleared, if any.
/// ref: docs/tasks.md "Landing"
pub fn move_branch(
    main: &Path,
    branch: &str,
    old_tip: &str,
    commit: &str,
    force: bool,
) -> Result<Option<LockCleared>> {
    move_as(
        main,
        branch,
        old_tip,
        commit,
        force,
        if force { "push" } else { "land" },
    )
}

fn move_as(
    main: &Path,
    branch: &str,
    old_tip: &str,
    commit: &str,
    force: bool,
    what: &str,
) -> Result<Option<LockCleared>> {
    match checked_move(main, branch, commit, what)? {
        Some((checkout, same)) => {
            // ^ `reset --keep` has no guard of its own: a land that moved the branch since
            // `old_tip` was read would be dropped by it.
            if force && resolve_commit(main, &format!("refs/heads/{branch}"))? != old_tip {
                bail!("{branch} moved since {} was read", short_commit(old_tip));
            }
            if !same.is_empty() {
                let mut add = vec!["add", "--all", "--"];
                add.extend(same.iter().map(String::as_str));
                git_clearing_lock(&checkout, &add)?;
            }
            let step: &[&str] = if force {
                &["reset", "--keep", "--quiet", commit]
            } else {
                &["merge", "--ff-only", "--quiet", commit]
            };
            git_clearing_lock(&checkout, step).map(|(_, cleared)| cleared)
        }
        None => git(
            main,
            &[
                "update-ref",
                &format!("refs/heads/{branch}"),
                commit,
                old_tip,
            ],
        )
        .map(|_| None),
    }
}

/// A commit of the main checkout's `files` as they are on disk, on top of `branch`'s tip,
/// which must be the checkout's HEAD; the checkout, its index and the branch stay as they are.
/// Gives back the commit and the tip it is on; `take_commit` moves the branch there.
/// ref: docs/tasks.md "Chat host"
pub fn commit_files(
    main: &Path,
    branch: &str,
    files: &[String],
    message: &str,
) -> Result<(String, String)> {
    let head = git(main, &["symbolic-ref", "--quiet", "HEAD"]).unwrap_or_default();
    if head.trim() != format!("refs/heads/{branch}") {
        bail!(
            "{} has {} checked out, not {branch}",
            main.display(),
            head.trim().trim_start_matches("refs/heads/")
        );
    }
    if let Some(bad) = files.iter().find(|file| {
        let path = Path::new(file);
        file.is_empty()
            || path.is_absolute()
            || path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
    }) {
        bail!("{bad:?} is not a path inside the checkout");
    }
    let tip = resolve_commit(main, "HEAD")?;
    // ^ A private index, so the owner's staged changes stay out of the commit and in place.
    let index = std::env::temp_dir().join(format!("wsx-commit-index-{}", std::process::id()));
    let with_index = |args: &[&str]| git_on_index(main, &index, args);
    let tree = (|| {
        with_index(&["read-tree", &tip])?;
        let mut add = vec!["update-index", "--add", "--remove", "--"];
        add.extend(files.iter().map(String::as_str));
        with_index(&add)?;
        let changed = with_index(&[
            "diff-index",
            "--cached",
            "--name-only",
            "--no-renames",
            &tip,
        ])?;
        let changed: std::collections::HashSet<&str> = changed.lines().collect();
        let unchanged: Vec<&str> = files
            .iter()
            .map(String::as_str)
            .filter(|file| !changed.contains(file))
            .collect();
        if !unchanged.is_empty() {
            bail!("{} has no change to commit", unchanged.join(", "));
        }
        with_index(&["write-tree"])
    })();
    let _ = fs::remove_file(&index);
    let tree = tree?;
    let commit = git(
        main,
        &["commit-tree", tree.trim(), "-p", &tip, "-m", message],
    )?;
    Ok((commit.trim().to_string(), tip))
}

/// Move `branch`, checked out in `main`, from `tip` to `commit` of `commit_files` (refused when
/// the branch moved meanwhile), and match the index of `files` to it; the files on disk and
/// the owner's other staged changes stay.
pub fn take_commit(
    main: &Path,
    branch: &str,
    tip: &str,
    commit: &str,
    files: &[String],
) -> Result<()> {
    let reflog = format!(
        "commit: {}",
        read(main, &["log", "-1", "--format=%s", commit])?.trim()
    );
    git(
        main,
        &[
            "update-ref",
            "-m",
            &reflog,
            &format!("refs/heads/{branch}"),
            commit,
            tip,
        ],
    )
    .context("nothing was committed")?;
    let mut reset = vec!["reset", "--quiet", commit, "--"];
    reset.extend(files.iter().map(String::as_str));
    git_clearing_lock(main, &reset)
        .with_context(|| format!("{branch} is at {commit}, but the index of the files is not"))
        .map(drop)
}

/// How long a call to the remote may take: `git_cmd`'s ssh never asks (BatchMode), but a
/// server can stall after it connects. ref: docs/tasks.md "Push"
const REMOTE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

fn remote_git(main: &Path, args: &[&str]) -> Result<String> {
    let (mut command, refused) = crate::git::remote_cmd(main);
    let output =
        crate::git::output_with_timeout(command.args(args), REMOTE_TIMEOUT).with_context(|| {
            format!(
                "git {} did not end within {} s",
                args.join(" "),
                REMOTE_TIMEOUT.as_secs()
            )
        })?;
    // ^ OpenSSH's words when no offered key is taken: say which agent was asked, or none.
    let keys_refused = !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("Permission denied (publickey");
    finished(args, output).map_err(|error| match keys_refused {
        true => anyhow::anyhow!("{error}; {refused}"),
        false => error,
    })
}

/// `branch`'s tip on `remote`, or none when the remote has no such branch.
pub fn remote_tip(main: &Path, remote: &str, branch: &str) -> Result<Option<String>> {
    let text = remote_git(
        main,
        &[
            "ls-remote",
            "--heads",
            remote,
            &format!("refs/heads/{branch}"),
        ],
    )?;
    Ok(text
        .lines()
        .find_map(|line| line.split_whitespace().next())
        .map(str::to_string))
}

/// Push `commit` to `remote`'s `branch`. With `lease` the push may rewrite the branch, but
/// only while the remote still has that tip (empty: no such branch): `--force-with-lease`.
pub fn push(
    main: &Path,
    remote: &str,
    branch: &str,
    commit: &str,
    lease: Option<&str>,
) -> Result<()> {
    let target = format!("refs/heads/{branch}");
    let lease = lease.map(|tip| format!("--force-with-lease={target}:{tip}"));
    let refspec = format!("{commit}:{target}");
    let mut args = vec!["push", "--quiet"];
    args.extend(lease.as_deref());
    args.extend([remote, refspec.as_str()]);
    remote_git(main, &args).map(|_| ())
}

/// Push `commit` to `remote`'s `branch` (only when the branch is not there, or holds `commit` or
/// a commit before it: another branch of the same name is never overwritten) and give the URL of the
/// pull request from `branch` into `base`: the open one GitHub has, else a new one with `title`
/// and `body` (`gh pr create`). `gh` runs in `main` and must be signed in; each step gives up
/// after a minute. A `land: pr` project's land. ref: docs/tasks.md "Landing"
pub fn open_pr(
    main: &Path,
    remote: &str,
    (branch, base): (&str, &str),
    commit: &str,
    (title, body): (&str, &str),
) -> Result<String> {
    let tip = remote_tip(main, remote, branch)?;
    if let Some(tip) = tip.as_deref() {
        if tip != commit && !is_ancestor(main, tip, commit).unwrap_or(false) {
            bail!(
                "{remote} has a branch {branch} at {tip:.12} that this task's work does not contain: delete it there, then land again. Nothing was pushed"
            );
        }
    }
    push(
        main,
        remote,
        branch,
        commit,
        Some(tip.as_deref().unwrap_or("")),
    )?;
    let gh = |args: &[&str]| -> Result<String> {
        let mut command = std::process::Command::new("gh");
        command.args(args).current_dir(main);
        let run = crate::process::run_bounded(
            &mut command,
            &crate::process::Options {
                timeout: std::time::Duration::from_secs(60),
                stdout: crate::process::Bound::Tail(64 * 1024),
                stderr: crate::process::Stderr::Own(crate::process::Bound::Tail(8 * 1024)),
                reap: false,
            },
        )
        .with_context(|| {
            format!(
                "cannot run gh {}; is the GitHub CLI installed?",
                args[..2].join(" ")
            )
        })?;
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
        if run.timed_out || !run.status.success() {
            bail!(
                "gh {} failed{}: {}",
                args[..2].join(" "),
                if run.timed_out {
                    " (after a minute)"
                } else {
                    ""
                },
                said(&run.stderr)
            );
        }
        Ok(said(&run.stdout))
    };
    let open = gh(&[
        "pr", "list", "--head", branch, "--state", "open", "--json", "url", "--jq", ".[0].url",
    ])?;
    if open.starts_with("https://") {
        return Ok(open);
    }
    let made = gh(&[
        "pr", "create", "--base", base, "--head", branch, "--title", title, "--body", body,
    ])?;
    made.lines()
        .rev()
        .find(|line| line.starts_with("https://"))
        .map(str::to_string)
        .with_context(|| format!("gh pr create gave no URL: {made}"))
}

/// What `sync` did to the local branch.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    /// The local branch has the remote's tip already, or more.
    Current,
    Moved {
        from: String,
        to: String,
    },
}

impl Synced {
    /// What happened, in a line.
    pub fn words(&self, branch: &str, remote: &str) -> String {
        match self {
            Self::Current => format!("{branch} has {remote}'s tip already"),
            Self::Moved { from, to } => format!(
                "{branch} moved from {} to {}, {remote}'s tip; the old tip stays in the reflog",
                short_commit(from),
                short_commit(to)
            ),
        }
    }
}

/// Fetch `remote`'s `branch` into its remote-tracking ref and give its tip.
pub fn fetch_tip(main: &Path, remote: &str, branch: &str) -> Result<String> {
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let refspec = format!("+refs/heads/{branch}:{tracking}");
    remote_git(main, &["fetch", "--quiet", remote, &refspec])?;
    resolve_commit(main, &tracking)
}

/// Move the local `branch` to `target` (a fetched remote tip) when no work is lost: the
/// branch is behind it, or each of its own commits is on `target` already (`git cherry`: a
/// rebase merge) or its files equal `target`'s (a squash merge); and the checkout has no
/// changed file that the move would overwrite with other content. Else refuse and name the
/// commits or files. Takes no approval and no `--force`. ref: docs/tasks.md "Sync"
pub fn sync(main: &Path, branch: &str, target: &str) -> Result<Synced> {
    let from = resolve_commit(main, &format!("refs/heads/{branch}"))?;
    if is_ancestor(main, target, &from)? {
        return Ok(Synced::Current);
    }
    let fast_forward = is_ancestor(main, &from, target)?;
    if !fast_forward {
        let lost = unmerged_work(main, &from, target)?;
        if !lost.is_empty() {
            bail!(
                "local {branch} ({}) has work that {} lacks: {}; nothing was moved",
                short_commit(&from),
                short_commit(target),
                lost.join("; ")
            );
        }
    }
    move_as(main, branch, &from, target, !fast_forward, "sync")?;
    Ok(Synced::Moved {
        from,
        to: target.to_string(),
    })
}

/// The work of `local` that `target` lacks, one line each: its commits that are not patch
/// equivalent on `target`, when files they changed differ there. None when `target` has it all.
fn unmerged_work(main: &Path, local: &str, target: &str) -> Result<Vec<String>> {
    let cherry = read(main, &["cherry", target, local])?;
    let ahead: Vec<&str> = cherry
        .lines()
        .filter_map(|l| l.strip_prefix("+ "))
        .collect();
    if ahead.is_empty() {
        return Ok(Vec::new());
    }
    let base = merge_base(main, local, target)?;
    let changed = read(main, &["diff", "--name-only", "--no-renames", &base, local])?;
    let differ = read(
        main,
        &["diff", "--name-only", "--no-renames", local, target],
    )?;
    let differ: std::collections::HashSet<&str> = differ.lines().collect();
    let files: Vec<&str> = changed
        .lines()
        .filter(|path| differ.contains(path))
        .collect();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut lost: Vec<String> = Vec::new();
    for commit in ahead.iter().take(MAX_LISTED_CHANGES) {
        let line = read(main, &["log", "-1", "--format=%h %s", commit])?;
        lost.push(line);
    }
    lost.push(format!(
        "differing files: {}",
        files
            .iter()
            .take(MAX_LISTED_CHANGES)
            .copied()
            .collect::<Vec<_>>()
            .join(", ")
    ));
    Ok(lost)
}

/// The refs that keep what closes dropped.
const DROPPED_REFS: &str = "refs/wsx/dropped/";

/// Keep what a close of the task drops under `refs/wsx/dropped/<id>/<unix ms>`: the copy's
/// changed and new files (as a commit), its HEAD, the task's branch and its last revision.
/// None when the default branch has all of it, and for a plain close of a landed task. The
/// copy and its index stay as they are; a copy git no longer knows gives its branch and
/// revision. ref: docs/tasks.md "Close"
pub fn keep_dropped(record: &TaskRecord, discard: bool) -> Result<Option<Dropped>> {
    if !discard && record.state == TaskState::Landed {
        return Ok(None);
    }
    let main = &record.project_path;
    let copy = &record.working_copy;
    let head = copy
        .join(".git")
        .exists()
        .then(|| resolve_commit(copy, "HEAD").ok())
        .flatten();
    let mut tips: Vec<String> = Vec::new();
    let branch = format!("refs/heads/{}", record.branch);
    let revision = format!("refs/wsx/task/{}/r{}", record.id, record.revision);
    for tip in head
        .clone()
        .into_iter()
        .chain(resolve_commit(main, &branch).ok())
        .chain(resolve_commit(main, &revision).ok())
    {
        if !tips.contains(&tip) {
            tips.push(tip);
        }
    }
    let Some(first) = tips.first().cloned() else {
        return Ok(None);
    };
    let changed = match &head {
        Some(_) if !uncommitted(copy)?.is_empty() => Some(tree_of_files(copy)?),
        _ => None,
    };
    let default = resolve_commit(main, &format!("refs/heads/{}", record.default_branch))
        .unwrap_or_else(|_| record.base.clone());
    let mut count = vec!["rev-list", "--count"];
    count.extend(tips.iter().map(String::as_str));
    count.extend(["--not", default.as_str()]);
    let commits: u32 = git(main, &count)?
        .parse()
        .context("git rev-list returned no count")?;
    if commits == 0 && changed.is_none() {
        return Ok(None);
    }
    let mut parents = vec![first.clone()];
    for tip in &tips[1..] {
        if !is_ancestor(main, tip, &first)? {
            parents.push(tip.clone());
        }
    }
    let kept = match (changed, parents.len()) {
        (None, 1) => first,
        (changed, _) => {
            let tree = match changed {
                Some(tree) => tree,
                None => tree(main, &first)?,
            };
            let mut args = vec!["commit-tree", tree.as_str()];
            for parent in &parents {
                args.extend(["-p", parent.as_str()]);
            }
            let message = format!("wsx: what the close of task t{} dropped", record.id);
            args.extend(["-m", message.as_str()]);
            // ^ wsx's own commit, on no branch: it must not fail where git has no identity.
            let output = git_cmd(main)
                .envs(["AUTHOR", "COMMITTER"].into_iter().flat_map(|who| {
                    [
                        (format!("GIT_{who}_NAME"), "wsx"),
                        (format!("GIT_{who}_EMAIL"), "wsx@localhost"),
                    ]
                }))
                .args(&args)
                .output()
                .context("cannot run git commit-tree")?;
            finished(&args, output)?
        }
    };
    let base = merge_base(main, &kept, &default).unwrap_or(default);
    let differ = git(main, &["diff", "--name-only", "--no-renames", &base, &kept])?;
    let reference = format!("{DROPPED_REFS}{}/{}", record.id, now_unix_ms());
    git(main, &["update-ref", &reference, &kept])?;
    let settings = load_task_config(main).unwrap_or_default();
    Ok(Some(Dropped {
        reference,
        commits,
        files_total: differ.lines().count() as u32,
        files: differ
            .lines()
            .take(NAMED_DROPPED)
            .map(str::to_string)
            .collect(),
        kept_secs: settings.prune_dropped_secs,
    }))
}

const NAMED_DROPPED: usize = 3;
const ADD_TRIES: usize = 5;

/// The tree of the checkout's files as they are, new ones included, ignored ones not, built
/// in a copy of its index.
fn tree_of_files(checkout: &Path) -> Result<String> {
    let index = PathBuf::from(git(
        checkout,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?);
    let spare = index.with_extension(format!("wsx-dropped-{}", std::process::id()));
    let built = (|| {
        fs::copy(&index, &spare).context("cannot copy the index")?;
        // ^ A file rewritten while git reads it fails the whole add ("short read"), and a
        // process the task left may still write its copy: read again.
        let add = || git_on_index(checkout, &spare, &["add", "-A"]);
        (1..ADD_TRIES).fold(add(), |added, _| added.or_else(|_| add()))?;
        git_on_index(checkout, &spare, &["write-tree"])
    })();
    let _ = fs::remove_file(&spare);
    built
}

/// Run git in `repo` with `index` as its index: the checkout's own stays as it is.
fn git_on_index(repo: &Path, index: &Path, args: &[&str]) -> Result<String> {
    let output = git_cmd(repo)
        .env("GIT_INDEX_FILE", index)
        .args(args)
        .output()
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    finished(args, output)
}

/// Delete the refs of closes kept longer than `keep_ms`.
pub fn expire_dropped(main: &Path, keep_ms: u64) -> Result<()> {
    let listed = read(main, &["for-each-ref", "--format=%(refname)", DROPPED_REFS])?;
    let now = now_unix_ms();
    for reference in listed.lines() {
        let kept_since = reference.rsplit('/').next().and_then(|ms| ms.parse().ok());
        if kept_since.is_some_and(|since: u64| now.saturating_sub(since) > keep_ms) {
            git(main, &["update-ref", "-d", reference])?;
        }
    }
    Ok(())
}

/// Commits on `branch` that `target` does not have.
pub fn unlanded_commits(main: &Path, branch: &str, target: &str) -> Result<u32> {
    commits_after(main, Some(target), branch)
}

/// Commits in `from..to`, or all of `to` when `from` is none.
pub fn commits_after(main: &Path, from: Option<&str>, to: &str) -> Result<u32> {
    let count = git(main, &["rev-list", "--count", &commit_range(from, to)])?;
    count
        .parse()
        .with_context(|| format!("git rev-list returned {count:?}"))
}

/// The commits in `from..to` (all of `to` when `from` is none), newest first, full ids.
pub fn commits_in(main: &Path, from: Option<&str>, to: &str) -> Result<Vec<String>> {
    let list = git(main, &["rev-list", &commit_range(from, to)])?;
    Ok(list.lines().map(str::to_string).collect())
}

/// How many commits `commit_lines` lists.
const MAX_LISTED_COMMITS: usize = 50;

/// The commits in `from..to` (all of `to` when `from` is none), newest first, as `(short id,
/// subject)`: at most `MAX_LISTED_COMMITS`, and whether there were more.
pub fn commit_lines(
    main: &Path,
    from: Option<&str>,
    to: &str,
) -> Result<(Vec<(String, String)>, bool)> {
    let max = format!("--max-count={}", MAX_LISTED_COMMITS + 1);
    let list = read(
        main,
        &["log", &max, "--format=%h%x09%s", &commit_range(from, to)],
    )?;
    let mut lines: Vec<(String, String)> = list
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, subject)| (id.to_string(), subject.to_string()))
        .collect();
    let more = lines.len() > MAX_LISTED_COMMITS;
    lines.truncate(MAX_LISTED_COMMITS);
    Ok((lines, more))
}

/// What a deploy's end note opens onto (`GET api/tasks/<project>/deploy`): the commits it
/// shipped, `since..commit`, newest first, and a failed run's output from its record.
#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DeployView {
    pub commits: Vec<DeployCommit>,
    /// More commits than `commits` lists.
    pub more: bool,
    pub output: Option<String>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DeployCommit {
    pub id: String,
    pub subject: String,
}

/// What a deploy's end note shows (`GET api/tasks/<project>/deploy`, the TUI's Deploy sheet):
/// `since..commit` of `main`, and a failed run's output from the record of `project_id` whose
/// `unix_ms` is `at` (0 when the note has none). A commit git no longer has lists nothing.
pub fn deploy_view(
    main: &Path,
    project_id: &str,
    commit: &str,
    since: Option<&str>,
    at: u64,
) -> Result<DeployView> {
    let (lines, more) = commit_lines(main, since, commit).unwrap_or_default();
    let output = match at {
        0 => None,
        at => super::store::read_deploys(project_id)?
            .into_iter()
            .find(|record| record.unix_ms == at)
            .and_then(|record| record.output),
    };
    Ok(DeployView {
        commits: lines
            .into_iter()
            .map(|(id, subject)| DeployCommit { id, subject })
            .collect(),
        more,
        output,
    })
}

fn commit_range(from: Option<&str>, to: &str) -> String {
    from.map_or_else(|| to.to_string(), |from| format!("{from}..{to}"))
}
