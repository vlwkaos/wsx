//! Claude worker adapter: one `claude -p` process with stream JSON on stdin and stdout.
//! ref: docs/tasks.md "Claude adapter"; knowledge "Headless Worker Transport"

use super::agent::{
    end_stream, note_blocks, read_json_lines, thinking_chars, turn_text, AgentLine, AgentProcess,
    Block, Launch, TurnResult, UsageLimit,
};
use super::boundary::Boundary;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use wsx_core::config::global::GlobalConfig;
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::{TaskWorkflow, WorkflowStep};
use wsx_core::task::chat_host::LINE_CHARS;
use wsx_core::task::policy::Role;
use wsx_core::task::view::clip;
use wsx_core::task::{now_unix_ms, store, worker_result_schema, TaskRecord, TurnUsage};

const PROGRESS_CHARS: usize = 160;
// ^ A worker keeps only `AGENT_ENV` from the host; `WSX_*` and the rest are dropped.
use wsx_core::task::AGENT_ENV;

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

impl Launch {
    /// A worker edits its working copy and returns a result.
    /// `broker`: the task host's socket for `wsx task check-run` (broker.rs).
    /// `folder`: the task's folder, where the link to the owner's skills goes.
    /// `model`: what this turn runs on (`wsx_core::task::turn_model`).
    pub fn worker(record: &TaskRecord, model: &str, broker: &Path, folder: &Path) -> Result<Self> {
        let settings = load_task_config(&record.project_path).map_err(anyhow::Error::msg)?;
        let root = config_root(&record.project_path)?;
        let skills = skills_link(folder, root.as_deref())?;
        let project_skills = project_skills(
            folder,
            (&record.project_id, &record.project, &record.project_path),
        );
        let env: Vec<(String, std::ffi::OsString)> = record
            .env
            .iter()
            .map(|(name, value)| (name.clone(), value.into()))
            .chain([
                (
                    super::broker::BROKER_ENV.into(),
                    broker.as_os_str().to_owned(),
                ),
                // ^ What the worker starts and leaves running ends with the task.
                (
                    wsx_core::process::OWNER_ENV.into(),
                    wsx_core::stale::task_owner(&record.project_id, record.id).into(),
                ),
            ])
            .chain(account_env(root.clone()))
            .collect();
        let policy = super::agent::policy(Role::Worker, &record.adapter, model, &env);
        let boundary = Boundary::worker(record, folder, policy)?
            .adapter(&record.adapter, root.as_deref())
            .reach(&record.adapter, model, &env)
            .skills(root.as_deref())
            .broker(broker);
        let structured = record.adapter == "claude";
        let mut instructions = worker_instructions(
            record,
            &settings.workflow,
            &skills_note(skills.as_deref(), project_skills.as_deref()),
            &wsx_core::task::profile::note(&record.working_copy, &settings.profiles),
        );
        // ^ An adapter without structured output reports through the broker (host.rs
        // `reported`); the schema is the same. ref: docs/tasks.md "Agents"
        if !structured {
            instructions.push_str(&format!(
                " End every turn by sending your result, one JSON object that matches this JSON \
                 Schema, on stdin to `wsx task result -` (for example with a quoted heredoc), \
                 then end the turn with no further tool call. A result it refuses names why: \
                 fix it and send it again. Schema: {}",
                worker_result_schema()
            ));
        }
        let mut launch = Self::new(&record.working_copy, boundary, model, instructions);
        launch.effort = record.effort.clone();
        launch.schema = structured.then(worker_result_schema);
        launch.env = env;
        launch.path_prefix = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        Ok(launch)
    }
}

