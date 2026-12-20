//! The ledger: the bounded project state the lead reads before it acts, and the web
//! client's project brief. ref: docs/tasks.md "Ledger"

use super::chains::Chains;
use super::chat_host::ApprovalLine;
use super::store::TaskDir;
use super::view::{
    check_outcomes, clip, overlaps, project_tasks, read_result, task_agent, task_summary,
};
use super::{copy, status, store, DeployKind, DeployRecord, TaskRecord, TaskState};
use crate::config::project::load_task_config;
use crate::model::workspace::TaskConfig;
use crate::{ops, runtime, stale};
use anyhow::Result;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The whole ledger fits in this many bytes of JSON.
const MAX_LEDGER_BYTES: usize = 16 * 1024;
const RECENT_TASKS: usize = 10;
const SUMMARY_CHARS: usize = 240;
const TITLE_CHARS: usize = 80;
pub const MEMO_CHARS: usize = 600;
const STRAY_WORKTREES: usize = 20;

/// The ledger's git calls, each bounded. A folder whose git timed out is not asked again in
/// this build, and the timeout is a note on the ledger, so a hung git costs one wait and a
/// line, not a list that stops updating.
#[derive(Default)]
struct Git {
    hung: Vec<PathBuf>,
    notes: Vec<String>,
}

impl Git {
    /// `args` in `dir`: its stdout when git succeeded, else none.
    fn run(&mut self, dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
        if self.hung.iter().any(|hung| hung == dir) {
            return None;
        }
        match crate::git::output_with_timeout(
            crate::git::git_cmd(dir).args(args),
            copy::READ_TIMEOUT,
        ) {
            Ok(output) => output.status.success().then_some(output.stdout),
            Err(error) => {
                self.timed_out(dir, &error);
                None
            }
        }
    }

    /// Note a timeout of git in `dir`; any other error is not one.
    fn timed_out(&mut self, dir: &Path, error: &std::io::Error) {
        if error.kind() == std::io::ErrorKind::TimedOut {
            self.hung.push(dir.to_path_buf());
            self.notes.push(format!(
                "git did not answer in {} s in {}; its facts are left out",
                copy::READ_TIMEOUT.as_secs(),
                dir.display()
            ));
        }
    }
}

/// The census's items the ledger names; `total` and `by_kind` count them all.
const CENSUS_ITEMS: usize = 10;

/// The ledger of one project. ref: docs/tasks.md "Ledger"
pub fn build(project_name: &str, main: &Path) -> Result<Value> {
    build_with(project_name, main, true, false)
}

/// `build` with the census of this Mac (`leftovers`), for `wsx chat ledger` alone: the census
/// reads every project's git, wsxd and every process, too much for the web's brief, which is
/// read every 2 s. ref: docs/tasks.md "Close"
pub fn build_with_census(project_name: &str, main: &Path) -> Result<Value> {
    build_with(project_name, main, true, true)
}

