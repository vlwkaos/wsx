#![allow(dead_code)]
//! OpenCode adapter: one `opencode run --standalone --format json` process per turn. The prompt
//! is written to stdin and stdin closed; JSONL events on stdout become progress and one result.
//! ref: docs/tasks.md "OpenCode adapter"

use super::agent::{
    end_stream, read_json_lines, turn_text, AgentLine, AgentProcess, Block, Launch, TurnResult,
    UsageLimit,
};
use super::claude::skill_read;
use super::turn_support;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wsx_core::agent::TurnUsage;
use wsx_core::workspace::{clip, LINE_CHARS};

const PROGRESS_CHARS: usize = 160;
const AGENT_NAME: &str = "wsx";
/// Kept from the host for the OpenCode CLI; the strict profile narrows API keys to its provider.
const KEPT_ENV: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "OPENCODE_API_KEY",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

pub struct OpenCodeAgent {
    pub(super) process: AgentProcess,
    model: String,
    /// Dropped after the process: the private config, state and cache folders go with it.
    _home: LaunchHome,
}

/// Per-launch XDG folders for OpenCode, so the owner's interactive config, plugins and agents are
/// not loaded while the session database stays in wsx's persistent `opencode_dir`.
struct LaunchHome(PathBuf);

static HOMES: AtomicU64 = AtomicU64::new(0);

impl LaunchHome {
    fn create(parent: &Path) -> Result<Self> {
        let path = parent.join(format!(
            "wsx-opencode-{}-{}",
            std::process::id(),
            HOMES.fetch_add(1, Ordering::Relaxed)
        ));
        std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700)
            .create(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        for name in ["config", "state", "cache", "data"] {
            std::os::unix::fs::DirBuilderExt::mode(
                std::fs::DirBuilder::new().recursive(true),
                0o700,
            )
            .create(path.join(name))
            .with_context(|| format!("cannot create {}", path.join(name).display()))?;
        }
        Ok(Self(path))
    }
}

impl Drop for LaunchHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl OpenCodeAgent {
    /// Start OpenCode for one turn. `session` resumes an existing conversation when `resume` is
    /// true and it is an OpenCode `ses_...` id; a fresh turn lets OpenCode create the id, reported
    /// as the `Init` line. `cost_base` is the session's last `session_cost_micro_usd`.
    pub fn spawn<E: Send + 'static>(
        launch: &Launch,
        session: &str,
        resume: bool,
        cost_base: u64,
        events: Sender<E>,
        wrap: impl Fn(Option<AgentLine>) -> E + Send + Sync + 'static,
    ) -> Result<Self> {
        let (tmp, _) = launch
            .boundary
            .private_folders()
            .unwrap_or_else(|| (std::env::temp_dir(), PathBuf::new()));
        let _ = std::fs::create_dir_all(&tmp);
        let home = LaunchHome::create(&tmp)?;
        let data_dir = wsx_core::folders::opencode_dir();
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("cannot create {}", data_dir.display()))?;
        std::fs::set_permissions(&data_dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("cannot protect {}", data_dir.display()))?;
        let text = |path: PathBuf| {
            path.to_str()
                .map(str::to_string)
                .with_context(|| format!("{} is not UTF-8", path.display()))
        };
        let db = data_dir.join("opencode.db");
        let config = json!({
            "agents": {
                AGENT_NAME: {
                    "mode": "primary",
                    "system": system_prompt(launch),
                    "permissions": [
                        {"action": "*", "resource": "*", "effect": "allow"},
                        {"action": "question", "resource": "*", "effect": "deny"}
                    ]
                }
            }
        })
        .to_string();
        let owned: Vec<(String, String)> = vec![
            ("XDG_CONFIG_HOME".into(), text(home.0.join("config"))?),
            ("XDG_STATE_HOME".into(), text(home.0.join("state"))?),
            ("XDG_CACHE_HOME".into(), text(home.0.join("cache"))?),
            ("XDG_DATA_HOME".into(), text(home.0.join("data"))?),
            ("OPENCODE_DB".into(), text(db)?),
            ("OPENCODE_CONFIG_CONTENT".into(), config),
            ("OPENCODE_CONFIG_PROJECT_DISABLE".into(), "1".into()),
            ("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()),
            ("OPENCODE_DISABLE_MODELS_FETCH".into(), "1".into()),
        ];
        let env: Vec<(&str, &str)> = owned
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let args = opencode_args(launch, session, resume);
        let bin = turn_support::opencode_bin().context("the opencode CLI is not installed")?;
        let (process, stdout) = if bin.components().count() > 1 || bin.is_absolute() {
            AgentProcess::spawn_path(
                launch,
                "opencode",
                &bin,
                args,
                KEPT_ENV,
                &env,
                std::process::Stdio::inherit(),
            )?
        } else {
            AgentProcess::spawn(
                launch,
                "opencode",
                args,
                KEPT_ENV,
                &env,
                std::process::Stdio::inherit(),
            )?
        };
        let model = model_id(&launch.model);
        let wrap = Arc::new(wrap);
        std::thread::spawn(move || {
            let read = read_stream(stdout, cost_base, &model, |line| {
                events.send(wrap(Some(line))).is_ok()
            });
            end_stream(&events, &*wrap, read);
        });
        Ok(Self {
            process,
            model: launch.model.clone(),
            _home: home,
        })
    }

    /// Send the one prompt of this turn and close stdin: `opencode run` reads it to EOF.
    pub fn send(&mut self, text: &str) -> Result<()> {
        self.process.write_text_and_close(text)
    }

    /// A model change needs a new process; workstream turns spawn one per turn.
    pub fn set_model(&mut self, model: &str) -> Result<()> {
        anyhow::ensure!(
            model == self.model,
            "an opencode model change needs a new process"
        );
        Ok(())
    }
}

