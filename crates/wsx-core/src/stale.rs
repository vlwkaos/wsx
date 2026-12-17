//! What wsx made that no live owner needs, and its end: the one cleanup pass of a project
//! (`pass`, run by its repo service), a task's close (`end_task`) and the census (`census`)
//! ask one question (`leftovers`). It also holds which of the owner's own worktrees and
//! sessions are stale, the rule the web's and the TUI's worktree delete read.
//! ref: docs/tasks.md "Close"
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
use crate::task::{
    copy::{READ_TIMEOUT, SCRATCH_DIR},
    ledger::default_ref,
    now_unix_ms, session_news, LogEvent, TaskRecord,
};
use anyhow::Result;
use std::path::{Path, PathBuf};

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
fn idle_sessions(facts: &Facts, rules: &Rules) -> Vec<SessionFact> {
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
fn worktree_idle(facts: &Facts) -> Option<u64> {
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
        .filter_map(crate::fs_util::unix_ms)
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

/// The mark of task `id`'s processes (`process::OWNER_ENV`); a check run adds `:check:<k>`.
pub fn task_owner(project_id: &str, id: u32) -> String {
    format!("task:{project_id}:{id}")
}

/// The one stop of the processes that outlived task `dir`'s open copy `copy` once the copy was
/// gone: those whose executable lay there. Under the lock of the task's log it records them
/// (`ProcessesStopped`, `by` names the stopper) before it signals them, so no stop goes untold.
/// It then looks again: one that is still there fails the stop.
/// ref: docs/tasks.md "Close"
pub fn stop_outlived(dir: &TaskDir, copy: &Path, by: &str) -> Result<Vec<Stopped>> {
    let log = dir.file(crate::task::store::LOG_FILE);
    let _lock = crate::task::store::open_locked(
        &log,
        std::fs::OpenOptions::new().append(true).create(true),
    )?;
    let roots = process::root_set(&[copy.to_path_buf()]);
    let find = || process::owned(&process::scan(), &roots, None);
    let found = find();
    if found.is_empty() {
        return Ok(found);
    }
    dir.append(LogEvent::ProcessesStopped {
        by: by.into(),
        processes: found.clone(),
    })?;
    process::stop(&found, process::STOP_GRACE);
    let left = find();
    if !left.is_empty() {
        anyhow::bail!(
            "{} process(es) are still running: {}",
            left.len(),
            process::stopped_words(&left)
        );
    }
    Ok(found)
}

/// The processes that hold task `dir`'s copy `copy` (`process::holding`): the copy stays while
/// they run, and nothing stops them. Under the lock of the task's log it records them
/// (`CopyHeld`) unless the last record names the same, so a pass that finds them again tells
/// nothing. ref: docs/tasks.md "Close"
fn holders(dir: &TaskDir, copy: &Path, by: &str) -> Result<Vec<Stopped>> {
    let roots = process::root_set(&[copy.to_path_buf()]);
    let mut found = process::holding(&process::scan(), &roots);
    if found.is_empty() {
        return Ok(found);
    }
    found.sort_by_key(|one| one.pid);
    let log = dir.file(crate::task::store::LOG_FILE);
    let _lock = crate::task::store::open_locked(
        &log,
        std::fs::OpenOptions::new().append(true).create(true),
    )?;
    let told = dir
        .read_log_tail(HELD_LOG_BYTES)?
        .into_iter()
        .rev()
        .find_map(|entry| match entry.event {
            LogEvent::CopyHeld { processes, .. } => Some(processes),
            _ => None,
        });
    if told.as_ref() != Some(&found) {
        dir.append(LogEvent::CopyHeld {
            by: by.into(),
            processes: found.clone(),
        })?;
    }
    Ok(found)
}

/// Whether a process holds the copy of an ended task of the project (`process::holding`): the
/// service looks again soon, not at the next sweep, so the copy goes when the hold ends.
/// ref: docs/tasks.md "Close"
pub fn held(project_id: &str) -> bool {
    let roots: Vec<PathBuf> = crate::task::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        .filter(|record| !record.state.is_open())
        .filter(|record| std::fs::symlink_metadata(&record.working_copy).is_ok())
        .flat_map(|record| process::root_set(&[record.working_copy]))
        .collect();
    !roots.is_empty() && !process::holding(&process::scan(), &roots).is_empty()
}

/// How much of a task's log a look for its last `CopyHeld` record reads.
const HELD_LOG_BYTES: u64 = 256 * 1024;

/// Whether task `record` has ended: wsx's own word (`closed` or `landed`), not git's, and no
/// host answers for it any more (a landed task's host closes it). An open task, also one on
/// `hand`, never has. ref: docs/tasks.md "Close"
fn task_ended(dir: &TaskDir, record: &TaskRecord) -> bool {
    !record.state.is_open() && std::os::unix::net::UnixStream::connect(dir.socket_path()).is_err()
}

/// One step of a task's end, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Sessions,
    Processes,
    Folder,
    Branch,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::Processes => "processes",
            Self::Folder => "folder",
            Self::Branch => "branch",
        }
    }
}

