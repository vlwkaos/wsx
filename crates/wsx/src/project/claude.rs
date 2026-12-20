#![allow(dead_code)]
//! Claude worker adapter: one `claude -p` process with stream JSON on stdin and stdout.
//! ref: docs/tasks.md "Claude adapter"; knowledge "Headless Worker Transport"

use super::agent::{
    end_stream, note_blocks, read_json_lines, thinking_chars, turn_text, AgentLine, AgentProcess,
    Block, Launch, TurnResult, UsageLimit,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use wsx_core::agent::{TurnUsage, AGENT_ENV};
use wsx_core::config::global::GlobalConfig;
use wsx_core::model::workspace::WorkflowStep;
use wsx_core::policy::Role;
use wsx_core::workspace::clip;
use wsx_core::workspace::now_unix_ms;
use wsx_core::workspace::LINE_CHARS;

const PROGRESS_CHARS: usize = 160;

pub struct ClaudeAgent {
    pub(super) process: AgentProcess,
    /// Control requests sent, for their ids.
    requests: u64,
}

/// The link to the owner's skills in a task's or chat's folder. The name stays from the Claude
/// plugin it was: a resumed conversation's prompt names this path.
const SKILLS_LINK: &str = "skills-plugin/skills";
/// The project's own skills (`wsx_core::skill`), copied into a task's or chat's folder at each
/// launch: only the ones in the index that pass the content check.
const PROJECT_SKILLS: &str = "skills-plugin/project-skills";

/// The agent account of the project at `project`: its profile's `CLAUDE_CONFIG_DIR`, None
/// for the host's own. A config wsx cannot read stops the start: a guess could pick the
/// wrong account. ref: docs/configuration.md "Profiles"
pub(super) fn config_root(project: &Path) -> Result<Option<PathBuf>> {
    let (config, warning) = GlobalConfig::load()?;
    if let Some(warning) = warning {
        anyhow::bail!("wsx config: {warning}");
    }
    config.claude_config_dir(project)
}

/// The owner's skills folder: `<root>/skills` of the account's folder `root`, else
/// `$CLAUDE_CONFIG_DIR/skills` or `~/.claude/skills`. None when it is not there.
pub(super) fn owner_skills(root: Option<&Path>) -> Option<PathBuf> {
    root.map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| dirs::home_dir().map(|home| home.join(".claude")))
        .map(|root| root.join("skills"))
        .filter(|skills| skills.is_dir())
}

/// How every agent reaches the owner's skills. It runs with project and local settings only,
/// which load no user skill, and gets no skill listing: `<folder>/skills-plugin/skills` links
/// `owner_skills`, whose `SKILL.md` files it reads by hand. The link, or none when the owner
/// has no skills. ref: docs/tasks.md "Skills"
pub(super) fn skills_link(folder: &Path, root: Option<&Path>) -> Result<Option<PathBuf>> {
    use std::os::unix::fs::{symlink, DirBuilderExt};
    let Some(skills) = owner_skills(root) else {
        return Ok(None);
    };
    let link = folder.join(SKILLS_LINK);
    let parent = link.parent().unwrap_or(folder);
    // ^ The agent writes its folder, the host writes here outside the boundary: a link in the
    // parent's place would lead the removal below to any folder named `skills`.
    if parent
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_symlink())
    {
        std::fs::remove_file(parent)
            .with_context(|| format!("cannot replace {}", parent.display()))?;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .with_context(|| format!("cannot create {}", parent.display()))?;
    // ^ A task from before every agent got every skill may hold a folder of links here.
    if link.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        std::fs::remove_dir_all(&link)
            .with_context(|| format!("cannot replace {}", link.display()))?;
    }
    match std::fs::read_link(&link) {
        Ok(target) if target == skills => return Ok(Some(link)),
        Ok(_) => std::fs::remove_file(&link)
            .with_context(|| format!("cannot replace {}", link.display()))?,
        Err(_) if link.symlink_metadata().is_ok() => {
            anyhow::bail!("{} is not a link to the owner's skills", link.display())
        }
        Err(_) => {}
    }
    symlink(&skills, &link).with_context(|| format!("cannot link {}", link.display()))?;
    Ok(Some(link))
}