/// The ledger as an agent reads it (`wsx chat ledger`): a private chat is its name and a mark,
/// and what waits in it for the owner keeps its kind but not its words
/// (`chats::hide_private`).
pub fn for_agent(mut ledger: Value) -> Value {
    let private: Vec<String> = ledger["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["private"] == true)
        .filter_map(|row| row["name"].as_str().map(str::to_string))
        .collect();
    if let Some(rows) = ledger["chats"].as_array_mut() {
        super::chats::hide_private(rows);
    }
    for item in ledger["for_you"].as_array_mut().into_iter().flatten() {
        if item["chat"]
            .as_str()
            .is_some_and(|chat| private.iter().any(|name| name == chat))
        {
            for words in ["line", "title", "text", "check"] {
                if let Some(value) = item.get_mut(words) {
                    *value = "".into();
                }
            }
            if let Some(options) = item.get_mut("options") {
                *options = Value::Array(Vec::new());
            }
        }
    }
    ledger
}

/// The ledger without its `usage`, for the TUI, which sums the spend on its own timer: the sum
/// parses each changed chat log whole, and the TUI's ledger is read again on every change, so a
/// new message in a 7.5 MiB chat parsed it all (2026-11-28).
pub fn build_without_usage(project_name: &str, main: &Path) -> Result<Value> {
    build_with(project_name, main, false, false)
}

fn build_with(
    project_name: &str,
    main: &Path,
    with_usage: bool,
    with_census: bool,
) -> Result<Value> {
    let settings = load_task_config(main).map_err(|error| anyhow::anyhow!(error))?;
    let project_id = super::store::project_id(project_name, main);
    let tasks = project_tasks(&project_id)?;
    let records: Vec<&TaskRecord> = tasks
        .iter()
        .filter_map(|(_, record)| record.as_ref().ok())
        .collect();
    let approvals = super::store::read_approvals(&project_id).unwrap_or_default();
    let pending = super::chat_host::pending_approvals(&approvals);
    let waiting = super::chat_host::waiting_approvals(&approvals);
    let now = super::now_unix_ms();
    let chains = Chains::of(&tasks, settings.land_auto);
    let mut git = Git::default();
    // ^ The chat each open task belongs to (`chats::owner`): the TUI's chat shows its own tasks.
    let (open_chats, main_chat) = (
        super::chats::open_names(),
        super::store::main_chat(&project_id),
    );
    let mut open = Vec::new();
    let mut recent = Vec::new();
    let mut broken = Vec::new();
    for (dir, record) in &tasks {
        let record = match record {
            Ok(record) => record,
            // ^ A record that does not parse stays on the ledger: one bad file hides no task.
            Err(error) => {
                broken.push(json!({
                    "id": dir.id,
                    "path": dir.file(store::RECORD_FILE),
                    "error": error.root_cause().to_string(),
                }));
                continue;
            }
        };
        if !record.state.is_open() {
            // ^ Its title and result are read after the cut: only the `RECENT_TASKS` kept need them.
            recent.push((record.updated_unix_ms, dir, record));
            continue;
        }
        let summary = task_summary(dir, record);
        let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
        // ^ Read once; the memo, the counts and the status all come from it.
        let result = read_result(dir);
        let mut row = open_row(
            dir,
            record,
            &title,
            &result,
            &Around {
                records: &records,
                pending: &pending,
                chains: &chains,
                settings: &settings,
            },
            now,
        );
        row["chat"] = json!(super::chats::owner(
            record.owner_chat(),
            &open_chats,
            main_chat.as_deref()
        ));
        // ^ The main checkout's changed files this land would overwrite: pressing
        // Land refuses until they are committed or stashed (docs/tasks.md "Ledger").
        if record.state == TaskState::Ready {
            row["land_blocked_by"] = json!(land_blockers_noted(record, &mut git));
        }
        open.push((
            chains.order().iter().position(|id| *id == record.id),
            record.id,
            row,
        ));
    }
    // ^ Chain order, the one rule of every list (`chains::Chains`).
    open.sort_by_key(|(order, id, _)| (*order, *id));
    recent.sort_by_key(|(updated, _, _)| std::cmp::Reverse(*updated));
    recent.truncate(RECENT_TASKS);
    let recent: Vec<Value> = recent
        .into_iter()
        .map(|(_, dir, record)| {
            let summary = task_summary(dir, record);
            let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
            let mut row = closed_row(record, &title, &read_result(dir));
            row["usage"] = json!(usage::task(dir));
            row
        })
        .collect();
    let copies: Vec<&Path> = records
        .iter()
        .filter(|record| record.state.is_open())
        .map(|record| record.working_copy.as_path())
        .collect();
    let main_checkout = main_checkout(main, &mut git);
    let (strays, stray_omitted) = stray_worktrees(main, &copies, &mut git);
    // ^ Open chats with their pill counts (`chats::open_rows`), the main chat is marked (`main`): the
    // TUI's chat rows mark them as the web's Home rows do. A closed chat is history
    // (docs/tasks.md "Chats").
    let attention = super::needs::Attention::read(&project_id, settings.land_auto);
    let chats: Vec<Value> = super::chats::open_rows(&project_id, &attention)
        .into_iter()
        .map(|(_, row)| json!(row))
        .collect();
    let mut ledger = json!({
        "project": project_name,
        // ^ A ready task lands by itself unless this is false (docs/tasks.md "Landing").
        "auto_land": settings.land_auto,
        // ^ Everything that waits for the owner in the project's chats (the TUI's For you list).
        "for_you": super::needs::rows(&attention.asks),
        // ^ Spend today and in 7 days, workers and lead apart (docs/tasks.md "Usage").
        "usage": if with_usage { json!(usage::project(&project_id, now)) } else { Value::Null },
        "main": main_checkout,
        "stray_worktrees": strays,
        "stray_worktrees_omitted": stray_omitted,
        "deploys": deploy_status(project_name, main, &settings).unwrap_or(Value::Null),
        "routines": routines(main),
        // ^ Where the story of a closed task lives; the ledger keeps none (docs/tasks.md "Search").
        "history": "wsx chat search --task <n> | <words>",
        "recent": recent,
        "open": open.iter().map(|(_, _, row)| row.clone()).collect::<Vec<_>>(),
        "open_omitted": 0,
        // ^ Each request in words, as the web and the TUI show it ("Approve push #319 (2 commits)");
        // one the owner approved in the chat that waits for a land reads "release after #382,
        // approved by the owner" (docs/tasks.md "Approvals").
        "approvals": pending
            .iter()
            .map(|line| (line, super::owner::approval_label(line)))
            .chain(waiting.iter().map(|line| (line, super::owner::waiting_label(line))))
            .map(|(line, label)| {
                let mut row = json!(line);
                row["label"] = json!(label);
                row
            })
            .collect::<Vec<_>>(),
        // ^ Open chats; a closed one is history (docs/tasks.md "Chats").
        "chats": chats,
    });
    // ^ Set after `fit_size` counted the rest, and kept: a few short lines.
    if !git.notes.is_empty() {
        ledger["notes"] = json!(git.notes);
    }
    if !broken.is_empty() {
        ledger["broken"] = json!(broken);
    }
    if with_census {
        ledger["leftovers"] = census();
    }
    fit_size(&mut ledger)?;
    Ok(ledger)
}

/// The census of every project on this Mac (`stale::census`): the count of what wsx made that
/// no live owner needs, by kind, and the first `CENSUS_ITEMS`. ref: docs/tasks.md "Close"
fn census() -> Value {
    let projects: Vec<(String, PathBuf)> = crate::config::global::GlobalConfig::load()
        .map(|(config, _)| config.projects)
        .unwrap_or_default()
        .into_iter()
        .map(|project| (project.name, project.path))
        .collect();
    let found = crate::stale::census(&projects);
    let mut by_kind = std::collections::BTreeMap::new();
    for (_, leftover) in &found {
        *by_kind.entry(leftover.kind).or_insert(0usize) += 1;
    }
    json!({
        "total": found.len(),
        "by_kind": by_kind,
        "items": found
            .iter()
            .take(CENSUS_ITEMS)
            .map(|(project, leftover)| {
                let mut row = json!(leftover);
                row["project"] = json!(project);
                row
            })
            .collect::<Vec<_>>(),
    })
}

/// The most lines of a landed row's `changed` and `left_open`.
const REPORT_LINES: usize = 4;

/// The row of a landed or closed task; its usage is added once the row stays.
fn closed_row(record: &TaskRecord, title: &str, result: &Option<Value>) -> Value {
    let mut row = json!({ "id": record.id, "title": title, "state": record.state, "revision": record.revision });
    // ^ The worker's memo, also in its land or close event (docs/tasks.md "Memo").
    if let Some(memo) = result
        .as_ref()
        .and_then(|r| r["result"]["memo"].as_str().map(str::trim))
        .filter(|memo| !memo.is_empty())
    {
        row["memo"] = json!(clip_lines(memo, MEMO_CHARS));
    }
    // ^ A landed task's report in the TUI: what changed, what proves it and what is left.
    let Some(result) = result
        .as_ref()
        .filter(|_| record.state == TaskState::Landed)
    else {
        return row;
    };
    let lines = |values: &Value, field: Option<&str>, most: usize| -> Vec<String> {
        values
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| field.map_or(value, |field| &value[field]).as_str())
            .take(most)
            .map(|line| clip(line, SUMMARY_CHARS))
            .collect()
    };
    row["changed"] = json!(lines(&result["result"]["changed"], None, REPORT_LINES));
    row["evidence"] = json!(lines(&result["result"]["evidence"], Some("check"), 2));
    row["left_open"] = json!(lines(&result["result"]["left_open"], None, REPORT_LINES));
    row["checks"] = check_outcomes(result)
        .into_iter()
        .map(|(command, outcome)| json!({ "command": command, "outcome": outcome }))
        .collect();
    row
}

