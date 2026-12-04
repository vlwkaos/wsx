//! The commands on one task: list, show, hand, close (docs/tasks.md).

use super::approve::owner_only;
use super::chat::chat_of_repo;
use crate::cli::PromptSource;
use crate::cli::{existing_daemon_snapshot, load_config};
use crate::runtime_util::print_json;
use crate::task::chat_runner::plain_event;
use crate::task::repo::say_chat;
use crate::task::{acting_as_chat, actor, open, owner_said, send};
use crate::task::{ask_host_ok, project_entry};
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};
use wsx_core::task::chat_host::Author;
use wsx_core::task::chats;
use wsx_core::task::checks::{self};
use wsx_core::task::owner::{self, HOST_TIMEOUT};
use wsx_core::task::status::Status;
use wsx_core::task::view::{checked_files, checked_title, short_commit};
use wsx_core::task::view::{
    overlaps, project_tasks, refuse_open_children, task_summary, MAX_RESULT_READ_BYTES,
};
use wsx_core::task::MAX_MESSAGE_BYTES;
use wsx_core::task::{
    call_host, copy, now_unix_ms,
    store::{self, TaskDir, REPORT_FILE, RESULT_FILE},
    HostRequest, LogEvent, MessageKind, TaskRecord, TaskState,
};
use wsx_core::{ops, runtime, stale};

pub(crate) const CLOSE_WAIT: Duration = Duration::from_secs(15);

pub(crate) fn list(project: Option<&str>, all: bool, json: bool) -> Result<()> {
    let (name, path) = project_entry(project)?;
    let tasks = project_tasks(&store::project_id(&name, &path))?;
    let records: Vec<&TaskRecord> = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .collect();
    let mut rows = Vec::new();
    for (dir, record) in &tasks {
        match record {
            Ok(record) if all || record.state.is_open() => {
                let mut row = task_summary(dir, record);
                row["paths_total"] = json!(record.paths_total);
                if record.state.is_open() {
                    row["overlaps"] = overlaps(record, &records, false);
                }
                rows.push((row, record.state.as_str()));
            }
            Ok(_) => {}
            // ^ The ledger lists it too (`broken`); the error names the file and the parse failure.
            Err(error) => rows.push((
                json!({ "id": dir.id, "state": "broken", "path": dir.file(store::RECORD_FILE), "error": format!("{error:#}") }),
                "broken",
            )),
        }
    }
    if json {
        let rows: Vec<_> = rows.into_iter().map(|(row, _)| row).collect();
        return print_json(&json!({ "project": name, "tasks": rows }));
    }
    if rows.is_empty() {
        println!("no tasks in {name}");
    }
    for (row, word) in rows {
        println!(
            "t{:<4} {:<9} r{:<3} {}",
            row["id"],
            word,
            row["revision"].as_u64().unwrap_or(0),
            row["title"]
                .as_str()
                .or(row["error"].as_str())
                .unwrap_or_default()
        );
    }
    Ok(())
}