/// `WSX_TEST_END_EXIT_AFTER=<point>`: the crash-point test ends the process right after that
/// point of a task's end (`Step::name`, or `files`: the folder is gone, git still knows the
/// copy), as a kill would.
pub(crate) fn crash_point(point: &str) {
    if std::env::var("WSX_TEST_END_EXIT_AFTER").is_ok_and(|wanted| wanted == point) {
        std::process::exit(86);
    }
}

/// What one end of a task did.
#[derive(Debug, Default)]
pub struct Ended {
    pub sessions: Vec<SessionId>,
    /// The processes that hold the copy: it and the branch stay until they end.
    pub held: Vec<Stopped>,
    pub folder: bool,
    pub branch: bool,
}

/// A step of a task's end that failed; the steps after it did not run.
#[derive(Debug)]
pub struct Failed {
    pub step: Step,
    pub error: anyhow::Error,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {:#}", self.step.name(), self.error)
    }
}

/// End what ended task `record` left, in order: the sessions in its copy, a look for the
/// processes that hold it (their current folder or executable lies there: the copy and the
/// branch stay while any runs, and none is stopped), its copy (git's registration and the
/// folder), its branch. Each
/// step looks at what exists, so one that ran already does nothing; the first that fails ends
/// the call, and the next pass starts again there. `_held` is the task's end lock
/// (`TaskDir::lock_end`): one end at a time, and a close holds it from its start, so a pass
/// never ends what that close is ending. The main checkout is never touched.
/// ref: docs/tasks.md "Close"
pub fn end_task(
    client: &Client,
    dir: &TaskDir,
    record: &TaskRecord,
    by: &str,
    _held: &std::fs::File,
) -> std::result::Result<Ended, Failed> {
    let fail = |step| move |error| Failed { step, error };
    let (main, copy) = (&record.project_path, &record.working_copy);
    if main.starts_with(copy) || same_folder(main, copy) {
        return Err(fail(Step::Sessions)(anyhow::anyhow!(
            "{} holds the main checkout",
            copy.display()
        )));
    }
    let mut ended = Ended {
        sessions: close_sessions_in(client, copy).map_err(fail(Step::Sessions))?,
        ..Ended::default()
    };
    crash_point(Step::Sessions.name());
    ended.held = holders(dir, copy, by).map_err(fail(Step::Processes))?;
    crash_point(Step::Processes.name());
    if !ended.held.is_empty() {
        return Ok(ended);
    }
    let registered = crate::git::worktree::list_worktrees(main)
        .map_err(fail(Step::Folder))?
        .iter()
        .any(|entry| same_folder(&entry.path, copy));
    if registered || std::fs::symlink_metadata(copy).is_ok() {
        ops::cargo_clean(copy);
        crate::task::copy::remove_folder(main, copy).map_err(fail(Step::Folder))?;
        ended.folder = true;
    }
    crash_point(Step::Folder.name());
    if crate::git::worktree::branch_exists(main, &record.branch) {
        delete_task_branch(dir, record).map_err(fail(Step::Branch))?;
        ended.branch = true;
    }
    Ok(ended)
}