impl Launch {
    /// A review job of a ready task: the project's lead agent (`tasks.chats.adapter`,
    /// `model`, `effort`), a fresh conversation, read-only on the working copy, ending with
    /// `review_schema` (or that JSON as its last text, for Pi). `folder`: its own folder.
    /// ref: docs/tasks.md "Review"
    pub fn reviewer(record: &TaskRecord, folder: &Path) -> Result<(String, Self)> {
        let settings = load_task_config(&record.project_path).map_err(anyhow::Error::msg)?;
        let root = config_root(&record.project_path)?;
        let adapter = settings.chats_adapter.clone();
        let model = settings.chats_model.clone();
        let env: Vec<(String, std::ffi::OsString)> =
            account_env(root.clone()).into_iter().collect();
        let policy = super::agent::policy(Role::Reviewer, &adapter, &model, &env);
        let boundary = Boundary::reviewer(record, folder, policy)?
            .adapter(&adapter, root.as_deref())
            .reach(&adapter, &model, &env);
        let structured = adapter == "claude";
        let mut instructions = wsx_core::task::review_instructions(
            (&record.default_branch, &record.working_copy),
            &settings.workflow.review,
            &record.paths,
        );
        if !structured {
            instructions.push_str(&format!(
                " End with one JSON object that matches this JSON Schema as your last text: {}",
                wsx_core::task::review_schema()
            ));
        }
        let mut launch = Self::new(&record.working_copy, boundary, &model, instructions);
        launch.effort = settings.chats_effort.clone();
        launch.schema = structured.then(wsx_core::task::review_schema);
        launch.env = env;
        Ok((adapter, launch))
    }
}

/// `CLAUDE_CONFIG_DIR` over the host's own, when the project's profile sets one.
pub(super) fn account_env(root: Option<PathBuf>) -> Option<(String, std::ffi::OsString)> {
    root.map(|root| ("CLAUDE_CONFIG_DIR".into(), root.into_os_string()))
}