pub(crate) fn show(dir: &TaskDir, json: bool) -> Result<()> {
    let record = dir.read_record()?;
    let result = dir
        .read_file(RESULT_FILE, MAX_RESULT_READ_BYTES)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let report = dir.file(REPORT_FILE);
    let report = report.exists().then_some(report);
    let host = call_host(&dir.socket_path(), &HostRequest::Status, HOST_TIMEOUT).is_ok();
    let mut summary = task_summary(dir, &record);
    let (status, tasks) = one_status(dir, &record)?;
    let records: Vec<&TaskRecord> = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .collect();
    if json {
        summary["status"] = json!(status);
        summary["record"] = serde_json::to_value(&record)?;
        summary["result"] = result.unwrap_or(serde_json::Value::Null);
        summary["report"] = json!(report);
        summary["report_text"] = json!(wsx_core::task::report::compose(dir, &record));
        summary["log"] = json!(dir.file(store::LOG_FILE));
        summary["usage"] = json!(wsx_core::task::usage::task(dir));
        summary["host_running"] = json!(host);
        if record.waits_on(wsx_core::task::WaitOn::Hand) {
            summary["hand"] = json!({
                "session": hand_label(record.id),
                "context": hand_context(dir, &record),
            });
        }
        summary["socket"] = json!(dir.socket_path());
        summary["to_check"] = json!(checks::read(&dir.project_id)?
            .into_iter()
            .filter(|item| item.task == record.id)
            .collect::<Vec<_>>());
        summary["overlaps"] = if record.state.is_open() {
            overlaps(&record, &records, true)
        } else {
            json!([])
        };
        return print_json(&summary);
    }
    println!(
        "t{} {}  r{}  {}",
        record.id,
        record.state.as_str(),
        record.revision,
        summary["title"].as_str().unwrap_or_default()
    );
    println!("status:       {}", status.sentence);
    println!("branch:       {}", record.branch);
    println!("working copy: {}", record.working_copy.display());
    println!(
        "host:         {}",
        if host { "running" } else { "not running" }
    );
    if let Some(result) = result {
        println!(
            "result:       {}: {}",
            result["result"]["status"].as_str().unwrap_or_default(),
            result["result"]["summary"].as_str().unwrap_or_default()
        );
    }
    if let Some(report) = report {
        println!("report:       {}", report.display());
    }
    let usage = wsx_core::task::usage::task(dir);
    if usage.turns > 0 {
        println!("usage:        {}", usage.line());
    }
    Ok(())
}

type Tasks = Vec<(TaskDir, Result<TaskRecord>)>;

/// The words every view shows for one task, which asks whether it is stuck too; with the
/// project's tasks.
fn one_status(dir: &TaskDir, record: &TaskRecord) -> Result<(Status, Tasks)> {
    let approvals = store::read_approvals(&dir.project_id).unwrap_or_default();
    let now = now_unix_ms();
    let stuck = wsx_core::task::stall::stuck(dir, record, now);
    let tasks = project_tasks(&dir.project_id)?;
    let records = tasks.iter().filter_map(|(_, record)| record.as_ref().ok());
    let waiters = wsx_core::task::status::waiters(records, record.id);
    let facts = wsx_core::task::status::Facts {
        approvals: &wsx_core::task::chat_host::pending_approvals(&approvals),
        stuck: stuck.as_deref(),
        deployed: None,
        waiters: &waiters,
    };
    let status = wsx_core::task::status::status(dir, record, &facts, now);
    Ok((status, tasks))
}

/// The lines of a task's story `why` shows.
const WHY_LINES: usize = 15;
/// Most characters of the last message `why` shows.
const WHY_MESSAGE_CHARS: usize = 600;

/// `wsx task why <n>`: where a task is and why: its status, what it waits on, the last message
/// it was given and the end of its story, so nobody reads its log by hand.
/// ref: docs/tasks.md "Chat host"
pub(crate) fn why(dir: &TaskDir, json: bool) -> Result<()> {
    let record = dir.read_record()?;
    let (status, _) = one_status(dir, &record)?;
    let host = call_host(&dir.socket_path(), &HostRequest::Status, HOST_TIMEOUT).is_ok();
    let last = dir.last_entry(|entry| match &entry.event {
        LogEvent::Message { mode, text } => Some((entry.unix_ms, *mode, text.clone())),
        _ => None,
    })?;
    let history = wsx_core::task::history::read(dir, WHY_LINES)?;
    let turn = wsx_core::task::stall::Turn::read(&dir.path);
    if json {
        return print_json(&json!({
            "task": record.id,
            "status": status,
            "waiting": record.waiting,
            "after": record.after,
            "hold": record.hold,
            "host_running": host,
            "turn": turn,
            "last_message": last.map(|(unix_ms, mode, text)| json!({
                "unix_ms": unix_ms, "mode": mode, "text": text,
            })),
            "history": history,
        }));
    }
    println!(
        "t{} {}  r{}  {}",
        record.id,
        record.state.as_str(),
        record.revision,
        history.title
    );
    println!("status:  {}", status.sentence);
    if let Some(waiting) = &record.waiting {
        println!("waiting: {}", waiting.reason.replace('\n', "\n         "));
    }
    if let Some(after) = &record.after {
        println!(
            "after:   #{} lands ({})",
            after.task,
            after.because.as_str()
        );
    }
    if let Some(hold) = &record.hold {
        println!("hold:    {hold}");
    }
    println!("host:    {}", if host { "running" } else { "not running" });
    if let Some(turn) = &turn {
        println!(
            "turn:    {}",
            turn_line(turn, wsx_core::task::now_unix_ms())
        );
    }
    if let Some((unix_ms, _, text)) = last {
        let text: String = text.chars().take(WHY_MESSAGE_CHARS).collect();
        println!(
            "last message ({}):",
            wsx_core::task::history::stamp(unix_ms)
        );
        println!("{}", text.trim_end());
    }
    println!("story:");
    for entry in &history.entries {
        println!(
            "{} {:<8} {}",
            wsx_core::task::history::stamp(entry.unix_ms),
            entry.label,
            entry.text
        );
    }
    Ok(())
}