/// Delete an ended task's branch: a landed task's work is on the default branch; a closed one
/// was closed with its commits landed or discarded. One whose branch still has commits off the
/// default branch and that no `--discard` closed keeps it.
fn delete_task_branch(dir: &TaskDir, record: &TaskRecord) -> Result<()> {
    let main = &record.project_path;
    if record.state != crate::task::TaskState::Landed {
        let unlanded =
            crate::task::copy::unlanded_commits(main, &record.branch, &record.default_branch)?;
        let discarded = || {
            dir.read_log().is_ok_and(|entries| {
                entries.iter().any(|entry| {
                    matches!(
                        entry.event,
                        LogEvent::Closed {
                            discarded: true,
                            ..
                        }
                    )
                })
            })
        };
        if unlanded > 0 && !discarded() {
            anyhow::bail!(
                "{} has {unlanded} commit(s) that are not on {} and the task was not closed with --discard",
                record.branch,
                record.default_branch
            );
        }
    }
    crate::task::copy::delete_branch(main, &record.branch)
}

/// Close every wsxd session of the worktree at `folder`. Without wsxd this fails: a session
/// it restores later would hold the folder.
fn close_sessions_in(client: &Client, folder: &Path) -> Result<Vec<SessionId>> {
    let snapshot = ops::runtime_snapshot(client)?;
    let mut closed = Vec::new();
    for session in sessions_of(&snapshot, folder) {
        close_session(client, session.id)?;
        closed.push(session.id);
    }
    Ok(closed)
}

/// Closes a session; one already gone (a chat start or the TUI closed it first) is closed.
fn close_session(client: &Client, session: SessionId) -> Result<()> {
    ops::kill_session(client, session).or_else(|error| {
        let gone = ops::runtime_snapshot(client)
            .is_ok_and(|snapshot| snapshot.sessions.iter().all(|item| item.id != session));
        if gone {
            Ok(())
        } else {
            Err(error)
        }
    })
}

fn sessions_of<'a>(
    snapshot: &'a Snapshot,
    folder: &'a Path,
) -> impl Iterator<Item = &'a crate::runtime::Session> {
    snapshot.sessions.iter().filter(move |session| {
        snapshot.worktrees.iter().any(|worktree| {
            worktree.id == session.worktree_id && same_folder(&worktree.path, folder)
        })
    })
}

/// What a leftover is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Session,
    Copy,
    Branch,
    Process,
    /// A `<repo>-<deploy|release|commit>-<pid>` copy whose run is gone.
    RunCopy,
}

/// Whose leftover it is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// An ended task, or an open one whose copy is gone (its processes only).
    Task(u32),
    /// A host session whose program exited: the host left.
    Host,
    /// wsx's naming (`<repo>-t<n>`, `wsx/t<n>`) and no task `n` in the store.
    Nobody(u32),
    /// The pid in a run copy's name.
    Run(i32),
}

/// A thing wsx made that no live owner needs. `what` is a path, a branch, a session label in a
/// folder or a process.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Leftover {
    pub kind: Kind,
    pub owner: Owner,
    pub what: String,
    #[serde(skip)]
    pub session: Option<SessionId>,
}

/// What every question of one look shares: wsxd's sessions (none without wsxd) and the
/// processes.
pub struct World {
    pub snapshot: Option<Snapshot>,
    pub processes: Vec<process::Seen>,
}

impl World {
    /// Read once through `client`.
    pub fn read(client: &Client) -> Self {
        Self {
            snapshot: ops::runtime_snapshot(client).ok(),
            processes: process::scan(),
        }
    }
}

