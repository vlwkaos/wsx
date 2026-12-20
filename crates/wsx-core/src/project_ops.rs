//! Project-side git, deploy/release records and small runtime files shared by the surviving
//! `wsx project` commands and stale-worktree checks. All state lives under
//! `$state/workstreams/runtime/<project-id>/`; the legacy task/chat store is migration input only.

use crate::git::{git_cmd, run_clearing_stale_lock, worktree::list_worktrees, LockCleared};
use crate::workspace::{
    now_unix_ms, open_locked, project_runtime_root, read_bounded_if_exists, replace_private_file,
    validate_project_id,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// The scratch folder of a checkout (the owner's convention for temp and generated files).
pub const SCRATCH_DIR: &str = ".work";
/// How long a read-only git call waits.
pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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

/// `git` that reads and gives up after `READ_TIMEOUT`.
pub fn read(repo: &Path, args: &[&str]) -> Result<String> {
    let output = crate::git::output_with_timeout(git_cmd(repo).args(args), READ_TIMEOUT)
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    finished(args, output)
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

fn git_clearing_lock(repo: &Path, args: &[&str]) -> Result<(String, Option<LockCleared>)> {
    let (output, cleared) = run_clearing_stale_lock(repo, args)
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    let text = finished(args, output).map_err(|error| match &cleared {
        Some(lock) => anyhow::anyhow!(
            "{error:#}; wsx had removed the stale {} ({} s old) first",
            lock.path.display(),
            lock.age_s
        ),
        None => error,
    })?;
    Ok((text, cleared))
}

/// A commit's first 12 characters.
pub fn short_commit(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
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

/// The ref a deploy defaults to and `behind` counts against: the local default branch.
pub fn default_ref(main: &Path) -> String {
    format!("refs/heads/{}", crate::ops::detect_default_branch(main))
}

fn merge_base(repo: &Path, head: &str, target: &str) -> Result<String> {
    git(repo, &["merge-base", head, target])
}

/// Where `head` leaves its default branch now.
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

/// A detached worktree at `path` for one commit (deploy, release, a commit's checks).
pub fn create_detached(main: &Path, revision: &str, path: &Path) -> Result<String> {
    if main.join(".gitmodules").exists() {
        bail!(
            "{} has submodules; detached working copies do not support them yet",
            main.display()
        );
    }
    let base = resolve_commit(main, revision)?;
    if fs::symlink_metadata(path).is_ok() {
        bail!("{} already exists", path.display());
    }
    let path_text = path.to_string_lossy().to_string();
    if let Err(error) = git(
        main,
        &["worktree", "add", "--detach", &path_text, base.as_str()],
    ) {
        let _ = remove_folder(main, path);
        return Err(error.context("nothing was left behind"));
    }
    Ok(base)
}

/// Remove the worktree at `path` and its branch, if it has one.
pub fn remove(main: &Path, path: &Path, branch: Option<&str>) -> Result<()> {
    remove_folder(main, path)?;
    branch.map_or(Ok(()), |branch| delete_branch(main, branch))
}

/// Remove a run copy ([`create_detached`]). With `keep`, what it left in `.work` first moves to
/// `<main>/.work/<copy's name>`.
pub fn remove_run(main: &Path, path: &Path, keep: bool) -> Result<Option<PathBuf>> {
    let scratch = path.join(SCRATCH_DIR);
    let left = keep && fs::read_dir(&scratch).is_ok_and(|mut entries| entries.next().is_some());
    let kept = match path.file_name() {
        Some(name) if left => {
            let mut kept = main.join(SCRATCH_DIR).join(name);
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

/// Remove the worktree's folder, then let git forget it.
pub fn remove_folder(main: &Path, path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok() {
        crate::fs_util::remove_tree(path)
            .with_context(|| format!("cannot remove {}", path.display()))?;
    }
    let _ = git(main, &["worktree", "prune"]);
    Ok(())
}

/// Delete `branch` when it exists.
pub fn delete_branch(main: &Path, branch: &str) -> Result<()> {
    if crate::git::worktree::branch_exists(main, branch) {
        git(main, &["branch", "-D", branch])?;
    }
    Ok(())
}

/// The worktree that has `branch` checked out, if one has.
fn checkout_of(main: &Path, branch: &str) -> Result<Option<PathBuf>> {
    Ok(list_worktrees(main)?
        .into_iter()
        .find(|worktree| worktree.branch == branch)
        .map(|worktree| worktree.path))
}

/// The files `checkout` has changed (tracked or new).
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

const MAX_LISTED_CHANGES: usize = 50;

fn same_as_commit(checkout: &Path, commit: &str, path: &str) -> Result<bool> {
    let spec = format!("{commit}:{path}");
    let committed = read(checkout, &["rev-parse", "--verify", "--quiet", &spec]).ok();
    let on_disk = match checkout.join(path).is_file() {
        true => Some(read(checkout, &["hash-object", "--", path])?),
        false => None,
    };
    Ok(committed == on_disk)
}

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
        bail!(
            "{branch} has uncommitted changes in {} that this {what} changes too; commit or stash them in {}, then {what} again",
            blocked.join(", "),
            checkout.display(),
        );
    }
    Ok(Some((checkout, same)))
}

/// Refuse to move `branch` to `commit` when its checkout has changed files the move would overwrite.
pub fn check_move(main: &Path, branch: &str, commit: &str, what: &str) -> Result<()> {
    checked_move(main, branch, commit, what).map(drop)
}

/// Move `branch` from `old_tip` to `commit`: a fast-forward, or any commit with `force`.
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

/// Run git in `repo` with `index` as its index: the checkout's own stays as it is.
fn git_on_index(repo: &Path, index: &Path, args: &[&str]) -> Result<String> {
    let output = git_cmd(repo)
        .env("GIT_INDEX_FILE", index)
        .args(args)
        .output()
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    finished(args, output)
}

/// A commit of the main checkout's `files` as they are on disk, on top of `branch`'s tip.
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

/// Move `branch`, checked out in `main`, from `tip` to `commit` of `commit_files`.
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

/// Push `commit` to `remote`'s `branch`. With `lease` the push may rewrite the branch only while
/// the remote still has that tip (empty: no such branch): `--force-with-lease`.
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

/// What `sync` did to the local branch.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    Current,
    Moved { from: String, to: String },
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

/// Move the local `branch` to `target` when no work is lost; else refuse and name the commits or
/// files. Takes no approval and no `--force`.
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

fn commits_after(main: &Path, from: Option<&str>, to: &str) -> Result<u32> {
    let range = from.map_or_else(|| to.to_string(), |from| format!("{from}..{to}"));
    let count = git(main, &["rev-list", "--count", &range])?;
    count
        .parse()
        .with_context(|| format!("git rev-list returned {count:?}"))
}

/// Commits on `branch` that `target` does not have.
pub fn unlanded_commits(main: &Path, branch: &str, target: &str) -> Result<u32> {
    commits_after(main, Some(target), branch)
}

/// One line of `deploys.jsonl`: a deploy or release of one commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployRecord {
    pub kind: DeployKind,
    pub commit: String,
    pub exit: Option<i32>,
    pub unix_ms: u64,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The landed tasks a successful run put live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Vec<u32>>,
    /// The commit of the previous successful run of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

/// `deploying.json`: the deploy or release that runs now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningDeploy {
    pub kind: DeployKind,
    pub commit: String,
    pub pid: u32,
    pub process_started_ms: u64,
    pub since_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DeployKind {
    Deploy,
    Release,
}

pub fn kind_name(kind: DeployKind) -> &'static str {
    match kind {
        DeployKind::Deploy => "deploy",
        DeployKind::Release => "release",
    }
}

/// The commit of the newest successful run of `kind` among `records`.
pub fn previous_success(records: &[DeployRecord], kind: DeployKind) -> Option<&str> {
    records
        .iter()
        .rev()
        .find(|record| record.kind == kind && record.exit == Some(0))
        .map(|record| record.commit.as_str())
}

/// The landed tasks a deploy or release of `commit` puts live.
pub fn made_live(
    _project_id: &str,
    _main: &Path,
    _records: &[DeployRecord],
    _kind: DeployKind,
    _commit: &str,
) -> Option<Vec<u32>> {
    Some(Vec::new())
}

/// The deploy or release that runs now.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunningNow {
    pub kind: DeployKind,
    pub commit: String,
    pub since_unix_ms: u64,
}

pub fn running_deploy(project_id: &str) -> Option<RunningNow> {
    store_running_deploy(project_id).map(|run| RunningNow {
        kind: run.kind,
        commit: run.commit,
        since_unix_ms: run.since_unix_ms,
    })
}

/// The last successful deploy and release, how far each is behind the default branch, how many
/// attempts failed since, and what runs now.
pub fn deploy_status(
    project_name: &str,
    main: &Path,
    settings: &crate::model::workspace::TaskConfig,
) -> Result<serde_json::Value> {
    let project_id = crate::workspace::project_id(project_name, main);
    let records = read_deploys(&project_id)?;
    let default = default_ref(main);
    let tip = resolve_commit(main, &default).ok();
    let running = running_deploy(&project_id);
    let mut out = serde_json::json!({ "default_branch": default, "tip": tip, "running": running });
    for kind in [DeployKind::Deploy, DeployKind::Release] {
        let configured = match kind {
            DeployKind::Deploy => settings.deploy_command.is_some(),
            DeployKind::Release => settings.release_command.is_some(),
        };
        let (mut last, mut failed_since, mut failed) = (None, 0, None);
        for record in records.iter().rev().filter(|record| record.kind == kind) {
            if record.exit == Some(0) {
                last = Some(record);
                break;
            }
            failed_since += 1;
            failed = failed.or(Some(record));
        }
        let name = kind_name(kind);
        out[name] = match last {
            None => {
                serde_json::json!({ "commit": null, "failed_since": failed_since, "configured": configured })
            }
            Some(record) => serde_json::json!({
                "commit": record.commit,
                "unix_ms": record.unix_ms,
                "behind": tip
                    .as_deref()
                    .and_then(|tip| unlanded_commits(main, tip, &record.commit).ok()),
                "failed_since": failed_since,
                "configured": configured,
            }),
        };
        if let Some(failed) = failed {
            out[name]["failed"] = serde_json::json!({
                "commit": failed.commit,
                "exit": failed.exit,
                "unix_ms": failed.unix_ms,
                "output": failed.output.as_deref().map(failed_tail),
            });
        }
    }
    Ok(out)
}

const FAILED_LINES: usize = 20;
const FAILED_BYTES: usize = 4000;

fn failed_tail(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let tail = lines[lines.len().saturating_sub(FAILED_LINES)..].join("\n");
    let mut start = tail.len().saturating_sub(FAILED_BYTES);
    while !tail.is_char_boundary(start) {
        start += 1;
    }
    tail[start..].to_string()
}

fn ensure_project_dir(project_id: &str) -> Result<PathBuf> {
    validate_project_id(project_id)?;
    let dir = project_runtime_root().join(project_id);
    crate::fs_util::private_dir(&dir)
        .with_context(|| format!("cannot create {}", dir.display()))?;
    Ok(dir)
}

fn project_dir(project_id: &str) -> Result<PathBuf> {
    validate_project_id(project_id)?;
    Ok(project_runtime_root().join(project_id))
}

fn open_nofollow(path: &Path, options: &mut OpenOptions) -> Result<File> {
    options
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))
}