/// The project's skills as the folder `folder` gets them: `current/` of the project's skill
/// store (served after the content check) copied to `skills-plugin/project-skills`, replacing
/// what a launch before left. None when the project has none. ref: docs/skills.md "Delivery"
pub(super) fn project_skills(
    folder: &Path,
    (id, name, root): (&str, &str, &Path),
) -> Option<PathBuf> {
    use wsx_core::skill::SkillStore;
    let dest = folder.join(PROJECT_SKILLS);
    // ^ The agent writes its folder, the host writes here outside the boundary: a link in the
    // parent's place would lead the removal below to any folder named `project-skills`.
    if let Some(parent) = dest.parent() {
        if parent
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_symlink())
        {
            std::fs::remove_file(parent).ok()?;
        }
    }
    let _ = std::fs::remove_dir_all(&dest);
    let settings = crate::cli::load_config()
        .map(|c| c.skills)
        .unwrap_or_default();
    let store = SkillStore::open(id, name, root, settings, super::owner_skill_names()).ok()?;
    store.serve().ok()?;
    let mut any = false;
    for entry in std::fs::read_dir(store.current_dir()).ok()?.flatten() {
        let text = std::fs::read(entry.path().join("SKILL.md")).ok()?;
        let target = dest.join(entry.file_name());
        wsx_core::fs_util::private_dir(&target).ok()?;
        std::fs::write(target.join("SKILL.md"), text).ok()?;
        any = true;
    }
    any.then_some(dest)
}

/// The sentence of an agent's instructions about the skills behind `link` (`skills_link`) and
/// the project's own (`project_skills`): their names only.
pub(super) fn skills_note(link: Option<&Path>, project: Option<&Path>) -> String {
    let mut note = match link {
        Some(link) => format!(
            "The owner's skills are not listed: read `{}/<name>/SKILL.md` when one fits. Skills: {}. ",
            link.display(),
            skill_names(link).join(", ")
        ),
        None => String::new(),
    };
    if let Some(project) = project {
        note.push_str(&format!(
            "This project's own skills, written for it: read `{}/<name>/SKILL.md` when one fits. \
             Project skills: {}. ",
            project.display(),
            skill_names(project).join(", ")
        ));
    }
    note
}