/// Claude records the system prompt of a conversation's first request and reuses it on
/// every resume (`--system-prompt-snapshot`): what changes is said in the user messages.
fn worker_instructions(
    record: &TaskRecord,
    workflow: &TaskWorkflow,
    skills: &str,
    edit_loop: &str,
) -> String {
    format!(
        "You are a task worker in a separate working copy on branch {}. \
         Nobody reads your terminal: work without asking questions. \
         Build what the prompt asks. Commit every change to the repository with git before \
         you finish. A deliverable that belongs outside the repository (a file in another \
         folder, such as iCloud or a vault) is not copied into it: write it where it belongs, \
         list its absolute path in `artifacts` of your last result, and make no commit for it; \
         a done result with artifacts and no change to the repository ends the task, so what \
         a person should look at goes in `look`. \
         Build and test what you change. {skills}{build} {edit_loop}\
         Every model call reads your whole context again, so use few calls: put the searches \
         and reads you already know you need in one message, not one after another, and read \
         line ranges, not whole files. Never poll:a background job tells you when it \
         ends. Wait for or stop each background job before your result: one that ends after \
         it starts another turn (the boundary lets you signal only your own processes). \
         Prove what you can: each check a command, a test or a capture shows goes to \
         `evidence` with that command or the capture's path, and a number or a cause in the \
         summary names its source. Anything a test, an assert or a \
         capture can show is yours to prove, also a state you must stage in a fixture (a \
         dirty checkout, a failed deploy, an error). `look` is how something looks or feels, said \
         to the owner as a plain message in the task's topic thread: `say` in free words that fit the \
         moment (\"it will change like this\", \"I'll change it like this\", or, once built, \"it's \
         changed; it should look like this now, check it\") and `pictures`, the path of each image \
         or short MP4 video of at most 25 MiB. Write them under `.work/look/` in this working copy, \
         which git ignores, and never commit a look picture or video: wsx keeps the look's own copy, and a \
         commit that adds a copy of one fails the checks and refuses the land (a real asset of \
         the project, such as an icon, may be committed). The owner answers in words, nothing is pressed and nothing waits: \
         show a picture in the plan step before a screen is built, and again once it is built. \
         Leave `pictures` empty when there is nothing to show. With several pictures, write one short \
         paragraph for each and put a marker `![](<the picture's file name>)` on its own line right \
         after its paragraph: wsx draws that picture there, in the same message, so the owner reads \
         each picture beside its own words. A picture no marker names goes at the end. \
         Before you finish a build, put in the result's memo a short, lean memo of durable \
         project knowledge a later task needs, a few lines at most: when you learned a \
         project convention, a gotcha or a decision and its reason, the memo must say it. \
         Leave the memo empty only when you learned none. \
         `changed` is what the whole task now does for the owner, in the owner's words: one to \
         four plain lines, the first at most 70 characters, the behavior and not the files or your \
         steps (never 'I ran', 'review points fixed' or 'passed'). Each step writes it again for the \
         whole task, so the last step's is the task's; `evidence` and `left_open` cover the whole task \
         too. A plan step writes what the task will deliver. \
         {checks}\
         You run inside wsx's boundary and nothing asks you for permission: write where \
         the work needs, listen on 127.0.0.1, open a PTY. The boundary refuses the owner's \
         secrets, wsx's config and state, other tasks' copies and the default branch's ref \
         (wsx lands). Keep your work in this working copy. {setuid} \
         When you cannot continue, return status blocked and say what you need: the chat that \
         owns the task answers, else the owner. The first line of a blocked summary is what the reader must do, in at most 70 \
         characters (`pick a layout`, `look at the settings mockups`). Choices end a blocked summary as a \
         list, `- ` and at most 80 characters each: they become buttons. Pictures to look at go in `look`. A run the boundary refuses because it is a sandbox (a \
         nested `sandbox-exec`, a test that starts its own boundary) \
         blocks nothing: the host runs a declared scenario outside it (`wsx task check-run \
         <name>`); with none declared, put the unproved part in `left_open` and go on. When \
         the boundary refuses something else the task needs, name it. When you need the answer of \
         a `check-run` that is still out to go on, return status waits_on with what is left: its \
         answer, pass or failure, is your next turn. When \
         your finished work leaves a question only the owner can answer (push a branch, pick one of \
         two ways), put it in `question`: its first line is the question in at most 70 characters, \
         choices below it as `- ` lines. A result with a `question` waits on the owner as a \
         blocked one, however its status reads; the question is never left in the summary. \
         When your branch is a pull request on the remote, give its `url` and `base` in \
         `pull_request`: `base` is the commit of the remote's default branch your branch \
         starts from (an ancestor of HEAD), so the count of your commits and files starts \
         there; leave both empty otherwise. \
         {steps}Write the summary and the report by this rule. {presentation}",
        record.branch,
        steps = steps_note(record),
        setuid = super::boundary::SETUID_NOTE,
        presentation = wsx_core::integration::PRESENTATION.trim_end(),
        build = workflow.build,
        checks = check_run_note(record),
        edit_loop = edit_loop,
    )
}

/// The workflow steps in order: each turn names its step.
fn steps_note(record: &TaskRecord) -> String {
    if record.steps.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = record.steps.iter().map(|step| step.name.as_str()).collect();
    format!(
        "The task runs in steps, one turn each: {}. Each turn names its step: do that step \
         only, then return status done as the turn's last call: nothing runs after it. When \
         a step needs a decision that is the owner's, return status blocked with the \
         `question`; otherwise decide yourself and go on. ",
        names.join(", ")
    )
}