fn open_if_exists(path: &Path) -> Result<Option<File>> {
    match open_nofollow(path, OpenOptions::new().read(true)) {
        Ok(file) => Ok(Some(file)),
        Err(error) => {
            let missing = match error.downcast_ref::<std::io::Error>() {
                Some(io) if io.kind() == std::io::ErrorKind::NotFound => true,
                Some(io) if io.raw_os_error() == Some(libc::ELOOP) => {
                    path.symlink_metadata().is_ok_and(|m| m.is_symlink()) && !path.exists()
                }
                _ => false,
            };
            if missing {
                Ok(None)
            } else {
                Err(error)
            }
        }
    }
}

fn save_private(path: &Path, bytes: &[u8]) -> Result<()> {
    replace_private_file(path, bytes)
}

fn read_tail_bytes(file: &mut File, limit: u64) -> std::io::Result<(Vec<u8>, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let start = file.metadata()?.len().saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    Read::take(&mut *file, limit).read_to_end(&mut bytes)?;
    Ok((bytes, start))
}

fn after_cut_line(bytes: &[u8], skipped: u64) -> &[u8] {
    if skipped == 0 {
        return bytes;
    }
    match bytes.iter().position(|byte| *byte == b'\n') {
        Some(end) => &bytes[end + 1..],
        None => &[],
    }
}