/// The run kinds whose detached copies are `<repo>-<kind>-<pid>`.
const RUN_KINDS: [&str; 3] = ["deploy", "release", "commit"];

/// The task number of a copy named `<repo>-t<n>`.
fn copy_number(repo: &str, name: &str) -> Option<u32> {
    name.strip_prefix(repo)?.strip_prefix("-t")?.parse().ok()
}

/// The pid of a run copy named `<repo>-<kind>-<pid>`.
fn run_pid(repo: &str, name: &str) -> Option<i32> {
    let rest = name.strip_prefix(repo)?.strip_prefix('-')?;
    RUN_KINDS.iter().find_map(|kind| {
        rest.strip_prefix(kind)?
            .strip_prefix('-')?
            .parse()
            .ok()
            .filter(|pid| *pid > 0)
    })
}

/// `kill(pid, 0)`: a process another user owns (`EPERM`) is alive too.
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    (unsafe { libc::kill(pid, 0) } == 0)
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The project's leftovers: what each ended task left (sessions, processes, copy, branch), the
/// processes of an open task whose copy is gone, host sessions whose program exited in the
/// project's folders (outside an open task's copy), `<repo>-t<n>` copies and `wsx/t<n>`
/// branches of no task in the store, and run copies whose run is gone. Read only: the census
/// and the pass ask the same question. ref: docs/tasks.md "Close"
pub fn leftovers(project_id: &str, main: &Path, world: &World) -> Vec<Leftover> {
    let Some(repo) = main
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return Vec::new();
    };
    // ^ What exists on disk is read before the store: a task's folder is made before its copy and
    // branch, so each copy or branch read here has its task in the store read after it, and a
    // creation that is running is never taken for a copy of no task.
    let worktrees = crate::git::worktree::list_worktrees(main).unwrap_or_default();
    let branches = task_branches(main);
    let siblings: Vec<PathBuf> = main
        .parent()
        .and_then(|parent| std::fs::read_dir(parent).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .chain(worktrees.iter().map(|entry| entry.path.clone()))
        .collect();
    let tasks = crate::task::view::project_tasks(project_id).unwrap_or_default();
    let mut found = Vec::new();
    let mut add = |kind, owner, what: String, session| {
        found.push(Leftover {
            kind,
            owner,
            what,
            session,
        })
    };
    let open: Vec<&Path> = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .filter(|record| record.state.is_open())
        .map(|record| record.working_copy.as_path())
        .collect();
    let mut known = std::collections::BTreeSet::new();
    let mut counted = Vec::new();
    for (dir, record) in &tasks {
        known.insert(dir.id);
        let Ok(record) = record else { continue };
        let copy = &record.working_copy;
        let roots = process::root_set(std::slice::from_ref(copy));
        if record.state.is_open() {
            if !copy.exists() {
                for one in process::owned(&world.processes, &roots, None) {
                    add(
                        Kind::Process,
                        Owner::Task(record.id),
                        process_words(&one),
                        None,
                    );
                }
            }
            continue;
        }
        if !task_ended(dir, record) || main.starts_with(copy) {
            continue;
        }
        let owner = Owner::Task(record.id);
        if let Some(snapshot) = &world.snapshot {
            for session in sessions_of(snapshot, copy) {
                counted.push(session.id);
                add(
                    Kind::Session,
                    owner.clone(),
                    format!("{} in {}", session.label, copy.display()),
                    Some(session.id),
                );
            }
        }
        for one in process::holding(&world.processes, &roots) {
            add(Kind::Process, owner.clone(), process_words(&one), None);
        }
        if std::fs::symlink_metadata(copy).is_ok()
            || worktrees.iter().any(|entry| same_folder(&entry.path, copy))
        {
            add(Kind::Copy, owner.clone(), copy.display().to_string(), None);
        }
        if branches.contains(&record.branch) {
            add(Kind::Branch, owner, record.branch.clone(), None);
        }
    }
    // ^ wsx's naming with no task in the store: a creation that ended between its copy and its
    // record, or a store that lost the task.
    let git_dir = crate::task::copy::git_common_dir(main).ok();
    let mut seen_paths: Vec<&PathBuf> = Vec::new();
    for path in &siblings {
        if seen_paths.iter().any(|seen| same_folder(seen, path)) {
            continue;
        }
        seen_paths.push(path);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // ^ A run copy is a detached worktree of this repository, registered or one git forgot
        // (its `.git` file still names the repository's git folder). One on a branch is
        // someone's work, and a folder of that name that is no worktree of it is not wsx's.
        let registered = worktrees
            .iter()
            .find(|entry| same_folder(&entry.path, path));
        let run_copy = match registered {
            Some(entry) => entry.branch == "HEAD",
            None => std::fs::read_to_string(path.join(".git")).is_ok_and(|text| {
                git_dir.as_ref().is_some_and(|dir| {
                    text.trim()
                        .starts_with(&format!("gitdir: {}/", dir.display()))
                })
            }),
        };
        if let Some(id) = copy_number(&repo, &name).filter(|id| !known.contains(id)) {
            add(
                Kind::Copy,
                Owner::Nobody(id),
                path.display().to_string(),
                None,
            );
        } else if let Some(pid) = run_pid(&repo, &name).filter(|pid| run_copy && !alive(*pid)) {
            add(
                Kind::RunCopy,
                Owner::Run(pid),
                path.display().to_string(),
                None,
            );
        }
    }
    for branch in &branches {
        if let Some(id) = branch
            .strip_prefix("wsx/t")
            .and_then(|id| id.parse::<u32>().ok())
            .filter(|id| !known.contains(id))
        {
            add(Kind::Branch, Owner::Nobody(id), branch.clone(), None);
        }
    }
    if let Some(snapshot) = &world.snapshot {
        for session in exited_hosts(snapshot, main, &open) {
            if counted.contains(&session.id) {
                continue;
            }
            let folder = snapshot
                .worktrees
                .iter()
                .find(|worktree| worktree.id == session.worktree_id)
                .map(|worktree| worktree.path.display().to_string())
                .unwrap_or_default();
            add(
                Kind::Session,
                Owner::Host,
                format!("{} in {folder}", session.label),
                Some(session.id),
            );
        }
    }
    found
}