/// The names of the skills in the folder `skills`, sorted: the folders that hold a `SKILL.md`.
pub(super) fn skill_names(skills: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(skills)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("SKILL.md").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// A step's prompt as the owner reads it: each `owner:<name>` skill is `/<name>`.
pub(super) fn shown_prompt(step: &WorkflowStep) -> String {
    let names: Vec<String> = step.skills().into_iter().map(String::from).collect();
    written(&step.prompt, &names, "/")
}

/// A prompt the owner typed, as a step stores it: `/<name>` of a skill the owner has is
/// `owner:<name>`, what `WorkflowStep::skills` reads.
pub(super) fn stored_prompt(prompt: &str, root: Option<&Path>) -> String {
    let names = owner_skills(root).map_or_else(Vec::new, |folder| skill_names(&folder));
    written(prompt, &names, "owner:")
}

fn written(prompt: &str, names: &[String], mark: &str) -> String {
    mentions(prompt, names)
        .into_iter()
        .map(|(words, found)| match found {
            Mark::Skill(name) => format!("{mark}{name}"),
            _ => words.to_string(),
        })
        .collect()
}

/// The folder of the owner's skills behind the link in the task folder `folder`.
pub(super) fn skills_dir(folder: &Path) -> PathBuf {
    folder.join(SKILLS_LINK)
}

/// The folder of the project's skills in the task folder `folder`.
pub(super) fn project_skills_dir(folder: &Path) -> PathBuf {
    folder.join(PROJECT_SKILLS)
}

/// The files of the skills `names` behind the link in the task folder `folder`, those the
/// owner has.
pub(super) fn skill_files(folder: &Path, names: &[&str]) -> Vec<PathBuf> {
    let link = folder.join(SKILLS_LINK);
    let files = names.iter().map(|name| link.join(name).join("SKILL.md"));
    files.filter(|file| file.is_file()).collect()
}

/// The skill a file read names, by the path the agent's instructions give: how an adapter's
/// stream shows that the agent took up a skill. ref: docs/tasks.md "Workflow"
pub(super) fn skill_read(path: &str) -> Option<&str> {
    let file = Path::new(path);
    let skill = file.parent().filter(|_| file.ends_with("SKILL.md"))?;
    let listed = skill.parent()?;
    (listed.ends_with(SKILLS_LINK) || listed.ends_with(PROJECT_SKILLS))
        .then(|| skill.file_name()?.to_str())?
}

impl ClaudeAgent {
    /// Start the agent. `resume` names a conversation that already exists;
    /// otherwise `session` becomes the new conversation's ID.
    /// `cost_base` is the session's last `session_cost_micro_usd`, which a resumed process
    /// counts on from.
    pub fn spawn<E: Send + 'static>(
        launch: &Launch,
        session: &str,
        resume: bool,
        cost_base: u64,
        events: Sender<E>,
        wrap: impl Fn(Option<AgentLine>) -> E + Send + 'static,
    ) -> Result<Self> {
        let (process, stdout) = AgentProcess::spawn(
            launch,
            "claude",
            claude_args(launch, session, resume),
            AGENT_ENV,
            &[("BASH_MAX_OUTPUT_LENGTH", BASH_MAX_OUTPUT)],
            std::process::Stdio::inherit(),
        )?;
        std::thread::spawn(move || {
            // ^ The account's newest limit state, for the usage views; a failed write only
            // leaves the last one. ref: docs/tasks.md "Usage"
            let limit = |info: &Value| {
                let _ = wsx_core::agent::note_rate_limit("claude", info, now_unix_ms());
                // ^ A call went through: a limit on record has lifted early.
                if rate_allows(info) {
                    wsx_core::agent::clear_limit("claude");
                }
            };
            let read = read_stream(stdout, cost_base, limit, |line| {
                events.send(wrap(Some(line))).is_ok()
            });
            end_stream(&events, &wrap, read);
        });
        Ok(Self {
            process,
            requests: 0,
        })
    }

    /// Send one user message. During a turn Claude takes it as a steer.
    pub fn send(&mut self, text: &str) -> Result<()> {
        self.write(&json!({
            "type": "user",
            "message": { "role": "user", "content": text },
        }))
    }

    /// The next turns run on `model`; the conversation stays. The SDK's `setModel` sends
    /// this control request; a refusal comes back as a progress line.
    /// ref: https://code.claude.com/docs/en/agent-sdk/typescript ("setModel")
    pub fn set_model(&mut self, model: &str) -> Result<()> {
        self.requests += 1;
        self.write(&json!({
            "type": "control_request",
            "request_id": format!("wsx-{}", self.requests),
            "request": { "subtype": "set_model", "model": model },
        }))
    }

    fn write(&mut self, value: &Value) -> Result<()> {
        self.process.write(value)
    }
}

/// Tool schemas no wsx agent calls. Each one rides in every model call of every conversation:
/// a disallowed tool leaves the request's tool list, and these with Agent were 7.4k of a fresh
/// request's 32k tokens (a `claude -p` call with and without `--disallowedTools`, 2026-11-15).
/// No subagents: on 2026-11-28, 39 subagents of six tasks were 80% of the workers' tokens
/// (transcripts: 241M cache reads against 56M for the six main conversations), each Explore or
/// general-purpose one about 6M and each fork starting at 149k. The host's review job is the
/// independent reader. ref: docs/tasks.md "Claude adapter"
const NEVER_TOOLS: &str = "Agent,Workflow,ScheduleWakeup,ReportFindings";
/// The longest Bash output Claude keeps in the conversation (characters; Claude Code's own default
/// is 30,000): a file read or a log through Bash is a third of a conversation's growth, and every
/// later call reads it again. About 2k tokens, the cap the replay measured.
const BASH_MAX_OUTPUT: &str = "8000";