/// "on claude/opus since 14:02, last output 3 min ago, ended by its host at 14:47 with no
/// output", or how the turn ended.
fn turn_line(turn: &wsx_core::task::stall::Turn, now: u64) -> String {
    use wsx_core::task::history::stamp;
    use wsx_core::task::status::span;
    match &turn.ended {
        Some(end) => format!(
            "on {} from {} to {}: {}",
            turn.agent,
            stamp(turn.started_ms),
            stamp(end.unix_ms),
            end.reason
        ),
        None => format!(
            "on {} since {}, last output {} ago, ended by its host at {} with no output",
            turn.agent,
            stamp(turn.started_ms),
            span(now.saturating_sub(turn.output_ms)),
            stamp(turn.deadline_ms)
        ),
    }
}

/// Most bytes of the diff `review` prints.
const REVIEW_DIFF_BYTES: usize = 256 * 1024;

/// What a task was asked (its prompt, each add and steer) and what it changed against its
/// base: its commits, the diff's stat and the diff (cut at `REVIEW_DIFF_BYTES`).
pub(crate) struct ReviewMaterial {
    record: wsx_core::task::TaskRecord,
    base: String,
    head: String,
    asked: Vec<(u64, MessageKind, String)>,
    commits: String,
    stat: String,
    diff: String,
}

impl ReviewMaterial {
    pub(crate) fn read(dir: &TaskDir) -> Result<Self> {
        let record = dir.read_record()?;
        let main = &record.project_path;
        let asked = dir
            .read_log()?
            .into_iter()
            .filter_map(|entry| match entry.event {
                LogEvent::Message { mode, text } => Some((entry.unix_ms, mode, text)),
                _ => None,
            })
            .collect();
        let head = match record.revision {
            0 => format!("refs/heads/{}", record.branch),
            revision => format!("refs/wsx/task/{}/r{revision}", record.id),
        };
        let head = copy::resolve_commit(main, &head)?;
        let base = copy::fork_point(main, &head, &record.default_branch)?;
        let range = format!("{base}..{head}");
        let commits = copy::read(main, &["log", "--oneline", "--no-decorate", &range])?;
        let stat = copy::read(main, &["diff", "--stat", &range])?;
        let mut diff = copy::read(main, &["diff", &range])?;
        let whole = diff.len();
        if whole > REVIEW_DIFF_BYTES {
            let mut cut = REVIEW_DIFF_BYTES;
            while !diff.is_char_boundary(cut) {
                cut -= 1;
            }
            diff.truncate(cut);
            diff += &format!(
                "\n[the diff has {whole} bytes; the rest: git -C {} diff {range}]\n",
                main.display()
            );
        }
        Ok(Self {
            record,
            base,
            head,
            asked,
            commits,
            stat,
            diff,
        })
    }