fn process_words(one: &Stopped) -> String {
    format!("pid {} {}", one.pid, one.path.display())
}

/// The branches `wsx/t<n>` of the repository.
fn task_branches(main: &Path) -> Vec<String> {
    output_with_timeout(
        git_cmd(main).args([
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/wsx/",
        ]),
        READ_TIMEOUT,
    )
    .ok()
    .filter(|output| output.status.success())
    .map(|output| {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|branch| branch.starts_with("wsx/t"))
            .map(String::from)
            .collect()
    })
    .unwrap_or_default()
}

/// The sessions of the project at `main` (its worktrees as wsxd knows them) that a wsx host
/// ran (`task-` labels) and whose every pane exited, outside the open task copies `open`: the
/// host left, and nothing restarts that session (a new start closes it first).
fn exited_hosts<'a>(
    snapshot: &'a Snapshot,
    main: &'a Path,
    open: &'a [&'a Path],
) -> impl Iterator<Item = &'a crate::runtime::Session> {
    let projects: Vec<_> = snapshot
        .projects
        .iter()
        .filter(|project| same_folder(&project.path, main))
        .map(|project| project.id)
        .collect();
    snapshot.sessions.iter().filter(move |session| {
        let Some(worktree) = snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == session.worktree_id)
        else {
            return false;
        };
        let panes: Vec<_> = snapshot
            .panes
            .iter()
            .filter(|pane| pane.session_id == session.id)
            .collect();
        session.label.starts_with("task-")
            && projects.contains(&worktree.project_id)
            && !open.iter().any(|copy| same_folder(copy, &worktree.path))
            && !panes.is_empty()
            && panes.iter().all(|pane| pane.exited)
    })
}