/// Claude's argv: stream JSON both ways, no prompt for any tool (`bypassPermissions`: the
/// boundary decides), and only project and local settings.
fn claude_args(launch: &Launch, session: &str, resume: bool) -> Vec<std::ffi::OsString> {
    // ^ Agent commits carry no AI attribution; `attribution` replaced `includeCoAuthoredBy`,
    // which older builds still read.
    let mut settings =
        json!({ "attribution": { "commit": "", "pr": "" }, "includeCoAuthoredBy": false });
    // ^ No agent loads Claude's auto memory: its index of past tasks was 27% of a worker's first
    // call, and 7 of 20 workers read one of its files (measured 2026-11; docs/tasks.md "Agents").
    settings["autoMemoryEnabled"] = json!(false);
    let role = launch.boundary.policy().role;
    if role.chat() && role != Role::Lead {
        // ^ The owner's CLAUDE.md files (user, project and the folders above it) are 7K to 14K
        // tokens at the start of every fresh conversation; the instructions carry the rules a
        // chat that only talks and runs tasks needs. A 12-turn blind replay judged its decisions
        // no worse. The trusted lead edits the main checkout itself, so it reads them as a plain
        // session does (docs/tasks.md "Lead").
        settings["claudeMdExcludes"] =
            json!(["**/CLAUDE.md", "**/CLAUDE.local.md", "**/AGENTS.md"]);
    }
    let mut args: Vec<std::ffi::OsString> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--setting-sources",
        "project,local",
        "--permission-mode",
        "bypassPermissions",
        // ^ No agent gets the Skill tool or the skill listing, 30 KB of every fresh
        // conversation: its instructions name the owner's skills (`skills_note`).
        "--disable-slash-commands",
        "--model",
        &launch.model,
        "--append-system-prompt",
        &launch.instructions,
        "--settings",
        &settings.to_string(),
        if resume { "--resume" } else { "--session-id" },
        session,
    ]
    .map(Into::into)
    .to_vec();
    if !launch.effort.is_empty() {
        args.extend(["--effort".into(), (&launch.effort).into()]);
    }
    if let Some(schema) = &launch.schema {
        args.extend(["--json-schema".into(), schema.to_string().into()]);
    }
    args.extend(["--disallowedTools".into(), NEVER_TOOLS.into()]);
    args
}

/// Read one process's stdout to its end, handing each parsed line to `send` (false stops)
/// and each `rate_limit_info` to `limit`. The reader thread and `stream_tests.rs` both run this.
pub(super) fn read_stream(
    stdout: impl Read,
    cost_base: u64,
    mut limit: impl FnMut(&Value),
    mut send: impl FnMut(AgentLine) -> bool,
) -> std::io::Result<()> {
    let mut turns = Turns {
        cost_base,
        ..Turns::default()
    };
    read_json_lines(stdout, |value| {
        if value["type"] == "rate_limit_event" {
            limit(&value["rate_limit_info"]);
        }
        let before = turns.context;
        let line = parse_line(&value, &mut turns);
        // ^ A main-conversation call's size, as it comes: the host bounds a turn by it. A line
        // without usage says nothing of the context, as a result without one (`on_result`).
        // ref: docs/tasks.md "Context rotation"
        let size = turns.context.filter(|&tokens| {
            tokens > 0 && value["type"] == "assistant" && turns.context != before
        });
        size.is_none_or(|tokens| send(AgentLine::Context(tokens))) && line.is_none_or(&mut send)
    })
}

/// What the reader keeps across the lines of one process.
/// ref: https://code.claude.com/docs/en/headless (stream-json `assistant` and `result`)
#[derive(Default)]
struct Turns {
    /// The session's `total_cost_usd` at its previous result, in micro USD.
    cost_base: u64,
    /// The context and model of the turn's last model call so far.
    context: Option<u64>,
    model: String,
    /// The turn's main-conversation calls so far, and the last one's message id.
    calls: u32,
    call_id: Option<String>,
    /// `resetsAt` and `rateLimitType` of the last rejected `rate_limit_info` before the result.
    resets_at: Option<u64>,
    window: Option<String>,
    /// The live background jobs of the last `background_tasks_changed`, its `ambient` ones
    /// (Claude's own) left out. None are announced at startup, so a process starts at 0.
    background: usize,
    /// The turn's main-conversation text blocks so far, in order: `result` holds the last one.
    said: Vec<Block>,
    /// The characters of the turn's main-conversation thinking so far.
    thought: usize,
    /// The skills the turn `Read` by path.
    skills_read: Vec<String>,
}

