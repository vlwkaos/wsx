#![allow(dead_code)]
//! What a task host and a chat host need from any headless agent: one process per
//! conversation, messages in, progress and turn results out. Each adapter (claude.rs) maps
//! its own stream to these types; the hosts never read an adapter's wire format.
//! ref: docs/tasks.md "Agents"

use super::boundary::Boundary;
use super::claude::ClaudeAgent;
use super::egress::Egress;
use super::floor;
use super::opencode::OpenCodeAgent;
use super::pi::PiAgent;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant};
use wsx_core::agent::{self as agent_support, TurnUsage, TREE_ENV};
use wsx_core::process::Tree;
use wsx_core::{local, policy};

/// Ping turns in a row, without a real turn between: three keep a conversation warm for
/// about 3 h 40 min and cost far less than the one rewrite they save.
/// ref: docs/tasks.md "Context rotation"
pub const KEEP_WARM_PINGS: u32 = 3;
/// How long Claude's prompt cache lives: a ping after that writes everything again.
pub const PROMPT_CACHE_MS: u64 = 3_600_000;
/// The ping turn's message: the agent answers it with one word.
pub const KEEP_WARM_TEXT: &str = "wsx keep-alive: the host is waiting and keeps this \
conversation's cache warm. Answer with the one word ok. Use no tool and return no result; \
nothing about the task changes.";

pub enum AgentLine {
    /// The conversation ID the agent runs under.
    Init(String),
    Progress {
        text: String,
        /// The agent's own words, not a tool call.
        said: bool,
    },
    Result(Box<TurnResult>),
    /// The context of the main conversation's newest model call, in tokens, as the call comes
    /// (Claude only): the task host bounds a turn's size by it. ref: docs/tasks.md "Context rotation"
    Context(u64),
}

pub struct TurnResult {
    pub is_error: bool,
    pub subtype: String,
    pub text: String,
    /// The turn's structured result, when the launch asked for one.
    pub structured: Option<Value>,
    pub denials: Vec<String>,
    pub usage: TurnUsage,
    /// The agent's usage limit ended the turn, before any model call.
    pub limit: Option<UsageLimit>,
    /// Background jobs still running when the turn ended: the agent starts its own turn
    /// when each ends. ref: docs/tasks.md "Claude adapter"
    pub background: usize,
    /// The characters of thinking text in the turn's main conversation: some of an answer can
    /// sit there, which no reader shows. ref: docs/tasks.md "Reply text"
    pub thought: usize,
    /// The turn's last model message called a tool: its words are planning, not an answer.
    /// Pi only (a Claude turn ends in its `result`).
    pub ends_on_tool: bool,
    /// The skills whose file the agent read in the turn: Claude's `Read`, Pi's `read`.
    /// ref: docs/tasks.md "Workflow"
    pub skills_read: Vec<String>,
}

/// The agent's provider refused the turn for its usage limit.
/// ref: docs/tasks.md "Usage limit"
pub struct UsageLimit {
    /// When the limit resets, in unix seconds, when the provider said.
    pub resets_at: Option<u64>,
    /// The window the provider named (Claude's `rateLimitType`, as `five_hour`).
    pub window: Option<String>,
}

/// A turn with no line from the agent for `quiet`, ended by its host: the agent is stopped
/// and this is the turn's error, said as its text. ref: docs/tasks.md "Agents"
pub fn hung_turn(quiet: Duration) -> TurnResult {
    TurnResult {
        is_error: true,
        subtype: "error".into(),
        text: format!(
            "no output for {}: the agent was stopped",
            agent_support::span(quiet.as_millis() as u64)
        ),
        structured: None,
        denials: Vec::new(),
        usage: TurnUsage::default(),
        limit: None,
        background: 0,
        thought: 0,
        ends_on_tool: false,
        skills_read: Vec::new(),
    }
}