/// The census: every project's leftovers, read only, with the project's name. Target: none
/// after one pass. ref: docs/tasks.md "Close"
pub fn census(projects: &[(String, PathBuf)]) -> Vec<(String, Leftover)> {
    // ^ Read only: a census never starts wsxd.
    let world = World::read(&Client::new(crate::runtime::default_socket_path()));
    projects
        .iter()
        .flat_map(|(name, main)| {
            let project_id = crate::task::store::project_id(name, main);
            leftovers(&project_id, main, &world)
                .into_iter()
                .map(move |leftover| (name.clone(), leftover))
        })
        .collect()
}

/// The one cleanup pass of the project: end what ended tasks left (`end_task`), close host
/// sessions whose program exited, end copies and branches with wsx's naming and no task when
/// they hold no work (flag them otherwise), remove run copies whose run is gone; then the stale
/// rules for the owner's own worktrees (`tasks.prune.*`) and the scratch folders. A step that
/// fails is told as a flag and runs again on the next pass. ref: docs/tasks.md "Close"
pub fn pass(
    client: &Client,
    project_id: &str,
    main: &Path,
    settings: &crate::model::workspace::TaskConfig,
    tell: &mut dyn FnMut(Note),
) -> Result<()> {
    let found = leftovers(project_id, main, &World::read(client));
    end_leftovers(client, project_id, main, &found, tell);
    let records: Vec<TaskRecord> = crate::task::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, record)| record.ok())
        .collect();
    let copies: Vec<PathBuf> = records
        .iter()
        .map(|record| record.working_copy.clone())
        .collect();
    let open: Vec<PathBuf> = records
        .iter()
        .filter(|record| record.state.is_open())
        .map(|record| record.working_copy.clone())
        .collect();
    let rules = rules(settings);
    let swept = match rules.off() {
        true => Ok(()),
        false => sweep(client, main, &copies, &rules, tell),
    };
    sweep_scratch(main, &open, settings.prune_scratch_secs * 1000, tell);
    if settings.prune_dropped_secs > 0 {
        if let Err(error) =
            crate::task::copy::expire_dropped(main, settings.prune_dropped_secs * 1000)
        {
            tell(Note {
                path: main.to_path_buf(),
                text: format!("cannot remove the old refs of discards: {error:#}"),
                flag: true,
            });
        }
    }
    swept
}

