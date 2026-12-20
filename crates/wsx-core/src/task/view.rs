//! Read-side views of a project's tasks, shared by `wsx task` and the web client.
//! ref: docs/tasks.md "Ledger", docs/web-client-tasks.md

use super::chains::Chains;
use super::store::{self, TaskDir, RESULT_FILE};
use super::{DeployKind, TaskRecord, TaskState, WaitOn};
use crate::model::workspace::TaskConfig;
use anyhow::Result;
use serde_json::Value;

pub const MAX_RESULT_READ_BYTES: u64 = 1024 * 1024;
/// Paths shown per overlapping task in `show`.
const OVERLAP_PATHS_SHOWN: usize = 20;
const TITLE_CHARS: usize = 120;
/// A hold's reason in a row's few words.
const FLOW_REASON_CHARS: usize = 40;

/// `#4 Fix the login: <what>`, the title cut at 60 characters and the line at 160.
fn task_line(task: u32, title: &str, what: &str) -> String {
    let title = clip(title.trim(), MAX_TITLE_CHARS);
    let line = if title.is_empty() {
        format!("#{task} {what}")
    } else {
        format!("#{task} {title}: {what}")
    };
    clip(&line, NOTICE_CHARS)
}
const NOTICE_CHARS: usize = 160;

/// The states a task is reported in: the routine digest and the web's "Since you left" line
/// list each task that entered one. `Landed` is the last.
const REPORTED_STATES: [TaskState; 3] = [TaskState::Ready, TaskState::Failed, TaskState::Landed];

/// Task states the lead hears about: the reported ones, a closed task and a task that waits
/// for anyone but the owner's hand (not a task the owner works on by hand).
pub fn is_event(record: &TaskRecord) -> bool {
    match record.state {
        TaskState::Waiting => !record.waits_on(WaitOn::Hand),
        TaskState::Closed => true,
        state => REPORTED_STATES.contains(&state),
    }
}

/// What a project's digest says since `after_ms`: each task that became ready, failed or
/// landed, in its latest state (`failed` names the first check that did not pass), and the
/// last deploy and release (docs/tasks.md "Routines").
pub fn digest_lines(project_id: &str, after_ms: u64) -> Vec<String> {
    let mut lines = Vec::new();
    for (dir, record) in project_tasks(project_id).unwrap_or_default() {
        let Ok(record) = record else { continue };
        if record.updated_unix_ms <= after_ms || !REPORTED_STATES.contains(&record.state) {
            continue;
        }
        let what = match record.state {
            TaskState::Failed => read_result(&dir)
                .and_then(|result| {
                    check_outcomes(&result)
                        .into_iter()
                        .find(|(_, outcome)| *outcome != "passed")
                        .map(|(command, outcome)| format!("failed: {command} {outcome}"))
                })
                .unwrap_or_else(|| "failed".into()),
            TaskState::Ready => "ready for review".into(),
            _ => "landed".into(),
        };
        let title = readable_title(&dir, &record).unwrap_or_default();
        lines.push(task_line(record.id, &title, &what));
    }
    let deploys = store::read_deploys(project_id).unwrap_or_default();
    for (kind, word) in [
        (DeployKind::Deploy, "deployed"),
        (DeployKind::Release, "released"),
    ] {
        if let Some(deploy) = deploys.iter().rev().find(|deploy| {
            deploy.kind == kind && deploy.exit == Some(0) && deploy.unix_ms > after_ms
        }) {
            lines.push(format!("{word} {}", short_commit(&deploy.commit)));
        }
    }
    lines
}