    /// The material as text: the head line, then each part under `== <part> ==`.
    pub(crate) fn text(&self) -> String {
        let mut out = format!(
            "t{} r{}  {}..{}\n",
            self.record.id,
            self.record.revision,
            short_commit(&self.base),
            short_commit(&self.head)
        );
        for (unix_ms, mode, text) in &self.asked {
            let mode = serde_json::to_value(mode).unwrap_or_default();
            out += &format!(
                "\n== {} {} ==\n{}\n",
                mode.as_str().unwrap_or_default(),
                wsx_core::task::history::stamp(*unix_ms),
                text.trim_end()
            );
        }
        out += &format!("\n== commits ==\n{}\n", self.commits.trim_end());
        out += &format!("\n== stat ==\n{}\n", self.stat.trim_end());
        out += &format!("\n== diff ==\n{}\n", self.diff.trim_end());
        out
    }
}

/// `wsx task review <n>`: the task's `ReviewMaterial`, the same text its review job reads.
/// ref: docs/tasks.md "Chat host", "Review"
pub(crate) fn review(dir: &TaskDir, json: bool) -> Result<()> {
    let material = ReviewMaterial::read(dir)?;
    if json {
        return print_json(&json!({
            "task": material.record.id,
            "revision": material.record.revision,
            "base": material.base,
            "head": material.head,
            "asked": material.asked.iter().map(|(unix_ms, mode, text)| json!({
                "unix_ms": unix_ms, "mode": mode, "text": text,
            })).collect::<Vec<_>>(),
            "commits": material.commits.lines().collect::<Vec<_>>(),
            "stat": material.stat,
            "diff": material.diff,
        }));
    }
    print!("{}", material.text());
    Ok(())
}

/// The session the owner works in while a task waits on `hand`.
pub(crate) fn hand_label(id: u32) -> String {
    format!("task-{id}-hand")
}

/// `wsx task hand`: the host stops the worker and holds every turn, check and landing; a
/// session `task-<n>-hand` in the task's own working copy resumes a fork of the worker's
/// conversation (docs/tasks.md "By hand").
pub(crate) fn hand(dir: &TaskDir, json: bool) -> Result<()> {
    owner_only("task hand")?;
    let record = dir.read_record()?;
    if !record.working_copy.exists() {
        bail!(
            "task t{} has no working copy at {}",
            record.id,
            record.working_copy.display()
        );
    }
    let response = ask_host_ok(dir, &HostRequest::Hand)?;
    let record = dir.read_record()?;
    let label = hand_label(record.id);
    let opened = match sessions_in(&record.working_copy, Some(&label))?.first() {
        Some(_) => false,
        None => {
            // ^ A fork leaves the worker's own conversation as it was for its next turn. A
            // resumed conversation keeps the system prompt it began with until compacted, so
            // the snapshot is off: the owner gets Claude's own prompt, not the worker rules.
            let argv = match &record.agent_session {
                Some(session) => vec![
                    "claude".into(),
                    "--resume".into(),
                    session.clone(),
                    "--fork-session".into(),
                    "--system-prompt-snapshot".into(),
                    "off".into(),
                ],
                None => Vec::new(),
            };
            ops::create_session_launch(&runtime::Client::local(), &load_config()?, &record.working_copy, label.clone(), argv, None)
                .with_context(|| {
                    format!(
                        "task t{} is worked by hand, but session {label} did not open; work in {} or run `wsx task hand {} --back`",
                        record.id,
                        record.working_copy.display(),
                        record.id
                    )
                })?;
            true
        }
    };
    let context = hand_context(dir, &record);
    if json {
        return print_json(&json!({
            "ok": true,
            "state": record.state,
            "message": response.message,
            "session": label,
            "session_opened": opened,
            "context": context,
        }));
    }
    println!(
        "t{} by hand in session {label}: {}",
        record.id, response.message
    );
    for (name, value) in context.as_object().into_iter().flatten() {
        if let Some(text) = value.as_str() {
            println!("{name:<13} {text}");
        }
    }
    println!(
        "when the work is committed: wsx task hand {} --back",
        record.id
    );
    Ok(())
}