fn end_leftovers(
    client: &Client,
    project_id: &str,
    main: &Path,
    found: &[Leftover],
    tell: &mut dyn FnMut(Note),
) {
    let tasks: std::collections::BTreeSet<u32> = found
        .iter()
        .filter_map(|leftover| match leftover.owner {
            Owner::Task(id) => Some(id),
            _ => None,
        })
        .collect();
    for id in tasks {
        let Ok((dir, record)) = TaskDir::open(project_id, id)
            .and_then(|dir| dir.read_record().map(|record| (dir, record)))
        else {
            continue;
        };
        let copy = record.working_copy.clone();
        let note = |text, flag| Note {
            path: copy.clone(),
            text,
            flag,
        };
        // ^ An open task whose copy is gone: only what runs from that folder, never its agent.
        if record.state.is_open() {
            if let Err(error) = stop_outlived(&dir, &copy, "sweep") {
                tell(note(
                    format!(
                        "cannot stop the processes that outlived task #{id} in {}: {error:#}",
                        copy.display()
                    ),
                    true,
                ));
            }
            continue;
        }
        // ^ A close that runs holds the lock: what it ends is its own.
        let Ok(Some(held)) = dir.lock_end(false) else {
            continue;
        };
        match end_task(client, &dir, &record, "sweep", &held) {
            Ok(ended) => {
                if let Some(words) = ended_words(&ended, &record) {
                    tell(note(format!("ended what task #{id} left: {words}"), false));
                }
            }
            Err(failed) => tell(note(
                format!("could not end what task #{id} left, at its {failed}; the next pass tries again"),
                true,
            )),
        }
    }
    for leftover in found {
        match (&leftover.kind, &leftover.owner, leftover.session) {
            // ^ Housekeeping no one acts on: only a failure is told.
            (Kind::Session, Owner::Host, Some(session)) => {
                if let Err(error) = close_session(client, session) {
                    tell(Note {
                        path: PathBuf::from(&leftover.what),
                        text: format!(
                            "cannot close the exited host session {}: {error:#}",
                            leftover.what
                        ),
                        flag: true,
                    });
                }
            }
            (Kind::RunCopy, Owner::Run(pid), _) => {
                let path = PathBuf::from(&leftover.what);
                ops::cargo_clean(&path);
                tell(match crate::task::copy::remove_run(main, &path, true) {
                    Ok(kept) => Note {
                        text: format!(
                            "removed {} (run {pid} that made it is gone){}",
                            path.display(),
                            kept.map_or_else(String::new, |kept| format!(
                                "; its {SCRATCH_DIR} is kept at {}",
                                kept.display()
                            ))
                        ),
                        path,
                        flag: false,
                    },
                    Err(error) => Note {
                        text: format!("could not remove {}: {error:#}", path.display()),
                        path,
                        flag: true,
                    },
                });
            }
            _ => {}
        }
    }
    let nobody: std::collections::BTreeSet<u32> = found
        .iter()
        .filter_map(|leftover| match leftover.owner {
            Owner::Nobody(id) => Some(id),
            _ => None,
        })
        .collect();
    for id in nobody {
        let of = |kind| {
            found
                .iter()
                .find(|leftover| leftover.kind == kind && leftover.owner == Owner::Nobody(id))
                .map(|leftover| leftover.what.clone())
        };
        let (copy, branch) = (of(Kind::Copy).map(PathBuf::from), of(Kind::Branch));
        tell(end_nobodys(main, id, copy, branch));
    }
}

/// End a `<repo>-t<n>` copy and `wsx/t<n>` branch of no task when they hold no work: nothing
/// uncommitted and no commit off the default branch or a remote. A copy git does not know
/// cannot be judged, so it stays with the rest and is flagged.
fn end_nobodys(main: &Path, id: u32, copy: Option<PathBuf>, branch: Option<String>) -> Note {
    let named = copy
        .as_ref()
        .map(|copy| copy.display().to_string())
        .into_iter()
        .chain(branch.clone())
        .collect::<Vec<_>>()
        .join(" and ");
    let path = copy
        .clone()
        .unwrap_or_else(|| main.join(format!("wsx/t{id}")));
    let known = copy.as_ref().is_none_or(|copy| {
        crate::git::worktree::list_worktrees(main)
            .unwrap_or_default()
            .iter()
            .any(|entry| same_folder(&entry.path, copy))
    });
    let judged = match (&copy, &branch) {
        _ if !known => None,
        (Some(copy), Some(branch)) => loss(main, copy, branch),
        (Some(copy), None) => loss(main, copy, "HEAD"),
        // ^ The copy's own place, which does not exist: nothing uncommitted, the branch judged.
        (None, Some(branch)) => crate::task::copy::working_copy_path_named(main, &format!("t{id}"))
            .ok()
            .and_then(|place| loss(main, &place, branch)),
        (None, None) => Some(Loss::default()),
    };
    let flag = |why: String| {
        Note {
        path: path.clone(),
        text: format!(
            "{named} has wsx's naming but no task #{id}, and is kept: {why}. Delete it in the web Sessions tab or the TUI if it is not needed"
        ),
        flag: true,
    }
    };
    match judged {
        Some(loss) if loss.is_empty() => {}
        Some(loss) => return flag(format!("it has {}", loss.words())),
        None => return flag("git cannot tell what it holds".into()),
    }
    if let Some(copy) = &copy {
        let roots = process::root_set(std::slice::from_ref(copy));
        let holding = process::holding(&process::scan(), &roots);
        if !holding.is_empty() {
            return flag(format!(
                "processes run in it: {}",
                process::stopped_words(&holding)
            ));
        }
    }
    let removed = copy
        .as_ref()
        .map_or(Ok(()), |copy| {
            ops::cargo_clean(copy);
            crate::task::copy::remove_folder(main, copy)
        })
        .and_then(|()| {
            branch.as_deref().map_or(Ok(()), |branch| {
                crate::task::copy::delete_branch(main, branch)
            })
        });
    match removed {
        Ok(()) => Note {
            path,
            text: format!("removed {named}: wsx's naming, no task #{id}, no work in it"),
            flag: false,
        },
        Err(error) => flag(format!("removing it failed: {error:#}")),
    }
}

