//! Landing a workstream proposal on main. The workstream branch is rebased onto the current
//! default branch when needed, then fast-forwarded through the main checkout's own checkout
//! guards; a conflict or dirty worktree leaves the proposal untouched and ready.

use super::coordinator::{LandOutcome, LandTarget};
use super::{ProposalState, Store};
use crate::project_ops;
use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

fn git(worktree: &Path, args: &[&str]) -> Result<std::process::Output> {
    Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(args)
        .env("GIT_EDITOR", "true")
        .output()
        .with_context(|| format!("cannot run git {}", args.join(" ")))
}

fn rebase_onto(worktree: &Path, tip: &str) -> Result<()> {
    let output = git(worktree, &["rebase", "--quiet", tip])?;
    if output.status.success() {
        return Ok(());
    }
    let _ = git(worktree, &["rebase", "--abort"]);
    let conflicts = git(worktree, &["diff", "--name-only", "--diff-filter=U"])
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr.trim();
    if conflicts.is_empty() {
        bail!(
            "could not rebase the workstream branch onto {}: {}",
            project_ops::short_commit(tip),
            detail
        );
    }
    bail!(
        "cannot land yet: the workstream branch conflicts with main in {} when rebased onto {}; resolve it in the workstream and try again",
        conflicts.replace('\n', ", "),
        project_ops::short_commit(tip)
    )
}

/// Land `proposal_id` on main or record its open PR URL. Main landing performs the git operation
/// before marking the proposal landed, so a conflict or refusal never reports success.
pub fn land(
    store: &Store,
    project_id: &str,
    project_path: &Path,
    proposal_id: u64,
    target: LandTarget,
    pr_url: Option<String>,
    now_ms: u64,
) -> Result<LandOutcome> {
    let state = store
        .load(project_id)?
        .context("no workstream state for this project")?;
    let proposal = state
        .proposal(proposal_id)
        .context(format!("unknown proposal {proposal_id}"))?;
    let mut landed_commit = None;
    if target == LandTarget::Main {
        if proposal.state != ProposalState::Ready {
            bail!(
                "proposal {proposal_id} is {:?}, not ready to land",
                proposal.state
            );
        }
        let workstream = state
            .workstream(proposal.workstream)
            .context(format!("proposal {proposal_id} has no workstream"))?;
        let worktree = workstream.worktree.clone().context(format!(
            "proposal {proposal_id}'s workstream has no worktree"
        ))?;
        if !worktree.is_dir() {
            bail!(
                "proposal {proposal_id}'s worktree {} is missing",
                worktree.display()
            );
        }
        let uncommitted = project_ops::uncommitted(&worktree)?;
        if !uncommitted.is_empty() {
            let listed: Vec<String> = uncommitted.iter().take(10).cloned().collect();
            bail!(
                "cannot land proposal {proposal_id}: its worktree has uncommitted changes in {}; commit or clean them first",
                listed.join(", ")
            );
        }
        let default_ref = project_ops::default_ref(project_path);
        let main_tip = project_ops::resolve_commit(project_path, &default_ref)?;
        let head = project_ops::resolve_commit(&worktree, "HEAD")?;
        if project_ops::is_ancestor(project_path, &head, &main_tip)? {
            bail!("proposal {proposal_id} has no commits that main does not already have");
        }
        let head = if project_ops::is_ancestor(&worktree, &main_tip, &head)? {
            head
        } else {
            rebase_onto(&worktree, &main_tip)?;
            project_ops::resolve_commit(&worktree, "HEAD")?
        };
        let branch = default_ref.strip_prefix("refs/heads/").unwrap_or("main");
        project_ops::move_branch(project_path, branch, &main_tip, &head, false).map_err(
            |error| {
                anyhow::anyhow!("cannot fast-forward {branch} to proposal {proposal_id}: {error:#}")
            },
        )?;
        landed_commit = Some(head);
    }
    let _lock = store.lock(project_id)?;
    let mut state = store
        .load(project_id)?
        .context("workstream state disappeared")?;
    let mut outcome = state.land_proposal(proposal_id, target, pr_url, now_ms)?;
    if target == LandTarget::Main {
        if let Some(commit) = landed_commit {
            if let Some(proposal) = state.proposal_mut(proposal_id) {
                proposal.landed_commit = Some(commit.clone());
            }
            let workstream_id = outcome.proposal.workstream;
            if let Some(workstream) = state.workstream_mut(workstream_id) {
                workstream.base = Some(commit.clone());
                workstream.updated_ms = now_ms;
            }
            outcome.proposal.landed_commit = Some(commit);
        }
    }
    store.save(&mut state, now_ms)?;
    Ok(outcome)
}

