//! Minimal executable workstream host: dispatch/reuse one active workstream batch, run one
//! adapter turn in its worktree, and persist the resulting proposal through the unified store.
//! This replaces the old task host entry point for the unified flow.

use super::agent::{self, Agent, AgentLine, Launch, UsageLimit};
use super::boundary::Boundary;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::Duration;
use wsx_core::agent::TurnUsage;
use wsx_core::policy::Role;
use wsx_core::workstream::coordinator::{BatchResult, DispatchOutcome};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::roles::Job;
use wsx_core::workstream::{
    CheckResult, ContextWait, Evidence, EvidenceKind, Handoff, KnowledgeDelta, ProjectState, Store,
    Workstream,
};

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
        None => {
            let branch = branch.unwrap_or_else(|| format!("wsx/ws-{workstream_id}"));
            // ^ A kept unmerged branch (its worktree was cleaned) reattaches instead of
            // failing `-b` on an existing ref.
            let attach = git_output(
                project_path,
                &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
            )
            .is_some();
            (
                parent.join(format!("{repo_name}-ws-{workstream_id}")),
                branch,
                attach,
            )
        }
    };
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(project_path)
        .args(["worktree", "add"]);
    if attach {
        command.arg(&path).arg(&branch);
    } else {
        command.arg("-b").arg(&branch).arg(&path).arg(&base);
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
    out
}

/// JSON Schema for the worker's structured result (Claude's `--json-schema`). Pi returns the
/// same object in a `wsx-result` fenced block, parsed below.
fn worker_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "title": {
                "type": "string",
                "description": "Optional short proposal title, at most 120 characters."
            },
            "status": {
                "type": "string",
                "enum": ["done", "blocked", "advise"],
                "description": "blocked only when one question only the owner can answer stops the work; advise to ask the advisor model one question and continue with its answer."
            },
            "question": {
                "type": "string",
                "description": "The one question when status is blocked (for the owner) or advise (for the advisor); empty otherwise."
            },
            "summary": {
                "type": "string",
                "description": "Concise human summary under the headings What changed, Verification and Left open."
            },
            "checks": {
                "type": "array",
                "description": "Focused checks actually run in this turn. Do not invent checks.",
                "items": {
                    "type": "object",
                    "properties": {
                        "command": {"type": "string", "description": "The exact command that ran."},
                        "exit": {"type": "integer", "description": "Exit code; omit when there was no exit code (for example timed out)."},
                        "timed_out": {"type": "boolean"},
                        "output": {"type": "string", "description": "Short tail of the check's output, at most a few lines."},
                        "ms": {"type": "integer", "description": "Duration in milliseconds."}
                    },
                    "required": ["command"]
                }
            },
            "evidence": {
                "type": "array",
                "description": "Artifacts the owner should see: screenshots, diagrams, logs or URLs. File paths are relative to the repository root and must be committed so the host can store them.",
                "items": {
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["image", "video", "log", "script", "command", "url"]},
                        "path": {"type": "string", "description": "Committed repository-relative file path, or an http(s) URL for kind url."},
                        "caption": {"type": "string"}
                    },
                    "required": ["kind", "path"]
                }
            },
            "knowledge": {
                "type": "array",
                "description": "Durable project knowledge this change establishes. Keep each item one short sentence; it becomes active only when the proposal lands.",
                "items": {
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["fact", "rule", "episode"]},
                        "text": {"type": "string"}
                    },
                    "required": ["kind", "text"]
                }
            },
            "handoff": {
                "type": "object",
                "properties": {
                    "goal": {"type": "string"},
                    "decisions": {"type": "array", "items": {"type": "string"}},
                    "files": {"type": "array", "items": {"type": "string"}},
                    "left_open": {"type": "array", "items": {"type": "string"}},
                    "next_steps": {"type": "array", "items": {"type": "string"}}
                }
            }
        },
        "required": ["summary"]
    })
}

fn result_guide(adapter: &str) -> String {
    let format = if adapter == "claude" {
        "The host requests this object with the JSON schema; fill every field from work you actually did."
    } else {
        "End your final message with one fenced code block tagged `wsx-result` containing exactly one JSON object with the fields above (title, summary, checks, evidence, knowledge, handoff). Do not put anything after that block."
    };
    format!(
        "Finish with a concise human summary under the headings: What changed, Verification, Left open.\n\
         Return one structured worker result for the host:\n\
         - summary: that same concise human summary;\n\
         - checks: every focused check you actually ran, with command, exit code, short output and duration; omit checks you did not run;\n\
         - evidence: screenshots, diagrams, logs or URLs worth showing the owner; commit file artifacts and use repository-relative paths (or kind url for http(s) links);\n\
         - knowledge: durable facts, rules or episodes this change establishes, one short sentence each; the host activates them when the proposal lands;\n\
         - handoff: goal, decisions, files, left_open and next_steps for a fresh conversation;\n\
         - status/question: set status blocked and question to the single question only the owner can answer when the work cannot continue without it; the host then waits on the owner instead of failing.\n\
         {format}\n"
    )
}

fn instructions(
    ws: &Workstream,
    branch: &str,
    project_path: &Path,
    skills_note: &str,
    profile_note: &str,
) -> String {
    let adapter = ws.agent.adapter.as_str();
    format!(
        "You are a workstream worker on branch {branch} working in this repository worktree. \
         Nobody reads your terminal, so work without asking questions in chat. Make the changes needed \
         for every requirement in this batch, build and test what you change, and commit every \
         change with git before you finish. If you cannot continue without the owner's answer to\n         one question, set status blocked with that question instead of guessing. Project: {}. Workstream: {}.\n{}{}{}{}",
        ws.goal,
        ws.title,
        profile_note,
        skills_note,
        workflow_guide(project_path),
        result_guide(adapter)
    )
}

/// Outcome of one adapter turn, shared by the worker host and the project Lead coordinator.
pub(crate) struct TurnOutcome {
    pub text: String,
    pub structured: Option<serde_json::Value>,
    pub session_id: Option<String>,
    pub context_tokens: u64,
    pub usage: TurnUsage,
    pub limit: Option<UsageLimit>,
    pub is_error: bool,
    pub ends_on_tool: bool,
    pub skills_read: Vec<String>,
}

