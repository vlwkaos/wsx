//! Which worktrees and sessions of a project are stale, and the one safe action for each.
//! The chat host's prune, the web's and the TUI's worktree delete read this rule alone.
//! ref: docs/tasks.md "Stale worktrees"
//!
//! A worktree is never judged when it is the main checkout (its shell session stays), an open
//! task's working copy, or holds a task's session, a session with a live agent turn or a
//! program in the foreground, or a clock wsxd does not give (an older daemon, or git that did
//! not answer): not knowing is not stale.

use crate::fs_util::same_folder;
use crate::git::{git_cmd, output_with_timeout};
use crate::ops;
use crate::process::{self, Stopped};
use crate::runtime::{AgentState, Client, Request, Response, SessionId, Snapshot};
use crate::task::store::TaskDir;
use crate::task::{copy::READ_TIMEOUT, ledger::default_ref, now_unix_ms, session_news, LogEvent};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const DAY_MS: u64 = 86_400_000;

/// The most dirty paths a loss names.
const NAMED_PATHS: usize = 5;

/// How long a session or a worktree may stand idle, in ms; 0 turns that action off.
/// `tasks.prune.idleDays` closes idle sessions, `tasks.prune.removeDays` removes the worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub idle_ms: u64,
    pub remove_ms: u64,
}

impl Rules {
    pub fn off(&self) -> bool {
        self.idle_ms == 0 && self.remove_ms == 0
    }
}

/// One session of a worktree as the rule sees it.
#[derive(Debug, Clone)]
pub struct SessionFact {
    pub id: SessionId,
    pub revision: u64,
    /// Ms since a pane of it last printed or got input; none when wsxd does not say.
    pub idle_ms: Option<u64>,
    /// An agent works or waits for an answer, or a program runs in the foreground.
    pub busy: bool,
    pub task: bool,
}

/// What the rule needs to know of one worktree.
#[derive(Debug, Clone)]
pub struct Facts {
    pub path: PathBuf,
    pub branch: String,
    pub sessions: Vec<SessionFact>,
    /// Ms since git last moved the worktree's HEAD (it was made, committed on, switched).
    pub git_idle_ms: Option<u64>,
}

/// What a delete of the worktree loses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loss {
    /// The first dirty paths, tracked or not.
    pub dirty: Vec<String>,
    pub dirty_total: usize,
    /// Commits of the branch that are neither in the default branch nor on any remote.
    pub unmerged: usize,
}

impl Loss {
    pub fn is_empty(&self) -> bool {
        self.dirty_total == 0 && self.unmerged == 0
    }