const DEPLOYS_FILE: &str = "deploys.jsonl";
const DEPLOYS_OLD_FILE: &str = "deploys.1.jsonl";
const MAX_DEPLOYS_READ_BYTES: u64 = 1024 * 1024;
const MAX_DEPLOYS_BYTES: u64 = 4 * 1024 * 1024;
const DEPLOY_LOCK_FILE: &str = "deploy.lock";
const RUNNING_DEPLOY_FILE: &str = "deploying.json";
const FOLLOW_UP_LOG_FILE: &str = "follow-up.log";
const MAX_FOLLOW_UP_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// The output of a detached follow-up run (deploy/release), appended; emptied first once over 4 MiB.
pub fn follow_up_log(project_id: &str) -> Result<File> {
    let path = follow_up_log_path(project_id)?;
    let file = open_nofollow(&path, OpenOptions::new().append(true).create(true))?;
    if file.metadata()?.len() > MAX_FOLLOW_UP_LOG_BYTES {
        file.set_len(0)?;
    }
    Ok(file)
}

pub fn follow_up_log_path(project_id: &str) -> Result<PathBuf> {
    Ok(ensure_project_dir(project_id)?.join(FOLLOW_UP_LOG_FILE))
}

/// Held while a deploy or release of the project runs, so they run one at a time.
pub fn lock_deploys(project_id: &str) -> Result<File> {
    let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    open_locked(&path, OpenOptions::new().write(true).create(true))
}

