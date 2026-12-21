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
         - handoff: goal, decisions, files, left_open and next_steps for a fresh conversation.\n\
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
         Nobody reads your terminal, so work without asking questions. Make the changes needed \
         for every requirement in this batch, build and test what you change, and commit every \
         change with git before you finish. If you cannot continue, stop and explain what blocked \
         you in your final message. Project: {}. Workstream: {}.\n{}{}{}{}",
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
    StructuredResult {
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
    host_check_failed: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn run_turn(
    ws: &Workstream,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    worktree: &Path,
    branch: &str,
    prompt: &str,
    json: bool,
) -> Result<WorkerTurn> {
    let runtime = super::turn_support::runtime_home(project_id, "agent");
    let _ = std::fs::create_dir_all(&runtime);
    let project_config = wsx_core::config::project::load_project_config(project_path);
    let profile_note = wsx_core::profile::note(worktree, &project_config.tasks.profiles);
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
    let outcome = adapter_turn(
        &ws.agent.adapter,
        &ws.agent.model,
        &ws.agent.effort,
        worktree,
        boundary,
        ws.context.session_id.as_deref(),
        ws.context.session_cost_micro_usd,
        prompt,
        schema,
        &instructions(ws, branch, project_path, &skills_note, &profile_note),
        json,
    )?;
    let parsed = parse_worker_result(&outcome, worktree);
    // ^ Host-run checks gate the proposal (docs/tasks.md "Checks"): when the project configures
    // checks, they replace the worker's self-reported ones, and a failure fails the batch with
    // the failing commands named. No configured checks: the self-report stands as evidence.
    let (host_checks, host_check_failed) = if outcome.is_error || outcome.ends_on_tool {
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
                    &ws.agent.adapter,
                    &ws.agent.model,
                    &outcome.usage,
                    now_ms(),
                )
            });
    Ok(WorkerTurn {
        summary: parsed.summary.unwrap_or_default(),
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
        host_check_failed,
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
    let mut state = store
        .load(project_id)?
        .context("workstream state disappeared while the worker was running")?;
    state.complete_batch(
        batch_id,
        BatchResult {
            failed: Some(message.to_string()),
            ..BatchResult::default()
        },
        now,
    )?;
    store.save(&mut state, now)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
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
        let dispatched = if skip_migrated {
            state.dispatch_batch_excluding_migrated(now)
        } else {
            state.dispatch_batch(now)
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
    let (worktree, branch, base) =
        match ensure_worktree(project_path, &mut state, workstream_id, now) {
            Ok(values) => {
                store.save(&mut state, now)?;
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
    let turn = match run_turn(
        &ws,
        project_id,
        project_name,
        project_path,
        &worktree,
        &branch,
        &prompt,
        json,
    ) {
        Ok(turn) => turn,
        Err(error) => {
            let message = format!("worker turn failed: {error:#}");
            complete_failed_batch(store, project_id, batch_id, &message)?;
            return Err(error);
        }
    };
    if turn.is_error {
        if let Some(wait) = &turn.wait {
            let finished = now_ms();
            let mut latest = store.load(project_id)?.with_context(|| {
                format!("no workstream state for {project_name}; run the cutover first")
            })?;
            if let Some(ws) = latest.workstream_mut(workstream_id) {
                ws.context.wait = Some(wait.clone());
                ws.updated_ms = finished;
            }
            store.save(&mut latest, finished)?;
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
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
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
    fn pi_result_block_is_extracted_and_stripped_from_the_human_summary() {
        let text = "What changed\n- nothing\n\n```wsx-result\n{\"summary\":\"What changed\",\"checks\":[]}\n```\n";
        let (human, value) = extract_result_block(text).expect("result block");
        assert_eq!(human, "What changed\n- nothing");
        assert_eq!(value["summary"], "What changed");
        assert!(value["checks"].as_array().is_some_and(Vec::is_empty));
    }
}