/// A commit's first 12 characters, as every answer and row names it.
pub fn short_commit(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// The first line of `text`, at most `chars` characters in all: a longer line keeps
/// `chars - 1` of them, without trailing space, and an ellipsis.
pub fn clip(text: &str, chars: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.chars().count() <= chars {
        true => line.to_string(),
        false if chars == 0 => String::new(),
        false => {
            let cut: String = line.chars().take(chars - 1).collect();
            format!("{}…", cut.trim_end())
        }
    }
}

/// A task's `result.json` as the file holds it: none when it is missing or unreadable.
pub fn read_result_file(dir: &TaskDir) -> Option<super::ResultFile> {
    dir.read_file(RESULT_FILE, MAX_RESULT_READ_BYTES)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// A task's `result.json`, or none when it is missing or unreadable.
pub fn read_result(dir: &TaskDir) -> Option<Value> {
    dir.read_file(RESULT_FILE, MAX_RESULT_READ_BYTES)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// What wsx ran on the task's latest revision, each check as `passed`, `failed` or
/// `timed out`: the lead states these, not the worker's words (docs/tasks.md "Ledger").
/// A task whose work resolves a landing conflict: its last conflict came after its last
/// revision. ref: docs/tasks.md "Landing"
pub fn resolving_conflict(dir: &TaskDir) -> bool {
    dir.last_event(|event| match event {
        super::LogEvent::Conflict { .. } => Some(true),
        super::LogEvent::Revision { .. } => Some(false),
        _ => None,
    })
    .ok()
    .flatten()
    .unwrap_or(false)
}

pub fn check_outcomes(result: &Value) -> Vec<(String, &'static str)> {
    result["checks"]
        .as_array()
        .map(|checks| {
            checks
                .iter()
                .map(|check| {
                    let outcome = if check["timed_out"].as_bool() == Some(true) {
                        "timed out"
                    } else if check["exit"].as_i64() == Some(0) {
                        "passed"
                    } else {
                        "failed"
                    };
                    (
                        clip(check["command"].as_str().unwrap_or_default(), 120),
                        outcome,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The longest `task new --title`. ref: docs/tasks.md "Store"
pub const MAX_TITLE_CHARS: usize = 60;
const MAX_MODEL_BYTES: usize = 256;

/// A `--title` as given, trimmed; refused when empty, too long or with control characters.
const MAX_HOLD_CHARS: usize = 240;

/// Why a task is held: one line in plain words. ref: docs/tasks.md "Hold"
pub fn checked_hold(reason: &str) -> Result<String> {
    let reason = reason.trim();
    if reason.is_empty()
        || reason.chars().count() > MAX_HOLD_CHARS
        || reason.chars().any(char::is_control)
    {
        anyhow::bail!("a hold reason is one line of 1 to {MAX_HOLD_CHARS} characters");
    }
    Ok(reason.to_string())
}

/// The thread a task belongs to (`task new --thread`): a topic's key, `reply-<id>` or `message-<id>`.
pub fn checked_topic(key: &str) -> Result<super::chat_host::Thread> {
    key.parse::<super::chat_host::Thread>()
        .map_err(|_| anyhow::anyhow!("a thread is `reply-<id>` or `message-<id>`, not {key}"))
}

/// The thread whose root is, or holds, the message or reply `key` names in `dir`'s log: the lead
/// names the reply it is at, which may be one inside a thread, and the task belongs to that thread.
pub fn topic_root(dir: &store::ChatDir, key: &str) -> Result<super::chat_host::Thread> {
    let (super::chat_host::Thread::Message(id) | super::chat_host::Thread::Reply(id)) =
        checked_topic(key)?;
    topic_in(&dir.read_holding(store::FIRST_READ_BYTES, &[id])?, key)
}

fn topic_in(log: &[super::chat_host::ChatEntry], key: &str) -> Result<super::chat_host::Thread> {
    let root = checked_topic(key)?;
    let (super::chat_host::Thread::Message(id) | super::chat_host::Thread::Reply(id)) = root;
    let Some(entry) = log.iter().find(|entry| entry.id() == Some(id)) else {
        anyhow::bail!("{key} is not in this chat");
    };
    Ok(entry.thread().unwrap_or(root))
}

/// The thread a task made now belongs to without `--thread`, by the lead's running turn:
/// - the owner's messages name it, when all are in one thread (the main chat's messages are each a
///   thread's root); messages in several threads are refused, since only the lead knows which one
///   the task is for;
/// - else the one task the turn's events are all about names it: that task's topic;
/// - else none: the lead's reply that announces the task roots its topic, and files it there when
///   it is written (`chat::file_tasks`).
///
/// ref: docs/tasks.md "Chat host"
pub fn default_topic(dir: &store::ChatDir) -> Result<Option<super::chat_host::Thread>> {
    let project = &dir.project_id;
    topic_of_turn(&dir.read_log()?, |task| {
        store::TaskDir::open(project, task)
            .ok()?
            .read_record()
            .ok()?
            .topic
    })
}

/// The topic of the turn that runs at the end of `log` (`default_topic`; the migration reads the
/// log up to a task's creation). `topic_of`: the topic of a task by its number.
pub fn topic_of_turn(
    log: &[super::chat_host::ChatEntry],
    topic_of: impl Fn(u32) -> Option<super::chat_host::Thread>,
) -> Result<Option<super::chat_host::Thread>> {
    let mut places: Vec<super::chat_host::Thread> = Vec::new();
    for place in turn_places(log) {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    match places.as_slice() {
        [] => Ok(match super::chat_host::event_tasks_of_turn(log).as_slice() {
            [task] => topic_of(*task),
            _ => None,
        }),
        [place] => Ok(Some(*place)),
        _ => anyhow::bail!(
            "this turn answers messages in {}: name the thread the task is for with `--thread <reply-id|message-id>`; no task was created",
            places.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// The thread a task the owner makes by hand belongs to: where the owner wrote newest, in the
/// main chat's log up to now (no lead's turn names one). None before the owner wrote anything.
pub fn home_topic(log: &[super::chat_host::ChatEntry]) -> Option<super::chat_host::Thread> {
    use super::chat_host::{Author, ChatEvent};
    let newest = log.iter().rev().find_map(|entry| match &entry.event {
        ChatEvent::Message {
            id,
            from: Author::Owner,
            ..
        } => Some(*id),
        _ => None,
    })?;
    topic_in(log, &format!("message-{newest}")).ok()
}

/// The thread each owner message of the turn that runs at the end of `log` is in, oldest message
/// first. The last is where the owner wrote newest (the migration's choice among several).
pub fn turn_places(log: &[super::chat_host::ChatEntry]) -> Vec<super::chat_host::Thread> {
    super::chat_host::owner_messages_of_turn(log)
        .into_iter()
        .filter_map(|id| topic_in(log, &format!("message-{id}")).ok())
        .collect()
}

/// At most this many expected path globs per task, each at most this many bytes.
pub const MAX_FILES: usize = 64;
const MAX_FILE_BYTES: usize = 256;

/// `globs` added to `kept`: each relative to the checkout, without `..`, a valid glob.
/// ref: docs/tasks.md "Store"
pub fn checked_files(kept: &[String], globs: &[String]) -> Result<Vec<String>> {
    let mut files = kept.to_vec();
    for glob in globs {
        let glob = glob.trim().trim_start_matches("./");
        if glob.is_empty() || glob.len() > MAX_FILE_BYTES {
            anyhow::bail!("--files '{glob}' is empty or longer than {MAX_FILE_BYTES} bytes");
        }
        if glob.starts_with('/') || glob.split('/').any(|part| part == "..") {
            anyhow::bail!("--files '{glob}' is not relative to the checkout or has '..'");
        }
        if glob.chars().any(char::is_control) {
            anyhow::bail!("--files '{glob}' has control characters");
        }
        glob::Pattern::new(glob).map_err(|error| anyhow::anyhow!("--files '{glob}': {error}"))?;
        if !files.iter().any(|kept| kept == glob) {
            files.push(glob.to_string());
        }
    }
    if files.len() > MAX_FILES {
        anyhow::bail!("a task has at most {MAX_FILES} --files globs");
    }
    Ok(files)
}

pub fn checked_title(title: &str) -> Result<String> {
    let title = title.trim();
    if title.is_empty() {
        anyhow::bail!("the title is empty");
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        anyhow::bail!("the title is longer than {MAX_TITLE_CHARS} characters");
    }
    if title.chars().any(char::is_control) {
        anyhow::bail!("the title has control characters");
    }
    Ok(title.to_string())
}

/// The name the web shows: the `--title`, else the first sentence of the worker's latest
/// summary, else `title` (docs/web-client-tasks.md). Events, the ledger and a pull request
/// keep `title`, which a worker's words never change.
pub fn readable_title(dir: &TaskDir, record: &TaskRecord) -> Option<String> {
    if record.title.is_some() {
        return title(dir, record);
    }
    summary_sentence(dir).or_else(|| title(dir, record))
}

/// The first sentence of the worker's latest summary, at most 120 characters.
fn summary_sentence(dir: &TaskDir) -> Option<String> {
    let summary = read_result(dir)
        .and_then(|file| Some(file.get("result")?.get("summary")?.as_str()?.to_string()))?;
    Some(first_sentence(&summary))
        .filter(|sentence| !sentence.is_empty())
        .map(|sentence| clip(&sentence, TITLE_CHARS))
}

/// A worker model named by `task new --model`: one word of at most 256 bytes, as
/// `tasks.agent.model` allows. ref: docs/tasks.md "Config"
pub fn checked_model(model: &str) -> Result<String> {
    if model.is_empty() {
        anyhow::bail!("the model is empty");
    }
    if model.len() > MAX_MODEL_BYTES {
        anyhow::bail!("the model is longer than {MAX_MODEL_BYTES} bytes");
    }
    if model.chars().any(|c| c.is_whitespace() || c.is_control()) {
        anyhow::bail!("the model must be one word");
    }
    // ^ It becomes the value of claude's `--model`; a leading dash would read as an option.
    if model.starts_with('-') {
        anyhow::bail!("the model must not start with '-'");
    }
    Ok(model.to_string())
}

/// The task's title: its `--title`, else the first line of its prompt (at most 120 characters),
/// shown without a leading `Owner <words>:`, which is how the lead's prompts open. Only the
/// shown title changes; the record and the prompt keep what was written. ref: docs/tasks.md "Store"
pub fn title(dir: &TaskDir, record: &TaskRecord) -> Option<String> {
    if let Some(title) = &record.title {
        return Some(match owner_lead(title) {
            Some((_, rest)) if !rest.is_empty() => rest.to_string(),
            _ => title.clone(),
        });
    }
    dir.prompt().ok().flatten().map(|prompt| {
        let mut lines = prompt
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        let first = lines.next().unwrap_or_default();
        let line = match owner_lead(first) {
            Some((_, rest)) if !rest.is_empty() => rest,
            // ^ A bare `Owner report (what it is about):` names its subject in the brackets.
            Some((lead, _)) => bracketed(lead).or_else(|| lines.next()).unwrap_or(first),
            None => first,
        };
        line.chars().take(TITLE_CHARS).collect()
    })
}

/// The first sentence of the first line of `text`: up to a `.`, `!` or `?` followed by a
/// space or the end ("Did x. Then y" → "Did x."): a title.
fn first_sentence(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    let end = line.char_indices().find(|&(index, mark)| {
        matches!(mark, '.' | '!' | '?')
            && line[index + mark.len_utf8()..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace)
    });
    end.map_or(line, |(index, mark)| &line[..index + mark.len_utf8()])
        .to_string()
}

/// The longest lead-in before the colon, as in `Owner report (UX failures in how a task asks):`.
const OWNER_LEAD_CHARS: usize = 80;

/// A line opening `Owner <words>:` as its words and the text after the colon (maybe empty);
/// `None` for anything else, such as `Owner: Alice's tool`. A colon inside brackets, or one
/// without a space after it (`http://`), is part of the words.
fn owner_lead(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("Owner ")?;
    let mut depth = 0i32;
    let colon = rest.char_indices().find_map(|(at, char)| {
        match char {
            '(' => depth += 1,
            ')' => depth -= 1,
            ':' if depth <= 0
                && rest[at + 1..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace) =>
            {
                return Some(at)
            }
            _ => {}
        }
        None
    })?;
    let lead = rest[..colon].trim();
    if !lead.starts_with(char::is_alphanumeric) || lead.chars().count() > OWNER_LEAD_CHARS {
        return None;
    }
    Some((lead, rest[colon + 1..].trim()))
}

/// `report (UX failures)` → `UX failures`.
fn bracketed(lead: &str) -> Option<&str> {
    let inner = lead[lead.find('(')? + 1..].strip_suffix(')')?.trim();
    (!inner.is_empty()).then_some(inner)
}

/// The agent a task runs on now: its adapter and the model of its current step
/// (`turn_model`). ref: docs/tasks.md "Agents"
pub fn task_agent(record: &TaskRecord, settings: &TaskConfig) -> Agent {
    Agent {
        adapter: record.adapter.clone(),
        model: turn_model(record, settings).to_string(),
        effort: record.effort.clone(),
    }
}

/// An agent: the adapter, the model and the effort it runs on.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Agent {
    pub adapter: String,
    pub model: String,
    pub effort: String,
}

/// The agent the lead's turns run on: `chats::runs_on`. ref: docs/tasks.md "Agents"
pub fn chat_agent(dir: &store::ChatDir, settings: &TaskConfig) -> Agent {
    let runs = super::chats::runs_on(dir, settings);
    Agent {
        adapter: runs.adapter,
        model: runs.model,
        effort: settings.chats_effort.clone(),
    }
}

/// The agent a project's chats run on unless they name their own: the lead's, as the
/// New chat form's Default.
pub fn default_agent(settings: &TaskConfig) -> Agent {
    Agent {
        adapter: settings.chats_adapter.clone(),
        model: settings.chats_model.clone(),
        effort: settings.chats_effort.clone(),
    }
}

/// An `agent` field in few words: `sonnet high`, `pi/qwen high`. The web client writes the
/// same (`agentWords` in `web/task-words.js`).
pub fn agent_label(agent: &Value) -> Option<String> {
    let model = agent["model"].as_str().filter(|model| !model.is_empty())?;
    let adapter = agent["adapter"].as_str().unwrap_or_default();
    let label = match adapter {
        "claude" => model.to_string(),
        _ => format!("{adapter}/{model}"),
    };
    Some(
        match agent["effort"].as_str().filter(|effort| !effort.is_empty()) {
            Some(effort) => format!("{label} {effort}"),
            None => label,
        },
    )
}

/// The owner's actions on a task that its state allows; the web's buttons and the TUI's keys
/// read this and no client makes its own rule. The host still decides; this only picks what
/// is offered. `status_kind` is the status's `kind`.
/// - `land`: a ready task with no pending approval of its own.
/// - `hand`, `handback`: take a build over in its working copy and give it back
///   (docs/tasks.md "By hand").
/// - `answer`: the owner talks to the lead: a wait for the owner or a failure.
///
/// Hold stays a command for the lead: the owner's message to the worker goes
/// through the lead (docs/web-client-tasks.md "Task in its topic").
pub fn owner_actions(
    state: TaskState,
    waiting: Option<WaitOn>,
    status_kind: Option<&str>,
) -> Vec<&'static str> {
    let mut actions = Vec::new();
    if (matches!(waiting, Some(WaitOn::Owner)) && status_kind != Some("after"))
        || state == TaskState::Failed
    {
        actions.push("answer");
    }
    match (state, waiting) {
        (TaskState::Waiting, Some(WaitOn::Hand)) => actions.push("handback"),
        (TaskState::Ready, _) => {
            // ^ A pending approval of this task is the owner's deed to decide: no second
            // button for the same land beside Approve.
            if status_kind != Some("approval") {
                // ^ A ready task that changed nothing ends with a plain close.
                actions.push(match status_kind {
                    Some("unchanged") => "close",
                    _ => "land",
                });
            }
            actions.push("hand");
        }
        (TaskState::Working | TaskState::Waiting | TaskState::Failed, _) => actions.push("hand"),
        (TaskState::Checking | TaskState::Landed | TaskState::Closed, _) => {}
    }
    actions
}

/// The `wsx task` argv that runs owner action `action` on task `task`, for the actions that run
/// as a command (`hand`, `handback`); the web and the TUI both use it.
pub fn action_argv(action: &str, task: u64) -> Vec<String> {
    let mut argv = vec!["task".to_string(), action.to_string(), task.to_string()];
    if action == "handback" {
        argv[1] = "hand".into();
        argv.push("--back".into());
    }
    argv
}

pub fn task_summary(dir: &TaskDir, record: &TaskRecord) -> TaskSummary {
    TaskSummary {
        id: record.id,
        state: record.state,
        title: title(dir, record),
        branch: record.branch.clone(),
        revision: record.revision,
        parent: record.parent,
        updated_unix_ms: record.updated_unix_ms,
    }
}

/// A task in few fields: what every list and a task's own page start from.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TaskSummary {
    pub id: u32,
    pub state: TaskState,
    pub title: Option<String>,
    pub branch: String,
    pub revision: u32,
    pub parent: Option<u32>,
    pub updated_unix_ms: u64,
}

/// Every task of a project with its record, or the error that hid it. A task whose folder
/// is removed while the list is read is left out.
pub fn project_tasks(project_id: &str) -> Result<Vec<(TaskDir, Result<TaskRecord>)>> {
    let root = store::project_dir(project_id)?;
    let mut tasks = Vec::new();
    for id in store::task_numbers(project_id)? {
        let dir = match TaskDir::open(project_id, id) {
            Ok(dir) => dir,
            Err(_) if !root.join(id.to_string()).exists() => continue,
            Err(error) => return Err(error),
        };
        let record = dir.read_record();
        if record.is_err() && !dir.path.exists() {
            continue;
        }
        tasks.push((dir, record));
    }
    Ok(tasks)
}

/// The tasks that name `parent` with `task new --into`, in number order.
/// ref: docs/tasks.md "Parent tasks"
pub fn children(project_id: &str, parent: u32) -> Result<Vec<(TaskDir, TaskRecord)>> {
    Ok(project_tasks(project_id)?
        .into_iter()
        .filter_map(|(dir, record)| record.ok().map(|record| (dir, record)))
        .filter(|(_, record)| record.parent == Some(parent))
        .collect())
}

/// Where a task stands among the others and where it goes, the one read every view shows:
/// `held` (the reason), `after` (`{task, because}`), `parent`, `into` (while open, the branch it
/// lands into: the default branch or `#<parent>`), `step` (`{name, at, of}` while it works on a
/// workflow step), `place` (`chains::Place`: root, under, depth, holds, band, sibling; the
/// order of every list) and `phrase`, the row's few words that the status label (`status`) does
/// not say already: "build 2/3 · frees #482", "after #453", "held: deploy freeze",
/// "2/4 landed, 1 working", "queued 12 min". Empty for a finished task.
/// `records` are the project's tasks. ref: docs/tasks.md "Where a task goes"
pub fn flow(
    record: &TaskRecord,
    records: &[&TaskRecord],
    status: &super::status::Status,
    chains: &Chains,
) -> Flow {
    let place = chains.place(record.id);
    let open = record.state.is_open();
    let children: Vec<&TaskRecord> = records
        .iter()
        .copied()
        .filter(|other| other.parent == Some(record.id))
        .collect();
    let into = open.then(|| {
        record.parent.map_or_else(
            || record.default_branch.clone(),
            |parent| format!("#{parent}"),
        )
    });
    let hold = record.hold.as_deref().filter(|_| open);
    let after = record.after.as_ref().filter(|_| open);
    let step = record
        .steps
        .get(record.step as usize)
        .filter(|_| record.state == TaskState::Working);
    let mut phrase: Vec<String> = Vec::new();
    if let Some(hold) = hold {
        let reason = clip(hold.trim_end_matches('.'), FLOW_REASON_CHARS);
        // ^ The label "Held" says the word already.
        phrase.push(match status.kind {
            "held" => reason,
            _ => format!("held: {reason}"),
        });
    }
    if let Some(after) = after {
        // ^ The label "Waiting for #m to land" names the task; the reason is what the row adds.
        phrase.push(match status.kind {
            "after" => super::status::kind_words(after.because).to_string(),
            _ => format!("after #{}", after.task),
        });
    }
    // ^ How long its checks have waited in the queue (`Holder::Queue`); the label names the queue.
    if let Some(on) = status
        .waits_on
        .filter(|on| on.kind == super::status::Holder::Queue)
    {
        phrase.push(format!(
            "queued {}",
            super::status::span(super::now_unix_ms().saturating_sub(on.since_unix_ms))
        ));
    }
    // ^ A working task's label already names its step (`status::working`): said once.
    if let Some(step) = step.filter(|_| record.state != TaskState::Working) {
        phrase.push(format!(
            "{} {}/{}",
            step.name,
            record.step + 1,
            record.steps.len()
        ));
    }
    // ^ What lands when this does: the tasks that wait for it, and how many more behind them.
    if open && !status.waited_by.is_empty() {
        let direct = status.waited_by.len() as u32;
        let mut frees = match direct {
            1..=2 => format!(
                "frees {}",
                task_list_plain(status.waited_by.iter().map(|w| w.task))
            ),
            _ => format!("frees {direct} tasks"),
        };
        if let Some(later) = place
            .map(|place| place.holds)
            .filter(|holds| *holds > direct)
        {
            frees.push_str(&format!(" +{} later", later - direct));
        }
        phrase.push(frees);
    }
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for child in children
        .iter()
        .filter(|child| open && child.state.is_open())
    {
        let word = child.state.as_str();
        match counts.iter_mut().find(|(state, _)| *state == word) {
            Some((_, count)) => *count += 1,
            None => counts.push((word, 1)),
        }
    }
    if open && !children.is_empty() {
        let total = children
            .iter()
            .filter(|child| child.state != TaskState::Closed)
            .count();
        let landed = children
            .iter()
            .filter(|child| child.state == TaskState::Landed)
            .count();
        let mut words = vec![format!("{landed}/{total} landed")];
        words.extend(
            counts
                .iter()
                .map(|(state, count)| format!("{count} {state}")),
        );
        phrase.push(words.join(", "));
    }
    // ^ A child says which of its parent's parts it is; the parent's number is the branch it lands into.
    match (place.and_then(|place| place.sibling), into.as_ref()) {
        (Some(sibling), Some(into)) => {
            phrase.push(format!("step {}/{} of {into}", sibling.at, sibling.of))
        }
        (None, Some(into))
            if record.parent.is_some()
                || matches!(record.state, TaskState::Working | TaskState::Checking) =>
        {
            phrase.push(format!("into {into}"))
        }
        _ => {}
    }
    Flow {
        held: hold.map(str::to_owned),
        after: after.map(|after| FlowAfter {
            task: after.task,
            because: super::status::kind_words(after.because),
        }),
        parent: record.parent,
        into,
        step: step.map(|step| FlowStep {
            name: step.name.clone(),
            at: record.step + 1,
            of: record.steps.len(),
        }),
        place: place.copied(),
        // ^ Who it waits on (`status::waits_on`): clients group and word by it, never derive it.
        waits_on: status.waits_on,
        phrase: phrase.join(" · "),
    }
}

/// Where a task stands among the others and where it goes (`flow`).
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Flow {
    pub held: Option<String>,
    pub after: Option<FlowAfter>,
    pub parent: Option<u32>,
    pub into: Option<String>,
    pub step: Option<FlowStep>,
    pub place: Option<super::chains::Place>,
    pub waits_on: Option<super::status::WaitsOn>,
    pub phrase: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FlowAfter {
    pub task: u32,
    pub because: &'static str,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FlowStep {
    pub name: String,
    pub at: u32,
    pub of: usize,
}

/// Refuse to `act` on a task while it has open children, naming them.
pub fn refuse_open_children(project_id: &str, parent: u32, act: &str) -> Result<()> {
    let open: Vec<u32> = children(project_id, parent)?
        .into_iter()
        .filter(|(_, record)| record.state.is_open())
        .map(|(_, record)| record.id)
        .collect();
    if !open.is_empty() {
        anyhow::bail!(
            "task t{parent} has open child tasks {}; land or close them before you {act} it",
            task_list(open)
        );
    }
    Ok(())
}

/// `#a #b`: task numbers in a row's few words.
fn task_list_plain(ids: impl IntoIterator<Item = u32>) -> String {
    ids.into_iter()
        .map(|id| format!("#{id}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `#a, #b` for an error or a chat line that names tasks. At most `TASK_LIST_SHOWN` numbers show:
/// a longer list reads `#a, #b, #c … #y, #z (297 tasks)`, so a release that lands hundreds of
/// tasks is one short line.
pub fn task_list(ids: impl IntoIterator<Item = u32>) -> String {
    const TASK_LIST_SHOWN: usize = 6;
    let named: Vec<String> = ids.into_iter().map(|id| format!("#{id}")).collect();
    if named.len() <= TASK_LIST_SHOWN {
        return named.join(", ");
    }
    format!(
        "{} … {} ({} tasks)",
        named[..3].join(", "),
        named[named.len() - 2..].join(", "),
        named.len()
    )
}

/// The other open tasks whose paths meet this task's. A task's paths are the ones its
/// revisions changed plus its declared `files` globs; `declared` marks a meeting found only
/// through a glob. Changed paths are capped per record, so `complete` is false when either
/// side kept fewer paths than it changed. ref: docs/tasks.md "Store"
pub fn overlaps(record: &TaskRecord, others: &[&TaskRecord], with_paths: bool) -> Vec<Overlap> {
    let mine: std::collections::HashSet<&str> = record.paths.iter().map(String::as_str).collect();
    let rows: Vec<Overlap> = others
        .iter()
        // ^ A parent and its children always share paths: not an overlap.
        .filter(|other| {
            other.id != record.id
                && other.state.is_open()
                && record.parent != Some(other.id)
                && other.parent != Some(record.id)
        })
        .filter_map(|other| {
            let mut common: Vec<&str> = other
                .paths
                .iter()
                .map(String::as_str)
                .filter(|path| mine.contains(path))
                .collect();
            let declared = common.is_empty();
            if declared {
                common = declared_meetings(&record.files, &record.paths, other);
            }
            if common.is_empty() {
                return None;
            }
            let complete = record.paths.len() as u32 == record.paths_total
                && other.paths.len() as u32 == other.paths_total;
            Some(Overlap {
                id: other.id,
                count: common.len(),
                complete,
                declared,
                paths: with_paths.then(|| {
                    common
                        .iter()
                        .take(OVERLAP_PATHS_SHOWN)
                        .map(|path| path.to_string())
                        .collect()
                }),
            })
        })
        .collect();
    rows
}

/// An open task that meets this one's paths (`overlaps`).
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Overlap {
    pub id: u32,
    pub count: usize,
    pub complete: bool,
    /// The meeting is by declared files, not by changed paths.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub declared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

/// The globs of `files`, a task not made yet, that meet `other`'s files or changed paths, by
/// the rule of `overlaps`. ref: docs/tasks.md "Lead"
pub fn meetings<'a>(files: &'a [String], other: &TaskRecord) -> Vec<&'a str> {
    declared_meetings(files, &[], other)
}

/// The globs `files` and paths `paths` of a task that meet one of `other`'s through a
/// declared glob.
fn declared_meetings<'a>(
    files: &'a [String],
    paths: &'a [String],
    other: &TaskRecord,
) -> Vec<&'a str> {
    fn entries<'b>(
        files: &'b [String],
        paths: &'b [String],
    ) -> impl Iterator<Item = (&'b str, bool)> {
        let globs = files.iter().map(|glob| (glob.as_str(), true));
        globs.chain(paths.iter().map(|path| (path.as_str(), false)))
    }
    entries(files, paths)
        .filter(|&(mine, my_glob)| {
            entries(&other.files, &other.paths)
                .any(|(their, their_glob)| (my_glob || their_glob) && meet(mine, their))
        })
        .map(|(mine, _)| mine)
        .collect()
}

/// Whether two path globs can name a common path. A literal also covers what is under it
/// (`docs` meets `docs/tasks.md`); two wildcard globs meet when their literal heads and
/// tails agree, which can report a meeting that no real path makes.
pub fn meet(a: &str, b: &str) -> bool {
    const WILD: [char; 3] = ['*', '?', '['];
    let under = |path: &str, dir: &str| {
        path == dir
            || path
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let matches = |glob: &str, path: &str| {
        let options = glob::MatchOptions {
            require_literal_separator: true,
            ..Default::default()
        };
        let head = &glob[..glob.find(WILD).unwrap_or(glob.len())];
        glob::Pattern::new(glob).is_ok_and(|pattern| {
            std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir))
                .any(|path| pattern.matches_with(path, options))
        }) || under(head.trim_end_matches('/'), path)
    };
    match (a.contains(WILD), b.contains(WILD)) {
        (false, false) => under(a, b) || under(b, a),
        (true, false) => matches(a, b),
        (false, true) => matches(b, a),
        (true, true) => {
            let (head_a, head_b) = (&a[..a.find(WILD).unwrap()], &b[..b.find(WILD).unwrap()]);
            let (tail_a, tail_b) = (
                &a[a.rfind(WILD).unwrap() + 1..],
                &b[b.rfind(WILD).unwrap() + 1..],
            );
            (head_a.starts_with(head_b) || head_b.starts_with(head_a))
                && (tail_a.ends_with(tail_b) || tail_b.ends_with(tail_a))
        }
    }
}

/// The model a turn of `record` runs on. The plan turn (a task with no steps, or the step named
/// `plan`) runs on the model the task was asked for (`record.model`). A later turn runs on
/// `tasks.agent.model` when that model is one of `tasks.agent.planOnlyModels`; the setting
/// belongs to its adapter, so another adapter's task keeps its own model.
pub fn turn_model<'a>(record: &'a TaskRecord, settings: &'a TaskConfig) -> &'a str {
    let plan_turn = record
        .steps
        .get(record.step as usize)
        .is_none_or(|step| step.name == "plan");
    let moves = !plan_turn
        && record.adapter == settings.adapter
        && settings
            .plan_only_models
            .iter()
            .any(|name| is_model(&record.model, name));
    match moves {
        true => &settings.model,
        false => &record.model,
    }
}

/// Whether `model` is `name`, as an alias (`fable`) or an id (`claude-fable-5-2`, `fable-5`),
/// whatever the case.
pub fn is_model(model: &str, name: &str) -> bool {
    let model = model.to_ascii_lowercase();
    let model = model.strip_prefix("claude-").unwrap_or(&model);
    let name = name.to_ascii_lowercase();
    model
        .strip_prefix(&name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}