/// `wsx task hand --back`: the host refuses uncommitted tracked changes, and the hand session
/// stays; otherwise the session closes and the commits are checked as the next revision.
pub(crate) fn handback(dir: &TaskDir, said: Option<u64>, json: bool) -> Result<()> {
    if acting_as_chat() {
        let said = owner_said(said).context(
            "wsx task hand --back is for the owner; a chat passes --owner-said <id> of the owner's \
             message of this turn that asks for it; nothing was handed back",
        )?;
        owner::check_owner_said(&dir.read_record()?.project_id, actor().chat(), said)?;
    }
    let response = ask_host_ok(dir, &HostRequest::Handback)?;
    let record = dir.read_record()?;
    let mut closed = Vec::new();
    for session in sessions_in(&record.working_copy, Some(&hand_label(record.id)))? {
        ops::kill_session(&runtime::Client::local(), session).with_context(|| {
            format!(
                "task t{} was handed back, but its hand session remains",
                record.id
            )
        })?;
        closed.push(session.0);
    }
    if json {
        return print_json(&json!({
            "ok": true,
            "state": response.state,
            "message": response.message,
            "sessions_closed": closed,
        }));
    }
    println!(
        "t{} {}: {}",
        record.id,
        response.state.as_str(),
        response.message
    );
    Ok(())
}

/// What the owner works from: the task's files in the store, the branch and its state.
pub(crate) fn hand_context(dir: &TaskDir, record: &TaskRecord) -> serde_json::Value {
    let existing = |name: &str| {
        let path = dir.file(name);
        path.exists().then(|| path.display().to_string())
    };
    let git = |args: &[&str]| {
        wsx_core::git::git_cmd(&record.working_copy)
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .trim_end()
                    .to_string()
            })
    };
    let status = git(&["status", "--short"]).map(|status| {
        let lines: Vec<&str> = status.lines().collect();
        match lines.len() {
            0 => "clean".to_string(),
            n if n <= 20 => lines.join("; "),
            n => format!("{}; and {} more", lines[..20].join("; "), n - 20),
        }
    });
    json!({
        "working_copy": record.working_copy.display().to_string(),
        "branch": record.branch,
        "head": git(&["rev-parse", "HEAD"]),
        "status": status,
        "report": existing(REPORT_FILE),
        "result": existing(RESULT_FILE),
    })
}