/// An error result that says the agent's sign-in failed (Claude's `Failed to authenticate:
/// OAuth session expired ...`), or that it could not save a refreshed token. A running agent
/// process keeps its old credentials, so the retry needs a new process.
/// ref: docs/tasks.md "Chat host"
pub fn auth_failed(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    // ^ Claude Code (2.1.316) names a real sign-in failure by its cause: "Failed to
    // authenticate: OAuth session expired and could not be refreshed", "OAuth token revoked",
    // "Please run /login", "Not logged in", "Invalid API key", or a 401. Its "Failed to
    // authenticate. API Error: <status>: <body>" wraps any 401 or 403 answer, also a 403 block
    // page ("Attention Required! | Cloudflare"), which no new sign-in fixes: the prefix alone
    // is no evidence. A refresh it could not finish says "Failed to refresh OAuth token: can't
    // save to the Keychain ..." (inside the boundary, always) or "... another Claude Code process
    // is refreshing it or exited mid-refresh" (2.1.332); its disk-full one is no sign-in failure.
    [
        "oauth session expired",
        "oauth token has expired",
        "oauth token revoked",
        "invalid api key",
        "please run /login",
        "not logged in",
        "api error: 401",
        "can't save to the keychain",
        "another claude code process is refreshing it",
    ]
    .iter()
    .any(|sign| text.contains(sign))
}

/// One text block the agent wrote in a turn, and whether a tool call came after it.
pub struct Block {
    pub text: String,
    pub tool_after: bool,
}