/// `removed <copy>, branch <b>, closed N session(s)`; none when it removed nothing (a stop alone
/// is told from its record).
pub fn ended_words(ended: &Ended, record: &TaskRecord) -> Option<String> {
    let mut words = Vec::new();
    if ended.folder {
        words.push(format!("removed {}", record.working_copy.display()));
    }
    if ended.branch {
        words.push(format!("deleted branch {}", record.branch));
    }
    if !ended.sessions.is_empty() {
        words.push(format!(
            "closed {} session{}",
            ended.sessions.len(),
            plural(ended.sessions.len())
        ));
    }
    (!words.is_empty()).then(|| words.join(", "))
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
/// task copies `copies`: close idle sessions, remove a clean merged or pushed worktree, flag
/// the rest. Nothing is forced, and nothing is done without wsxd.
fn sweep(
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

/// Remove each entry of the `.work` folder of the main checkout, its worktrees and the open
/// task copies `copies` that nothing changed for `keep_ms` (its newest file, folder or link)
/// and under which no process runs. A hidden entry stays. 0 is off. One note per entry.
/// ref: docs/tasks.md "Stale worktrees"
fn sweep_scratch(main: &Path, copies: &[PathBuf], keep_ms: u64, tell: &mut dyn FnMut(Note)) {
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
                Ok(kind) if kind.is_dir() => crate::fs_util::remove_tree(&path),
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
    let at = crate::fs_util::unix_ms(meta.modified().ok()?)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsx_naming_names_a_task_copy_and_a_run_copy_of_this_repo_only() {
        assert_eq!(copy_number("wsx", "wsx-t581"), Some(581));
        assert_eq!(copy_number("wsx", "wsx-web-t5"), None);
        assert_eq!(copy_number("wsx", "wsxd-t5"), None);
        assert_eq!(copy_number("wsx", "wsx-t5x"), None);
        assert_eq!(copy_number("wsx", "wsx-deploy-12"), None);
        assert_eq!(run_pid("wsx", "wsx-deploy-12"), Some(12));
        assert_eq!(run_pid("wsx", "wsx-release-7"), Some(7));
        assert_eq!(run_pid("wsx", "wsx-commit-9"), Some(9));
        assert_eq!(run_pid("wsx", "wsx-deploy-0"), None);
        assert_eq!(run_pid("wsx", "wsx-t12"), None);
        assert_eq!(run_pid("wsx", "dgv3-deploy-12"), None);
    }

    #[test]
    fn a_mark_is_its_task_s_and_its_runs_never_a_longer_number_s() {
        let owner = task_owner("wsx-8cbe3f08", 58);
        assert!(process::owned_by(&owner, &owner));
        assert!(process::owned_by(&format!("{owner}:check:1-2"), &owner));
        assert!(!process::owned_by(&task_owner("wsx-8cbe3f08", 581), &owner));
        assert!(!process::owned_by(&task_owner("dgv3-d57a96cc", 58), &owner));
        let run = format!("{owner}:check:1-2");
        assert!(!process::owned_by(&format!("{owner}:check:1-21"), &run));
        assert!(!process::owned_by(&owner, &run));
    }
}