pub(crate) fn close(dir: &TaskDir, discard: bool, json: bool) -> Result<()> {
    // ^ Held from the start: the repo service's pass, which sees the task end, leaves its end to
    // this close. ref: docs/tasks.md "Close"
    let held = dir
        .lock_end(true)?
        .context("the end lock of the task was not taken")?;
    let mut record = dir.read_record()?;
    // ^ Also with --discard: the children's work would lose its branch.
    refuse_open_children(&dir.project_id, record.id, "close")?;
    let main = record.project_path.clone();
    let working_copy_exists = record.working_copy.exists();
    // ^ A landed task's commits are on the default branch, also when a remote merged them.
    if working_copy_exists && !discard && record.state != TaskState::Landed {
        let unlanded = copy::unlanded_commits(&main, &record.branch, &record.default_branch)
            .with_context(|| format!("task t{} is unchanged", record.id))?;
        if unlanded > 0 {
            bail!(
                "{} has {unlanded} commit(s) that are not on {}; task t{} is unchanged ({}). Land them, or run `wsx task close {} --discard`",
                record.branch,
                record.default_branch,
                record.id,
                record.state.as_str(),
                record.id
            );
        }
    }
    // ^ The host is the writer while it runs: ask it to close and wait for it to exit.
    let socket = dir.socket_path();
    if let Ok(response) = call_host(&socket, &HostRequest::Close { discard }, HOST_TIMEOUT) {
        if !response.ok {
            bail!("{}; task t{} is not closed", response.message, record.id);
        }
        let deadline = Instant::now() + CLOSE_WAIT;
        while socket.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        if socket.exists() {
            bail!(
                "the host of task t{} did not exit; it is closed but its working copy remains. Run `wsx task close {}{}` again",
                record.id,
                record.id,
                if discard { " --discard" } else { "" }
            );
        }
        record = dir.read_record()?;
    } else if record.state != TaskState::Closed
        && (record.state != TaskState::Landed || working_copy_exists)
    {
        let dropped = match discard {
            true => copy::keep_dropped(&record).with_context(|| {
                format!(
                    "cannot keep what it drops; task t{} is unchanged",
                    record.id
                )
            })?,
            false => None,
        };
        let _ = std::fs::remove_file(&socket);
        dir.append(LogEvent::Closed {
            discarded: discard,
            dropped,
        })?;
        // ^ A landed task keeps `landed`: its work is on the default branch.
        if record.state != TaskState::Landed || discard {
            record.move_to(TaskState::Closed, None)?;
        }
        record.updated_unix_ms = now_unix_ms();
        dir.write_record(&record)?;
    }
    // ^ The end of what the task left is the cleanup pass's own (`stale::end_task`): a step
    // that fails here stays, and the repo service's next pass ends it. ref: docs/tasks.md
    // "Close"
    let client = runtime::Client::new(runtime::default_socket_path());
    let (ended, pending) = match stale::end_task(&client, dir, &record, "close", &held) {
        Ok(ended) => (ended, None),
        Err(failed) => (stale::Ended::default(), Some(failed.to_string())),
    };
    if discard {
        delete_revision_refs(&main, record.id);
    }
    let dropped = discard
        .then(|| {
            dir.last_event(|event| match event {
                LogEvent::Closed { dropped, .. } => dropped.clone(),
                _ => None,
            })
        })
        .and_then(|found| found.ok().flatten())
        .map(|dropped| dropped.words());
    if json {
        return print_json(&json!({
            "id": record.id,
            "state": record.state,
            "discarded": discard,
            "dropped": dropped,
            "sessions_removed": ended.sessions.iter().map(|session| session.0).collect::<Vec<_>>(),
            "processes_stopped": ended.stopped.iter().map(|one| json!({"pid": one.pid, "path": one.path})).collect::<Vec<_>>(),
            "working_copy_removed": ended.folder,
            "branch_deleted": ended.branch,
            "cleanup_pending": pending,
        }));
    }
    let done = stale::ended_words(&ended, &record).unwrap_or_else(|| "nothing was left".into());
    let stopped = match ended.stopped.len() {
        0 => String::new(),
        count => format!(", stopped {count} process(es)"),
    };
    println!("task t{} closed; {done}{stopped}", record.id);
    if let Some(dropped) = dropped {
        println!("{dropped}");
    }
    if let Some(pending) = pending {
        eprintln!(
            "the end of what task t{} left stopped at its {pending}; the repo service's next pass ends it",
            record.id
        );
    }
    Ok(())
}

/// The sessions in the working copy; with `label`, only those named so.
pub(crate) fn sessions_in(
    working_copy: &Path,
    label: Option<&str>,
) -> Result<Vec<runtime::SessionId>> {
    let snapshot = existing_daemon_snapshot()?;
    let worktrees: Vec<_> = snapshot
        .worktrees
        .iter()
        .filter(|worktree| wsx_core::fs_util::same_folder(&worktree.path, working_copy))
        .map(|worktree| worktree.id)
        .collect();
    Ok(snapshot
        .sessions
        .iter()
        .filter(|session| {
            worktrees.contains(&session.worktree_id)
                && label.is_none_or(|label| session.label == label)
        })
        .map(|session| session.id)
        .collect())
}

pub(crate) fn delete_revision_refs(main: &Path, id: u32) {
    let prefix = format!("refs/wsx/task/{id}/");
    let Ok(output) = wsx_core::git::git_cmd(main)
        .args(["for-each-ref", "--format=%(refname)", &prefix])
        .output()
    else {
        return;
    };
    for reference in String::from_utf8_lossy(&output.stdout).lines() {
        let _ = wsx_core::git::git_cmd(main)
            .args(["update-ref", "-d", reference])
            .status();
    }
}