/// Add the text blocks of one model message to the turn's `said`, in order; each tool call
/// (`tool_use` in Claude, `toolCall` in Pi) marks the blocks before it. Empty text is no block.
pub fn note_blocks(said: &mut Vec<Block>, content: &[Value]) {
    for item in content {
        match item["type"].as_str() {
            Some("text") => said.extend(
                item["text"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .map(|text| Block {
                        text: text.to_string(),
                        tool_after: false,
                    }),
            ),
            Some("tool_use" | "toolCall") => {
                said.iter_mut().for_each(|block| block.tool_after = true)
            }
            _ => {}
        }
    }
}

/// The words of a turn, the reply: its text blocks in order, joined with a blank line, but the
/// progress lines the agent wrote while it worked (`progress_line`: one short line before a
/// tool call) are left out; they are logged as they come (`ChatEvent::Agent`). The last block
/// is always the reply, so a turn of only progress lines keeps its last. A block of `-` or
/// nothing is dropped, so a turn that ends in `-` has no words and stays quiet. With no block
/// seen, the stream's own `fallback` (Claude's `result`) is the text. ref: docs/tasks.md "Reply text"
pub fn turn_text(blocks: &[Block], fallback: String) -> String {
    if blocks.is_empty() {
        return fallback;
    }
    let last = blocks.len() - 1;
    blocks
        .iter()
        .enumerate()
        .map(|(at, block)| (at, block.text.trim(), block.tool_after))
        .filter(|(at, text, tool_after)| {
            *at == last || !(*tool_after && wsx_core::workspace::progress_line(text))
        })
        .map(|(_, text, _)| text)
        .filter(|text| !wsx_core::workspace::says_nothing(text))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Thinking shorter than this is no answer.
const THOUGHT_MIN_CHARS: usize = 100;

/// The characters of the `thinking` blocks among a message's content blocks.
pub fn thinking_chars(content: &[Value]) -> usize {
    content
        .iter()
        .filter(|item| item["type"] == "thinking")
        .filter_map(|item| item["thinking"].as_str())
        .map(|text| text.trim().chars().count())
        .sum()
}

impl TurnResult {
    /// What ended the turn, for its record (`stall::Turn`): an error's first line, else the
    /// result's kind.
    pub fn ended(&self) -> String {
        match self.text.lines().next().filter(|_| self.is_error) {
            Some(line) => line.to_string(),
            None => self.subtype.clone(),
        }
    }

    /// The turn thought far more than it said (twice its words, at least `THOUGHT_MIN_CHARS`;
    /// a `-` or empty reply has none): the answer may be in the thinking. Both adapters count
    /// the thinking, so one rule serves both; an error result is judged before (`on_result`). ref: docs/tasks.md "Reply text"
    pub fn answered_in_thinking(&self) -> bool {
        let said = if wsx_core::workspace::says_nothing(&self.text) {
            0
        } else {
            self.text.trim().chars().count()
        };
        self.thought >= THOUGHT_MIN_CHARS && self.thought >= 2 * said
    }

    /// No result and no model call: the agent's own turn for a background-task notification
    /// (a job that ended or was killed, also on a resume), which answers no message.
    pub fn answers_nothing(&self) -> bool {
        !self.is_error
            && self.structured.is_none()
            && self.usage.input_tokens == 0
            && self.usage.output_tokens == 0
    }
}

/// What one agent process runs with. Every role gets its launch from `Launch::new`.
/// ref: docs/tasks.md "Permissions"
pub struct Launch {
    pub cwd: PathBuf,
    pub model: String,
    /// Claude's `--effort`, Pi's `--thinking`; empty passes none. ref: docs/tasks.md "Agents"
    pub effort: String,
    /// The role's OS boundary over the whole agent process tree; the agent itself prompts
    /// for nothing.
    pub boundary: Boundary,
    /// JSON Schema of the final result, when the turn must end with structured output.
    pub schema: Option<Value>,
    pub instructions: String,
    /// Set on top of the adapter's kept environment.
    pub env: Vec<(String, std::ffi::OsString)>,
    /// Put first on `PATH`, so the agent's commands find this wsx build.
    pub path_prefix: Option<PathBuf>,
    /// A stand-in's one call: no tools and no stored conversation.
    pub minimal: bool,
}

impl Launch {
    pub fn new(cwd: &Path, boundary: Boundary, model: &str, instructions: String) -> Self {
        Self {
            cwd: cwd.to_path_buf(),
            model: model.to_string(),
            effort: String::new(),
            boundary,
            schema: None,
            instructions,
            env: Vec::new(),
            path_prefix: None,
            minimal: false,
        }
    }
}

/// One running agent process of a configured adapter (`tasks.agent.adapter`,
/// `tasks.chats.adapter`). ref: docs/tasks.md "Agents"
pub enum Agent {
    Claude(ClaudeAgent),
    Pi(PiAgent),
    OpenCode(OpenCodeAgent),
}

impl Agent {
    /// Start `adapter` on conversation `session`; `resume` says it exists already.
    /// `cost_base` is the session's last `session_cost_micro_usd`.
    pub fn spawn<E: Send + 'static>(
        adapter: &str,
        launch: &Launch,
        session: &str,
        resume: bool,
        cost_base: u64,
        events: Sender<E>,
        wrap: impl Fn(Option<AgentLine>) -> E + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(match adapter {
            "claude" => Self::Claude(ClaudeAgent::spawn(
                launch, session, resume, cost_base, events, wrap,
            )?),
            "pi" => Self::Pi(PiAgent::spawn(launch, session, cost_base, events, wrap)?),
            "opencode" => Self::OpenCode(OpenCodeAgent::spawn(
                launch, session, resume, cost_base, events, wrap,
            )?),
            other => bail!("no task adapter {other}"),
        })
    }

    /// Whether the agent's program file is another than the one this process started from,
    /// with the words for the log. Asked between turns only: a replaced agent is stopped and
    /// started again on the same conversation.
    pub fn replaced(&self) -> Option<String> {
        match self {
            Self::Claude(agent) => agent.process.replaced(),
            Self::Pi(agent) => agent.process.replaced(),
            Self::OpenCode(agent) => agent.process.replaced(),
        }
    }

    /// Send one user message; during a turn the agent takes it as a steer.
    pub fn send(&mut self, text: &str) -> Result<()> {
        match self {
            Self::Claude(agent) => agent.send(text),
            Self::Pi(agent) => agent.send(text),
            Self::OpenCode(agent) => agent.send(text),
        }
    }

    /// The next turns run on `model`; the conversation stays.
    pub fn set_model(&mut self, model: &str) -> Result<()> {
        match self {
            Self::Claude(agent) => agent.set_model(model),
            Self::Pi(agent) => agent.set_model(model),
            Self::OpenCode(agent) => agent.set_model(model),
        }
    }

    /// Stop the agent's whole process tree and reap it; dropping it does the same.
    pub fn stop(self) {
        match self {
            Self::Claude(agent) => drop(agent),
            Self::Pi(agent) => agent.stop(),
            Self::OpenCode(agent) => drop(agent),
        }
    }
}

/// What the agent about to start may do (`wsx_core::policy`): trust from its adapter and
/// the `ANTHROPIC_BASE_URL` in its environment `env`; its role's group cut down to the `may`
/// of each registry entry with its adapter and model (no entry or no list: all of the role's).
pub fn policy(
    role: policy::Role,
    adapter: &str,
    model: &str,
    env: &[(String, OsString)],
) -> policy::Policy {
    let base_url = env
        .iter()
        .find(|(name, _)| name == "ANTHROPIC_BASE_URL")
        .map(|(_, value)| value.as_os_str());
    let mut may: Option<Vec<policy::Capability>> = None;
    for entry in local::registry().iter().filter(|entry| {
        entry.adapter.as_deref() == Some(adapter) && entry.model.as_deref() == Some(model)
    }) {
        let Some(list) = entry.may.clone() else {
            continue;
        };
        // ^ Several entries for one model: it holds only what all of them pass.
        may = Some(match may {
            None => list,
            Some(have) => have.into_iter().filter(|cap| list.contains(cap)).collect(),
        });
    }
    policy::Policy::of(policy::trust(adapter, base_url), role, may.as_deref())
}

/// A registry agent a host can run headless.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub adapter: String,
    pub model: String,
}