    /// `3 uncommitted files (a, b, c) and 2 commits that are not merged or pushed`.
    pub fn words(&self) -> String {
        let mut parts = Vec::new();
        if self.dirty_total > 0 {
            let more = self.dirty_total.saturating_sub(self.dirty.len());
            parts.push(format!(
                "{} uncommitted file{} ({}{})",
                self.dirty_total,
                plural(self.dirty_total),
                self.dirty.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            ));
        }
        if self.unmerged > 0 {
            parts.push(format!(
                "{} commit{} that {} not merged or pushed",
                self.unmerged,
                plural(self.unmerged),
                if self.unmerged == 1 { "is" } else { "are" }
            ));
        }
        parts.join(" and ")
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// The sessions to close: idle for `idle_ms`, none of them busy or a task's. A worktree that
/// holds a task's session, or a session with no clock, is left whole.
pub fn idle_sessions(facts: &Facts, rules: &Rules) -> Vec<SessionFact> {
    if rules.idle_ms == 0 || facts.sessions.iter().any(|session| session.task) {
        return Vec::new();
    }
    facts
        .sessions
        .iter()
        .filter(|session| {
            !session.busy && session.idle_ms.is_some_and(|idle| idle >= rules.idle_ms)
        })
        .cloned()
        .collect()
}

/// Ms the worktree has stood idle: its newest session, else git's last move. None: not known.
pub fn worktree_idle(facts: &Facts) -> Option<u64> {
    if facts.sessions.is_empty() {
        return facts.git_idle_ms;
    }
    facts
        .sessions
        .iter()
        .map(|session| session.idle_ms)
        .collect::<Option<Vec<u64>>>()?
        .into_iter()
        .min()
}

/// What happens to the worktree itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Keep,
    /// Clean, merged or pushed, and idle past `removeDays`.
    Remove,
    /// Idle past `removeDays` but not safe to remove: the owner decides, with this loss.
    Flag(Loss),
}

/// The end of a worktree. `loss` is asked only when the worktree is idle enough to matter.
pub fn end(facts: &Facts, rules: &Rules, loss: impl FnOnce() -> Option<Loss>) -> End {
    if rules.remove_ms == 0 || facts.sessions.iter().any(|s| s.task || s.busy) {
        return End::Keep;
    }
    let past = rules.remove_ms.max(rules.idle_ms);
    if worktree_idle(facts).is_none_or(|idle| idle < past) {
        return End::Keep;
    }
    match loss() {
        Some(loss) if loss.is_empty() => End::Remove,
        Some(loss) => End::Flag(loss),
        None => End::Keep,
    }
}

/// What a delete of `path` on `branch` loses; none when git did not answer. `branch` `HEAD`
/// is a detached worktree, judged by its own HEAD.
pub fn loss(main: &Path, path: &Path, branch: &str) -> Option<Loss> {
    loss_with(main, path, branch, &mut |dir, args| {
        output_with_timeout(git_cmd(dir).args(args), READ_TIMEOUT)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    })
}

/// `loss` with the caller's way to run git (`read`: stdout of `git args` in a folder, none when
/// git failed or did not answer), so the ledger keeps its own timeout notes. A folder that is
/// gone has no uncommitted files. ref: docs/tasks.md "Ledger"
pub fn loss_with(
    main: &Path,
    path: &Path,
    branch: &str,
    read: &mut dyn FnMut(&Path, &[&str]) -> Option<String>,
) -> Option<Loss> {
    let status = match path.is_dir() {
        true => read(path, &["status", "--porcelain"])?,
        false => String::new(),
    };
    let paths: Vec<String> = status
        .lines()
        .filter(|line| line.len() > 3)
        .map(|line| line[3..].to_string())
        .collect();
    let default = default_ref(main);
    let counted = if branch == "HEAD" {
        read(
            path,
            &[
                "rev-list",
                "--count",
                "HEAD",
                "--not",
                &default,
                "--remotes",
            ],
        )
    } else {
        let tip = format!("refs/heads/{branch}");
        read(
            main,
            &["rev-list", "--count", &tip, "--not", &default, "--remotes"],
        )
    }?;
    Some(Loss {
        dirty_total: paths.len(),
        dirty: paths.into_iter().take(NAMED_PATHS).collect(),
        unmerged: counted.trim().parse().ok()?,
    })
}

/// Ms since git last moved the worktree's HEAD, from its own git folder.
fn git_idle(path: &Path, now_ms: u64) -> Option<u64> {
    let output = output_with_timeout(
        git_cmd(path).args(["rev-parse", "--absolute-git-dir"]),
        READ_TIMEOUT,
    )
    .ok()?;
    let dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    ["HEAD", "logs/HEAD"]
        .iter()
        .filter_map(|name| std::fs::metadata(dir.join(name)).ok()?.modified().ok())
        .filter_map(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as u64)
        .max()
        .map(|newest| now_ms.saturating_sub(newest))
}

/// The facts of one worktree from wsxd's snapshot and git.
pub fn facts(snapshot: &Snapshot, path: &Path, branch: &str, now_ms: u64) -> Facts {
    let worktree = snapshot
        .worktrees
        .iter()
        .find(|w| same_folder(&w.path, path));
    let sessions = snapshot
        .sessions
        .iter()
        .filter(|session| worktree.is_some_and(|w| w.id == session.worktree_id))
        .map(|session| {
            let panes: Vec<_> = snapshot
                .panes
                .iter()
                .filter(|pane| pane.session_id == session.id)
                .collect();
            let activity = |pane: &crate::runtime::Pane| {
                snapshot.pane_activity.iter().find(|a| a.pane_id == pane.id)
            };
            // ^ A session is as new as its newest pane; a pane without a clock gives no idle.
            let last = panes
                .iter()
                .map(|pane| activity(pane).map_or(0, |a| a.last_io_unix_ms))
                .collect::<Vec<_>>();
            let idle_ms = (!last.is_empty() && last.iter().all(|ms| *ms > 0))
                .then(|| now_ms.saturating_sub(last.into_iter().max().unwrap_or(0)));
            let busy = panes.iter().any(|pane| {
                !pane.exited
                    && (pane.agent.as_ref().is_some_and(|agent| {
                        matches!(agent.state, AgentState::Working | AgentState::Blocked)
                    }) || activity(pane).is_some_and(|a| a.foreground_job))
            });
            SessionFact {
                id: session.id,
                revision: session.revision,
                idle_ms,
                busy,
                task: is_task_session(snapshot, session),
            }
        })
        .collect();
    Facts {
        path: path.to_path_buf(),
        branch: branch.to_string(),
        sessions,
        git_idle_ms: git_idle(path, now_ms),
    }
}

/// A task's agent session, by its label or its provider (`session_news::is_task_session`).
fn is_task_session(snapshot: &Snapshot, session: &crate::runtime::Session) -> bool {
    let provider = snapshot
        .panes
        .iter()
        .filter(|pane| pane.session_id == session.id)
        .find_map(|pane| pane.agent.as_ref())
        .map(|agent| agent.provider.as_str());
    session_news::is_task_session(&session.label, provider)
}

/// Whether the worktree holds a task's session: the task, not the owner, owns it.
pub fn holds_task_session(snapshot: &Snapshot, worktree: crate::runtime::WorktreeId) -> bool {
    snapshot
        .sessions
        .iter()
        .filter(|session| session.worktree_id == worktree)
        .any(|session| is_task_session(snapshot, session))
}

/// The working copies of the project's open tasks (`project_id` is the task store's id).
pub fn open_copies(project_id: &str) -> Vec<PathBuf> {
    crate::task::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        .filter(|record| record.state.is_open())
        .map(|record| record.working_copy)
        .collect()
}

/// The one stop of the processes of this user whose executable lies in `copy`, the working copy
/// of task `dir`: they outlived it (a daemon that left the agent's group and cleared its
/// environment). Under the lock of the task's log it records them there (`ProcessesStopped`,
/// `by` names the stopper) before it signals them, so no stop goes untold: the repo service
/// tells the lead from the record, also when the stopper or the service ends first. A stop
/// that cannot be recorded does not happen, and one that waited for the lock finds the
/// processes gone. Returns what it stopped. ref: docs/tasks.md "Close"
pub fn stop_outlived(dir: &TaskDir, copy: &Path, by: &str) -> Result<Vec<Stopped>> {
    let log = dir.file(crate::task::store::LOG_FILE);
    let _lock = crate::task::store::open_locked(
        &log,
        std::fs::OpenOptions::new().append(true).create(true),
    )?;
    let found = process::under(&[copy.to_path_buf()]);
    if !found.is_empty() {
        dir.append(LogEvent::ProcessesStopped {
            by: by.into(),
            processes: found.clone(),
        })?;
        process::stop(&found, process::STOP_GRACE);
    }
    Ok(found)
}

/// Stop the processes that outlived each task of the project that is closed or landed, or
/// whose folder is gone (`stop_outlived`). An open task's copy is never touched, nor a folder
/// that holds the main checkout. A stop that cannot be recorded is told as a flag.
/// ref: docs/tasks.md "Stale worktrees"
pub fn stop_leaked(project_id: &str, main: &Path, tell: &mut dyn FnMut(Note)) {
    let tasks = crate::task::view::project_tasks(project_id).unwrap_or_default();
    for (dir, record) in tasks {
        let Ok(record) = record else { continue };
        let copy = record.working_copy;
        if (record.state.is_open() && copy.exists()) || main.starts_with(&copy) {
            continue;
        }
        if let Err(error) = stop_outlived(&dir, &copy, "sweep") {
            tell(Note {
                text: format!(
                    "cannot stop the processes that outlived task #{} in {}: {error:#}",
                    record.id,
                    copy.display()
                ),
                path: copy,
                flag: true,
            });
        }
    }
}

/// One line for the lead's chat and whether it needs the owner. The sweep's functions `tell`
/// each one as soon as its action ends: a later step that stalls must not hold back what was
/// already done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub path: PathBuf,
    pub text: String,
    /// Left for the owner (not done): posted again only when its text changes.
    pub flag: bool,
}