impl Turns {
    /// A main-conversation `assistant` line carries the usage of its own model call; a
    /// subagent's (`parent_tool_use_id` set) is another context. Claude writes one line per
    /// content block, each with its call's message id: a line without one is its own call.
    fn note_call(&mut self, value: &Value) {
        if is_subagent(value) {
            return;
        }
        let id = value
            .pointer("/message/id")
            .and_then(Value::as_str)
            .map(str::to_string);
        if id.is_none() || id != self.call_id {
            self.calls += 1;
        }
        self.call_id = id;
        if let Some(usage) = value.pointer("/message/usage") {
            self.context = Some(context_of(usage));
        }
        if let Some(model) = value.pointer("/message/model").and_then(Value::as_str) {
            self.model = model.to_string();
        }
    }

    /// A rejected `rate_limit_info`, on a `rate_limit_event` or an API error's `assistant`
    /// line, names when the limit resets.
    fn note_limit(&mut self, info: Option<&Value>) {
        let Some(info) = info.filter(|info| info["status"] == "rejected") else {
            return;
        };
        // ^ The top-level `resetsAt` and `rateLimitType` are the representative claim's (Claude
        // Code copies the `anthropic-ratelimit-unified-representative-claim` and `-reset`
        // headers), which can be a window that still allows calls: a 7-day reset days ahead
        // was taken for a 5-hour limit. The binding window is one of `unifiedWindows` with
        // `status: rejected`; with several, the limit lifts when the last of them resets.
        let binding = info["unifiedWindows"].as_object().and_then(|windows| {
            windows
                .iter()
                .filter(|(_, window)| window["status"] == "rejected")
                .filter_map(|(name, window)| window["resetsAt"].as_u64().map(|at| (at, name)))
                .max()
        });
        if let Some((at, name)) = binding {
            self.resets_at = Some(at);
            self.window = Some(name.clone());
            return;
        }
        if let Some(at) = info.get("resetsAt").and_then(Value::as_u64) {
            self.resets_at = Some(at);
        }
        if let Some(window) = info.get("rateLimitType").and_then(Value::as_str) {
            self.window = Some(window.to_string());
        }
    }
}

fn is_subagent(value: &Value) -> bool {
    value
        .get("parent_tool_use_id")
        .is_some_and(|parent| !parent.is_null())
}

/// Input, cache read and cache write tokens of one `usage` object.
fn context_of(usage: &Value) -> u64 {
    [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ]
    .iter()
    .filter_map(|name| usage.get(name).and_then(Value::as_u64))
    .sum()
}

fn parse_line(value: &Value, turns: &mut Turns) -> Option<AgentLine> {
    match value.get("type")?.as_str()? {
        "system" if value.get("subtype")?.as_str()? == "init" => Some(AgentLine::Init(
            value.get("session_id")?.as_str()?.to_string(),
        )),
        "system" if value.get("subtype")?.as_str()? == "background_tasks_changed" => {
            turns.background = value
                .get("tasks")?
                .as_array()?
                .iter()
                .filter(|task| task["ambient"] != true)
                .count();
            None
        }
        "rate_limit_event" => {
            turns.note_limit(value.get("rate_limit_info"));
            None
        }
        "assistant" => {
            turns.note_call(value);
            turns.note_limit(value.pointer("/api_error_params/rate_limit_info"));
            // ^ The limit's own words are no progress: the host says when it resumes.
            if value["api_error"] == "usage_limit_reached" {
                return None;
            }
            let content = value.pointer("/message/content")?.as_array()?;
            turns
                .skills_read
                .extend(content.iter().filter_map(read_skill));
            // ^ An API error's words are the result's reason, not a reply; a subagent's are no
            // reply of this conversation.
            if !is_subagent(value) && !value["isApiErrorMessage"].as_bool().unwrap_or(false) {
                note_blocks(&mut turns.said, content);
                turns.thought += thinking_chars(content);
            }
            content
                .iter()
                .rev()
                .find_map(progress_text)
                .map(|(text, said)| AgentLine::Progress { text, said })
        }
        "control_response" if value.pointer("/response/subtype")?.as_str()? == "error" => {
            Some(AgentLine::Progress {
                text: format!(
                    "claude refused a control request: {}",
                    value
                        .pointer("/response/error")
                        .and_then(Value::as_str)
                        .unwrap_or("no reason")
                ),
                said: false,
            })
        }
        "result" => {
            let is_error = value
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let said = std::mem::take(&mut turns.said);
            // ^ An error's `result` is its reason, whatever was said before it.
            let text = if is_error {
                str_field(value, "result")
            } else {
                turn_text(&said, str_field(value, "result"))
            };
            Some(AgentLine::Result(Box::new(TurnResult {
                limit: usage_limit(value, turns.resets_at.take(), turns.window.take()),
                background: turns.background,
                thought: std::mem::take(&mut turns.thought),
                ends_on_tool: false,
                skills_read: std::mem::take(&mut turns.skills_read),
                is_error,
                subtype: str_field(value, "subtype"),
                text,
                structured: value.get("structured_output").cloned(),
                denials: value
                    .get("permission_denials")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(denial_text)
                    .collect(),
                usage: turn_usage(value, turns),
            })))
        }
        _ => None,
    }
}