/// The project's checks by number, and how the worker runs them before it reports done.
fn check_run_note(record: &TaskRecord) -> String {
    if record.checks.is_empty() {
        return String::new();
    }
    let listed: Vec<String> = record
        .checks
        .iter()
        .enumerate()
        .map(|(index, check)| format!("{}. `{check}`", index + 1))
        .collect();
    // ^ After a done result the host runs the scenarios the change's paths touch
    // (host.rs run_touched_scenarios); one without paths runs only by name.
    let scenarios = wsx_core::config::project::load_task_config(&record.project_path)
        .map(|settings| settings.scenarios)
        .unwrap_or_default();
    let listed_scenarios: Vec<String> = scenarios
        .iter()
        .enumerate()
        .map(|(at, (name, scenario))| {
            let by_name = if scenario.paths.is_empty() {
                ", by name only"
            } else {
                ""
            };
            let number = record.checks.len() + at + 1;
            format!("{number}. `{name}` (`{}`{by_name})", scenario.command)
        })
        .collect();
    let scenarios = match listed_scenarios.is_empty() {
        true => String::new(),
        false => format!(
            "Then it runs each end-to-end scenario whose paths your commits touch, in the \
             background: your result never waits for it, a pass is recorded and a failure \
             reopens the task as your next turn; one without paths runs only when you name \
             it: {}. Prove your change with an integration test when one proves it as well, \
             and then name no scenario; add a scenario assert only for a core contract or a \
             bug that came back. ",
            listed_scenarios.join(" ")
        ),
    };
    format!(
        "After your result wsx runs all of the project's checks once: {}. {scenarios}\
         `wsx task check-run 2 3` runs the checks or scenarios you name before that, for what only \
         the host can run: it runs them outside your boundary exactly as it will after your \
         result, so a test that needs a terminal or a browser works there. It is not your edit \
         loop, and `wsx task check-run` with no name, which runs every check, is answered only \
         in your last step. A check waits for the \
         machine's one check slot, a scenario for one of its scenario slots, where the \
         scenarios of one run run at once. Commit first and run it in the foreground: a run that must wait answers `queued` at once; \
         then do not wait or poll, finish the step and return its result: a pass is \
         recorded, a failure comes back as your next turn. A check that already ran on the \
         same commit, with nothing uncommitted, answers from its stored result. Fix what \
         fails in code you changed. A check that fails in code you did not touch is not \
         yours: do not run it again, name it in your summary. ",
        listed.join(" ")
    )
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
                let _ = store::note_rate_limit("claude", info, now_unix_ms());
                // ^ A call went through: a limit on record has lifted early.
                if rate_allows(info) {
                    store::clear_limit("claude");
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
    let limit = store::account_limit("claude", now).filter(|l| l.until_ms > now + every);
    if limit.is_none() && !store::sign_in_refresh_due("claude", now) {
        return;
    }
    if !store::claim_probe("claude", now, every) {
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
        .current_dir(store::state_dir())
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
                let _ = store::note_rate_limit("claude", info, now);
                allowed |= rate_allows(info);
                signed_in = true;
            }
            Some("result") => allowed |= value["is_error"] == false,
            _ => {}
        }
    }
    if allowed {
        store::clear_limit("claude");
    }
    // ^ A failed write leaves the wait, which retries by its time.
    let _ = store::note_sign_in_refresh("claude", allowed || signed_in, now);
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

    /// Every worker adapter is told, by the one worker prompt, to put a marker for each picture
    /// right after its paragraph (`pictures::parts` reads it).
    #[test]
    fn every_adapter_is_told_how_to_place_a_look_s_pictures() {
        for adapter in ["claude", "codex", "pi"] {
            let record: TaskRecord = serde_json::from_value(serde_json::json!({
                "id": 7, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
                "default_branch": "main", "base": "abc", "branch": "wsx/t7", "working_copy": "/p-t",
                "pane_id": null, "adapter": adapter, "model": "m", "checks": [],
                "agent_session": null, "state": "working", "revision": 0, "created_by": "owner",
                "created_unix_ms": 1, "updated_unix_ms": 1,
            }))
            .unwrap();
            let words = worker_instructions(&record, &TaskWorkflow::default(), "", "");
            assert!(
                words.contains("marker `![](<the picture's file name>)` on its own line right after its paragraph"),
                "{adapter}"
            );
        }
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