/// Whether a worktree has nothing left to protect: no undone batch, no open item and no open
/// proposal depends on it. A failed proposal keeps its worktree for inspection and retry by
/// re-queue; only landed/closed (or never-started parked) workstreams are candidates.
pub fn worktree_cleanup_candidate(
    state: &super::ProjectState,
    workstream: &super::Workstream,
) -> bool {
    if workstream.worktree.is_none() || workstream.batches.iter().any(|b| !b.done) {
        return false;
    }
    let proposals: Vec<&super::Proposal> = state
        .proposals
        .iter()
        .filter(|p| p.workstream == workstream.id)
        .collect();
    if proposals.iter().any(|p| {
        matches!(
            p.state,
            ProposalState::Ready | ProposalState::PendingReview | ProposalState::PrOpen
        )
    }) {
        return false;
    }
    if proposals.is_empty()
        && !(workstream.batches.is_empty() && workstream.state == super::WorkstreamState::Parked)
    {
        return false;
    }
    if proposals.iter().any(|p| p.state == ProposalState::Failed) {
        return false;
    }
    !state.items.iter().any(|item| {
        !matches!(item.placement, super::ItemPlacement::Done)
            && (item.target == Some(workstream.id)
                || matches!(item.placement, super::ItemPlacement::Queued { workstream: w } if w == workstream.id)
                || matches!(item.placement, super::ItemPlacement::InBatch { workstream: w, .. } if w == workstream.id))
    })
}

/// Remove a candidate workstream's worktree when it is clean (never forced), delete its branch
/// when merged into its base, and clear both fields so the next dispatch recreates them.
/// Returns a note for the log. A dirty or missing-presence worktree is left untouched.
/// ref: docs/design/unified-workstreams.md "Lifecycle"
pub fn cleanup_worktree(
    store: &Store,
    project_id: &str,
    project_path: &Path,
    workstream_id: u64,
    now_ms: u64,
) -> Result<Option<String>> {
    let state = match store.load(project_id)? {
        Some(state) => state,
        None => return Ok(None),
    };
    let Some(ws) = state.workstream(workstream_id).cloned() else {
        return Ok(None);
    };
    if !worktree_cleanup_candidate(&state, &ws) {
        return Ok(None);
    }
    let path = ws.worktree.clone().expect("candidate has a worktree");
    let _ = git(project_path, &["worktree", "prune"]);
    if path.is_dir() {
        let status = git(&path, &["status", "--porcelain"])?;
        if !status.status.success() || !String::from_utf8_lossy(&status.stdout).trim().is_empty() {
            return Ok(None);
        }
        let removed = git(
            project_path,
            &["worktree", "remove", &path.to_string_lossy()],
        )?;
        if !removed.status.success() {
            return Ok(None);
        }
    }
    let mut note = format!("removed worktree {}", path.display());
    let mut branch_note = String::new();
    if let (Some(branch), Some(base)) = (&ws.branch, &ws.base) {
        let merged = git(project_path, &["merge-base", "--is-ancestor", branch, base])
            .map(|o| o.status.success())
            .unwrap_or(false);
        if merged {
            let _ = git(project_path, &["branch", "-d", branch]);
            branch_note = format!(" and deleted merged branch {branch}");
        }
    }
    // ^ git ran without the lock; the cleared fields go into the state as it is now.
    let deleted = !branch_note.is_empty();
    store.update(project_id, now_ms, |state| {
        if let Some(ws) = state.workstream_mut(workstream_id) {
            ws.worktree = None;
            if deleted {
                ws.branch = None;
            }
            ws.updated_ms = now_ms;
        }
        Ok(())
    })?;
    note.push_str(&branch_note);
    Ok(Some(note))
}

