//! Minimal executable workstream host: dispatch/reuse one active workstream batch, run one
//! adapter turn in its worktree, and persist the resulting proposal through the unified store.
//! This replaces the old task host entry point for the unified flow.

use super::agent::{self, Agent, AgentLine, Launch};
use super::boundary::Boundary;
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::Duration;
use wsx_core::policy::Role;
use wsx_core::workstream::coordinator::{BatchResult, DispatchOutcome};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{Handoff, ProjectState, Store, Workstream};

fn git_output(worktree: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn detect_base(project_path: &Path) -> String {
    if git_output(project_path, &["rev-parse", "--verify", "refs/heads/main"]).is_some() {
        return "main".into();
    }
    git_output(project_path, &["branch", "--show-current"])
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| "main".into())
}

fn ensure_worktree(
    project_path: &Path,
    state: &mut ProjectState,
    workstream_id: u64,
    now_ms: u64,
) -> Result<(PathBuf, String, String)> {
    let (existing, branch, base) = {
        let ws = state
            .workstream(workstream_id)
            .ok_or_else(|| anyhow::anyhow!("unknown workstream {workstream_id}"))?;
        (
            ws.worktree.clone(),
            ws.branch.clone(),
            ws.base.clone().unwrap_or_else(|| detect_base(project_path)),
        )
    };
    let repo_name = project_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("project");
    let parent = project_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no parent", project_path.display()))?;
    let (path, branch, attach) = match existing {
        Some(path) => {
            let branch = branch.unwrap_or_else(|| format!("wsx/ws-{workstream_id}"));
            if path.is_dir() {
                return Ok((path, branch, base));
            }
            (path, branch, true)
        }
        None => (
            parent.join(format!("{repo_name}-ws-{workstream_id}")),
            branch.unwrap_or_else(|| format!("wsx/ws-{workstream_id}")),
            false,
        ),
    };
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(project_path)
        .args(["worktree", "add"]);
    if !attach {
        command.arg("-b");
    }
    command.arg(path.to_str().context("worktree path is not UTF-8")?);
    if attach {
        command.arg(&branch);
    } else {
        command.arg(&branch).arg(&base);
    }
    let output = command.output().context("cannot run git worktree add")?;
    if !output.status.success() {
        bail!(
            "cannot {} worktree {}: {}",
            if attach { "attach" } else { "create" },
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    if let Some(ws) = state.workstream_mut(workstream_id) {
        ws.worktree = Some(path.clone());
        ws.branch = Some(branch.clone());
        ws.base = Some(base.clone());
        ws.updated_ms = now_ms;
    }
    Ok((path, branch, base))
}

/// The workflow guidance a worker turn follows: the shared lean loop, plus the owner's configured
/// `tasks.workflow.steps` (the project's own or the owner's). The old multi-turn task host ran
/// each step separately; a workstream batch runs as one turn and follows the same order.
fn workflow_guide(project_path: &Path) -> String {
    let steps = wsx_core::config::workflow::workflow_steps(Some(project_path))
        .map(|(_, steps)| steps)
        .unwrap_or_default();
    let mut out = String::from(
        "Follow this workflow before finishing, without spending tokens on unnecessary work:\n\
         1. Context: read the repository guidance and only the code and knowledge this batch needs; use the project's recall/seek skills when they fit.\n\
         2. Plan: briefly name what changes and which readers, writers and stored formats are affected.\n\
         3. Build: make the smallest complete change in the repository's existing style.\n\
         4. Check: run focused checks that prove the changed behavior; do not run the whole suite when a smaller check is enough.\n\
         5. Review: inspect your diff for removed behavior, stale callers and unneeded code.\n\
         6. Knowledge: update durable project knowledge when the change establishes or corrects a rule, using the project's memo/knowledge workflow when available.\n",
    );
    if !steps.is_empty() {
        out.push_str("The owner's project workflow steps, in order:\n");
        for step in steps.iter().take(12) {
            let prompt: String = step.prompt.trim().chars().take(1200).collect();
            out.push_str(&format!("- {}: {prompt}\n", step.name));
        }
    }
    out.push_str(
        "Finish with a concise plain-text summary under the headings: What changed, Verification, Left open.\n",
    );
    out
}

fn instructions(ws: &Workstream, branch: &str, project_path: &Path) -> String {
    format!(
        "You are a workstream worker on branch {branch} working in this repository worktree. \
         Nobody reads your terminal, so work without asking questions. Make the changes needed \
         for every requirement in this batch, build and test what you change, and commit every \
         change with git before you finish. If you cannot continue, stop and explain what blocked \
         you in your final message. Project: {}. Workstream: {}.\n{}",
        ws.goal,
        ws.title,
        workflow_guide(project_path)
    )
}

/// Outcome of one adapter turn, shared by the worker host and the project Lead coordinator.
pub(crate) struct TurnOutcome {
    pub text: String,
    pub structured: Option<serde_json::Value>,
    pub session_id: Option<String>,
    pub context_tokens: u64,
    pub is_error: bool,
    pub ends_on_tool: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn adapter_turn(
    adapter: &str,
    model: &str,
    effort: &str,
    cwd: &Path,
    boundary: Boundary,
    session: Option<&str>,
    prompt: &str,
    schema: Option<serde_json::Value>,
    instructions: &str,
    json: bool,
) -> Result<TurnOutcome> {
    let mut launch = Launch::new(cwd, boundary, model, instructions.to_string());
    launch.effort = effort.to_string();
    launch.schema = schema;
    launch.path_prefix = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let (resume, session) = match session {
        Some(session) => (true, session.to_string()),
        None => (false, agent::new_session_id()?),
    };
    let (events, rx) = channel::<Option<AgentLine>>();
    let mut running = Agent::spawn(adapter, &launch, &session, resume, 0, events, |line| line)?;
    running.send(prompt)?;
    let mut session_id = resume.then(|| session.clone());
    let mut context_tokens = 0u64;
    let mut result = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(60 * 60);
    while result.is_none() {
        let remaining = deadline
            .checked_duration_since(std::time::Instant::now())
            .unwrap_or_default();
        if remaining.is_zero() {
            running.stop();
            bail!("the adapter turn timed out");
        }
        let line = match rx.recv_timeout(remaining) {
            Ok(line) => line,
            Err(error) => {
                running.stop();
                return Err(anyhow::anyhow!("the adapter did not end: {error}"));
            }
        };
        match line {
            Some(AgentLine::Init(id)) => session_id = Some(id),
            Some(AgentLine::Context(tokens)) => context_tokens = tokens,
            Some(AgentLine::Progress { text, .. }) => {
                if !json {
                    eprintln!("{text}");
                }
            }
            Some(AgentLine::Result(turn)) => result = Some(*turn),
            None => break,
        }
    }
    running.stop();
    let turn = result.context("the adapter ended without a result")?;
    let text = if turn.text.trim().is_empty() {
        turn.structured
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_default()
    } else {
        turn.text.trim().to_string()
    };
    Ok(TurnOutcome {
        text,
        structured: turn.structured,
        session_id,
        context_tokens: turn.usage.context_tokens.max(context_tokens),
        is_error: turn.is_error,
        ends_on_tool: turn.ends_on_tool,
    })
}

fn run_turn(
    ws: &Workstream,
    project_path: &Path,
    worktree: &Path,
    branch: &str,
    prompt: &str,
    json: bool,
) -> Result<(String, Option<String>, u64, bool, bool)> {
    let env: Vec<(String, std::ffi::OsString)> = Vec::new();
    let policy = agent::policy(Role::Worker, &ws.agent.adapter, &ws.agent.model, &env);
    let base = ws.base.clone().unwrap_or_else(|| detect_base(project_path));
    let boundary = Boundary::workstream(project_path, worktree, &base, policy)?
        .adapter(&ws.agent.adapter, None)
        .reach(&ws.agent.adapter, &ws.agent.model, &env)
        .skills(None);
    let outcome = adapter_turn(
        &ws.agent.adapter,
        &ws.agent.model,
        &ws.agent.effort,
        worktree,
        boundary,
        ws.context.session_id.as_deref(),
        prompt,
        None,
        &instructions(ws, branch, project_path),
        json,
    )?;
    let summary = if outcome.text.trim().is_empty() {
        outcome
            .structured
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_default()
    } else {
        outcome.text.trim().to_string()
    };
    let tokens = outcome.context_tokens.max(ws.context.tokens);
    Ok((
        summary,
        outcome
            .session_id
            .clone()
            .or_else(|| ws.context.session_id.clone()),
        tokens,
        outcome.is_error,
        outcome.ends_on_tool,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_batch(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    batch: Option<u64>,
    json: bool,
) -> Result<()> {
    let now = now_ms();
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
    let (workstream_id, batch_id, prompt) = if let Some(batch_id) = batch {
        let ws = state
            .workstreams
            .iter()
            .find(|ws| {
                ws.batches
                    .iter()
                    .any(|item| item.id == batch_id && !item.done)
            })
            .ok_or_else(|| anyhow::anyhow!("no running batch {batch_id}"))?;
        let found = ws
            .batches
            .iter()
            .find(|item| item.id == batch_id)
            .context("batch disappeared")?;
        (ws.id, batch_id, found.prompt.clone())
    } else {
        match state.dispatch_batch(now) {
            (
                DispatchOutcome::Started {
                    workstream,
                    batch,
                    prompt,
                    ..
                },
                _,
            ) => {
                store.save(&mut state, now)?;
                (workstream, batch, prompt)
            }
            (outcome, _) => {
                if json {
                    crate::runtime_util::print_json(
                        &json!({"started": false, "outcome": format!("{outcome:?}")}),
                    )?;
                } else {
                    println!("{outcome:?}");
                }
                return Ok(());
            }
        }
    };
    let (worktree, branch, base) = ensure_worktree(project_path, &mut state, workstream_id, now)?;
    store.save(&mut state, now)?;
    let ws = state
        .workstream(workstream_id)
        .cloned()
        .context("workstream disappeared")?;
    let (summary, session_id, context_tokens, is_error, ends_on_tool) =
        run_turn(&ws, project_path, &worktree, &branch, &prompt, json)?;
    let files = git_output(
        &worktree,
        &["diff", "--name-only", &format!("{base}..HEAD")],
    )
    .map(|text| {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let commits = git_output(
        &worktree,
        &["rev-list", "--count", &format!("{base}..HEAD")],
    )
    .and_then(|text| text.parse::<u32>().ok())
    .unwrap_or(0);
    let failed = if is_error {
        Some(format!("worker ended with an error: {summary}"))
    } else if ends_on_tool {
        Some("worker ended on a tool call without a final summary".into())
    } else {
        None
    };
    let completion = state.complete_batch(
        batch_id,
        BatchResult {
            title: None,
            summary: summary.clone(),
            checks: vec![],
            evidence: vec![],
            files: files.clone(),
            commits,
            handoff: Some(Handoff {
                goal: ws.goal.clone(),
                files: files.clone(),
                ..Handoff::default()
            }),
            knowledge: vec![],
            context_tokens,
            session_id,
            failed,
        },
        now_ms(),
    )?;
    store.save(&mut state, now_ms())?;
    if json {
        crate::runtime_util::print_json(&json!({
            "workstream": workstream_id,
            "batch": batch_id,
            "proposal": completion.proposal,
            "state": completion.state,
            "summary": summary,
            "worktree": worktree,
            "branch": branch,
            "commits": commits,
        }))?;
    } else {
        println!(
            "proposal #{} for workstream {}: {:?}",
            completion.proposal, completion.workstream, completion.state
        );
        if !summary.is_empty() {
            println!("{summary}");
        }
    }
    Ok(())
}