/// The skill a `tool_use` of `Read` takes up.
fn read_skill(item: &Value) -> Option<String> {
    let path = item.pointer("/input/file_path")?.as_str()?;
    (item["type"] == "tool_use" && item["name"] == "Read")
        .then(|| skill_read(path).map(str::to_string))?
}

/// The result's `usage` sums every model call of the turn and `total_cost_usd` counts the
/// whole process: the turn's cost is the difference, its context the last call's.
fn turn_usage(value: &Value, turns: &mut Turns) -> TurnUsage {
    let count = |pointer: &str| value.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
    let total = value
        .get("total_cost_usd")
        .and_then(Value::as_f64)
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
        .map(|cost| (cost * 1_000_000.0).round() as u64);
    // ^ A total below the base: the process did not restore the session's spend (a crash,
    // an older CLI), so it counts from zero.
    let cost = total.map_or(0, |total| {
        total.checked_sub(turns.cost_base).unwrap_or(total)
    });
    turns.cost_base = total.unwrap_or(turns.cost_base);
    turns.call_id = None;
    TurnUsage {
        duration_ms: count("/duration_ms"),
        input_tokens: count("/usage/input_tokens"),
        output_tokens: count("/usage/output_tokens"),
        cache_read_tokens: count("/usage/cache_read_input_tokens"),
        cache_creation_tokens: count("/usage/cache_creation_input_tokens"),
        cost_micro_usd: cost,
        session_cost_micro_usd: turns.cost_base,
        // ^ No `assistant` usage seen (an older CLI): the sum is all there is.
        context_tokens: turns
            .context
            .take()
            .unwrap_or_else(|| value.get("usage").map_or(0, context_of)),
        model: std::mem::take(&mut turns.model),
        adapter: "claude".into(),
        calls: std::mem::take(&mut turns.calls),
    }
}

/// A result that Claude's usage limit ended, with its reset from the stream or its words.
fn usage_limit(
    result: &Value,
    resets_at: Option<u64>,
    window: Option<String>,
) -> Option<UsageLimit> {
    (result["api_error"] == "usage_limit_reached").then(|| UsageLimit {
        resets_at: resets_at
            .or_else(|| text_reset(&str_field(result, "result"), now_unix_ms() / 1000)),
        window,
    })
}

/// The reset in Claude's own words, "You've hit your session limit · resets 12:10am
/// (Asia/Seoul)", as the next such time after `now` (unix s). Only a time of day in this
/// machine's zone is read: anything else gives none, and the host backs off.
fn text_reset(text: &str, now: u64) -> Option<u64> {
    let (_, rest) = text.rsplit_once("resets ")?;
    let (clock, zone) = rest.trim_end().strip_suffix(')')?.split_once(" (")?;
    if Some(zone) != local_zone().as_deref() {
        return None;
    }
    let (clock, pm) = match clock.strip_suffix("pm") {
        Some(clock) => (clock, true),
        None => (clock.strip_suffix("am")?, false),
    };
    let (hour, minute) = clock.split_once(':').unwrap_or((clock, "0"));
    let (hour, minute) = (hour.parse::<i32>().ok()?, minute.parse::<i32>().ok()?);
    if !(1..=12).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    let mut tm = wsx_core::routine::local::local_tm(now as i64)?;
    tm.tm_hour = hour % 12 + if pm { 12 } else { 0 };
    tm.tm_min = minute;
    tm.tm_sec = 0;
    tm.tm_isdst = -1;
    // SAFETY: `tm` is a valid, initialized value for the call.
    let at = u64::try_from(unsafe { libc::mktime(&mut tm) }).ok()?;
    Some(if at <= now { at + 86_400 } else { at })
}