/// The model id without its `provider/` prefix, for usage records.
fn model_id(model: &str) -> String {
    model.rsplit('/').next().unwrap_or(model).to_string()
}

/// The system prompt OpenCode uses: wsx's instructions plus the project's `AGENTS.md` or
/// `CLAUDE.md`, as Pi receives it. Bounded so a huge file cannot exceed one exec environment.
fn system_prompt(launch: &Launch) -> String {
    let mut prompt = launch.instructions.clone();
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let file = launch.cwd.join(name);
        if let Ok(text) = std::fs::read_to_string(&file) {
            prompt.push_str("\n\n");
            prompt.extend(text.chars().take(200_000));
            break;
        }
    }
    prompt
}

/// Headless OpenCode: private standalone server (so it runs inside the agent boundary), JSONL
/// events, no prompts, and the model's effort as its `#variant` when it has one. A store-only
/// session id is passed back with `--session` to keep its prompt cache.
fn opencode_args(launch: &Launch, session: &str, resume: bool) -> Vec<std::ffi::OsString> {
    let effort = launch.effort.trim();
    let model = if effort.is_empty() || launch.model.contains('#') {
        launch.model.clone()
    } else {
        format!("{}#{effort}", launch.model)
    };
    let mut args: Vec<std::ffi::OsString> = [
        "run",
        "--standalone",
        "--format",
        "json",
        "--auto",
        "--thinking",
        "--agent",
        AGENT_NAME,
        "--model",
        &model,
    ]
    .map(Into::into)
    .to_vec();
    if resume && session.starts_with("ses_") {
        args.extend(["--session".into(), session.into()]);
    }
    args
}

/// Read one process's stdout to its end, handing each parsed line to `send` (false stops), and
/// emit the turn's one `Result` when the stream ends (or on a terminal `error` event). The reader
/// thread and `stream_tests.rs` both run this.
pub(super) fn read_stream(
    stdout: impl Read,
    cost_base: u64,
    model: &str,
    mut send: impl FnMut(AgentLine) -> bool,
) -> std::io::Result<()> {
    let mut run = Run {
        cost_base,
        model: model.to_string(),
        ..Run::default()
    };
    read_json_lines(stdout, |value| {
        for line in run.parse(&value) {
            if !send(line) {
                return false;
            }
        }
        true
    })?;
    if !run.finished {
        let line = AgentLine::Result(Box::new(run.finish()));
        let _ = send(line);
    }
    Ok(())
}

/// What the reader keeps over one `opencode run` turn, from the first event to process exit.
#[derive(Default)]
struct Run {
    cost_base: u64,
    model: String,
    /// The conversation id reported by the stream; an `Init` line is sent once.
    session: Option<String>,
    started: Option<Instant>,
    usage: TurnUsage,
    /// The run's assistant text blocks in order; tool calls mark the blocks before them.
    said: Vec<Block>,
    /// The characters of the run's reasoning text.
    thought: usize,
    /// The skills the run read by path, as the agent's `read` tool shows.
    skills_read: Vec<String>,
    /// The last step's finish reason: `stop`, `tool-calls`, `error`.
    stop: String,
    error: String,
    error_type: String,
    error_json: String,
    finished: bool,
}