/// The row of one task for the head of its thread (`wsx chat`'s TUI), read from its own folder:
/// the ledger caps its size and drops rows, a thread's head must not depend on that. A landed
/// task has its report's lists; an open one has its status as the ledger's row has it, without
/// what only the whole project knows (approvals, waiters, chains).
pub fn head_row(project_id: &str, id: u32) -> Option<Value> {
    let dir = TaskDir::open(project_id, id).ok()?;
    let record = dir.read_record().ok()?;
    let summary = task_summary(&dir, &record);
    let title = clip(summary.title.as_deref().unwrap_or_default(), TITLE_CHARS);
    let result = read_result(&dir);
    let mut row = closed_row(&record, &title, &result);
    let settings = load_task_config(&record.project_path).unwrap_or_default();
    row["agent"] = json!(task_agent(&record, &settings));
    if record.state.is_open() {
        let facts = status::Facts::default();
        let now = super::now_unix_ms();
        row["status"] = json!(status::status_with_result(
            &dir,
            &record,
            &facts,
            Some(&result),
            now
        ));
    }
    Some(row)
}

/// What an open row reads of the other tasks: the project's records, the pending approvals and
/// the chains (`chains::Chains`).
#[derive(Clone, Copy)]
struct Around<'a> {
    records: &'a [&'a TaskRecord],
    pending: &'a [&'a ApprovalLine],
    chains: &'a Chains,
    settings: &'a TaskConfig,
}

/// The row of an open task, with `result` as it read `result.json`.
fn open_row(
    dir: &TaskDir,
    record: &TaskRecord,
    title: &str,
    result: &Option<Value>,
    around: &Around,
    now: u64,
) -> Value {
    let Around {
        records,
        pending,
        chains,
        settings,
    } = *around;
    let waiters = status::waiters(records.iter().copied(), record.id);
    let facts = status::Facts {
        approvals: pending,
        waiters: &waiters,
        ..Default::default()
    };
    let status = status::status_with_result(dir, record, &facts, Some(result), now);
    let mut row = json!({
        "id": record.id,
        "title": title,
        "state": record.state,
        "revision": record.revision,
        "agent": task_agent(record, settings),
        "overlaps": overlaps(record, records, false),
        "pictures": result.as_ref().map_or(0, |r| r["result"]["look"]["pictures"].as_array().map_or(0, Vec::len)),
        "summary": result.as_ref().and_then(|r| r["result"]["summary"].as_str()).map(|s| clip(s, SUMMARY_CHARS)),
        // ^ What the host ran; it outranks the worker's summary (docs/tasks.md "Ledger").
        // ^ With each check's run time and its run's wait for the check slot, in ms.
        "checks": result.as_ref().map(|result| check_outcomes(result).into_iter()
            .zip(result["checks"].as_array().into_iter().flatten())
            .map(|((command, outcome), check)| json!({
                "command": command, "outcome": outcome,
                "ms": check["ms"].as_u64().unwrap_or(0),
                "queued_ms": check["queued_ms"].as_u64().unwrap_or(0),
            }))
            .collect::<Vec<_>>()).unwrap_or_default(),
        // ^ What a waiting task waits for: the owner, disk, the check slot or a person's hands.
        "waiting": record.waiting,
        // ^ The same words as every other view (docs/tasks.md "Status").
        "status": status,
        // ^ Held for the owner to try before it lands (docs/tasks.md "Hold").
        "hold": record.hold,
        // ^ Its deliverable is a pull request: the owner's land only ends it (docs/tasks.md "Ready").
        "pull_request": record.pull_request,
        "after": record.after,
        // ^ Held, after, parent, children and where it goes, in the words of every view.
        "flow": super::view::flow(record, records, &status, chains),
        "usage": usage::task(dir),
    });
    // ^ A parent task and its open children (docs/tasks.md "Parent tasks").
    if let Some(parent) = record.parent {
        row["parent"] = json!(parent);
    }
    let children = records
        .iter()
        .filter(|other| other.parent == Some(record.id) && other.state.is_open())
        .count();
    if children > 0 {
        row["children"] = json!(children);
    }
    row
}

/// ^ Memos go first, then the least urgent open tasks, when the ledger is over its size.
fn fit_size(ledger: &mut Value) -> Result<()> {
    if serde_json::to_vec(&*ledger)?.len() > MAX_LEDGER_BYTES {
        for row in ledger["recent"].as_array_mut().into_iter().flatten() {
            row.as_object_mut().map(|fields| fields.remove("memo"));
        }
    }
    let mut omitted = 0;
    while serde_json::to_vec(&*ledger)?.len() > MAX_LEDGER_BYTES {
        if ledger["open"].as_array_mut().and_then(Vec::pop).is_none() {
            ledger["recent"] = json!([]);
            break;
        }
        omitted += 1;
        ledger["open_omitted"] = json!(omitted);
    }
    Ok(())
}

/// The main checkout's changed files that landing `record`'s revision would overwrite;
/// none when that cannot be told. ref: docs/tasks.md "Landing"
pub fn land_blockers(record: &TaskRecord) -> Vec<String> {
    land_blockers_noted(record, &mut Git::default())
}

fn land_blockers_noted(record: &TaskRecord, git: &mut Git) -> Vec<String> {
    if git.hung.contains(&record.project_path) {
        return Vec::new();
    }
    copy::resolve_commit(&record.working_copy, "HEAD")
        .and_then(|head| copy::land_blockers(&record.project_path, &record.default_branch, &head))
        .unwrap_or_else(|error| {
            if let Some(io) = error.root_cause().downcast_ref::<std::io::Error>() {
                git.timed_out(&record.project_path, io);
            }
            Vec::new()
        })
}