/// `wsx task add`: a message after the current turn, with more paths it expects to change and
/// the title of what it now carries. `now` types it into the running turn instead.
pub(crate) fn add_command(
    task: &str,
    text: PromptSource,
    files: &[String],
    title: Option<&str>,
    now: bool,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    let dir = open(project, task)?;
    crate::task::refuse_stopped(&dir.project_id, "add")?;
    let text = text.read(MAX_MESSAGE_BYTES)?;
    if now {
        return send(&dir, HostRequest::Steer { text }, json);
    }
    let files = checked_files(&dir.read_record()?.files, files)?;
    let title = title.map(checked_title).transpose()?;
    send(&dir, HostRequest::Add { text, files, title }, json)
}

/// `wsx task stop`: interrupt the worker.
pub(crate) fn stop_command(task: &str, project: Option<&str>, json: bool) -> Result<()> {
    send(&open(project, task)?, HostRequest::Stop, json)
}

/// `wsx project stop`: the stop file first, so a turn that ends now starts no other; then each
/// chat of the project whose host runs, and each open task that runs or would go on by itself
/// (working, checking, or waiting on disk, load, a slot, a limit or its check-run). A task at rest
/// (ready, failed, waiting on the owner, a plan or hands) is left as it is. The asking chat's own
/// turn goes on to its reply. One call, no model turn. ref: docs/tasks.md "Stop all"
pub(crate) fn stop_all(project: Option<&str>, off: bool, json: bool) -> Result<()> {
    use wsx_core::task::chat_host::{ChatRequest, ChatResponse};
    use wsx_core::task::{call_socket, WaitOn};
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    if off {
        owner_only("project stop --off")?;
        store::set_project_stopped(&project_id, false)?;
        let message = format!("the stop of {name} ended");
        if json {
            return print_json(&json!({ "project": name, "stopped": false, "message": message }));
        }
        println!("{message}");
        return Ok(());
    }
    store::set_project_stopped(&project_id, true)?;
    let asker = actor().chat().map(str::to_string);
    let mut chats_stopped = Vec::new();
    for dir in chats::open_chats(&project_id) {
        if asker.as_deref() == Some(dir.name()) {
            continue;
        }
        // ^ Only a running host: a socket with no host fails at once and starts none.
        let answer =
            call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Stop, HOST_TIMEOUT);
        // ^ `busy`: a turn ran when the stop came, so it was stopped.
        if answer.is_ok_and(|answer| answer.ok && answer.busy) {
            chats_stopped.push(dir.name().to_string());
        }
    }
    let goes_on = |record: &TaskRecord| match record.state {
        TaskState::Working | TaskState::Checking => true,
        TaskState::Waiting => ![WaitOn::Owner, WaitOn::Plan, WaitOn::Hand]
            .into_iter()
            .any(|on| record.waits_on(on)),
        _ => false,
    };
    let (mut tasks_stopped, mut refused) = (Vec::new(), Vec::new());
    for (dir, record) in project_tasks(&project_id)? {
        if !record.as_ref().is_ok_and(goes_on) {
            continue;
        }
        // ^ The running host only: `ask_host` would start a new one for a gone host, and a new
        // host of a working task starts its turn again. A gone host runs nothing.
        let answer = call_socket::<_, wsx_core::task::HostResponse>(
            &dir.socket_path(),
            &HostRequest::Stop,
            HOST_TIMEOUT,
        );
        match answer {
            Ok(answer) if answer.ok => tasks_stopped.push(dir.id),
            Ok(answer) => refused.push(format!("#{}: {}", dir.id, answer.message)),
            Err(error) => refused.push(format!("#{}: {error:#}", dir.id)),
        }
    }
    let list = |ids: &[u32]| {
        ids.iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut message = format!(
        "{name} is stopped: {} chat turn(s) and {} task(s) stopped{}{}; no chat takes a turn and \
         no agent opens, adds to or lands a task until the owner's next message",
        chats_stopped.len(),
        tasks_stopped.len(),
        match chats_stopped.is_empty() {
            true => String::new(),
            false => format!(" (chats {})", chats_stopped.join(", ")),
        },
        match tasks_stopped.is_empty() {
            true => String::new(),
            false => format!(" ({})", list(&tasks_stopped)),
        },
    );
    if !refused.is_empty() {
        message.push_str(&format!("; not stopped: {}", refused.join("; ")));
    }
    if json {
        return print_json(&json!({
            "project": name, "stopped": true, "chats": chats_stopped, "tasks": tasks_stopped,
            "refused": refused, "message": message,
        }));
    }
    println!("{message}");
    Ok(())
}