impl Run {
    fn parse(&mut self, value: &Value) -> Vec<AgentLine> {
        let mut out = Vec::new();
        if self.finished {
            return out;
        }
        if let Some(id) = value
            .get("sessionID")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            if self.session.as_deref() != Some(id) {
                self.session = Some(id.to_string());
                out.push(AgentLine::Init(id.to_string()));
            }
        }
        let part = value.get("part").unwrap_or(&Value::Null);
        match value.get("type").and_then(Value::as_str).unwrap_or("") {
            "step_start" => {
                if self.started.is_none() {
                    self.started = Some(Instant::now());
                }
            }
            "text" => {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    let text = text.trim();
                    if !text.is_empty() {
                        self.said.push(Block {
                            text: text.to_string(),
                            tool_after: false,
                        });
                        out.push(AgentLine::Progress {
                            text: clip(text, LINE_CHARS),
                            said: true,
                        });
                    }
                }
            }
            "reasoning" => {
                let text = part
                    .get("text")
                    .or_else(|| part.get("reasoning"))
                    .or_else(|| part.get("thinking"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.thought += text.trim().chars().count();
            }
            "tool_use" => {
                let name = part.get("tool").and_then(Value::as_str).unwrap_or("tool");
                let input = part.pointer("/state/input").unwrap_or(&Value::Null);
                if name == "read" {
                    if let Some(skill) = input
                        .get("path")
                        .and_then(Value::as_str)
                        .and_then(skill_read)
                    {
                        self.skills_read.push(skill.to_string());
                    }
                }
                let text = match key_argument(input) {
                    Some(argument) => format!("{name} {}", clip(&argument, PROGRESS_CHARS)),
                    None => name.to_string(),
                };
                self.said
                    .iter_mut()
                    .for_each(|block| block.tool_after = true);
                out.push(AgentLine::Progress { text, said: false });
            }
            "step_finish" => self.note_step(part),
            "error" => {
                let error = value.get("error").unwrap_or(&Value::Null);
                self.error_type = error
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .to_string();
                self.error = error
                    .get("message")
                    .and_then(Value::as_str)
                    .or_else(|| error.as_str())
                    .filter(|message| !message.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| error.to_string());
                self.error_json = error.to_string();
                self.stop = "error".into();
                self.finished = true;
                out.push(AgentLine::Result(Box::new(self.finish())));
            }
            // ^ Retries stay silent: OpenCode retries a transient provider error itself, and the
            // turn reports only its outcome. Other event kinds (a retry's result, tool metadata)
            // are not progress words.
            _ => {}
        }
        out
    }

    fn note_step(&mut self, part: &Value) {
        let count = |pointer: &str| part.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
        let input = count("/tokens/input");
        let output = count("/tokens/output");
        let reasoning = count("/tokens/reasoning");
        let cache_read = count("/tokens/cache/read");
        let cache_write = count("/tokens/cache/write");
        let usage = &mut self.usage;
        usage.input_tokens += input;
        usage.output_tokens += output + reasoning;
        usage.cache_read_tokens += cache_read;
        usage.cache_creation_tokens += cache_write;
        usage.context_tokens = input + cache_read + cache_write;
        usage.calls += 1;
        let cost = part
            .get("cost")
            .and_then(Value::as_f64)
            .filter(|cost| cost.is_finite() && *cost >= 0.0)
            .map_or(0, |cost| (cost * 1_000_000.0).round() as u64);
        usage.cost_micro_usd += cost;
        self.stop = part
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
    }

    /// One ended stream (or terminal error) is one turn result.
    fn finish(&mut self) -> TurnResult {
        let run = std::mem::take(self);
        self.cost_base = run.cost_base + run.usage.cost_micro_usd;
        let failed = run.stop == "error" || !run.error.is_empty();
        let mut usage = run.usage;
        usage.duration_ms = run
            .started
            .map_or(0, |started| started.elapsed().as_millis() as u64);
        usage.session_cost_micro_usd = self.cost_base;
        usage.adapter = "opencode".into();
        usage.model = run.model;
        self.finished = true;
        TurnResult {
            is_error: failed,
            subtype: if failed { "error" } else { "success" }.into(),
            limit: failed
                .then(|| refusal(&run.error, &run.error_type, &run.error_json))
                .flatten(),
            text: if failed {
                run.error
            } else {
                turn_text(&run.said, String::new())
            },
            structured: None,
            denials: Vec::new(),
            usage,
            background: 0,
            thought: run.thought,
            ends_on_tool: run.stop == "tool-calls",
            skills_read: run.skills_read,
        }
    }
}

/// How long an account without credit, without a valid login or without the model counts as
/// limited: nothing tells when the owner fixes it, so a later turn tries again.
const UNAVAILABLE_SECS: u64 = 6 * 3600;

/// A provider refusal from OpenCode's terminal error event: missing credit, a refused login and
/// an unknown model back off for hours; a rate limit or transient server error backs off briefly.
fn refusal(error: &str, kind: &str, raw: &str) -> Option<UsageLimit> {
    let lower = format!("{kind} {error} {raw}").to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if says(&[
        "credit balance",
        "insufficient credit",
        "insufficient_quota",
        "billing",
        "authentication",
        "invalid api key",
        "no api key",
        "no credentials",
        "permission_error",
        "model_not_found",
        "model not found",
        "model unavailable",
        "unknown model",
        "provider.auth",
        "unauthorized",
        "not logged in",
        "no route",
    ]) || lower.starts_with("401")
        || lower.starts_with("403")
    {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        return Some(UsageLimit {
            resets_at: Some(now + UNAVAILABLE_SECS),
            window: None,
        });
    }
    says(&[
        "429",
        "rate limit",
        "rate_limit",
        "usage limit",
        "quota",
        "econnrefused",
        "fetch failed",
        "connection error",
        "server_error",
        "provider.internal",
        "unavailable",
        "timed out",
    ])
    .then_some(UsageLimit {
        resets_at: None,
        window: None,
    })
}

fn key_argument(input: &Value) -> Option<String> {
    ["command", "path", "file_path", "pattern", "url"]
        .iter()
        .find_map(|key| input.get(key)?.as_str().map(str::to_string))
}