/// This machine's IANA zone name: `TZ`, else the target of `/etc/localtime`.
fn local_zone() -> Option<String> {
    let zone = match std::env::var("TZ") {
        Ok(zone) => zone,
        Err(_) => std::fs::read_link("/etc/localtime")
            .ok()?
            .to_string_lossy()
            .into_owned(),
    };
    let zone = zone.trim_start_matches(':');
    Some(
        zone.split_once("zoneinfo/")
            .map_or(zone, |(_, name)| name)
            .to_string(),
    )
}

fn str_field(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// `Bash(rm -rf x)` style text for one denied tool call.
fn denial_text(denial: &Value) -> String {
    let tool = denial
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or("tool");
    match denial.get("tool_input").and_then(key_argument) {
        Some(argument) => format!("{tool}({})", clip(&argument, PROGRESS_CHARS)),
        None => tool.to_string(),
    }
}

fn key_argument(input: &Value) -> Option<String> {
    ["command", "file_path", "path", "pattern", "url"]
        .iter()
        .find_map(|key| input.get(key)?.as_str().map(str::to_string))
}

fn progress_text(item: &Value) -> Option<(String, bool)> {
    match item.get("type")?.as_str()? {
        "tool_use" => {
            let name = item.get("name")?.as_str()?;
            let line = match item.get("input").and_then(key_argument) {
                Some(argument) => format!("{name} {}", clip(&argument, PROGRESS_CHARS)),
                None => name.to_string(),
            };
            Some((line, false))
        }
        "text" => {
            let text = item.get("text")?.as_str()?.trim();
            (!text.is_empty()).then(|| (clip(text, LINE_CHARS), true))
        }
        _ => None,
    }
}

/// How often one host on the machine asks Claude whether a usage limit or a failed sign-in on
/// record still holds (`WSX_TEST_LIMIT_PROBE_SECS` in tests), and how long
/// that call may take: less than the period, so probes never overlap. ref: docs/tasks.md "Agents"
const PROBE_EVERY_MS: u64 = 30_000;
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);

fn probe_every_ms() -> u64 {
    std::env::var("WSX_TEST_LIMIT_PROBE_SECS")
        .ok()
        .and_then(|secs| secs.parse::<u64>().ok())
        .map_or(PROBE_EVERY_MS, |secs| secs * 1000)
}

/// Claude's rate limit event says the account takes calls.
fn rate_allows(info: &Value) -> bool {
    matches!(
        info["status"].as_str(),
        Some("allowed") | Some("allowed_warning")
    )
}

/// While Claude's usage limit or a failed sign-in is on record, make one tiny call outside the
/// boundary, on the model the limit refused: the provider's answer, not the stored time, decides
/// every wait. It also refreshes an expired token, which an agent inside the boundary cannot save
/// to the keychain. An allowed answer removes the limit record; any answer of the provider's, a
/// rejected limit too, ends the sign-in wait. Every waiting host calls this at each look; it runs
/// in its own thread, at most once per period on the machine, and not for a reset that comes
/// within the period. ref: docs/tasks.md "Agents"
pub fn probe_account() {
    let now = now_unix_ms();
    let every = probe_every_ms();
    let limit = wsx_core::agent::account_limit("claude", now).filter(|l| l.until_ms > now + every);
    if limit.is_none() && !wsx_core::agent::sign_in_refresh_due("claude", now) {
        return;
    }
    if !wsx_core::agent::claim_probe("claude", now, every) {
        return;
    }
    let model = limit.and_then(|limit| limit.model);
    std::thread::spawn(move || run_probe(model.as_deref().unwrap_or("haiku")));
}