/// `wsx task move`: the open chat `chat` of this repo owns the tasks from now on, open and landed
/// alike (`TaskRecord::owner_chat`). A chat's agent moves only what it owns. Each chat that
/// owned one and the new owner hear one event. ref: docs/tasks.md "Chats"
pub(crate) fn move_command(
    tasks: &[String],
    chat: &str,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    chat_of_repo(chat, &project_id)?;
    let by = actor();
    let viewer = chats::Viewer::new(&project_id, by.chat());
    let mut moves = Vec::new();
    for task in tasks {
        let dir = open(project, task)?;
        let record = dir.read_record()?;
        let from = chats::owner(record.owner_chat(), viewer.open(), viewer.main())
            .unwrap_or_default()
            .to_string();
        if by.chat().is_some() && from != viewer.name() {
            bail!(
                "task t{} is chat {from}'s, not yours; nothing was moved",
                dir.id
            );
        }
        if from != chat {
            moves.push((dir, record, from));
        }
    }
    for (dir, record, _) in &mut moves {
        // ^ A running host is the writer of the record; with none, write it here.
        let request = HostRequest::Move {
            chat: chat.into(),
            by: by.clone(),
        };
        match call_host(&dir.socket_path(), &request, HOST_TIMEOUT) {
            Ok(response) if !response.ok => bail!("task t{}: {}", dir.id, response.message),
            Ok(_) => {}
            Err(_) => {
                record.moved_to = Some(chat.into());
                record.updated_unix_ms = now_unix_ms();
                dir.write_record(record)?;
                dir.append(LogEvent::Moved {
                    chat: chat.into(),
                    by: by.clone(),
                })?;
            }
        }
    }
    let ids: Vec<u32> = moves.iter().map(|(dir, ..)| dir.id).collect();
    if json {
        print_json(&json!({ "moved": ids, "chat": chat }))?;
    } else {
        println!("moved {} task(s) to chat {chat}", ids.len());
    }
    if ids.is_empty() {
        return Ok(());
    }
    let numbers: Vec<String> = ids.iter().map(|id| format!("#{id}")).collect();
    let line = format!(
        "{} moved to chat {chat} by {}",
        numbers.join(", "),
        String::from(by)
    );
    let mut hearers: Vec<&str> = moves.iter().map(|(.., from)| from.as_str()).collect();
    hearers.push(chat);
    hearers.sort_unstable();
    hearers.dedup();
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    for to in hearers {
        let lines = vec![plain_event(line.clone())];
        if !say_chat(&project_id, &name, &exe, to, lines, Author::Events) {
            eprintln!("chat {to} did not take the event");
        }
    }
    Ok(())
}

/// `wsx task close`: remove the task. A chat closes by its own judgment: what `--discard`
/// drops is kept under a ref for a while. ref: docs/tasks.md "Close"
pub(crate) fn close_command(
    task: &str,
    discard: bool,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    let dir = open(project, task)?;
    let record = dir.read_record()?;
    // ^ A task the owner works on by hand is theirs: no chat closes it.
    if acting_as_chat() && record.waits_on(wsx_core::task::WaitOn::Hand) {
        bail!(
            "task t{} is worked on by hand: only the owner closes it",
            record.id
        );
    }
    close(&dir, discard, json)
}