/// Remove the build-output folders (`tasks.profiles[].output`) a parked workstream's worktree
/// holds, keeping its sources and commits. Bounded disk for copies that may run again.
pub fn trim_build_outputs(
    worktree: &Path,
    profiles: &std::collections::BTreeMap<String, crate::profile::Profile>,
) {
    for out in crate::profile::outputs(worktree, profiles) {
        let dir = worktree.join(&out);
        if dir.is_dir() && !dir.is_symlink() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Sweep every candidate worktree in the project, and trim build outputs of parked ones that
/// stay. Returns one note per removal.
pub fn cleanup_all(
    store: &Store,
    project_id: &str,
    project_path: &Path,
    profiles: &std::collections::BTreeMap<String, crate::profile::Profile>,
    now_ms: u64,
) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let ids: Vec<u64> = store
        .load(project_id)?
        .map(|state| {
            state
                .workstreams
                .iter()
                .filter(|ws| ws.worktree.is_some())
                .map(|ws| ws.id)
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        if let Some(note) = cleanup_worktree(store, project_id, project_path, id, now_ms)? {
            notes.push(note);
            continue;
        }
        if let Some(state) = store.load(project_id)? {
            if let Some(ws) = state.workstream(id) {
                if ws.state == super::WorkstreamState::Parked {
                    if let Some(path) = &ws.worktree {
                        trim_build_outputs(path, profiles);
                    }
                }
            }
        }
    }
    Ok(notes)
}

/// What follows a landed proposal, for every caller that lands one: its clean worktree goes, its
/// knowledge is applied, and a landing on main with `tasks.deploy.auto` deploys (docs/tasks.md
/// "Deploy and release"). The land stands whatever fails here; each failure is a note.
pub struct AfterLand {
    pub notes: Vec<String>,
    pub knowledge: super::knowledge::KnowledgeApply,
}

pub fn after_landed(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    proposal: &super::Proposal,
    now_ms: u64,
) -> AfterLand {
    let mut after = AfterLand {
        notes: Vec::new(),
        knowledge: Default::default(),
    };
    if proposal.state != ProposalState::Landed {
        return after;
    }
    match cleanup_worktree(store, project_id, project_path, proposal.workstream, now_ms) {
        Ok(note) => after.notes.extend(note),
        Err(error) => after.notes.push(format!("worktree cleanup: {error:#}")),
    }
    match super::knowledge::apply_landed(project_id, project_name, project_path, proposal) {
        Ok(report) => {
            let failed = report.failed.iter();
            after
                .notes
                .extend(failed.map(|failure| format!("workstream knowledge: {failure}")));
            after.knowledge = report;
        }
        Err(error) => after.notes.push(format!("workstream knowledge: {error:#}")),
    }
    if proposal.landed_commit.is_some() {
        match start_deploy(project_id, project_name, project_path) {
            Ok(note) => after.notes.extend(note),
            Err(error) => after
                .notes
                .push(format!("deploy after the land: {error:#}")),
        }
    }
    after
}

/// With `tasks.deploy.auto` and a deploy command, `wsx project deploy --if-new` of the default
/// tip, after `tasks.deploy.quietMinutes`. `sh` puts it in the background and exits, so it
/// belongs to no caller's process tree: a deploy of wsx restarts the web server that landed it,
/// and the process manager ends that server's tree.
fn start_deploy(
    project_id: &str,
    project_name: &str,
    project_path: &Path,
) -> Result<Option<String>> {
    use std::ffi::{OsStr, OsString};
    let settings = crate::config::project::load_task_config(project_path)
        .map_err(|error| anyhow::anyhow!(error))?;
    if !settings.deploy_auto || settings.deploy_command.is_none() {
        return Ok(None);
    }
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    drop(project_ops::follow_up_log(project_id)?);
    // ^ Opened once for its bound: it is emptied past its size.
    let log = project_ops::follow_up_log_path(project_id)?;
    let quiet = settings.deploy_quiet_secs.to_string();
    let script = r#"log=$1; shift; cd / && "$@" >>"$log" 2>&1 </dev/null &"#;
    let mut args: Vec<OsString> = vec!["-c".into(), script.into(), "sh".into(), log.clone().into()];
    args.push(exe.into());
    args.extend(
        [
            "project",
            "deploy",
            "-p",
            project_name,
            "--if-new",
            "--quiet",
            &quiet,
        ]
        .map(OsString::from),
    );
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let env_remove = [crate::workspace::ACTOR_ENV, crate::process::OWNER_ENV];
    crate::process::spawn_detached(Path::new("/bin/sh"), &args, &env_remove, false)
        .and_then(|mut sh| sh.wait())
        .context("cannot start the deploy")?;
    Ok(Some(format!(
        "the deploy of the landed commit started; its output goes to {}",
        log.display()
    )))
}