pub use agent_support::account;

/// When `account` may be tried again: its usage limit or its failed sign-in on record, the
/// later of the two. ref: docs/tasks.md "Agents"
pub fn blocked_until(account: &str, now_ms: u64) -> Option<u64> {
    agent_support::limited_until(account, now_ms)
        .max(agent_support::sign_in_failed_until(account, now_ms))
}

/// Until when `account`'s failed sign-in holds it, if one is on record.
pub fn sign_in_failed_until(account: &str, now_ms: u64) -> Option<u64> {
    agent_support::sign_in_failed_until(account, now_ms)
}

/// Note that `account`'s sign-in failed, so every host skips it until the retry time returned
/// (unix ms), and the message when the record cannot be written. Claude's token is then tried
/// outside the boundary at once (`claude::probe_account`). ref: docs/tasks.md "Agents"
pub fn record_sign_in_failed(adapter: &str, model: &str, now_ms: u64) -> (u64, Option<String>) {
    let problem = agent_support::mark_sign_in_failed(&account(adapter, model), now_ms)
        .err()
        .map(|error| format!("cannot record the failed sign-in: {error:#}"));
    if adapter == "claude" {
        super::claude::probe_account();
    }
    (now_ms + agent_support::sign_in_retry_ms(), problem)
}

/// The first of `names` (the global `[[agents]]`) with a headless adapter and a model, and no
/// limit or failed sign-in on record on its account that may fill `role` (`AgentEntry::allows`). A name the
/// registry does not hold is skipped. `local`: only an entry whose model runs on this Mac (a
/// private chat's words reach no other). ref: docs/tasks.md "Agents", "Private chats"
pub fn fallback(names: &[String], now_ms: u64, role: policy::Role, local: bool) -> Option<Choice> {
    if names.is_empty() {
        return None;
    }
    let agents = local::registry();
    names.iter().find_map(|name| {
        let entry = agents.iter().find(|agent| &agent.name == name)?;
        if !entry.allows(role) {
            return None;
        }
        let adapter = entry.adapter.clone()?;
        let model = entry.model.clone()?;
        if local && !wsx_core::local::is_local(&adapter, &model) {
            return None;
        }
        blocked_until(&account(&adapter, &model), now_ms)
            .is_none()
            .then(|| Choice {
                name: name.clone(),
                adapter,
                model,
            })
    })
}

/// The agent that answers the owner while the lead's is held: the first of `names` that
/// fills the stand-in job, else the local floor when its endpoint answers. None: nobody
/// answers. `local`: a private chat's, which only an agent on this Mac answers: the floor
/// counts when its endpoint is on the loopback. ref: docs/tasks.md "Agents", "Private chats"
pub fn stand_in(names: &[String], now_ms: u64, local: bool) -> Option<Choice> {
    fallback(names, now_ms, policy::Role::Organizer, local).or_else(|| {
        floor::choice(now_ms)
            .filter(|floor| !local || wsx_core::local::is_local(&floor.adapter, &floor.model))
    })
}

/// When a host asks where it goes next. ref: docs/tasks.md "Agents"
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// A turn is about to start. A Claude limit on record does not stop it: the refusal costs
    /// nothing, and the limit queue orders the resumes.
    Turn,
    /// A wait on the own agent looks again: its record decides.
    Look,
}

/// Where a host goes. A host keeps its own agent for life: a limit or a failed sign-in is waited
/// out on it, never handed to another model (docs/tasks.md "Agents").
/// ref: docs/tasks.md "Agents"
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// On the own agent until (unix ms), looking again.
    Wait(u64),
    /// The own agent takes the turn.
    Stay,
}

/// The one rule of where a host goes, asked before every turn and at every look of a wait by
/// the task host and the chat host: `own` is the (adapter, model) the host runs on.
/// ref: docs/tasks.md "Agents"
pub fn next(own: (&str, &str), ask: Ask, now_ms: u64) -> Next {
    let account = account(own.0, own.1);
    let blocked = match ask {
        Ask::Look => blocked_until(&account, now_ms),
        Ask::Turn => agent_support::sign_in_failed_until(&account, now_ms).or_else(|| {
            (own.0 != "claude")
                .then(|| agent_support::limited_until(&account, now_ms))
                .flatten()
        }),
    };
    match blocked {
        Some(until_ms) => Next::Wait(until_ms),
        None => Next::Stay,
    }
}