/// The project's push lock, waited for.
pub fn lock_pushes(project_id: &str) -> Result<File> {
    let path = ensure_project_dir(project_id)?.join("push.lock");
    open_locked(&path, OpenOptions::new().write(true).create(true))
}

/// `lock_deploys` without waiting: `None` while another deploy or release runs.
pub fn try_lock_deploys(project_id: &str) -> Result<Option<File>> {
    let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    let file = open_nofollow(&path, OpenOptions::new().write(true).create(true))?;
    let locked = crate::fs_util::flock(file.as_raw_fd(), true)
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(locked.then_some(file))
}

/// The deploy lock a detached run was started with, as descriptor `fd`.
pub fn adopt_deploy_lock(project_id: &str, fd: i32) -> Result<File> {
    let path = project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    let expected =
        fs::symlink_metadata(&path).with_context(|| format!("cannot read {}", path.display()))?;
    // SAFETY: fstat only writes the zeroed struct it is given.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut stat) } != 0
        || stat.st_dev as u64 != expected.dev()
        || stat.st_ino as u64 != expected.ino()
    {
        bail!("descriptor {fd} is not {}", path.display());
    }
    if !crate::fs_util::flock(fd, true)
        .with_context(|| format!("cannot lock {}", path.display()))?
    {
        bail!(
            "descriptor {fd} does not hold the lock of {}",
            path.display()
        );
    }
    // SAFETY: fcntl only sets a flag of the open descriptor fstat checked above.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        bail!("cannot keep descriptor {fd} to this process");
    }
    // SAFETY: `fd` is open (fstat passed) and this process owns it from here on.
    Ok(unsafe { <File as std::os::unix::io::FromRawFd>::from_raw_fd(fd) })
}