/// A throttled progress recorder: every few seconds the host persists the agent's latest
/// progress line as a quiet notice in its conversation, so the open page shows work moving
/// instead of a static typing bubble for the whole turn. Failures are silent; the turn's own
/// result is the record that matters.
pub(crate) fn progress_recorder(
    store: Store,
    project_id: String,
    conversation: wsx_core::workstream::Conversation,
) -> impl Fn(&str) + Sync + Send {
    let last = std::sync::Arc::new(std::sync::Mutex::new(
        std::time::Instant::now() - std::time::Duration::from_secs(60),
    ));
    move |text: &str| {
        let mut slot = last.lock().unwrap_or_else(|e| e.into_inner());
        if slot.elapsed() < std::time::Duration::from_secs(10) {
            return;
        }
        *slot = std::time::Instant::now();
        drop(slot);
        let now = now_ms();
        let body: String = text.chars().take(200).collect();
        if body.trim().is_empty() {
            return;
        }
        let _ = store.update(&project_id, now, |state| {
            state.notice(conversation, body, now);
            Ok(())
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn adapter_turn(
    adapter: &str,
    model: &str,
    effort: &str,
    cwd: &Path,
    boundary: Boundary,
    session: Option<&str>,
    cost_base: u64,
    prompt: &str,
    schema: Option<serde_json::Value>,
    instructions: &str,
    json: bool,
    on_progress: Option<&(dyn Fn(&str) + Sync + Send)>,
) -> Result<TurnOutcome> {
    let mut launch = Launch::new(cwd, boundary, model, instructions.to_string());
    launch.effort = effort.to_string();
    launch.schema = schema;
    let opencode_provider = matches!(
        wsx_core::provider::id_of(adapter, model).as_str(),
        "opencode" | "opencode-go"
    );
    if opencode_provider && adapter == "pi" {
        if let Some(key) = super::turn_support::opencode_key() {
            launch
                .env
                .push(("OPENCODE_API_KEY".to_string(), key.into()));
        }
    }
    if opencode_provider && adapter == "opencode" {
        let key = super::turn_support::opencode_key().with_context(|| {
            format!(
                "No OpenCode login for {model}: run `opencode auth login` or set OPENCODE_API_KEY"
            )
        })?;
        launch
            .env
            .push(("OPENCODE_API_KEY".to_string(), key.into()));
    }
    launch.path_prefix = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let (resume, session) = match session {
        Some(session) => (true, session.to_string()),
        None => (false, agent::new_session_id()?),
    };
    let (events, rx) = channel::<Option<AgentLine>>();
    let mut running = Agent::spawn(
        adapter,
        &launch,
        &session,
        resume,
        cost_base,
        events,
        |line| line,
    )?;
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
                if let Some(progress) = on_progress {
                    progress(&text);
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
    let mut usage = turn.usage;
    usage.context_tokens = usage.context_tokens.max(context_tokens);
    Ok(TurnOutcome {
        text,
        structured: turn.structured,
        session_id,
        context_tokens: usage.context_tokens,
        usage,
        limit: turn.limit,
        is_error: turn.is_error,
        ends_on_tool: turn.ends_on_tool,
        skills_read: turn.skills_read,
    })
}

const MAX_CHECK_OUTPUT_CHARS: usize = 8000;
const MAX_KNOWLEDGE_CHARS: usize = 2000;
const MAX_EVIDENCE_ITEMS: usize = 32;

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn clean_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn string_field(value: Option<&Value>, key: &str) -> Option<String> {
    value
        .and_then(|value| value.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .take(32)
        .map(|text| clip_chars(text, 500))
        .collect()
}

fn normalize_evidence_path(raw: &str, worktree: &Path) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    let root = std::fs::canonicalize(worktree).ok()?;
    let relative = if path.is_absolute() {
        let source = std::fs::canonicalize(path).ok()?;
        source.strip_prefix(&root).ok()?.to_path_buf()
    } else {
        let mut clean = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => clean.push(part),
                Component::CurDir => {}
                _ => return None,
            }
        }
        clean
    };
    if relative.as_os_str().is_empty() {
        return None;
    }
    let source = std::fs::canonicalize(worktree.join(&relative)).ok()?;
    if !source.starts_with(&root) || !source.is_file() {
        return None;
    }
    Some(relative.to_string_lossy().replace('\\', "/"))
}

#[derive(Default)]
struct StructuredResult {
    blocked: Option<String>,
    advise: Option<String>,
    summary: Option<String>,
    title: Option<String>,
    checks: Vec<CheckResult>,
    evidence: Vec<Evidence>,
    knowledge: Vec<KnowledgeDelta>,
    handoff: Option<Handoff>,
}

fn parse_structured(value: &Value, worktree: &Path) -> StructuredResult {
    let summary = string_field(Some(value), "summary");
    let title = string_field(Some(value), "title").map(|title| clip_chars(&title, 120));
    let checks = value
        .get("checks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|item| {
            let command = string_field(Some(item), "command")?;
            let exit = item
                .get("exit")
                .and_then(Value::as_i64)
                .map(|code| code.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            let timed_out = item
                .get("timed_out")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let output = string_field(Some(item), "output")
                .map(|output| clip_chars(&output, MAX_CHECK_OUTPUT_CHARS))
                .unwrap_or_default();
            let ms = item.get("ms").and_then(Value::as_u64).unwrap_or(0);
            Some(CheckResult {
                command,
                exit,
                timed_out,
                output,
                ms,
            })
        })
        .collect();
    let mut evidence = Vec::new();
    for item in value
        .get("evidence")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if evidence.len() >= MAX_EVIDENCE_ITEMS {
            break;
        }
        let Some(raw_path) = string_field(Some(item), "path") else {
            continue;
        };
        let kind = match string_field(Some(item), "kind")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "image" => EvidenceKind::Image,
            "video" => EvidenceKind::Video,
            "log" => EvidenceKind::Log,
            "script" => EvidenceKind::Script,
            "command" => EvidenceKind::Command,
            "url" => EvidenceKind::Url,
            _ => continue,
        };
        let path = match kind {
            EvidenceKind::Url => {
                if raw_path.starts_with("http://") || raw_path.starts_with("https://") {
                    raw_path
                } else {
                    continue;
                }
            }
            EvidenceKind::Command => raw_path,
            _ => match normalize_evidence_path(&raw_path, worktree) {
                Some(path) => path,
                None => continue,
            },
        };
        let caption = string_field(Some(item), "caption").unwrap_or_default();
        if evidence
            .iter()
            .any(|existing: &Evidence| existing.kind == kind && existing.path == path)
        {
            continue;
        }
        evidence.push(Evidence {
            kind,
            path,
            caption,
        });
    }
    let mut knowledge: Vec<KnowledgeDelta> = Vec::new();
    for item in value
        .get("knowledge")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if knowledge.len() >= 32 {
            break;
        }
        let Some(raw_text) = string_field(Some(item), "text") else {
            continue;
        };
        let text = clean_text(&raw_text);
        if text.is_empty() || knowledge.iter().any(|entry| entry.text == text) {
            continue;
        }
        let kind = match string_field(Some(item), "kind")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rule" => "rule",
            "episode" => "episode",
            _ => "fact",
        };
        knowledge.push(KnowledgeDelta {
            kind: kind.to_string(),
            text: clip_chars(&text, MAX_KNOWLEDGE_CHARS),
            verified_by: string_field(Some(item), "verified_by").unwrap_or_default(),
        });
    }
    if let Some(memo) = string_field(Some(value), "memo") {
        let text = clip_chars(&clean_text(&memo), MAX_KNOWLEDGE_CHARS);
        if !text.is_empty() && !knowledge.iter().any(|entry| entry.text == text) {
            knowledge.push(KnowledgeDelta {
                kind: "fact".into(),
                text,
                verified_by: String::new(),
            });
        }
    }
    let handoff_value = value.get("handoff");
    let handoff = handoff_value
        .and_then(Value::as_object)
        .map(|_| Handoff {
            goal: string_field(handoff_value, "goal").unwrap_or_default(),
            decisions: string_list(handoff_value.and_then(|h| h.get("decisions"))),
            files: string_list(handoff_value.and_then(|h| h.get("files"))),
            left_open: string_list(handoff_value.and_then(|h| h.get("left_open"))),
            next_steps: string_list(handoff_value.and_then(|h| h.get("next_steps"))),
        })
        .filter(|handoff| {
            !handoff.goal.is_empty()
                || !handoff.decisions.is_empty()
                || !handoff.files.is_empty()
                || !handoff.left_open.is_empty()
                || !handoff.next_steps.is_empty()
        });
    let status = string_field(Some(value), "status").unwrap_or_default();
    let question = string_field(Some(value), "question").filter(|q| !q.trim().is_empty());
    // ^ A question for the advisor is not one for the owner.
    let advise = status
        .eq_ignore_ascii_case("advise")
        .then(|| question.clone())
        .flatten();
    let blocked = match (status.eq_ignore_ascii_case("blocked"), question) {
        _ if advise.is_some() => None,
        (_, Some(q)) => Some(q),
        (true, _) => Some(summary.clone().unwrap_or_else(|| "blocked".into())),
        _ => None,
    };
    StructuredResult {
        blocked,
        advise,
        summary,
        title,
        checks,
        evidence,
        knowledge,
        handoff,
    }
}