/// At most `chars` characters of `text`, its lines kept.
fn clip_lines(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The main checkout's branch and how many files it has changed (tracked or new).
fn main_checkout(main: &Path, git: &mut Git) -> Value {
    let mut text = |args: &[&str]| {
        git.run(main, args)
            .map(|stdout| String::from_utf8_lossy(&stdout).into_owned())
    };
    json!({
        "path": main,
        "branch": text(&["rev-parse", "--abbrev-ref", "HEAD"]).map(|branch| branch.trim().to_string()),
        "changed_files": text(&["status", "--porcelain"]).map(|status| status.lines().count()),
    })
}

/// The project's worktrees, from git and wsxd, that are neither the main checkout nor an
/// open task's working copy: the owner's cleanup candidates. Nothing here deletes one.
/// ref: docs/tasks.md "Ledger"
fn stray_worktrees(main: &Path, copies: &[&Path], git: &mut Git) -> (Vec<Value>, usize) {
    let same = crate::fs_util::same_folder;
    let mut found: Vec<(PathBuf, String)> = crate::git::worktree::list_worktrees(main)
        .unwrap_or_else(|error| {
            if let Some(io) = error.root_cause().downcast_ref::<std::io::Error>() {
                git.timed_out(main, io);
            }
            Vec::new()
        })
        .into_iter()
        .map(|entry| (entry.path, entry.branch))
        .collect();
    // ^ wsxd keeps a worktree it knows with its sessions, also after git forgot it.
    let snapshot = runtime::Client::new(runtime::default_socket_path())
        .call(&runtime::Request::Snapshot)
        .ok()
        .and_then(|response| match response {
            runtime::Response::Snapshot(snapshot) => Some(snapshot),
            _ => None,
        });
    if let Some(snapshot) = &snapshot {
        let project = snapshot
            .projects
            .iter()
            .find(|project| same(&project.path, main));
        for worktree in snapshot
            .worktrees
            .iter()
            .filter(|worktree| project.is_some_and(|project| project.id == worktree.project_id))
        {
            if !found.iter().any(|(path, _)| same(path, &worktree.path)) {
                found.push((worktree.path.clone(), worktree.branch.clone()));
            }
        }
    }
    found.retain(|(path, _)| !same(path, main) && !copies.iter().any(|copy| same(path, copy)));
    found.sort();
    let omitted = found.len().saturating_sub(STRAY_WORKTREES);
    let rows = found
        .into_iter()
        .take(STRAY_WORKTREES)
        .map(|(path, branch)| {
            let missing = !path.is_dir();
            // ^ The sweep's rule (`stale::loss`) with this ledger's git runs, which keep their
            // timeout notes. Git silent: dirty and unmerged are null.
            let loss = stale::loss_with(main, &path, &branch, &mut |dir, args| {
                git.run(dir, args)
                    .map(|stdout| String::from_utf8_lossy(&stdout).into_owned())
            });
            let sessions = snapshot.as_ref().map_or(0, |snapshot| {
                snapshot
                    .worktrees
                    .iter()
                    .filter(|worktree| same(&worktree.path, &path))
                    .map(|worktree| {
                        snapshot
                            .sessions
                            .iter()
                            .filter(|session| session.worktree_id == worktree.id)
                            .count()
                    })
                    .sum::<usize>()
            });
            json!({
                "path": path,
                "branch": branch,
                "dirty": loss.as_ref().map(|loss| loss.dirty_total),
                "unmerged": loss.as_ref().map(|loss| loss.unmerged),
                "missing": missing,
                "sessions": sessions,
            })
        })
        .collect();
    (rows, omitted)
}

/// The ref a deploy defaults to and `behind` counts against: the local default branch.
pub fn default_ref(main: &Path) -> String {
    format!("refs/heads/{}", ops::detect_default_branch(main))
}

pub fn kind_name(kind: DeployKind) -> &'static str {
    match kind {
        DeployKind::Deploy => "deploy",
        DeployKind::Release => "release",
    }
}

/// The routines `routine_rows` lists, or why it cannot: an `error` when the scheduler does not
/// answer and the project has routines.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum RoutineList {
    Rows(Vec<RoutineRow>),
    Failed { error: String },
}

/// One routine as the scheduler lists it. `command` and the last run's `finished_unix_ms` come
/// with `full`, its `message` with a `chat`.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RoutineRow {
    pub name: String,
    pub enabled: bool,
    pub post: bool,
    pub trigger: String,
    pub next_run_unix_ms: Option<i64>,
    pub running: bool,
    pub last: Option<RoutineLast>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings_exit: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RoutineLast {
    pub status: crate::routine::RunStatus,
    pub exit: Option<i32>,
    pub unix_ms: i64,
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_unix_ms: Option<i64>,
    /// The id of the events message that told of the run's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<u64>,
}

/// The ledger lists at most this many routines.
const ROUTINES: usize = 20;

/// A full row's command keeps this many words, each cut to this many characters.
const ARGV_WORDS: usize = 40;
const ARGV_CHARS: usize = 200;

/// The project's routines as wsxd's scheduler lists them, without starting it: name, trigger,
/// next run and the last run; `{error}` when the scheduler does not answer and the project
/// has routines. ref: docs/tasks.md "Routines"
pub fn routines(main: &Path) -> Value {
    json!(routine_rows(main, ROUTINES, false, None).0)
}

/// The counts of the project's routines (`routine::Counts`), zero when the scheduler does not
/// answer. ref: docs/web-client-tasks.md "Home"
pub fn routine_counts(main: &Path) -> crate::routine::Counts {
    routine_rows(main, 0, false, None).1
}

/// `routines` for at most `limit` routines; `full` adds each row's `command` (clipped) and the
/// last run's `finished_unix_ms`; `chat` adds its `message`, the id of the events message that
/// told of its end (`chat::run_messages`, null for none). The web client's routine list reads
/// it that way; the agent's ledger does not, so the id costs no tokens. The counts are those of
/// all the routines, not only the rows shown.
pub fn routine_rows(
    main: &Path,
    limit: usize,
    full: bool,
    chat: Option<&super::store::ChatDir>,
) -> (RoutineList, crate::routine::Counts) {
    let none = crate::routine::Counts::default();
    use crate::routine::{request, store, Action, Response};
    let listed = request(&crate::runtime::Client::local(), main, Action::List);
    let views = match listed {
        Ok(Response::Routines { routines, .. }) => routines,
        Ok(other) => {
            return (
                RoutineList::Failed {
                    error: format!("unexpected answer: {other:?}"),
                },
                none,
            )
        }
        Err(error) => {
            // ^ No routine file: nothing to schedule, so a stopped scheduler is not news.
            let defined = store::canonical_project(main)
                .is_ok_and(|project| store::project_file(&store::root(), &project).exists());
            return match defined {
                true => (
                    RoutineList::Failed {
                        error: format!("the routine scheduler does not answer: {error}"),
                    },
                    none,
                ),
                false => (RoutineList::Rows(Vec::new()), none),
            };
        }
    };
    let shown: Vec<&crate::routine::RoutineView> = views.iter().take(limit).collect();
    let messages = chat.map(|dir| {
        let runs: Vec<_> = shown
            .iter()
            .filter_map(|view| view.latest_run.as_ref())
            .collect();
        let found = super::chat::run_messages(dir, &runs);
        let mut found = found.into_iter();
        shown
            .iter()
            .map(|view| {
                view.latest_run
                    .as_ref()
                    .and_then(|_| found.next().flatten())
            })
            .collect::<Vec<_>>()
    });
    let rows: Vec<RoutineRow> = shown
        .iter()
        .enumerate()
        .map(|(at, view)| RoutineRow {
            name: view.routine.name.clone(),
            enabled: view.routine.enabled,
            post: view.routine.post,
            trigger: crate::routine::local::trigger_text(&view.routine.trigger),
            next_run_unix_ms: view.next_run_epoch.map(|epoch| epoch * 1000),
            running: view.running,
            last: view.latest_run.as_ref().map(|run| RoutineLast {
                status: run.status,
                exit: run.exit_code,
                unix_ms: run.started_epoch * 1000,
                duration_ms: run
                    .finished_epoch
                    .map(|end| (end - run.started_epoch) * 1000),
                finished_unix_ms: run
                    .finished_epoch
                    .filter(|_| full)
                    .map(|epoch| epoch * 1000),
                message: messages.as_ref().and_then(|messages| messages[at]),
            }),
            findings_exit: view.routine.findings_exit.clone(),
            command: full.then(|| {
                view.routine
                    .command
                    .iter()
                    .take(ARGV_WORDS)
                    .map(|word| word.chars().take(ARGV_CHARS).collect())
                    .collect()
            }),
        })
        .collect();
    (RoutineList::Rows(rows), crate::routine::Counts::of(&views))
}