fn process_started_ms(pid: u32) -> Option<u64> {
    let (_, started) = crate::runtime::process_identity(i32::try_from(pid).ok()?).ok()?;
    u64::try_from(started).ok()
}

/// Record that this process runs a deploy or release of `commit` now, until `end_deploy`.
pub fn begin_deploy(project_id: &str, kind: DeployKind, commit: &str) -> Result<()> {
    let pid = std::process::id();
    let running = RunningDeploy {
        kind,
        commit: commit.to_string(),
        pid,
        process_started_ms: process_started_ms(pid).context("cannot read this process's start")?,
        since_unix_ms: now_unix_ms(),
    };
    let path = ensure_project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
    save_private(&path, &serde_json::to_vec(&running)?)
}

pub fn end_deploy(project_id: &str) -> Result<()> {
    let path = project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
    fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))
}

/// The deploy or release that runs now. A record whose process is gone is no run.
pub fn store_running_deploy(project_id: &str) -> Option<RunningDeploy> {
    let path = project_dir(project_id).ok()?.join(RUNNING_DEPLOY_FILE);
    let bytes = read_bounded_if_exists(&path, 4096).ok()??;
    let running: RunningDeploy = serde_json::from_slice(&bytes).ok()?;
    (process_started_ms(running.pid)? == running.process_started_ms).then_some(running)
}

/// Append one deploy or release record to `deploys.jsonl`.
pub fn append_deploy(project_id: &str, record: &DeployRecord) -> Result<()> {
    use std::io::Write;
    let dir = ensure_project_dir(project_id)?;
    let path = dir.join(DEPLOYS_FILE);
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.len() > MAX_DEPLOYS_BYTES) {
        fs::rename(&path, dir.join(DEPLOYS_OLD_FILE))
            .with_context(|| format!("cannot roll over {}", path.display()))?;
    }
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    open_nofollow(&path, OpenOptions::new().append(true).create(true))?
        .write_all(&line)
        .with_context(|| format!("cannot append to {}", path.display()))
}

/// The project's deploy and release records, oldest first, from the last MiB of the records.
pub fn read_deploys(project_id: &str) -> Result<Vec<DeployRecord>> {
    let dir = project_dir(project_id)?;
    let mut records = Vec::new();
    let mut room = MAX_DEPLOYS_READ_BYTES;
    for name in [DEPLOYS_FILE, DEPLOYS_OLD_FILE] {
        let Some(mut file) = open_if_exists(&dir.join(name))? else {
            continue;
        };
        let (bytes, skipped) = read_tail_bytes(&mut file, room)?;
        let found: Vec<DeployRecord> = after_cut_line(&bytes, skipped)
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect();
        records.splice(0..0, found);
        room = room.saturating_sub(bytes.len() as u64);
        if skipped > 0 || room == 0 {
            break;
        }
    }
    Ok(records)
}

const STOPPED_FILE: &str = "stopped.json";

/// Whether the owner stopped the project (`wsx project stop`).
pub fn project_stopped(project_id: &str) -> bool {
    project_dir(project_id).is_ok_and(|dir| dir.join(STOPPED_FILE).exists())
}

/// Set or clear the owner's project stop marker.
pub fn set_project_stopped(project_id: &str, stopped: bool) -> Result<()> {
    if stopped {
        let since = serde_json::json!({ "since_ms": now_unix_ms() });
        return save_private(
            &ensure_project_dir(project_id)?.join(STOPPED_FILE),
            &serde_json::to_vec(&since)?,
        );
    }
    match fs::remove_file(project_dir(project_id)?.join(STOPPED_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).context("cannot end the project's stop")
        }
        _ => Ok(()),
    }
}