/// The budget of an agent that has none set.
const DEFAULT_BUDGET_USD_PER_DAY: u32 = 10;

/// Count a turn's cost on its account. Past the day's budget the account counts as limited
/// until midnight, and the message says so. Claude's plan has no such bill, and a local model
/// costs nothing. ref: docs/tasks.md "Agents"
pub fn note_spend(adapter: &str, model: &str, micro_usd: u64, now_ms: u64) -> Option<String> {
    if adapter == "claude" || micro_usd == 0 {
        return None;
    }
    let account = account(adapter, model);
    // ^ A budget belongs to the account: the smallest any of its agents sets.
    let budget = wsx_core::config::global::GlobalConfig::load()
        .ok()
        .and_then(|(config, _)| {
            config
                .agents
                .iter()
                .filter(|agent| match (&agent.adapter, &agent.model) {
                    (Some(adapter), Some(model)) => self::account(adapter, model) == account,
                    _ => false,
                })
                .filter_map(|agent| agent.budget_usd_per_day)
                .min()
        })
        .unwrap_or(DEFAULT_BUDGET_USD_PER_DAY);
    let today = agent_support::local_midnight_ms(now_ms);
    let spent = match agent_support::add_spend(&account, today, micro_usd) {
        Ok(spent) => spent,
        Err(error) => return Some(format!("cannot record the spend: {error:#}")),
    };
    if spent < u64::from(budget) * 1_000_000 {
        return None;
    }
    let midnight = agent_support::local_midnight_ms(today + 26 * 3_600_000);
    match agent_support::mark_limited(&account, midnight, now_ms, false, None) {
        Ok(()) => Some(format!(
            "{account} spent {} of its {budget} USD for today: limited until midnight",
            agent_support::usd(spent)
        )),
        Err(error) => Some(format!("cannot record the budget: {error:#}")),
    }
}

/// Longest stdout line the host reads; a longer one (a huge tool result) is skipped.
const MAX_LINE_BYTES: u64 = 4 * 1024 * 1024;

/// Hand each line of an agent's output to `each` (false stops), to the end of the stream.
/// A line over `MAX_LINE_BYTES` is dropped in buffer-sized steps, never held.
/// A read error ends the stream too and comes back, so the reader can say why.
pub(super) fn read_lines(
    source: impl Read,
    mut each: impl FnMut(&[u8]) -> bool,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(source);
    loop {
        let mut line = Vec::new();
        match (&mut reader)
            .take(MAX_LINE_BYTES)
            .read_until(b'\n', &mut line)?
        {
            0 => return Ok(()),
            length if !line.ends_with(b"\n") && length as u64 >= MAX_LINE_BYTES => {
                if !skip_line(&mut reader)? {
                    return Ok(());
                }
            }
            _ => {
                if !each(&line) {
                    return Ok(());
                }
            }
        }
    }
}

/// `read_lines` over an agent's stdout: each JSON line goes to `each`; a line that is no JSON
/// is skipped.
pub(super) fn read_json_lines(
    stdout: impl Read,
    mut each: impl FnMut(Value) -> bool,
) -> std::io::Result<()> {
    read_lines(stdout, |line| {
        serde_json::from_slice::<Value>(line).map_or(true, &mut each)
    })
}

/// The reader thread's end: a read error is said first, so the log tells why the stream
/// ended. The host then drops the agent, which stops its whole tree and reaps it.
pub(super) fn end_stream<E>(
    events: &Sender<E>,
    wrap: &impl Fn(Option<AgentLine>) -> E,
    read: std::io::Result<()>,
) {
    if let Err(error) = read {
        let text = format!("cannot read the agent's output: {error}; the host stops it");
        let _ = events.send(wrap(Some(AgentLine::Progress { text, said: false })));
    }
    let _ = events.send(wrap(None));
}

/// Lines that wait for a slow agent's stdin before `write` refuses the next one.
const INPUT_LINES: usize = 64;
static SPAWNED: AtomicU64 = AtomicU64::new(0);