/// The ledger's `deploys` show this many last lines of a failed attempt's output.
const FAILED_LINES: usize = 40;

/// ... and at most this many bytes of them, so the ledger stays small.
const FAILED_BYTES: usize = 4 * 1024;

/// The last `lines` lines of `text`.
pub fn tail_lines(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.trim_end().lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// The end of a failed attempt's output as the ledger shows it.
fn failed_tail(text: &str) -> String {
    let tail = tail_lines(text, FAILED_LINES);
    let mut start = tail.len().saturating_sub(FAILED_BYTES);
    while !tail.is_char_boundary(start) {
        start += 1;
    }
    tail[start..].to_string()
}

/// The commit of the newest successful run of `kind` among `records`: where what the next run
/// ships begins.
pub fn previous_success(records: &[DeployRecord], kind: DeployKind) -> Option<&str> {
    records
        .iter()
        .rev()
        .find(|record| record.kind == kind && record.exit == Some(0))
        .map(|record| record.commit.as_str())
}

/// The landed tasks a deploy or release of `commit` puts live: those whose landed commit it
/// holds and the previous success of its kind did not. `records`: the ones before this run. None
/// when git cannot list them. ref: docs/tasks.md "Deploy and release"
pub fn made_live(
    _project_id: &str,
    main: &Path,
    records: &[DeployRecord],
    kind: DeployKind,
    commit: &str,
) -> Option<Vec<u32>> {
    let previous = previous_success(records, kind);
    let _ = copy::commits_in(main, previous, commit).ok()?;
    Some(Vec::new())
}

/// The deploy or release that runs now, as `{kind, commit, since_unix_ms}`, or `null`.
pub fn running_deploy(project_id: &str) -> Option<RunningNow> {
    store::running_deploy(project_id).map(|run| RunningNow {
        kind: run.kind,
        commit: run.commit,
        since_unix_ms: run.since_unix_ms,
    })
}

/// The deploy or release that runs now.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunningNow {
    pub kind: DeployKind,
    pub commit: String,
    pub since_unix_ms: u64,
}

/// The last successful deploy and release, how far each is behind the default branch,
/// how many attempts failed since, and what runs now.
pub fn deploy_status(
    project_name: &str,
    main: &Path,
    settings: &TaskConfig,
) -> Result<serde_json::Value> {
    let project_id = store::project_id(project_name, main);
    let records = store::read_deploys(&project_id)?;
    let default = default_ref(main);
    let tip = copy::resolve_commit(main, &default).ok();
    let running = running_deploy(&project_id);
    let mut out = json!({ "default_branch": default, "tip": tip, "running": running });
    for kind in [DeployKind::Deploy, DeployKind::Release] {
        let configured = match kind {
            DeployKind::Deploy => settings.deploy_command.is_some(),
            DeployKind::Release => settings.release_command.is_some(),
        };
        // ^ Newest first: attempts that failed until the last success of this kind.
        let (mut last, mut failed_since, mut failed) = (None, 0, None);
        for record in records.iter().rev().filter(|record| record.kind == kind) {
            if record.exit == Some(0) {
                last = Some(record);
                break;
            }
            failed_since += 1;
            failed = failed.or(Some(record));
        }
        let name = kind_name(kind);
        out[name] = match last {
            None => {
                json!({ "commit": null, "failed_since": failed_since, "configured": configured })
            }
            Some(record) => json!({
                "commit": record.commit,
                "unix_ms": record.unix_ms,
                "behind": tip
                    .as_deref()
                    .and_then(|tip| copy::unlanded_commits(main, tip, &record.commit).ok()),
                "failed_since": failed_since,
                "configured": configured,
            }),
        };
        // ^ What the newest failed attempt ended with: the end of its output.
        if let Some(failed) = failed {
            out[name]["failed"] = json!({
                "commit": failed.commit,
                "exit": failed.exit,
                "unix_ms": failed.unix_ms,
                "output": failed.output.as_deref().map(failed_tail),
            });
        }
    }
    Ok(out)
}

#[allow(dead_code)]
pub mod usage {
    //! Token use and cost summed from the task and lead logs' `usage`, for `task show`, the
    //! ledger, the TUI and the web client. ref: docs/tasks.md "Usage"

