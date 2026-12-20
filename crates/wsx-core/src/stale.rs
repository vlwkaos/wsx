//! What a worktree delete loses, and which workstream worktrees and sessions an ordinary
//! worktree delete must leave alone. The legacy task cleanup pass and stale-sweep records were
//! retired with the task store; only the owner-facing safety questions remain.

use crate::git::{git_cmd, output_with_timeout};
use crate::project_ops::{default_ref, READ_TIMEOUT};
use crate::runtime::Snapshot;
use std::path::{Path, PathBuf};

/// The most dirty paths a loss names.
const NAMED_PATHS: usize = 5;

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
/// git failed or did not answer), so another caller can keep its own timeout notes.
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

/// A task's agent session, by its label or its provider (`session_news::is_task_session`).
fn is_task_session(snapshot: &Snapshot, session: &crate::runtime::Session) -> bool {
    let provider = snapshot
        .panes
        .iter()
        .filter(|pane| pane.session_id == session.id)
        .find_map(|pane| pane.agent.as_ref())
        .map(|agent| agent.provider.as_str());
    crate::session_news::is_task_session(&session.label, provider)
}

/// Whether the worktree holds a task's session: the task, not the owner, owns it.
pub fn holds_task_session(snapshot: &Snapshot, worktree: crate::runtime::WorktreeId) -> bool {
    snapshot
        .sessions
        .iter()
        .filter(|session| session.worktree_id == worktree)
        .any(|session| is_task_session(snapshot, session))
}

/// The working copies of the project's open workstreams.
pub fn open_copies(project_id: &str) -> Vec<PathBuf> {
    let Ok(Some(state)) = crate::workspace::load_workstream(project_id) else {
        return Vec::new();
    };
    state
        .workstreams
        .into_iter()
        .filter(|workstream| {
            workstream.state != crate::workstream::WorkstreamState::Parked
                || workstream.batches.iter().any(|batch| !batch.done)
        })
        .filter_map(|workstream| workstream.worktree)
        .collect()
}

/// The mark of workstream `id`'s processes (`process::OWNER_ENV`).
pub fn task_owner(project_id: &str, id: u32) -> String {
    format!("task:{project_id}:{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_its_task_s_and_its_runs_never_a_longer_number_s() {
        let owner = task_owner("wsx-8cbe3f08", 58);
        assert!(crate::process::owned_by(&owner, &owner));
        assert!(crate::process::owned_by(
            &format!("{owner}:check:1-2"),
            &owner
        ));
        assert!(!crate::process::owned_by(
            &task_owner("wsx-8cbe3f08", 581),
            &owner
        ));
        assert!(!crate::process::owned_by(
            &task_owner("dgv3-d57a96cc", 58),
            &owner
        ));
        let run = format!("{owner}:check:1-2");
        assert!(!crate::process::owned_by(
            &format!("{owner}:check:1-21"),
            &run
        ));
        assert!(!crate::process::owned_by(&owner, &run));
    }
}