/// The file an agent program resolves to: its first match on the search folders, through
/// symlinks (`~/.local/bin/claude` points into `versions/<version>`), with its size and
/// modification time, so an update in place counts too.
#[derive(PartialEq)]
struct Binary {
    path: PathBuf,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Binary {
    fn find(program: &str, search: &[PathBuf]) -> Option<Self> {
        let path = search
            .iter()
            .map(|dir| dir.join(program))
            .find(|path| path.is_file())?
            .canonicalize()
            .ok()?;
        let meta = path.metadata().ok()?;
        Some(Self {
            path,
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// One agent process. It leads its own process group, a thread writes its stdin so a hung
/// agent cannot block the host, and dropping it stops its whole tree and reaps it.
/// ref: docs/tasks.md "Agents"
pub(super) struct AgentProcess {
    child: Child,
    input: Option<SyncSender<Vec<u8>>>,
    /// `WSX_AGENT_TREE=<value>` as it stands in each tree process's environment.
    marker: Vec<u8>,
    program: &'static str,
    /// The file `program` was started from, and the folders it was looked up in.
    binary: Option<Binary>,
    search: Vec<PathBuf>,
    /// A strict agent's route to its remote provider; it ends after the agent's tree.
    _egress: Option<Egress>,
}

impl AgentProcess {
    /// Start `program` with `args` in the launch's boundary, folder and environment: `kept`
    /// names the host variables it keeps, `env` adds the adapter's own. `stderr`: inherited,
    /// or piped for the adapter to read (`take_stderr`).
    pub(super) fn spawn(
        launch: &Launch,
        program: &'static str,
        args: Vec<OsString>,
        kept: &[&str],
        env: &[(&str, &str)],
        stderr: Stdio,
    ) -> Result<(Self, ChildStdout)> {
        Self::spawn_target(launch, program, None, args, kept, env, stderr)
    }

    /// Like `spawn`, from an exact executable file (for example `~/.opencode/bin/opencode`, which
    /// is not on a service's `PATH`).
    pub(super) fn spawn_path(
        launch: &Launch,
        program: &'static str,
        executable: &Path,
        args: Vec<OsString>,
        kept: &[&str],
        env: &[(&str, &str)],
        stderr: Stdio,
    ) -> Result<(Self, ChildStdout)> {
        Self::spawn_target(launch, program, Some(executable), args, kept, env, stderr)
    }

    fn spawn_target(
        launch: &Launch,
        program: &'static str,
        executable: Option<&Path>,
        args: Vec<OsString>,
        kept: &[&str],
        env: &[(&str, &str)],
        stderr: Stdio,
    ) -> Result<(Self, ChildStdout)> {
        let target: &std::ffi::OsStr =
            executable.map_or_else(|| std::ffi::OsStr::new(program), Path::as_os_str);
        // ^ The host's boundary confines the agent; the adapter only adds its own argv.
        let mut command = launch.boundary.command(target)?;
        command.args(args).env_clear();
        let egress = launch.boundary.egress()?;
        let strict = launch.boundary.policy().strict();
        for name in kept {
            // ^ A strict agent's proxy is its egress proxy (set below); the host's own is not reachable.
            if strict && name.to_ascii_lowercase().ends_with("_proxy") {
                continue;
            }
            // ^ An untrusted agent holds no model key but its own provider's: `env` would print them.
            if launch.boundary.policy().strict()
                && name.ends_with("_API_KEY")
                && launch.boundary.provider_key() != Some(name)
            {
                continue;
            }
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        // ^ The folders the program is looked up in: the prefix first, as the agent's own PATH.
        let search: Vec<PathBuf> = executable
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .into_iter()
            .chain(launch.path_prefix.iter().cloned())
            .chain(
                std::env::var_os("PATH")
                    .iter()
                    .flat_map(std::env::split_paths),
            )
            .collect();
        if launch.path_prefix.is_some() {
            command.env("PATH", std::env::join_paths(&search)?);
        }
        for (name, value) in &launch.env {
            command.env(name, value);
        }
        // ^ No terminal to edit in: `git rebase --continue` and `git commit` keep their message.
        command.env("GIT_EDITOR", "true");
        for (name, value) in env {
            command.env(name, value);
        }
        if let Some(egress) = &egress {
            let url = egress.url();
            for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
                command.env(name, &url);
            }
            for name in ["NO_PROXY", "no_proxy"] {
                command.env(name, "127.0.0.1,localhost,::1");
            }
        }
        let tree = format!(
            "{}-{}",
            std::process::id(),
            SPAWNED.fetch_add(1, Ordering::Relaxed)
        );
        command.env(TREE_ENV, &tree);
        // ^ Its own group: a stop reaches the tool processes in it and never the host.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command
            .current_dir(&launch.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .with_context(|| {
                let shown = executable
                    .map_or_else(|| program.to_string(), |path| path.display().to_string());
                format!("cannot start {shown}; is it on PATH?")
            })?;
        guard_from_outside(child.id() as libc::pid_t, &tree);
        let mut process = Self {
            child,
            input: None,
            marker: format!("{TREE_ENV}={tree}").into_bytes(),
            program,
            binary: Binary::find(program, &search),
            search,
            _egress: egress,
        };
        let mut stdin = process
            .child
            .stdin
            .take()
            .context("the agent has no stdin")?;
        let stdout = process
            .child
            .stdout
            .take()
            .context("the agent has no stdout")?;
        let (input, lines) = sync_channel::<Vec<u8>>(INPUT_LINES);
        // ^ Ends when the sender is dropped, which closes stdin, or when a write fails.
        std::thread::spawn(move || {
            for line in lines {
                if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        process.input = Some(input);
        Ok((process, stdout))
    }

    /// How the file `program` names now differs from the one this process started from, in the
    /// words of the log line (`2.1.316 -> 2.1.326`). None when it is the same, or when either
    /// lookup finds nothing (an update in the middle of its swap): the next turn looks again.
    pub(super) fn replaced(&self) -> Option<String> {
        let old = self.binary.as_ref()?;
        let new = Binary::find(self.program, &self.search)?;
        if *old == new {
            return None;
        }
        let name = |binary: &Binary| {
            binary
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        };
        Some(match (name(old), name(&new)) {
            (Some(a), Some(b)) if old.path != new.path => format!("{a} -> {b}"),
            _ => format!("{} changed in place", new.path.display()),
        })
    }

    /// The piped stderr, once; none when it is inherited.
    pub(super) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// Queue one JSON line for the agent's stdin; never waits for the agent to read it.
    pub(super) fn write(&self, value: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(value)?;
        line.push(b'\n');
        let input = self.input.as_ref().context("the agent is stopped")?;
        match input.try_send(line) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => bail!(
                "{} does not read its input: {INPUT_LINES} lines wait",
                self.program
            ),
            Err(TrySendError::Disconnected(_)) => bail!("cannot write to {}", self.program),
        }
    }

    /// Send one raw message and close the agent's stdin: `opencode run` reads a prompt to EOF.
    pub(super) fn write_text_and_close(&mut self, text: &str) -> Result<()> {
        let input = self.input.as_ref().context("the agent is stopped")?;
        match input.try_send(text.as_bytes().to_vec()) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => bail!(
                "{} does not read its input: {INPUT_LINES} lines wait",
                self.program
            ),
            Err(TrySendError::Disconnected(_)) => bail!("cannot write to {}", self.program),
        }
        self.input.take();
        Ok(())
    }
}

/// Start the process that ends this agent's tree when the host dies without stopping it. A host
/// closed with its pane gets SIGKILL and no time (`Terminal::terminate`): the drop below never
/// runs, and an agent in its own group would carry on its turn, with the tools it started, in
/// the task's copy.
fn guard_from_outside(leader: libc::pid_t, tree: &str) {
    let args = [
        "task".to_string(),
        "agent-guard".to_string(),
        std::process::id().to_string(),
        leader.to_string(),
        tree.to_string(),
    ];
    let started = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .map_err(anyhow::Error::from)
        .and_then(|null| {
            super::hosting::spawn_wsx(&args.each_ref().map(String::as_str), null, None)
        });
    if let Err(error) = started {
        eprintln!("cannot guard the agent from outside: {error:#}");
    }
}

/// `wsx task agent-guard`: waits until the host is gone or the agent's leader has ended, which
/// the host's drop below does itself. A host that is gone stopped nothing: the guard stops what
/// carries the agent's mark, as the drop does.
pub fn guard(host: libc::pid_t, leader: libc::pid_t, tree: &str) -> Result<()> {
    let gone = |pid: libc::pid_t| {
        // SAFETY: signal 0 only asks whether the process exists; EPERM means it does.
        (unsafe { libc::kill(pid, 0) }) == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    };
    while !gone(host) {
        if gone(leader) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let marker = format!("{TREE_ENV}={tree}").into_bytes();
    wsx_core::process::stop_found(
        |_, env| env.contains(&marker.as_slice()),
        wsx_core::process::STOP_GRACE,
    );
    Ok(())
}

/// Close stdin, SIGTERM the tree, give the leader `STOP_GRACE` to end, SIGKILL what is left,
/// then reap the leader. The tree is the leader's group, the processes that carry the mark and
/// the processes descended from the leader or from them, taken before the first signal (an
/// agent that ends leaves its children to init); the group has not been reaped yet, so its
/// ID is still the leader's own.
impl Drop for AgentProcess {
    fn drop(&mut self) {
        let leader = self.child.id() as libc::pid_t;
        let marker = &self.marker;
        let tree = || Tree::find(&[leader], |_, env| env.contains(&marker.as_slice()));
        // ^ Before stdin closes: an agent that reads its end ends at once, and the scan takes
        // long enough for it to end before the SIGTERM it should have got.
        let first = tree();
        drop(self.input.take());
        wsx_core::process::signal_group(leader, libc::SIGTERM);
        first.signal(libc::SIGTERM);
        let deadline = Instant::now() + wsx_core::process::STOP_GRACE;
        while !exited(leader) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        // ^ The set again: a tool the agent started while it ended is in it.
        wsx_core::process::signal_group(leader, libc::SIGKILL);
        first.signal(libc::SIGKILL);
        tree().signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}

/// The leader has ended. `WNOWAIT` leaves it a zombie, so its pid and group cannot be
/// reused before the SIGKILL.
fn exited(pid: libc::pid_t) -> bool {
    // SAFETY: a zeroed siginfo_t is valid, and waitid writes only into it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    if unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) } != 0 {
        return true;
    }
    #[cfg(target_os = "macos")]
    let ended = info.si_pid;
    // SAFETY: waitid filled the struct.
    #[cfg(not(target_os = "macos"))]
    let ended = unsafe { info.si_pid() };
    ended != 0
}

/// Drop the rest of an oversized line one buffer at a time. Returns false at end of input.
fn skip_line(reader: &mut impl BufRead) -> std::io::Result<bool> {
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(false);
        }
        match buffer.iter().position(|byte| *byte == b'\n') {
            Some(end) => {
                reader.consume(end + 1);
                return Ok(true);
            }
            None => {
                let length = buffer.len();
                reader.consume(length);
            }
        }
    }
}

/// A random version 4 UUID for a new conversation.
pub fn new_session_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .context("cannot read /dev/urandom")?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private chat's stand-in is never a remote agent: the entry that stands in for it runs
    /// its model on this Mac, and with none such there is no stand-in (the floor's endpoint
    /// does not answer here). Each test is a process of its own (nextest), so it sets its
    /// environment. ref: docs/tasks.md "Private chats"
    #[test]
    fn a_private_chats_stand_in_runs_on_this_mac() {
        let _tmp_home = tempfile::tempdir().unwrap();
        let home = _tmp_home.path().to_path_buf();
        std::fs::create_dir_all(home.join("config")).unwrap();
        std::fs::create_dir_all(home.join("pi")).unwrap();
        std::fs::write(
            home.join("pi/models.json"),
            r#"{"providers":{"lan":{"baseUrl":"http://127.0.0.1:9/v1"},"far":{"baseUrl":"https://models.example.com/v1"}}}"#,
        )
        .unwrap();
        let entry = |name: &str, model: &str| {
            format!("[[agents]]\nname = \"{name}\"\ncommand = [\"pi\"]\nadapter = \"pi\"\nmodel = \"{model}\"\nmay = [\"answer\"]\n")
        };
        std::fs::write(
            home.join("config/config-v2.toml"),
            entry("far", "far/m") + &entry("near", "lan/m"),
        )
        .unwrap();
        // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
        unsafe {
            std::env::set_var("WSX_HOME", &home);
            std::env::set_var("PI_CODING_AGENT_DIR", home.join("pi"));
            std::env::set_var("LOCAL_MODEL_URL", "http://127.0.0.1:9");
        }
        let names: Vec<String> = ["far", "near"].map(String::from).to_vec();
        let name = |choice: Option<Choice>| choice.map(|choice| choice.name);
        // ^ An ordinary chat takes the first that fills the job; a private one skips the remote.
        assert_eq!(name(stand_in(&names, 0, false)), Some("far".into()));
        assert_eq!(name(stand_in(&names, 0, true)), Some("near".into()));
        assert_eq!(name(stand_in(&names[..1], 0, true)), None);
    }
}