    use crate::task::chat_host::{ChatEntry, ChatEvent};
    use crate::task::store::{self, ChatDir, TaskDir};
    use crate::task::view::project_tasks;
    use crate::task::{LogEvent, TurnUsage};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use std::collections::{BTreeSet, HashMap};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Instant, SystemTime};

    const DAY_MS: u64 = 24 * 3_600_000;

    /// What some turns cost: the sum of their `usage`.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[serde(default)]
    pub struct Usage {
        pub cost_micro_usd: u64,
        pub input_tokens: u64,
        pub cache_read_tokens: u64,
        pub cache_creation_tokens: u64,
        pub output_tokens: u64,
        pub turns: u64,
        /// Of `turns`, the keep-warm pings (docs/tasks.md "Context rotation").
        pub pings: u64,
    }

    impl Usage {
        fn add(&mut self, other: &Usage) {
            self.cost_micro_usd += other.cost_micro_usd;
            self.input_tokens += other.input_tokens;
            self.cache_read_tokens += other.cache_read_tokens;
            self.cache_creation_tokens += other.cache_creation_tokens;
            self.output_tokens += other.output_tokens;
            self.turns += other.turns;
            self.pings += other.pings;
        }

        /// "$3.42 · in 12k · cache 1.2M read / 80k write · out 9k · 14 turns".
        pub fn line(&self) -> String {
            format!(
                "{} · in {} · cache {} read / {} write · out {} · {} turn{}",
                usd(self.cost_micro_usd),
                tokens(self.input_tokens),
                tokens(self.cache_read_tokens),
                tokens(self.cache_creation_tokens),
                tokens(self.output_tokens),
                self.turns,
                if self.turns == 1 { "" } else { "s" }
            )
        }

        /// The turns of `turns` at or after `since` (unix ms).
        pub fn since(turns: &[Turn], since: u64) -> Usage {
            let mut sum = Usage::default();
            for turn in turns.iter().filter(|turn| turn.unix_ms >= since) {
                sum.add(&turn.usage);
            }
            sum
        }
    }

    /// What a project's spend is split into per day: the usual workflow steps, any other worker
    /// turn, and the lead. The web client gives each one fixed color. ref: docs/tasks.md "Usage"
    const PARTS: [&str; 7] = [
        "build", "plan", "context", "review", "memo", "other", "manager",
    ];
    const PART_REVIEW: usize = 3;
    const PART_OTHER: usize = 5;
    const PART_MANAGER: usize = 6;

    /// One model turn: when, of which part, on which agent, and what it cost.
    #[derive(Debug, Clone)]
    pub struct Turn {
        pub unix_ms: u64,
        part: usize,
        /// `adapter/model`, or `unknown` for a turn whose adapter no record names.
        agent: Arc<str>,
        pub usage: Usage,
    }

    /// Who ran a turn: a task's worker or the project's lead.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Who {
        Workers,
        Manager,
    }

    /// The turns a spend's days and total count: since this machine's midnight, the 7 days, or
    /// since the start of Claude's current limit window of that kind (`limits`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Period {
        Today,
        Week,
        FiveHour,
        SevenDay,
    }

    /// Which turns a spend counts (docs/web-client-tasks.md "Usage"). The default counts all of
    /// the 7 days.
    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Filter {
        pub period: Option<Period>,
        pub who: Option<Who>,
        /// An adapter (`claude`) or one model of it (`claude/claude-opus-5-5`).
        pub agent: Option<String>,
    }

    impl Filter {
        /// A turn of this agent and of these hands; the period is `start`'s.
        fn takes(&self, turn: &Turn) -> bool {
            let who = match self.who {
                Some(Who::Workers) => turn.part != PART_MANAGER,
                Some(Who::Manager) => turn.part == PART_MANAGER,
                None => true,
            };
            who && self.agent.as_deref().is_none_or(|agent| {
                *turn.agent == *agent
                    || turn
                        .agent
                        .strip_prefix(agent)
                        .is_some_and(|model| model.starts_with('/'))
            })
        }
    }

    /// `adapter/model` of a turn: its own adapter, else `adapter` (its task's, from task.json).
    /// A turn with neither is `unknown`; one with no model is `<adapter>/unknown`.
    fn agent_of(usage: Option<&TurnUsage>, adapter: &str) -> Arc<str> {
        let own = usage.map_or("", |usage| usage.adapter.as_str());
        let adapter = if own.is_empty() { adapter } else { own };
        let model = usage.map_or("", |usage| usage.model.as_str());
        match (adapter, model) {
            ("", _) => "unknown".into(),
            (adapter, "") => format!("{adapter}/unknown").into(),
            (adapter, model) => format!("{adapter}/{model}").into(),
        }
    }

    /// "$3.42".
    pub fn usd(micro: u64) -> String {
        format!("${:.2}", micro as f64 / 1e6)
    }

    /// "950", "12k", "1.2M".
    pub fn tokens(count: u64) -> String {
        match count {
            0..1_000 => count.to_string(),
            1_000..1_000_000 => format!("{}k", count / 1_000),
            _ => format!("{:.1}M", count as f64 / 1e6),
        }
    }

    /// Each turn with its time. A line written before `session_cost_micro_usd` existed (commit
    /// 94f0b26) has it 0 and `cost_micro_usd` holding the session's running total, so its
    /// turn's part is the difference from the previous such line, as `scripts/usage-report.py`
    /// counts it.
    fn turns<'a>(
        lines: impl Iterator<Item = (u64, usize, Option<&'a TurnUsage>, bool)>,
        adapter: &str,
    ) -> Vec<Turn> {
        let mut running = 0;
        lines
            .map(|(unix_ms, part, usage, ping)| {
                let agent = agent_of(usage, adapter);
                let legacy = usage.is_some_and(|usage| usage.session_cost_micro_usd == 0);
                let usage = usage.cloned().unwrap_or_default();
                let mut cost = usage.cost_micro_usd;
                if legacy {
                    cost = cost.checked_sub(running).unwrap_or(cost);
                    running = usage.cost_micro_usd;
                }
                Turn {
                    unix_ms,
                    part,
                    agent,
                    usage: Usage {
                        cost_micro_usd: cost,
                        input_tokens: usage.input_tokens,
                        cache_read_tokens: usage.cache_read_tokens,
                        cache_creation_tokens: usage.cache_creation_tokens,
                        output_tokens: usage.output_tokens,
                        turns: 1,
                        pings: u64::from(ping),
                    },
                }
            })
            .collect()
    }

    type Stamp = Vec<Option<(u64, SystemTime)>>;
    type Turns = Arc<Vec<Turn>>;

    /// A cached log not asked for in this long is dropped at the next read of a log.
    const CACHE_IDLE: std::time::Duration = std::time::Duration::from_secs(600);

    struct Entry {
        stamp: Stamp,
        turns: Turns,
        used: Instant,
    }

    /// ^ Each log's turns, read again only when one of its files changed size or mtime: the web
    /// server and the TUI ask for them on every poll. A log that nobody asked for in
    /// `CACHE_IDLE` (a task or project that is gone, a project the view left) leaves it, so a
    /// long session over many projects does not keep every log it ever saw.
    static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

    /// The cache, also after a panic while it was held: an entry is whole or absent.
    fn cache() -> std::sync::MutexGuard<'static, Option<HashMap<PathBuf, Entry>>> {
        CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn cached(files: &[PathBuf], read: impl FnOnce() -> Vec<Turn>) -> Turns {
        let stamp: Stamp = files
            .iter()
            .map(|path| {
                let meta = std::fs::metadata(path).ok()?;
                Some((meta.len(), meta.modified().ok()?))
            })
            .collect();
        let key = files[files.len() - 1].clone();
        if let Some(entry) = cache().get_or_insert_default().get_mut(&key) {
            if entry.stamp == stamp {
                entry.used = Instant::now();
                return entry.turns.clone();
            }
        }
        let turns = Arc::new(read());
        let mut cache = cache();
        let map = cache.get_or_insert_default();
        map.retain(|_, entry| entry.used.elapsed() < CACHE_IDLE);
        map.insert(
            key,
            Entry {
                stamp,
                turns: turns.clone(),
                used: Instant::now(),
            },
        );
        turns
    }

    /// The worker turns of a task: its log's `result`, `ping` and `review` lines. A line from before
    /// `adapter` counts under the task's adapter. ref: docs/tasks.md "Usage"
    fn task_turns(dir: &TaskDir) -> Turns {
        cached(&[dir.file(store::LOG_FILE)], || {
            let log = dir.read_log().unwrap_or_default();
            let adapter = dir
                .read_record()
                .map(|record| record.adapter)
                .unwrap_or_default();
            let lines = log.iter().filter_map(|entry| match &entry.event {
                LogEvent::Result { usage, step, .. } => {
                    let part = step
                        .as_deref()
                        .and_then(|step| PARTS[..PART_OTHER].iter().position(|part| *part == step))
                        .unwrap_or(PART_OTHER);
                    Some((entry.unix_ms, part, usage.as_ref(), false))
                }
                // ^ A keep-warm ping is no step's work. ref: docs/tasks.md "Context rotation"
                LogEvent::Ping { usage } => Some((entry.unix_ms, PART_OTHER, usage.as_ref(), true)),
                // ^ The review job's call. ref: docs/tasks.md "Review"
                LogEvent::Review { usage, .. } => {
                    Some((entry.unix_ms, PART_REVIEW, usage.as_ref(), false))
                }
                _ => None,
            });
            turns(lines, &adapter)
        })
    }

    /// A task's whole usage.
    pub fn task(dir: &TaskDir) -> Usage {
        Usage::since(&task_turns(dir), 0)
    }

    /// The lead's turns: its replies and pings in both log files. A line from before `adapter`
    /// is `unknown`: no record tells which agent the lead ran then.
    fn chat_turns(dir: &ChatDir) -> Turns {
        cached(&dir.log_files(), || {
            chat_log_turns(&dir.read_log().unwrap_or_default())
        })
    }

    fn chat_log_turns(log: &[ChatEntry]) -> Vec<Turn> {
        let lines = log.iter().filter_map(|entry| match &entry.event {
            ChatEvent::Reply { usage, .. } => {
                Some((entry.unix_ms, PART_MANAGER, usage.as_ref(), false))
            }
            ChatEvent::Ping { usage } => Some((entry.unix_ms, PART_MANAGER, usage.as_ref(), true)),
            _ => None,
        });
        turns(lines, "")
    }

    /// How many days the project's usage covers, today included.
    const DAYS: usize = 7;
    /// The earliest a period reaches back: a 7-day limit window can start before the 7 days'
    /// first midnight.
    const SINCE_MAX_MS: u64 = 8 * DAY_MS;

    /// The local midnight that starts the 7 days, today included.
    fn week_start(now_ms: u64) -> u64 {
        let mut week = local_midnight_ms(now_ms);
        for _ in 1..DAYS {
            week = local_midnight_ms(week.saturating_sub(1));
        }
        week
    }

    /// When `filter`'s period starts. A limit window not in `limits` has reset and its next one
    /// starts with Claude's next turn, so it holds none yet.
    fn start(filter: &Filter, now_ms: u64, limits: &[LimitState]) -> u64 {
        let window = |kind: &str| {
            limits
                .iter()
                .flat_map(|limit| &limit.windows)
                .find(|window| window.kind == kind)
                .and_then(|window| window.start_ms)
                .unwrap_or(now_ms)
        };
        let since = match filter.period {
            None | Some(Period::Week) => week_start(now_ms),
            Some(Period::Today) => local_midnight_ms(now_ms),
            Some(Period::FiveHour) => window("five_hour"),
            Some(Period::SevenDay) => window("seven_day"),
        };
        since.max(now_ms.saturating_sub(SINCE_MAX_MS))
    }

    /// Workers and lead apart, over one window.
    #[derive(Debug, Clone, Copy, Default, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct Window {
        workers: Usage,
        manager: Usage,
    }

    /// One day: its cost per `PARTS` and its token use.
    #[derive(Debug, Clone, Copy, Default)]
    struct Day {
        day_ms: u64,
        costs: [u64; PARTS.len()],
        usage: Usage,
    }

    /// What `project` and `all` sum: the windows, the days from the filter's start (newest
    /// first), the filter's whole slice, and the agents of the 7 days.
    #[derive(Debug, Clone, Default)]
    struct Spend {
        today: Window,
        week: Window,
        days: Vec<Day>,
        total: Usage,
        agents: BTreeSet<String>,
    }

    impl Spend {
        fn add(&mut self, other: &Spend) {
            for (mine, theirs) in [
                (&mut self.today, &other.today),
                (&mut self.week, &other.week),
            ] {
                mine.workers.add(&theirs.workers);
                mine.manager.add(&theirs.manager);
            }
            self.days.resize(other.days.len(), Day::default());
            for (mine, theirs) in self.days.iter_mut().zip(&other.days) {
                mine.day_ms = theirs.day_ms;
                for (cost, other) in mine.costs.iter_mut().zip(theirs.costs) {
                    *cost += other;
                }
                mine.usage.add(&theirs.usage);
            }
            self.total.add(&other.total);
            self.agents.extend(other.agents.iter().cloned());
        }

        fn report(&self) -> SpendReport {
            SpendReport {
                today: self.today,
                week: self.week,
                days: self
                    .days
                    .iter()
                    .map(|day| DayReport {
                        day_ms: day.day_ms,
                        parts: PARTS
                            .iter()
                            .zip(day.costs)
                            .filter(|(_, cost)| *cost > 0)
                            .map(|(part, cost)| (part.to_string(), cost))
                            .collect(),
                        usage: day.usage,
                    })
                    .collect(),
            }
        }
    }

    /// A spend: today's and the week's windows, and each day's.
    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct SpendReport {
        pub today: Window,
        pub week: Window,
        pub days: Vec<DayReport>,
    }

    /// One day: the cost of each part (workers, lead, ...) that spent, and the day's usage.
    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct DayReport {
        pub day_ms: u64,
        pub parts: std::collections::BTreeMap<String, u64>,
        pub usage: Usage,
    }

    /// The granted projects' spend of a filter (`all`).
    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct AllReport {
        #[serde(flatten)]
        pub spend: SpendReport,
        pub total: Usage,
        pub agents: BTreeSet<String>,
        pub projects: Vec<ProjectCost>,
        pub limits: Vec<LimitState>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct ProjectCost {
        pub name: String,
        pub cost_micro_usd: u64,
    }

    /// Claude's limit state (`limits`).
    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct LimitState {
        pub agent: &'static str,
        pub as_of_ms: Option<u64>,
        pub status: String,
        pub windows: Vec<LimitWindow>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct LimitWindow {
        pub kind: String,
        pub status: String,
        /// 0 to 1, when known.
        pub utilization: Option<f64>,
        pub resets_ms: u64,
        pub start_ms: Option<u64>,
    }

    /// The project's spend: see `Spend`. The windows follow the filter's agent and hands; the
    /// days and the total also `since`, the period's `start`. A task not updated since then had
    /// no turn in them and is not read.
    fn spend(project_id: &str, now_ms: u64, filter: &Filter, since: u64) -> Spend {
        let today = local_midnight_ms(now_ms);
        let week = week_start(now_ms);
        let mut starts = vec![today];
        while starts[starts.len() - 1] > since {
            starts.push(local_midnight_ms(
                starts[starts.len() - 1].saturating_sub(1),
            ));
        }
        let mut sum = Spend {
            days: starts
                .iter()
                .map(|day_ms| Day {
                    day_ms: *day_ms,
                    ..Day::default()
                })
                .collect(),
            ..Spend::default()
        };
        let add = |sum: &mut Spend, turns: &[Turn]| {
            let (mut on_today, mut on_week) = (Usage::default(), Usage::default());
            for turn in turns {
                if turn.unix_ms >= week && !sum.agents.contains(&*turn.agent) {
                    if let Some((adapter, _)) = turn.agent.split_once('/') {
                        sum.agents.insert(adapter.to_string());
                    }
                    sum.agents.insert(turn.agent.to_string());
                }
                if !filter.takes(turn) {
                    continue;
                }
                if turn.unix_ms >= today {
                    on_today.add(&turn.usage);
                }
                if turn.unix_ms >= week {
                    on_week.add(&turn.usage);
                }
                if turn.unix_ms >= since {
                    if let Some(day) = starts.iter().position(|start| turn.unix_ms >= *start) {
                        sum.days[day].costs[turn.part] += turn.usage.cost_micro_usd;
                        sum.days[day].usage.add(&turn.usage);
                    }
                    sum.total.add(&turn.usage);
                }
            }
            (on_today, on_week)
        };
        for (dir, record) in project_tasks(project_id).unwrap_or_default() {
            if record.is_ok_and(|record| record.updated_unix_ms >= since.min(week)) {
                let (today, week) = add(&mut sum, &task_turns(&dir));
                sum.today.workers.add(&today);
                sum.week.workers.add(&week);
            }
        }
        let manager = ChatDir::main(project_id)
            .ok()
            .flatten()
            .map(|dir| chat_turns(&dir))
            .unwrap_or_default();
        (sum.today.manager, sum.week.manager) = add(&mut sum, &manager);
        sum
    }

    /// The project's spend today (since local midnight) and in the last 7 days from a local
    /// midnight, workers and lead apart, and per day (newest first) by `PARTS`.
    pub fn project(project_id: &str, now_ms: u64) -> SpendReport {
        spend(project_id, now_ms, &Filter::default(), week_start(now_ms)).report()
    }

    /// `project`'s spend of `filter` summed over `projects` (name, task store id), plus `total`
    /// (the filter's slice), `agents` (each adapter and `adapter/model` of the 7 days, for the
    /// agent choice), `projects` (each one's cost in the slice, the dearest first; one that spent
    /// nothing has no row) and `limits` (see `limits`). ref: docs/web-client-tasks.md "Usage"
    pub fn all(projects: &[(String, String)], now_ms: u64, filter: &Filter) -> AllReport {
        let mut sum = Spend::default();
        let mut rows: Vec<(String, u64)> = Vec::new();
        let limits = limits(now_ms);
        let since = start(filter, now_ms, &limits);
        for (name, store) in projects {
            let each = spend(store, now_ms, filter, since);
            sum.add(&each);
            if each.total.cost_micro_usd > 0 {
                rows.push((name.clone(), each.total.cost_micro_usd));
            }
        }
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        AllReport {
            spend: sum.report(),
            total: sum.total,
            agents: sum.agents,
            projects: rows
                .into_iter()
                .map(|(name, cost_micro_usd)| ProjectCost {
                    name,
                    cost_micro_usd,
                })
                .collect(),
            limits,
        }
    }

    /// How long each of Claude's limit windows lasts, by the kind `rate_limit_info` names.
    const WINDOWS: [(&str, u64); 2] = [("five_hour", 5 * 3_600_000), ("seven_day", 7 * DAY_MS)];

    /// Claude's newest limit state (`store::rate_limit` of the `claude` account; Pi reports none):
    /// `[{agent, as_of_ms, status, windows}]`, each window `{kind, status, utilization,
    /// resets_ms, start_ms}` that has not reset yet. `utilization` (0 to 1) and `start_ms`
    /// (`resets_ms` less the window's length) only when known. Empty with no record or none left.
    /// ref: docs/tasks.md "Usage"
    pub fn limits(now_ms: u64) -> Vec<LimitState> {
        let Some(record) = store::rate_limit("claude", now_ms) else {
            return Vec::new();
        };
        let info = &record["info"];
        let window = |kind: &str, each: &Value| {
            let resets_ms = each["resetsAt"].as_u64()?.checked_mul(1000)?;
            (resets_ms > now_ms).then(|| {
                let length = WINDOWS.iter().find(|(name, _)| *name == kind);
                LimitWindow {
                    kind: kind.to_string(),
                    status: each["status"].as_str().unwrap_or("").to_string(),
                    utilization: each["utilization"].as_f64(),
                    resets_ms,
                    start_ms: length.map(|(_, length)| resets_ms.saturating_sub(*length)),
                }
            })
        };
        // ^ Claude Code 2.1.316 names each window in `unifiedWindows`; an older line names one.
        let windows: Vec<LimitWindow> = match info["unifiedWindows"].as_object() {
            Some(each) => each
                .iter()
                .filter_map(|(kind, each)| window(kind, each))
                .collect(),
            None => info["rateLimitType"]
                .as_str()
                .and_then(|kind| window(kind, info))
                .into_iter()
                .collect(),
        };
        if windows.is_empty() {
            return Vec::new();
        }
        vec![LimitState {
            agent: "claude",
            as_of_ms: record["unix_ms"].as_u64(),
            status: info["status"].as_str().unwrap_or("").to_string(),
            windows,
        }]
    }

    /// The start of `now_ms`'s day in this machine's zone; 24 hours back when that cannot be told.
    pub fn local_midnight_ms(now_ms: u64) -> u64 {
        let fallback = now_ms.saturating_sub(DAY_MS);
        let Some(mut tm) = i64::try_from(now_ms / 1000)
            .ok()
            .and_then(crate::routine::local::local_tm)
        else {
            return fallback;
        };
        (tm.tm_hour, tm.tm_min, tm.tm_sec) = (0, 0, 0);
        tm.tm_isdst = -1;
        // SAFETY: tm is a valid, filled struct.
        let midnight = unsafe { libc::mktime(&mut tm) };
        u64::try_from(midnight).map_or(fallback, |secs| secs * 1000)
    }
}