/// Apply the safe actions to the project's worktrees other than its main checkout and the
/// open task copies `copies`: close idle sessions, remove a clean merged or pushed worktree,
/// flag the rest. Nothing is forced, and nothing is done without wsxd.
pub fn sweep(
    client: &Client,
    main: &Path,
    copies: &[PathBuf],
    rules: &Rules,
    tell: &mut dyn FnMut(Note),
) -> Result<()> {
    let Ok(snapshot) = ops::runtime_snapshot(client) else {
        return Ok(());
    };
    let now = now_unix_ms();
    for entry in crate::git::worktree::list_worktrees(main)? {
        if entry.is_main
            || same_folder(&entry.path, main)
            || copies.iter().any(|c| same_folder(c, &entry.path))
        {
            continue;
        }
        let facts = facts(&snapshot, &entry.path, &entry.branch, now);
        let name = if entry.branch == "HEAD" {
            entry.path.display().to_string()
        } else {
            entry.branch.clone()
        };
        let verdict = end(&facts, rules, || loss(main, &entry.path, &entry.branch));
        let idle_days = worktree_idle(&facts).map_or(0, |idle| idle / DAY_MS);
        if verdict == End::Remove {
            match ops::delete_worktree(client, main, &entry.path, &entry.branch, false) {
                Ok(_) => tell(Note {
                    path: entry.path,
                    text: format!(
                        "removed worktree {name} (clean, merged or pushed, idle {idle_days} days)"
                    ),
                    flag: false,
                }),
                Err(error) => tell(Note {
                    path: entry.path,
                    text: format!("could not remove worktree {name}: {error:#}"),
                    flag: true,
                }),
            }
            continue;
        }
        let idle = idle_sessions(&facts, rules);
        let mut closed = 0;
        for session in &idle {
            let sent = client.call(&Request::SessionClose {
                session_id: session.id,
                expected_revision: session.revision,
            });
            // ^ A conflict means the session moved since the snapshot: it is not idle now.
            closed += usize::from(matches!(sent, Ok(Response::Ack { .. })));
        }
        if closed > 0 {
            tell(Note {
                path: entry.path.clone(),
                text: format!("closed {closed} idle session{} in {name}", plural(closed)),
                flag: false,
            });
        }
        if let End::Flag(loss) = verdict {
            tell(Note {
                path: entry.path,
                text: format!(
                    "worktree {name} is idle and kept: it has {}. Delete it in the web Sessions tab or the TUI if it is not needed",
                    loss.words()
                ),
                flag: true,
            });
        }
    }
    Ok(())
}