/// A Pi (and fallback) final-message result block: the JSON inside the last ```wsx-result fence,
/// with the fence removed from the human text.
fn extract_result_block(text: &str) -> Option<(String, Value)> {
    const MARKER: &str = "```wsx-result";
    let start = text.rfind(MARKER)?;
    let after_marker = &text[start + MARKER.len()..];
    let body = match after_marker.find('\n') {
        Some(at) => &after_marker[at + 1..],
        None => after_marker.trim_start(),
    };
    let end = body.find("```")?;
    let value: Value = serde_json::from_str(body[..end].trim()).ok()?;
    let rest = format!("{}{}", &text[..start], &body[end + 3..]);
    Some((rest.trim().to_string(), value))
}

fn parse_worker_result(outcome: &TurnOutcome, worktree: &Path) -> StructuredResult {
    let block = extract_result_block(&outcome.text);
    let cleaned = block
        .as_ref()
        .map(|(text, _)| text.clone())
        .unwrap_or_else(|| outcome.text.trim().to_string());
    let mut parsed = if let Some(value) = &outcome.structured {
        parse_structured(value, worktree)
    } else if let Some((_, value)) = &block {
        parse_structured(value, worktree)
    } else {
        let trimmed = outcome.text.trim();
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            serde_json::from_str::<Value>(trimmed)
                .map(|value| parse_structured(&value, worktree))
                .unwrap_or_default()
        } else {
            StructuredResult::default()
        }
    };
    if parsed
        .summary
        .as_deref()
        .map(str::trim)
        .is_none_or(str::is_empty)
    {
        if !cleaned.is_empty() {
            parsed.summary = Some(cleaned);
        } else if let Some(value) = &outcome.structured {
            parsed.summary = Some(value.to_string());
        }
    }
    parsed
}

/// Run the project's configured checks host-side in the worktree, in config order. Returns
/// the results (empty when none are configured) and, when any failed or timed out, the words
/// for the failed proposal. A check the host cannot run at all (shell missing) counts failed.
/// ref: docs/tasks.md "Checks, revisions and report"
/// Score the served skills' names and openings against the batch prompt's words and pick
/// the few that fit; the host records the pick so a use is counted from the pick and the
/// read alike. Deterministic word overlap, no model call.
fn pick_skills(runtime: &Path, prompt: &str) -> Vec<String> {
    fn words(text: &str) -> std::collections::HashSet<String> {
        text.split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| w.len() > 2)
            .map(|w| w.to_ascii_lowercase())
            .collect()
    }
    let prompt_words = words(prompt);
    let mut scored: Vec<(usize, String)> = Vec::new();
    for base in ["skills", "project-skills"] {
        let dir = runtime.join("skills-plugin").join(base);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else {
                continue;
            };
            // ^ Char-bounded, never byte-truncated: a multibyte (e.g. Korean) skill body
            // panics on `String::truncate(600)` when byte 600 splits a character.
            let text: String = text.chars().take(600).collect();
            let score = words(&format!("{name} {text}"))
                .intersection(&prompt_words)
                .count();
            if score > 0 {
                scored.push((score, name));
            }
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().take(3).map(|(_, name)| name).collect()
}

/// The skills the configured `review` workflow step names (`owner:<name>`), whose read is
/// the review proof. Empty when no review step names one.
fn review_skill_names(project_path: &Path) -> Vec<String> {
    let Ok((_, steps)) = wsx_core::config::workflow::workflow_steps(Some(project_path)) else {
        return Vec::new();
    };
    let Some(step) = steps.iter().find(|s| s.name == "review") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let mut rest = step.prompt.as_str();
    while let Some(at) = rest.find("owner:") {
        let tail = &rest[at + "owner:".len()..];
        let name: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let len = name.len();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
        rest = &tail[len..];
    }
    names
}