fn run_probe(model: &str) {
    use wsx_core::process::{run_bounded, Bound, Options, Stderr};
    let mut command = std::process::Command::new("claude");
    // ^ No project folder: no CLAUDE.md or settings, no tools asked for.
    command
        .current_dir(wsx_core::folders::state_dir())
        .env_clear()
        .envs(
            AGENT_ENV
                .iter()
                .filter_map(|name| Some((*name, std::env::var_os(name)?))),
        )
        .args(["-p", "--output-format", "stream-json", "--verbose"])
        .args(["--model", model, "--setting-sources", ""])
        .arg("Reply with the word ok.")
        .stdin(std::process::Stdio::null());
    let options = Options {
        timeout: PROBE_TIMEOUT,
        stdout: Bound::Tail(256 * 1024),
        stderr: Stderr::Null,
        reap: true,
    };
    // ^ A call that could not run is one that did not go through.
    let stdout = run_bounded(&mut command, &options)
        .map(|run| run.stdout)
        .unwrap_or_default();
    let now = now_unix_ms();
    // ^ Only a signed-in call gets the account's limit answered.
    let (mut allowed, mut signed_in) = (false, false);
    for line in stdout.split(|byte| *byte == b'\n') {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        match value["type"].as_str() {
            Some("rate_limit_event") => {
                let info = &value["rate_limit_info"];
                let _ = wsx_core::agent::note_rate_limit("claude", info, now);
                allowed |= rate_allows(info);
                signed_in = true;
            }
            Some("result") => allowed |= value["is_error"] == false,
            _ => {}
        }
    }
    if allowed {
        wsx_core::agent::clear_limit("claude");
    }
    // ^ A failed write leaves the wait, which retries by its time.
    let _ = wsx_core::agent::note_sign_in_refresh("claude", allowed || signed_in, now);
}

#[cfg(test)]
mod skill_tests {
    use super::*;

    #[test]
    fn a_read_names_the_skill_of_the_listed_path_only() {
        let listed = "/t/1/skills-plugin/skills";
        assert_eq!(skill_read(&format!("{listed}/vet/SKILL.md")), Some("vet"));
        assert_eq!(skill_read(&format!("{listed}/vet/notes.md")), None);
        assert_eq!(skill_read("/elsewhere/vet/SKILL.md"), None);
        let project = "/t/1/skills-plugin/project-skills";
        assert_eq!(
            skill_read(&format!("{project}/release/SKILL.md")),
            Some("release")
        );
        assert_eq!(
            skill_read("/t/1/skills-plugin/other/release/SKILL.md"),
            None
        );
    }
}

/// What a run of words is: plain, a task `#N`, or one of the owner's skills, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark<'a> {
    Plain,
    Task(u64),
    Skill(&'a str),
}

/// `words` cut at its marks: a task `#N` and owner skills `/<name>` (or `owner:<name>`).
fn mentions<'a>(words: &'a str, skills: &[String]) -> Vec<(&'a str, Mark<'a>)> {
    let (mut out, mut plain) = (Vec::new(), 0);
    for (at, char) in words.char_indices() {
        if at < plain {
            continue;
        }
        let before = words[..at].chars().next_back();
        let found = match char {
            '#' => task_at(&words[at..], before),
            '/' | 'o' if before.is_none_or(char::is_whitespace) => skill_at(&words[at..], skills),
            _ => None,
        };
        let Some((length, mark)) = found else {
            continue;
        };
        if plain < at {
            out.push((&words[plain..at], Mark::Plain));
        }
        out.push((&words[at..at + length], mark));
        plain = at + length;
    }
    if plain < words.len() {
        out.push((&words[plain..], Mark::Plain));
    }
    out
}

fn task_at(words: &str, before: Option<char>) -> Option<(usize, Mark<'_>)> {
    let digits = words[1..].bytes().take_while(u8::is_ascii_digit).count();
    let end = 1 + digits;
    let fits = (1..=6).contains(&digits)
        && before.is_none_or(|c| !c.is_alphanumeric() && c != '&')
        && words[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
    let id = words[1..end].parse::<u64>().ok().filter(|id| *id > 0)?;
    fits.then_some((end, Mark::Task(id)))
}

fn skill_at<'a>(words: &'a str, skills: &[String]) -> Option<(usize, Mark<'a>)> {
    let rest = match words.strip_prefix('/') {
        Some(rest) => rest.strip_prefix("owner:").unwrap_or(rest),
        None => words.strip_prefix("owner:")?,
    };
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut length = 0;
    for (at, c) in rest.char_indices() {
        let joins = matches!(c, '.' | ':') && length > 0 && rest[at + 1..].starts_with(part);
        if !part(c) && !joins {
            break;
        }
        length = at + 1;
    }
    let name = &rest[..length];
    let known = !rest[length..].starts_with('/') && skills.iter().any(|skill| skill == name);
    known.then_some((words.len() - rest.len() + length, Mark::Skill(name)))
}