/// The scratch folder of a checkout (the owner's convention for temp and generated files).
const SCRATCH_DIR: &str = ".work";

/// Remove each entry of the `.work` folder of the main checkout, its worktrees and the open
/// task copies `copies` that nothing changed for `keep_ms` (its newest file, folder or link)
/// and under which no process runs. A hidden entry stays. 0 is off. One note per entry.
/// ref: docs/tasks.md "Stale worktrees"
pub fn sweep_scratch(main: &Path, copies: &[PathBuf], keep_ms: u64, tell: &mut dyn FnMut(Note)) {
    if keep_ms == 0 {
        return;
    }
    let mut checkouts = vec![main.to_path_buf()];
    let worktrees = crate::git::worktree::list_worktrees(main).unwrap_or_default();
    for path in worktrees
        .into_iter()
        .map(|entry| entry.path)
        .chain(copies.iter().cloned())
    {
        if !checkouts.iter().any(|known| same_folder(known, &path)) {
            checkouts.push(path);
        }
    }
    let now = now_unix_ms();
    for checkout in checkouts {
        // ^ A linked `.work` is not the checkout's own: its target is left alone.
        let scratch = checkout.join(SCRATCH_DIR);
        if !std::fs::symlink_metadata(&scratch).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&scratch) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Some((newest, bytes)) = walk(&path, now.saturating_sub(keep_ms)) else {
                continue;
            };
            if !crate::process::under(std::slice::from_ref(&path)).is_empty() {
                continue;
            }
            let removed = match entry.file_type() {
                Ok(kind) if kind.is_dir() => std::fs::remove_dir_all(&path),
                _ => std::fs::remove_file(&path),
            };
            let shown = format!("{SCRATCH_DIR}/{name} in {}", checkout.display());
            tell(match removed {
                Ok(()) => Note {
                    text: format!(
                        "removed {shown} (unchanged {} days, {} MB)",
                        now.saturating_sub(newest) / DAY_MS,
                        bytes.div_ceil(1 << 20)
                    ),
                    path,
                    flag: false,
                },
                Err(error) => Note {
                    text: format!("could not remove {shown}: {error}"),
                    path,
                    flag: true,
                },
            });
        }
    }
}

/// The newest change under `path` (its own, a file's, a folder's or a link's, unix ms) and the
/// bytes of its files, or none as soon as something changed at or after `since`: that entry
/// stays, and the walk stops there. Links are not followed; an entry that cannot be read counts
/// as changed.
fn walk(path: &Path, since: u64) -> Option<(u64, u64)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let at = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    if at >= since {
        return None;
    }
    if !meta.is_dir() {
        return Some((at, meta.len()));
    }
    let mut found = (at, 0);
    for entry in std::fs::read_dir(path).ok()? {
        let (newest, bytes) = walk(&entry.ok()?.path(), since)?;
        found = (found.0.max(newest), found.1 + bytes);
    }
    Some(found)
}

/// `Rules` from the project's task settings.
pub fn rules(settings: &crate::model::workspace::TaskConfig) -> Rules {
    Rules {
        idle_ms: settings.prune_idle_secs * 1000,
        remove_ms: settings.prune_remove_secs * 1000,
    }
}