/// The machine-wide check slot (`$state/check-slot.lock`, flock): held for one host's whole
/// check run, released on drop.
struct CheckSlot(std::fs::File);

impl CheckSlot {
    fn acquire() -> Self {
        let path = wsx_core::folders::state_dir().join("check-slot.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap_or_else(|_| std::fs::File::open("/dev/null").expect("dev null"));
        // SAFETY: flock on our own fd; LOCK_EX blocks until the lane is free.
        unsafe {
            libc::flock(std::os::unix::io::AsRawFd::as_raw_fd(&file), libc::LOCK_EX);
        }
        Self(file)
    }
}

impl Drop for CheckSlot {
    fn drop(&mut self) {
        // SAFETY: releasing our own lock at drop.
        unsafe {
            libc::flock(
                std::os::unix::io::AsRawFd::as_raw_fd(&self.0),
                libc::LOCK_UN,
            );
        }
    }
}

fn host_run_checks(
    project_id: &str,
    project_path: &Path,
    worktree: &Path,
    runtime: &Path,
    config: &wsx_core::model::workspace::ProjectConfig,
) -> (Vec<CheckResult>, Option<String>) {
    if config.tasks.checks.is_empty() {
        return (Vec::new(), None);
    }
    // ^ Machine-wide check slot: one host's checks at a time across projects (flock, so a
    // dead host never blocks), the old system's check lane in miniature.
    let _slot = CheckSlot::acquire();
    let env = wsx_core::profile::task_env(
        project_path,
        &config.tasks.profiles,
        config.tasks.env.clone(),
    );
    let timeout = Duration::from_secs(config.tasks.check_timeout_secs.max(1));
    let mark = super::checks::run_mark(project_id);
    let mut results = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for (index, command) in config.tasks.checks.iter().enumerate() {
        let log = runtime.join(format!("host-check-{index}.log"));
        let result = super::checks::run_check(worktree, command, &env, &mark, timeout, &log);
        if result.exit != Some(0) {
            let tail: String = result
                .output
                .chars()
                .rev()
                .take(240)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            failed.push(format!("`{command}`: {tail}"));
        }
        results.push(result);
    }
    let failure =
        (!failed.is_empty()).then(|| format!("host checks failed: {}", failed.join("; ")));
    (results, failure)
}

struct WorkerTurn {
    summary: String,
    title: Option<String>,
    checks: Vec<CheckResult>,
    evidence: Vec<Evidence>,
    knowledge: Vec<KnowledgeDelta>,
    handoff: Option<Handoff>,
    session_id: Option<String>,
    context_tokens: u64,
    session_cost_micro_usd: u64,
    wait: Option<ContextWait>,
    is_error: bool,
    ends_on_tool: bool,
    skills_read: Vec<String>,
    skills_picked: Vec<String>,
    host_check_failed: Option<String>,
    blocked: Option<String>,
    advise: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn run_turn(
    store: &Store,
    ws: &Workstream,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    worktree: &Path,
    branch: &str,
    prompt: &str,
    json: bool,
    session: Option<&str>,
    cost_base: u64,
    attachment_hashes: &[String],
) -> Result<WorkerTurn> {
    let runtime = super::turn_support::runtime_home(project_id, "agent");
    // ^ Owner-only with its parents: the project's runtime folder also holds deploy and stop
    // records, which refuse a folder others can read.
    wsx_core::fs_util::private_dir(&runtime)
        .with_context(|| format!("cannot create {}", runtime.display()))?;
    let project_config = wsx_core::config::project::load_project_config(project_path);
    let profile_note = wsx_core::profile::edit_loop_note(worktree, &project_config.tasks.profiles);
    let skills_note =
        super::turn_support::prepare_skills(project_id, project_name, project_path, &runtime)
            .unwrap_or_default();
    let env: Vec<(String, std::ffi::OsString)> = Vec::new();
    let policy = agent::policy(Role::Worker, &ws.agent.adapter, &ws.agent.model, &env);
    let base = ws.base.clone().unwrap_or_else(|| detect_base(project_path));
    let boundary = Boundary::workstream(project_path, worktree, &base, policy)?
        .adapter(&ws.agent.adapter, None)
        .reach(&ws.agent.adapter, &ws.agent.model, &env)
        .skills(Some(&runtime));
    let schema = (ws.agent.adapter == "claude").then(worker_schema);
    let skills_picked = pick_skills(&runtime, prompt);
    let mut full_instructions = instructions(ws, branch, project_path, &skills_note, &profile_note);
    let attachment_section = super::turn_support::stage_attachments(attachment_hashes, &runtime);
    if !attachment_section.is_empty() {
        full_instructions.push_str(&attachment_section);
    }
    if !skills_picked.is_empty() {
        full_instructions.push_str(&format!(
            "Picked for this batch: {}. Read its SKILL.md first.\n",
            skills_picked.join(", ")
        ));
    }
    if let Some(advisor) = usable_helper(ws, Job::Advisor) {
        full_instructions.push_str(&format!(
            "- status advise and question: when a judgment stops you (a design choice, an approach that failed twice), ask the advisor ({}) one question instead of guessing; its answer comes back in this same conversation. At most {} times a batch.\n",
            advisor.model,
            wsx_core::workstream::ADVICE_PER_BATCH
        ));
    }
    let recorder = progress_recorder(
        store.clone(),
        project_id.to_string(),
        wsx_core::workstream::Conversation::Workstream(ws.id),
    );
    let outcome = adapter_turn(
        &ws.agent.adapter,
        &ws.agent.model,
        &ws.agent.effort,
        worktree,
        boundary,
        session,
        cost_base,
        prompt,
        schema,
        &full_instructions,
        json,
        Some(&recorder),
    )?;
    // ^ When the turn ended: the host's checks below can take minutes.
    let finished = now_ms();
    let parsed = parse_worker_result(&outcome, worktree);
    // ^ Host-run checks gate the proposal (docs/tasks.md "Checks"): when the project configures
    // checks, they replace the worker's self-reported ones, and a failure fails the batch with
    // the failing commands named. No configured checks: the self-report stands as evidence.
    let (host_checks, host_check_failed) =
        if outcome.is_error || outcome.ends_on_tool || parsed.advise.is_some() {
            (Vec::new(), None)
        } else {
            host_run_checks(
                project_id,
                project_path,
                worktree,
                &runtime,
                &project_config,
            )
        };
    let tokens = outcome.context_tokens.max(ws.context.tokens);
    let wait =
        super::turn_support::turn_wait(&ws.agent.adapter, &ws.agent.model, &outcome, now_ms())
            .or_else(|| {
                super::turn_support::spend_wait(
                    (
                        project_id,
                        wsx_core::workstream::Conversation::Workstream(ws.id),
                    ),
                    &ws.agent.adapter,
                    &ws.agent.model,
                    &outcome.usage,
                    finished,
                )
            });
    let blocked = parsed.blocked.clone();
    let advise = parsed.advise.clone();
    Ok(WorkerTurn {
        summary: blocked
            .clone()
            .or_else(|| parsed.summary.clone())
            .unwrap_or_default(),
        title: parsed.title,
        checks: if host_checks.is_empty() {
            parsed.checks
        } else {
            host_checks
        },
        evidence: parsed.evidence,
        knowledge: parsed.knowledge,
        handoff: parsed.handoff,
        session_id: outcome
            .session_id
            .clone()
            .or_else(|| ws.context.session_id.clone()),
        context_tokens: tokens,
        session_cost_micro_usd: outcome.usage.session_cost_micro_usd,
        wait,
        is_error: outcome.is_error,
        ends_on_tool: outcome.ends_on_tool,
        skills_read: outcome.skills_read.clone(),
        skills_picked,
        host_check_failed,
        blocked,
        advise,
    })
}

fn print_waiting(json: bool, wait: &ContextWait, extra: Value) -> Result<()> {
    if json {
        crate::runtime_util::print_json(&json!({
            "started": false,
            "waiting_until_ms": wait.until_ms,
            "wait_reason": wait.reason,
            "wait": extra,
        }))?;
    } else {
        println!("waiting until {}: {}", wait.until_ms, wait.reason);
    }
    Ok(())
}

fn complete_failed_batch(
    store: &Store,
    project_id: &str,
    batch_id: u64,
    message: &str,
) -> Result<()> {
    let now = now_ms();
    store.update(project_id, now, |state| {
        state.complete_batch(
            batch_id,
            BatchResult {
                failed: Some(message.to_string()),
                ..BatchResult::default()
            },
            now,
        )?;
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
/// The host's lane admission for one dispatch: the load-adaptive budget (absolute cap),
/// the gate's hard max, and its starvation wait — sampled now, from this machine.
pub(crate) fn lane_admission(state: &ProjectState, project_path: &Path) -> (usize, usize, u64) {
    let gate = wsx_core::workstream::lanes::owner_gate(
        state,
        wsx_core::config::project::load_project_config(project_path)
            .tasks
            .turns,
    );
    let (load, cores) = wsx_core::workstream::lanes::sample_load();
    (
        wsx_core::workstream::lanes::lane_budget(state, &gate, load, cores, now_ms()),
        gate.max,
        gate.wait_secs.saturating_mul(1000),
    )
}

/// The planner or advisor this workstream may use now: the role's model, unless it is the
/// worker's own, waits on its account, or is remote while the workstream is private (its code
/// reaches only models on this Mac).
fn usable_helper(ws: &Workstream, job: Job) -> Option<wsx_core::workstream::AgentSpec> {
    wsx_core::workstream::roles::of(job).filter(|agent| {
        (agent.adapter != ws.agent.adapter || agent.model != ws.agent.model)
            && !wsx_core::workstream::roles::waits(agent, now_ms())
            && (ws.privacy != wsx_core::workstream::Privacy::Private
                || wsx_core::provider::is_local(&agent.adapter, &agent.model))
    })
}

/// The worktree's commit and its uncommitted files, to see what a read-only turn changed.
fn tree_state(worktree: &Path) -> (Option<String>, Option<String>) {
    (
        git_output(worktree, &["rev-parse", "HEAD"]),
        git_output(worktree, &["status", "--porcelain"]),
    )
}

/// One read-only turn of another model in the batch's worktree (the planner, the advisor): a
/// fresh session, the reviewer's reach (read and recall), its usage in the project's ledger.
/// What it writes is its answer; it changes no file.
#[allow(clippy::too_many_arguments)]
fn consult(
    project_id: &str,
    workstream: u64,
    project_path: &Path,
    worktree: &Path,
    base: &str,
    agent: &wsx_core::workstream::AgentSpec,
    instructions: &str,
    prompt: &str,
    json: bool,
) -> Result<String> {
    let env: Vec<(String, std::ffi::OsString)> = Vec::new();
    let policy = agent::policy(Role::Reviewer, &agent.adapter, &agent.model, &env);
    let boundary = Boundary::workstream(project_path, worktree, base, policy)?
        .adapter(&agent.adapter, None)
        .reach(&agent.adapter, &agent.model, &env);
    let before = tree_state(worktree);
    let outcome = adapter_turn(
        &agent.adapter,
        &agent.model,
        &agent.effort,
        worktree,
        boundary,
        None,
        0,
        prompt,
        None,
        instructions,
        json,
        None,
    )?;
    let _ = super::turn_support::spend_wait(
        (
            project_id,
            wsx_core::workstream::Conversation::Workstream(workstream),
        ),
        &agent.adapter,
        &agent.model,
        &outcome.usage,
        now_ms(),
    );
    // ^ It may only read: what it changed goes. A tree it found clean is put back as it was; on
    // a tree that held the worker's own work nothing is undone and the turn is refused instead.
    let after = tree_state(worktree);
    if after != before {
        let clean = before
            .1
            .as_deref()
            .is_some_and(|status| status.trim().is_empty());
        if let (true, Some(head)) = (clean, &before.0) {
            let _ = git_output(worktree, &["reset", "-q", "--hard", head]);
            let _ = git_output(worktree, &["clean", "-q", "-fd"]);
        }
        anyhow::bail!(
            "{} changed files while it may only read; its answer is not used",
            agent.model
        );
    }
    anyhow::ensure!(
        !outcome.is_error,
        "{} failed: {}",
        agent.model,
        outcome.text
    );
    Ok(outcome.text.trim().chars().take(8_000).collect())
}

const PLANNER: &str = "You are the planner of one batch of work in this repository worktree. You change no file and run nothing that writes: read the code, and look up what the project already knows with `wsx memory recall \"<question>\"` and `wsx memory search <words>` (its decisions, facts and past episodes), starting from the memory block below. Then write the plan a worker model follows: the goal in one line; the steps in order, each naming the files; the checks that prove it; the risks; and a section \"Knowledge used\" listing the records or briefs you relied on (slug and one line each), so the worker does not look them up again. At most 60 lines. Answer with the plan only.";

const ADVISOR: &str = "You advise a worker model that is stuck in this repository worktree. You change no file. Read what you need, then answer its question in at most 15 lines: the decision, and why. Be concrete (files, functions, commands).";

pub(crate) fn run_batch(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    batch: Option<u64>,
    skip_migrated: bool,
    json: bool,
) -> Result<()> {
    let now = now_ms();
    if wsx_core::project_ops::project_stopped(project_id) {
        if json {
            crate::runtime_util::print_json(&json!({"started": false, "outcome": "Stopped"}))?;
        } else {
            println!("the project is stopped; nothing runs until the owner's next message");
        }
        return Ok(());
    }
    let lock = store.lock(project_id)?;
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
        let (lane_limit, hard_max, wait_ms) = lane_admission(&state, project_path);
        let dispatched = if skip_migrated {
            state.dispatch_batch_excluding_migrated_with_limit(now, lane_limit, hard_max, wait_ms)
        } else {
            state.dispatch_batch_with_limit(now, lane_limit, hard_max, wait_ms)
        };
        match dispatched {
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
    // ^ One host per batch: a second one (a restarted runner, a CLI run beside the web's)
    // leaves it to the first.
    let Some(_lease) = store.try_lease(project_id, &format!("batch-{batch_id}"))? else {
        drop(lock);
        if json {
            crate::runtime_util::print_json(
                &json!({"started": false, "outcome": "Running", "batch": batch_id}),
            )?;
        } else {
            println!("batch {batch_id} already runs in another host");
        }
        return Ok(());
    };
    let ws_before = state
        .workstream(workstream_id)
        .cloned()
        .context("workstream disappeared")?;
    if let Some(wait) = ws_before
        .context
        .wait
        .as_ref()
        .filter(|wait| wait.until_ms > now)
    {
        print_waiting(
            json,
            wait,
            json!({"workstream": workstream_id, "batch": batch_id}),
        )?;
        return Ok(());
    }
    if let Some(wait) =
        super::turn_support::preflight_wait(&ws_before.agent.adapter, &ws_before.agent.model, now)
    {
        if let Some(ws) = state.workstream_mut(workstream_id) {
            ws.context.wait = Some(wait.clone());
            ws.updated_ms = now;
        }
        store.save(&mut state, now)?;
        print_waiting(
            json,
            &wait,
            json!({"workstream": workstream_id, "batch": batch_id}),
        )?;
        return Ok(());
    }
    let stopped_midway = state
        .workstream_mut(workstream_id)
        .and_then(|ws| ws.batches.iter_mut().find(|b| b.id == batch_id))
        .map(|b| std::mem::replace(&mut b.started, true))
        .unwrap_or(false);
    store.save(&mut state, now)?;
    drop(lock);
    // ^ git runs without the lock; the worktree fields go into the state as it is now.
    let (worktree, branch, base) =
        match ensure_worktree(project_path, &mut state, workstream_id, now) {
            Ok(values) => {
                let (path, branch, base) = values.clone();
                store.update(project_id, now, |latest| {
                    if let Some(ws) = latest.workstream_mut(workstream_id) {
                        ws.worktree = Some(path);
                        ws.branch = Some(branch);
                        ws.base = Some(base);
                        ws.updated_ms = now;
                    }
                    Ok(())
                })?;
                values
            }
            Err(error) => {
                let message = format!("worker could not prepare its worktree: {error:#}");
                complete_failed_batch(store, project_id, batch_id, &message)?;
                return Err(error);
            }
        };
    let ws = state
        .workstream(workstream_id)
        .cloned()
        .context("workstream disappeared")?;
    let mut prompt = prompt;
    if stopped_midway {
        prompt = format!(
            "This batch was started before and stopped before it finished (a restart, a stop or a model switch). The worktree may already hold part of the work: read `git status` and `git log {base}..HEAD` first and continue from there.\n\n{prompt}"
        );
    }
    if ws.context.session_id.is_none() {
        let mut files = ws.files.clone();
        if let Some(batch) = ws.batches.iter().find(|batch| batch.id == batch_id) {
            for id in &batch.item_ids {
                if let Some(item) = state.item(*id) {
                    files.extend(item.files.iter().cloned());
                }
            }
        }
        files.sort();
        files.dedup();
        if let Some(context) = super::turn_support::memory_context(
            project_id,
            project_name,
            project_path,
            &files,
            true,
        ) {
            prompt.push_str("\n\n");
            prompt.push_str(&context);
        }
    }
    // ^ The planner (`roles` planner) plans the batch first, unless the Front marked it direct,
    // the worker is the same model, or an earlier run already planned it. The plan reaches the
    // worker in its prompt and is shown in the chat.
    let batch_now = ws.batches.iter().find(|b| b.id == batch_id).cloned();
    let direct = batch_now.as_ref().is_some_and(|batch| {
        batch.item_ids.iter().any(|id| {
            state
                .item(*id)
                .is_some_and(|item| item.tags.iter().any(|tag| tag == "direct"))
        })
    });
    let mut plan = batch_now.as_ref().and_then(|batch| batch.plan.clone());
    let planner = usable_helper(&ws, Job::Planner);
    if let (None, false, Some(planner)) = (&plan, direct, planner) {
        let mut files = ws.files.clone();
        if let Some(batch) = &batch_now {
            files.extend(
                batch
                    .item_ids
                    .iter()
                    .filter_map(|id| state.item(*id))
                    .flat_map(|item| item.files.iter().cloned()),
            );
        }
        let memory = super::turn_support::memory_context(
            project_id,
            project_name,
            project_path,
            &files,
            true,
        )
        .unwrap_or_default();
        let asked = format!(
            "{}\n\n{memory}",
            batch_now.as_ref().map(|b| b.prompt.as_str()).unwrap_or("")
        );
        match consult(
            project_id,
            workstream_id,
            project_path,
            &worktree,
            &base,
            &planner,
            PLANNER,
            &asked,
            json,
        ) {
            Ok(text) if !text.is_empty() => {
                let by = format!("{}/{}", planner.adapter, planner.model);
                let finished = now_ms();
                store.update(project_id, finished, |latest| {
                    if let Some(batch) = latest
                        .workstream_mut(workstream_id)
                        .and_then(|ws| ws.batches.iter_mut().find(|b| b.id == batch_id))
                    {
                        batch.plan = Some(text.clone());
                    }
                    let id = latest.alloc_id();
                    latest.messages.push(wsx_core::workstream::Message {
                        state: wsx_core::workstream::MessageState::Answered,
                        by: Some(by.clone()),
                        ..wsx_core::workstream::Message::new(
                            id,
                            wsx_core::workstream::Conversation::Workstream(workstream_id),
                            wsx_core::workstream::Author::Worker {
                                workstream: workstream_id,
                            },
                            wsx_core::workstream::MessageKind::Plan,
                            text.clone(),
                            finished,
                        )
                    });
                    Ok(())
                })?;
                plan = Some(text);
            }
            // ^ A planner that fails or says nothing leaves the worker to plan for itself.
            Ok(_) => {}
            Err(error) => {
                let said =
                    format!("The planner did not plan ({error:#}); the worker plans this batch.");
                store.update(project_id, now_ms(), |latest| {
                    latest.notice(
                        wsx_core::workstream::Conversation::Workstream(workstream_id),
                        said.chars().take(300).collect(),
                        now_ms(),
                    );
                    Ok(())
                })?;
            }
        }
    }
    if let Some(plan) = &plan {
        prompt.push_str(&format!(
            "\n\nThe planner's plan for this batch (follow it; where the code says otherwise, say why in your summary):\n{plan}\n"
        ));
    }
    let advisor = usable_helper(&ws, Job::Advisor);
    let mut advice_used = batch_now.as_ref().map_or(0, |b| b.advice);
    let mut refused_advice = false;
    // ^ One verification retry: a failed host check or a missing review-skill read sends the
    // worker back once in the same session with the defect named, instead of failing the batch.
    let review_skills = review_skill_names(project_path);
    let mut turn_prompt = prompt.clone();
    let mut turn_session = ws.context.session_id.clone();
    let mut turn_cost = ws.context.session_cost_micro_usd;
    let mut attempt = 0u32;
    let turn = loop {
        let batch_attachment_hashes: Vec<String> = {
            let batch = ws.batches.iter().find(|b| b.id == batch_id);
            batch
                .map(|b| {
                    b.item_ids
                        .iter()
                        .filter_map(|item_id| state.item(*item_id))
                        .flat_map(|item| item.message_ids.iter())
                        .filter_map(|mid| state.message(*mid))
                        .flat_map(|m| m.attachments.iter().cloned())
                        .collect()
                })
                .unwrap_or_default()
        };
        let current = match run_turn(
            store,
            &ws,
            project_id,
            project_name,
            project_path,
            &worktree,
            &branch,
            &turn_prompt,
            json,
            turn_session.as_deref(),
            turn_cost,
            &batch_attachment_hashes,
        ) {
            Ok(turn) => turn,
            Err(error) => {
                let message = format!("worker turn failed: {error:#}");
                complete_failed_batch(store, project_id, batch_id, &message)?;
                return Err(error);
            }
        };
        turn_session = current.session_id.clone();
        turn_cost = current.session_cost_micro_usd;
        // ^ The worker asked the advisor: the host asks it (read-only, outside the worker's
        // boundary) and the same conversation continues with the answer, a few times a batch.
        // ^ Past the cap and one "decide yourself", another question ends the turn as it is.
        let asks_again = advice_used >= wsx_core::workstream::ADVICE_PER_BATCH && refused_advice;
        if let (Some(question), false, false) =
            (current.advise.clone(), current.is_error, asks_again)
        {
            let answer = match &advisor {
                Some(advisor) if advice_used < wsx_core::workstream::ADVICE_PER_BATCH => {
                    let asked = format!(
                        "The worker of \"{}\" (goal: {}) asks:\n{question}\n\nThe batch:\n{}",
                        ws.title,
                        ws.goal,
                        prompt.chars().take(6_000).collect::<String>()
                    );
                    advice_used += 1;
                    let used = advice_used;
                    store.update(project_id, now_ms(), |latest| {
                        if let Some(batch) = latest
                            .workstream_mut(workstream_id)
                            .and_then(|ws| ws.batches.iter_mut().find(|b| b.id == batch_id))
                        {
                            batch.advice = used;
                        }
                        latest.notice(
                            wsx_core::workstream::Conversation::Workstream(workstream_id),
                            format!(
                                "Asked {}: {}",
                                advisor.model,
                                question.chars().take(180).collect::<String>()
                            ),
                            now_ms(),
                        );
                        Ok(())
                    })?;
                    match consult(
                        project_id,
                        workstream_id,
                        project_path,
                        &worktree,
                        &base,
                        advisor,
                        ADVISOR,
                        &asked,
                        json,
                    ) {
                        Ok(text) => format!("The advisor ({}) answers:\n{text}", advisor.model),
                        Err(error) => {
                            format!("The advisor could not answer ({error:#}): decide yourself.")
                        }
                    }
                }
                _ => {
                    refused_advice = true;
                    advice_used = advice_used.max(wsx_core::workstream::ADVICE_PER_BATCH);
                    "No advisor answers in this batch any more: decide yourself.".to_string()
                }
            };
            turn_prompt = format!(
                "{answer}\n\nContinue in this same conversation and finish with the same structured result."
            );
            continue;
        }
        // ^ Asked again past the advisor's answers: the owner is the one left to answer it.
        let mut current = current;
        if asks_again {
            if let Some(question) = current.advise.take() {
                current.summary = question.clone();
                current.blocked = Some(question);
            }
        }
        if current.is_error || current.blocked.is_some() || attempt >= 1 {
            break current;
        }
        let mut defects: Vec<String> = Vec::new();
        if let Some(failure) = &current.host_check_failed {
            defects.push(failure.clone());
        }
        if !review_skills.is_empty()
            && !review_skills
                .iter()
                .any(|name| current.skills_read.contains(name))
        {
            defects.push(format!(
                "review skill not read: read one of {} (its SKILL.md in the skills folder your instructions name), review the diff against it, and finish again",
                review_skills.join(", ")
            ));
        }
        if defects.is_empty() {
            break current;
        }
        attempt += 1;
        turn_prompt = format!(
            "{}\nContinue in this same conversation: fix the above, commit, and finish again with the same structured result.",
            defects.join("\n")
        );
    };
    if turn.is_error {
        if let Some(wait) = &turn.wait {
            let finished = now_ms();
            store.update(project_id, finished, |latest| {
                if let Some(ws) = latest.workstream_mut(workstream_id) {
                    ws.context.wait = Some(wait.clone());
                    ws.updated_ms = finished;
                    // ^ An account wait ends this run on purpose: the retry is no restart.
                    if let Some(batch) = ws.batches.iter_mut().find(|b| b.id == batch_id) {
                        batch.started = false;
                    }
                }
                Ok(())
            })?;
            print_waiting(
                json,
                wait,
                json!({"workstream": workstream_id, "batch": batch_id}),
            )?;
            return Ok(());
        }
    }
    let summary = turn.summary;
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
    let failed = if turn.is_error {
        Some(format!("worker ended with an error: {summary}"))
    } else if turn.blocked.is_some() {
        None
    } else if let Some(failure) = &turn.host_check_failed {
        Some(failure.clone())
    } else if turn.ends_on_tool {
        Some("worker ended on a tool call without a final summary".into())
    } else {
        None
    };
    let mut handoff = turn.handoff.clone().unwrap_or_default();
    if handoff.goal.is_empty() {
        handoff.goal = ws.goal.clone();
    }
    if !files.is_empty() {
        handoff.files = files.clone();
    }
    // Reload before recording the result: a user action or model switch during the long worker
    // turn is newer than the snapshot this host loaded before dispatch.
    let lock = store.lock(project_id)?;
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
    // ^ The owner switched this chat's model during the turn: the old model's result is not
    // recorded (its session belongs to the old model). The batch stays open and runs again on
    // the new model, which finds this attempt's commits in the worktree.
    let switched_to = state
        .workstream(workstream_id)
        .map(|now_ws| &now_ws.agent)
        .filter(|agent| **agent != ws_before.agent)
        .cloned();
    if let Some(agent) = switched_to {
        state.alert(
            wsx_core::workstream::Conversation::Workstream(workstream_id),
            format!(
                "Model switched to {}: this run on {} is not used; the batch runs again on {}.",
                agent.model, ws_before.agent.model, agent.model
            ),
            now_ms(),
        );
        store.save(&mut state, now_ms())?;
        if json {
            crate::runtime_util::print_json(
                &json!({"started": true, "outcome": "Switched", "batch": batch_id}),
            )?;
        }
        return Ok(());
    }
    let batch_failed = failed.is_some();
    let completion = state.complete_batch(
        batch_id,
        BatchResult {
            title: turn.title.clone(),
            summary: summary.clone(),
            checks: turn.checks.clone(),
            evidence: turn.evidence.clone(),
            files: files.clone(),
            commits,
            handoff: Some(handoff),
            knowledge: turn.knowledge.clone(),
            context_tokens: turn.context_tokens,
            session_id: turn.session_id.clone(),
            session_cost_micro_usd: turn.session_cost_micro_usd,
            wait: turn.wait.clone(),
            failed,
            skills_read: turn.skills_read.clone(),
            skills_picked: turn.skills_picked.clone(),
            blocked: turn.blocked.clone(),
        },
        now_ms(),
    )?;
    if !turn.evidence.is_empty() {
        match wsx_core::workstream::evidence::store_all(
            project_id,
            completion.proposal,
            &turn.evidence,
            &worktree,
        ) {
            Ok(stored) => {
                let kept = stored.iter().filter(|path| path.is_some()).count();
                if kept > 0 && !json {
                    println!("stored {kept} evidence artifact(s)");
                }
            }
            Err(error) => eprintln!("wsx: workstream evidence: {error:#}"),
        }
    }
    store.save(&mut state, now_ms())?;
    drop(lock);
    // ^ Count this batch's skill uses in the project store (picks and reads; a failed batch
    // that read a skill counts a failed use). Owner skills are not counted by the store.
    {
        let settings = crate::cli::load_config()
            .map(|config| config.skills)
            .unwrap_or_default();
        if let Ok(skill_store) = wsx_core::skill::SkillStore::open(
            project_id,
            project_name,
            project_path,
            settings,
            super::owner_skill_names(),
        ) {
            let task_ref = u32::try_from(completion.proposal).unwrap_or(0);
            let at = now_ms();
            for name in &turn.skills_picked {
                let _ =
                    skill_store.note_use(at, wsx_core::skill::Use::Pick, name, task_ref, "batch");
            }
            for name in &turn.skills_read {
                let _ =
                    skill_store.note_use(at, wsx_core::skill::Use::Read, name, task_ref, "batch");
                if batch_failed {
                    let _ = skill_store.note_use(
                        at,
                        wsx_core::skill::Use::Failed,
                        name,
                        task_ref,
                        "batch",
                    );
                }
            }
        }
    }
    if json {
        crate::runtime_util::print_json(&json!({
            "workstream": workstream_id,
            "batch": batch_id,
            "proposal": completion.proposal,
            "state": completion.state,
            "title": turn.title,
            "summary": summary,
            "worktree": worktree,
            "branch": branch,
            "commits": commits,
            "checks": turn.checks.len(),
            "evidence": turn.evidence.len(),
            "knowledge": turn.knowledge.len(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_skills_tolerates_multibyte_skill_bodies() {
        let root = std::env::temp_dir().join(format!("wsx-pick-skills-{}", std::process::id()));
        let dir = root.join("skills-plugin/skills/vet");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            format!(
                "---\ndescription: review the diff\n---\n{}",
                "검증".repeat(400)
            ),
        )
        .unwrap();
        let picked = pick_skills(&root, "please vet review the diff");
        assert_eq!(picked, vec!["vet".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pi_result_block_is_extracted_and_stripped_from_the_human_summary() {
        let text = "What changed\n- nothing\n\n```wsx-result\n{\"summary\":\"What changed\",\"checks\":[]}\n```\n";
        let (human, value) = extract_result_block(text).expect("result block");
        assert_eq!(human, "What changed\n- nothing");
        assert_eq!(value["summary"], "What changed");
        assert!(value["checks"].as_array().is_some_and(Vec::is_empty));
    }
}
