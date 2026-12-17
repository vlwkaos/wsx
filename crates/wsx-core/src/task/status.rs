//! A task's status in words: a short label for a row or a pill, and a sentence that says what
//! the task waits for, why, how long, and what comes next. The web client, the TUI, `wsx task`
//! and the lead's events all show these words; none makes its own. Decisions never read
//! them: they test the record. ref: docs/tasks.md "Status"

use super::chat_host::ApprovalLine;
use super::needs::what;
use super::store::TaskDir;
use super::view::{check_outcomes, clip, read_result, readable_title, resolving_conflict};
use super::{
    AfterKind, LogEvent, PullRequest, ReviewVerdict, TaskRecord, TaskState, WaitOn, Waiting,
};
use crate::config::project::load_task_config;
use serde::Serialize;
use serde_json::Value;

const FACT_CHARS: usize = 240;
/// The reason the host gives a stop the owner asked for. ref: crates/wsx/src/task/host.rs `stop`
pub const STOPPED_BY_REQUEST: &str = "stopped by request";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Status {
    /// Which row of the table in docs/tasks.md "Status" matched: "check_slot", "review",
    /// "owner". A client picks its tone or icon by it, never by the words.
    pub kind: &'static str,
    /// "Waiting for the check slot", "Ready: check 2 things, then Land".
    pub label: String,
    /// The label, how long, the facts and what comes next: "Waiting for the scenario test
    /// slot for 4 min: #233 runs its scenario tests now, 2 more tasks ahead. Its scenario
    /// tests start when the slot is free."
    pub sentence: String,
    /// When the wait the sentence counts began: a page that shows the sentence reads it again
    /// as minutes pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_unix_ms: Option<u64>,
    /// What an open task that waits for another task (`wsx task after`) adds to its row, in few
    /// words (`kind_words`): "its checks fail".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<String>,
    /// The open tasks that wait for this one (`Facts::waiters`); the sentence names them too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waited_by: Vec<Waiter>,
    /// Who the open task waits on now (`waits_on`); none for a landed or closed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_on: Option<WaitsOn>,
    /// Where the label and the time end in `sentence`, and the facts `words` put after them.
    #[serde(skip)]
    head_len: usize,
    #[serde(skip)]
    facts: String,
}

impl Status {
    /// The sentence after the label and the time, for a page that shows the label and the age
    /// itself: the facts, then what comes next, and the notes added after them.
    pub fn rest(&self) -> String {
        let tail = self.sentence[self.head_len..].trim_start_matches([':', '.']);
        // ^ A question to the owner is shown on its own line, so the rest starts after it.
        let tail = if self.asks() {
            tail.trim_start()
                .strip_prefix(clip(&self.facts, FACT_CHARS).as_str())
                .unwrap_or(tail)
        } else {
            tail
        };
        upper_first(tail.trim_start_matches('.').trim_start())
    }

    /// The question a task that waits for the owner's answer, or for an approval, asks (`rest` leaves it out).
    pub fn ask(&self) -> Option<String> {
        (self.asks() && !self.facts.is_empty()).then(|| upper_first(&self.facts))
    }

    fn asks(&self) -> bool {
        matches!(self.kind, "owner" | "approval")
    }
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Who holds an open task now: whose deed, or which resource, it waits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    Owner,
    /// The lead of the chat that owns it, woken to answer it (`wakes_its_chat`).
    Lead,
    /// The review job of a ready task runs (docs/tasks.md "Review").
    Review,
    /// Another task's landing (`after`): `WaitsOn::task` names it.
    Task,
    /// Its own host: the worker's turn runs.
    Host,
    /// Its checks or its own check-run run now.
    Check,
    /// Its checks or its own check-run wait in a queue for the machine's slot.
    /// `WaitsOn::since_unix_ms` is when it began to wait.
    Queue,
    Limit,
    Disk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WaitsOn {
    pub kind: Holder,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    pub since_unix_ms: u64,
}

/// The one rule of who an open task waits on, read from its `state`, `waiting`, `hold` and
/// `after`; none for a landed or closed task. A ready task waits for its review job while the
/// project lands by itself (`land_auto`, `tasks.land.auto`), checks prove it and no review of
/// this revision has ended (`under_review`); a held one and a stopped landing wait on the owner,
/// a wait on its check-run is the check's. A stop its chat is woken to answer (`wakes_its_chat`:
/// blocked, an orphan, an interrupted turn, a plan, a failure, a result that asks, nothing to
/// land) waits on that chat's lead until the lead has tried (`lead_tried`) or asks the owner
/// about it (`lead_ask`). One parked on another task (`after`) waits on that task, unless the
/// lead asks. ref: docs/tasks.md "Status", "Landing", "Review"
pub fn waits_on(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Option<WaitsOn> {
    let entered = entered(record);
    let on = |kind| WaitsOn {
        kind,
        task: None,
        since_unix_ms: entered,
    };
    let after = || {
        record.after.as_ref().map(|after| WaitsOn {
            kind: Holder::Task,
            task: Some(after.task),
            since_unix_ms: after.since_unix_ms,
        })
    };
    let asked = || {
        lead_ask(record).map(|ask| WaitsOn {
            kind: Holder::Owner,
            task: None,
            since_unix_ms: ask.unix_ms,
        })
    };
    let answerer = || {
        asked().unwrap_or_else(|| {
            let leads = lead_chat(record).is_some()
                && wakes_its_chat(dir, record)
                && lead_tried(record).is_none();
            on(if leads { Holder::Lead } else { Holder::Owner })
        })
    };
    Some(
        match (record.state, record.waiting.as_ref().map(|w| w.on)) {
            (TaskState::Landed | TaskState::Closed, _) => return None,
            (TaskState::Checking, _) | (_, Some(WaitOn::CheckSlot)) => {
                match queued_since(dir, record, entered) {
                    Some(since_unix_ms) => WaitsOn {
                        kind: Holder::Queue,
                        task: None,
                        since_unix_ms,
                    },
                    None => on(Holder::Check),
                }
            }
            (_, Some(WaitOn::CheckRun)) => on(Holder::Check),
            (_, Some(WaitOn::Disk)) => on(Holder::Disk),
            (_, Some(WaitOn::Load)) => on(Holder::Queue),
            (_, Some(WaitOn::Limit)) => on(Holder::Limit),
            (_, Some(WaitOn::Hand | WaitOn::LandStopped)) => on(Holder::Owner),
            (_, Some(WaitOn::Plan)) => asked().or_else(after).unwrap_or_else(answerer),
            (_, Some(WaitOn::Owner)) if owner_waits_after(dir, record) => {
                asked().or_else(after).unwrap_or(on(Holder::Owner))
            }
            (_, Some(WaitOn::Owner)) => answerer(),
            (TaskState::Ready, None) if record.hold.is_some() => on(Holder::Owner),
            (TaskState::Ready, None) if record.after.is_some() => {
                asked().or_else(after).unwrap_or(on(Holder::Owner))
            }
            (TaskState::Ready, None) => match under_review(dir, record, land_auto) {
                true => on(Holder::Review),
                false => answerer(),
            },
            (TaskState::Failed, None) => answerer(),
            (TaskState::Working | TaskState::Waiting, None) => on(Holder::Host),
        },
    )
}

/// When the task entered its state; its creation in a record from before that field.
fn entered(record: &TaskRecord) -> u64 {
    record.state_unix_ms.max(record.created_unix_ms)
}

/// The open chat whose lead answers for the task (`chats::owner`), none when no chat is open.
fn lead_chat(record: &TaskRecord) -> Option<super::store::ChatDir> {
    let main = super::store::main_chat(&record.project_id);
    let open = super::chats::open_names();
    let chat = super::chats::owner(record.owner_chat(), &open, main.as_deref())?;
    super::store::ChatDir::existing(chat).ok()?
}

/// How far back a chat log is read for what its lead did about a stop: a task that waits longer
/// reads as one whose lead has not answered, and the log is not read whole at each look.
const STOP_READ_MS: u64 = 30 * 24 * 3_600_000;

fn since_stop(since: u64) -> u64 {
    since.max(super::now_unix_ms().saturating_sub(STOP_READ_MS))
}

/// The open question to the owner by that lead that answers an event of this task and names it
/// alone (`chat::lead_asked`), asked since the task stopped. Older than a chat question may be: it
/// asks while the task stays so, up to `STOP_READ_MS`.
pub fn lead_ask(record: &TaskRecord) -> Option<super::chat::OpenAsk> {
    super::chat::lead_asked(
        &lead_chat(record)?,
        record.id,
        since_stop(record.state_unix_ms),
    )
    .ok()?
}

/// The lead's try at the task's stop: the words of its reply to an event of this task since the
/// task entered its state, empty when it had `tasks.ownerReminder.firstHours` and gave none (a
/// usage limit, a closed laptop). None while it may still try.
/// ref: docs/design/owner-state/README.md "Who holds a stop"
pub fn lead_tried(record: &TaskRecord) -> Option<String> {
    let since = entered(record);
    let chat = lead_chat(record)?;
    if let Ok(Some(words)) = super::chat::lead_replied(&chat, record.id, since_stop(since)) {
        return Some(words);
    }
    let hours = load_task_config(&record.project_path)
        .unwrap_or_default()
        .owner_reminder
        .first_hours;
    let waited = super::now_unix_ms().saturating_sub(since);
    (waited >= hours.saturating_mul(3_600_000)).then(String::new)
}

/// Whether the owner's move on a task that waits on the owner and has no question is `Stopped`:
/// its checks failed, someone stopped it, or its lead tried a stop and asks nothing. A task
/// whose worker stopped to ask (`blocked`) keeps the worker's question and its choices, whoever
/// made it and whatever its lead did.
pub fn stopped(dir: &TaskDir, record: &TaskRecord) -> bool {
    match (record.state, record.waiting.as_ref().map(|w| w.on)) {
        (TaskState::Failed, _) => true,
        (TaskState::Waiting, Some(WaitOn::Owner))
            if stop_reason(dir).as_deref() == Some(STOPPED_BY_REQUEST) =>
        {
            true
        }
        (TaskState::Waiting, Some(WaitOn::Owner | WaitOn::Plan)) => {
            wakes_its_chat(dir, record)
                && lead_chat(record).is_some()
                && !matches!(turn_end(dir), Some(TurnEnd::Blocked))
        }
        _ => false,
    }
}

/// Whether the task's project lands by itself (`tasks.land.auto`); an unreadable config does
/// not. ref: docs/tasks.md "Landing"
pub fn land_auto(record: &TaskRecord) -> bool {
    // ^ A pull request is merged on the remote by the owner: nothing lands by itself.
    record.pull_request.is_none()
        && load_task_config(&record.project_path).is_ok_and(|settings| settings.land_auto)
}

/// Whether a ready task is the review job's: the project lands by itself, it changed the
/// repository, checks prove it, nothing holds it, and no review of this revision has ended. The host starts the job
/// on these same terms (host.rs `start_review`). ref: docs/tasks.md "Review"
pub fn under_review(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> bool {
    land_auto
        && record.state == TaskState::Ready
        && record.waiting.is_none()
        && record.hold.is_none()
        && record.after.is_none()
        && !record.nothing_to_land()
        && !record.checks.is_empty()
        && last_review(dir, record.revision).is_none()
}

/// The review that ended on `revision`, if any: its verdict and findings.
fn last_review(dir: &TaskDir, revision: u32) -> Option<(ReviewVerdict, Vec<String>)> {
    dir.last_event(|event| match event {
        LogEvent::Review {
            revision: of,
            verdict,
            findings,
            ..
        } if *of == revision => Some((*verdict, findings.clone())),
        _ => None,
    })
    .ok()
    .flatten()
}

/// When the task's checks began to wait for the check slot (`waiting` on `check_slot`, since
/// its `check_queued`), or none while they run. The one place that tells a queued check from a
/// running one. ref: docs/tasks.md "Status"
fn queued_since(dir: &TaskDir, record: &TaskRecord, entered: u64) -> Option<u64> {
    record
        .waits_on(WaitOn::CheckSlot)
        .then(|| slot_since(dir, entered))
}

/// An open task that waits for another task to land, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Waiter {
    pub task: u32,
    pub because: AfterKind,
}

/// The open tasks of `records` that wait for task `id`, by number.
pub fn waiters<'a>(records: impl IntoIterator<Item = &'a TaskRecord>, id: u32) -> Vec<Waiter> {
    let mut found: Vec<Waiter> = records
        .into_iter()
        .filter(|record| record.state.is_open())
        .filter_map(|record| {
            let after = record.after.as_ref().filter(|after| after.task == id)?;
            Some(Waiter {
                task: record.id,
                because: after.because,
            })
        })
        .collect();
    found.sort_by_key(|waiter| waiter.task);
    found
}

/// Why a task waits for `other`, as a phrase: "its checks fail on main until #283 lands".
fn because_phrase(kind: AfterKind, other: u32) -> String {
    match kind {
        AfterKind::Needs => format!("it builds on #{other}'s change"),
        AfterKind::Files => format!("it changes the same files as #{other}, so it lands after it"),
        AfterKind::Check => format!("its checks fail on main until #{other} lands"),
    }
}

/// `because_phrase` as a sentence: "Its checks fail on main until #283 lands."
fn because_sentence(kind: AfterKind, other: u32) -> String {
    let phrase = because_phrase(kind, other);
    let mut chars = phrase.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

/// The reason of a wait in few words, for a row and for "Waited for by #279 (same files)".
pub fn kind_words(kind: AfterKind) -> &'static str {
    match kind {
        AfterKind::Needs => "builds on it",
        AfterKind::Files => "same files",
        AfterKind::Check => "its checks fail",
    }
}

/// "Waited for by #279, #282."; the kinds follow each number when they differ.
fn waited_by_sentence(waiters: &[Waiter]) -> String {
    let differ = waiters
        .iter()
        .any(|waiter| waiter.because != waiters[0].because);
    let list: Vec<String> = waiters
        .iter()
        .map(|waiter| match differ {
            true => format!("#{} ({})", waiter.task, kind_words(waiter.because)),
            false => format!("#{}", waiter.task),
        })
        .collect();
    format!("Waited for by {}.", list.join(", "))
}

/// What a caller knows beyond the task's own files.
#[derive(Default)]
pub struct Facts<'a> {
    /// The project's pending approval requests (`chat_host::pending_approvals`).
    pub approvals: &'a [&'a ApprovalLine],
    /// `stall::stuck`: it asks the task host, so only a view of one task passes it.
    pub stuck: Option<&'a str>,
    /// For a landed task: whether the project's last deploy has it. None when the project
    /// does not deploy or the caller does not know.
    pub deployed: Option<bool>,
    /// `waiters` of the project's tasks; none when the caller has no list of them.
    pub waiters: &'a [Waiter],
}

/// The status of one task now.
pub fn status(dir: &TaskDir, record: &TaskRecord, facts: &Facts, now_ms: u64) -> Status {
    status_with_result(dir, record, facts, None, now_ms)
}

/// `status` for a caller that has read `result.json` already: `Some(&None)` is a task
/// without one, `None` lets the status read it when it needs it.
pub fn status_with_result(
    dir: &TaskDir,
    record: &TaskRecord,
    facts: &Facts,
    result: Option<&Option<Value>>,
    now_ms: u64,
) -> Status {
    let land_auto = record.state == TaskState::Ready && land_auto(record);
    let waits_on = waits_on(dir, record, land_auto);
    let mut status = status_of(dir, record, facts, result, waits_on, now_ms);
    status.waits_on = waits_on;
    if let (Some(after), true) = (&record.after, record.state.is_open()) {
        // ^ A ready row already says "Waiting for #m to land"; the reason is what it adds.
        status.wait = Some(
            match record.state == TaskState::Ready || status.kind == "after" {
                true => kind_words(after.because).to_string(),
                false => format!(
                    "then waits for #{}: {}",
                    after.task,
                    kind_words(after.because)
                ),
            },
        );
    }
    if !facts.waiters.is_empty() && record.state.is_open() {
        status.sentence.push(' ');
        status.sentence.push_str(&waited_by_sentence(facts.waiters));
        status.waited_by = facts.waiters.to_vec();
    }
    status
}

/// What wsx ran on the task's latest revision: the caller's read of `result.json`, else a read.
fn outcomes(dir: &TaskDir, result: Option<&Option<Value>>) -> Vec<(String, &'static str)> {
    match result {
        Some(read) => read.as_ref().map(check_outcomes),
        None => read_result(dir).map(|read| check_outcomes(&read)),
    }
    .unwrap_or_default()
}

fn status_of(
    dir: &TaskDir,
    record: &TaskRecord,
    facts: &Facts,
    result: Option<&Option<Value>>,
    waits_on: Option<WaitsOn>,
    now_ms: u64,
) -> Status {
    let entered = entered(record);
    let main = &record.default_branch;
    let approval = facts.approvals.iter().find_map(|line| match line {
        ApprovalLine::Request {
            task: Some(task),
            unix_ms,
            ..
        } if *task == record.id => Some((super::owner::approval_label(line), *unix_ms)),
        _ => None,
    });
    if let (Some((label, asked)), true) = (approval, record.state.is_open()) {
        return words(
            "approval",
            "Waiting for your approval",
            Some(asked),
            &format!("its chat asks: {label}"),
            "It goes on when you approve or deny it.",
            now_ms,
        );
    }
    if let (Some(why), true) = (facts.stuck, record.state.is_open()) {
        return words(
            "stuck",
            "Stuck",
            None,
            why,
            "Its chat hears of the stall and decides what to do.",
            now_ms,
        );
    }
    let lead = waits_on.is_some_and(|on| on.kind == Holder::Lead);
    let tried = waits_on.is_some_and(|on| on.kind == Holder::Owner)
        && record.state.is_open()
        && stopped(dir, record)
        && lead_ask(record).is_none();
    let mut status = match (record.state, record.waiting.as_ref()) {
        (TaskState::Failed, _) if lead => words(
            "lead",
            "Waiting for its chat",
            Some(entered),
            "it failed",
            "Its chat answers it, or asks you.",
            now_ms,
        ),
        // ^ Someone's own stop keeps its words (`waiting_on`).
        (TaskState::Waiting, Some(waiting)) if tried && stop_reason(dir).is_none() => words(
            "stopped",
            "Stopped",
            Some(entered),
            &waiting.reason,
            "Try again or close it.",
            now_ms,
        ),
        (_, Some(waiting)) if lead => words(
            "lead",
            "Waiting for its chat",
            Some(entered),
            &waiting.reason,
            "Its chat answers it, or asks you.",
            now_ms,
        ),
        // ^ A check wait holds in any state, a stopped landing and a question also in Ready; every
        // other wait only in Waiting.
        (state, Some(waiting))
            if state == TaskState::Waiting
                || matches!(
                    waiting.on,
                    WaitOn::CheckSlot | WaitOn::LandStopped | WaitOn::Owner
                ) =>
        {
            waiting_on(dir, record, waiting, entered, now_ms)
        }
        (TaskState::Checking, _) => words(
            "checking",
            "Running checks",
            Some(entered),
            &format!(
                "{} of r{} run now",
                count(record.checks.len(), "check"),
                record.revision
            ),
            "When they pass it is ready; a failed check goes back to the worker.",
            now_ms,
        ),
        (TaskState::Working, _) if resolving_conflict(dir) => words(
            "conflict",
            "Resolving a conflict",
            None,
            &format!("the worker rebases it onto {main}"),
            "It lands when its checks pass.",
            now_ms,
        ),
        (TaskState::Working | TaskState::Waiting, _) => working(record, now_ms),
        (TaskState::Ready, _) => ready(dir, record, result, entered, waits_on, now_ms),
        (TaskState::Failed, _) => failed(dir, result, now_ms),
        (TaskState::Landed, _) => match delivered(dir) {
            Some(artifacts) => words(
                "landed",
                "Delivered",
                None,
                &format!(
                    "its result is outside the repository: {}",
                    artifacts.join(", ")
                ),
                "",
                now_ms,
            ),
            None => words(
                "landed",
                "Landed",
                None,
                &match facts.deployed {
                    Some(false) => format!("on {main}; the last deploy does not have it yet"),
                    _ => format!("on {main}"),
                },
                "",
                now_ms,
            ),
        },
        (TaskState::Closed, _) => words(
            "closed",
            "Closed",
            None,
            "it ended without landing",
            "",
            now_ms,
        ),
    };
    // ^ A hold matters once it is ready; before, the sentence says it is coming.
    if let (Some(hold), true) = (&record.hold, record.state.is_open()) {
        if record.state != TaskState::Ready {
            status.sentence.push_str(&format!(
                " Held: {}.",
                clip(hold.trim_end_matches('.'), FACT_CHARS)
            ));
        }
    }
    // ^ A wait for another task matters once it is ready; before, the sentence says it follows.
    if let (Some(after), true) = (&record.after, record.state.is_open()) {
        if record.state != TaskState::Ready && status.kind != "after" {
            status
                .sentence
                .push_str(&format!(" Then it waits for #{} to land.", after.task));
            status.sentence.push(' ');
            status
                .sentence
                .push_str(&because_sentence(after.because, after.task));
        }
    }
    status
}

/// How the task's last turn ended: stopped without the worker's answer (a stop, a host restart),
/// or the worker's own `blocked` or result.
enum TurnEnd {
    Stopped(String),
    Blocked,
    Orphan,
    Result,
}

fn turn_end(dir: &TaskDir) -> Option<TurnEnd> {
    dir.last_event(|event| match event {
        LogEvent::Stopped { reason } => Some(TurnEnd::Stopped(reason.clone())),
        LogEvent::Blocked { .. } => Some(TurnEnd::Blocked),
        LogEvent::Orphan { .. } => Some(TurnEnd::Orphan),
        LogEvent::Result { .. } => Some(TurnEnd::Result),
        _ => None,
    })
    .ok()
    .flatten()
}

/// Why the task stopped without the worker's answer: the reason of its last `stopped`, none when
/// the worker answered last (blocked, or a result).
fn stop_reason(dir: &TaskDir) -> Option<String> {
    match turn_end(dir)? {
        TurnEnd::Stopped(reason) => Some(reason),
        TurnEnd::Blocked | TurnEnd::Orphan | TurnEnd::Result => None,
    }
}

/// Whether the task is stopped by request and a check-run of its worker ended after the stop:
/// nothing wakes the worker, so its event line says so. The answer joins the
/// worker's next turn. ref: docs/tasks.md "Check-run"
pub fn answered_after_stop(dir: &TaskDir, record: &TaskRecord) -> bool {
    record.state == TaskState::Waiting
        && record.stopped_by_request()
        && dir
            .last_event(|event| match event {
                LogEvent::CheckRun { .. } => Some(true),
                LogEvent::Stopped { .. } => Some(false),
                _ => None,
            })
            .ok()
            .flatten()
            == Some(true)
}

/// Whether the task is parked on another (`after`): its worker is idle, or it was parked after
/// its stop, which answers the stop. It asks nobody and wakes nobody; `waiting_on` says
/// "Waiting for #m to land". A question asked while it already waited is a stop like any other,
/// and so is a stop or an interrupted host.
pub fn owner_waits_after(dir: &TaskDir, record: &TaskRecord) -> bool {
    let Some(after) = &record.after else {
        return false;
    };
    record.state == TaskState::Waiting
        && record.waits_on(WaitOn::Owner)
        && match turn_end(dir) {
            Some(TurnEnd::Stopped(_)) => false,
            Some(TurnEnd::Blocked | TurnEnd::Orphan) => after.since_unix_ms >= entered(record),
            Some(TurnEnd::Result) | None => true,
        }
}

/// The artifacts of a task that ended as delivered.
pub fn delivered(dir: &TaskDir) -> Option<Vec<String>> {
    dir.last_event(|event| match event {
        LogEvent::Delivered { artifacts } => Some(artifacts.clone()),
        _ => None,
    })
    .ok()
    .flatten()
}

/// What the task's close dropped and kept under a ref.
pub fn dropped(dir: &TaskDir) -> Option<super::Dropped> {
    dir.last_event(|event| match event {
        LogEvent::Closed { dropped, .. } => dropped.clone(),
        _ => None,
    })
    .ok()
    .flatten()
}

/// How many stops of a task its lead may answer with `add`: from the next, its event tells it
/// to ask the owner or close the task (`stops`).
pub const CHAT_ANSWERS: usize = 2;

/// Whether a task's new state starts a turn of the chat that owns it: it cannot go on by itself.
/// Its worker stopped on a need (a `blocked` result, or a done one that ends with a question,
/// a `ready` task that waits on the owner), wrote a plan, lost its mover (`LogEvent::Orphan`) or its turn was
/// interrupted, it failed, or it is ready with nothing to land where the project lands by itself.
/// Every such stop, on a task a chat owns. The chat answers with `add`, closes it or asks the
/// owner. A stop someone asked for, a wait for another task and a task of the owner's own wake
/// nobody. A closed owner's lines go to the main chat (`chats::owner`), which then answers in its
/// place. ref: docs/tasks.md "Chat host"
pub fn wakes_its_chat(dir: &TaskDir, record: &TaskRecord) -> bool {
    if record.owner_chat().is_none() {
        return false;
    }
    match (record.state, record.waiting.as_ref().map(|w| w.on)) {
        (TaskState::Ready, Some(WaitOn::Owner)) | (TaskState::Failed, None) => true,
        (TaskState::Ready, None) => {
            record.nothing_to_land()
                && record.hold.is_none()
                && record.after.is_none()
                && land_auto(record)
        }
        (TaskState::Waiting, Some(WaitOn::Plan)) => record.after.is_none(),
        (TaskState::Waiting, Some(WaitOn::Owner)) => {
            !owner_waits_after(dir, record)
                && match turn_end(dir) {
                    Some(TurnEnd::Blocked | TurnEnd::Orphan) => true,
                    Some(TurnEnd::Stopped(reason)) => reason != STOPPED_BY_REQUEST,
                    _ => false,
                }
        }
        _ => false,
    }
}

/// The task's stops on a need, each counted once: a `blocked` event, an orphan, a done result
/// whose summary asks (host.rs `on_result`), also one that went on to a next step, or, under auto
/// land, a revision with nothing to land whose result asked nothing.
pub fn stops(dir: &TaskDir, record: &TaskRecord) -> usize {
    let auto = land_auto(record);
    let mut asked = false;
    dir.read_log()
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| match &entry.event {
            LogEvent::Blocked { .. } | LogEvent::Orphan { .. } => true,
            LogEvent::Result {
                status, summary, ..
            } => {
                asked = status == "done" && super::chat_host::asks_owner(summary);
                asked
            }
            LogEvent::Revision { paths_total, .. } => {
                !std::mem::take(&mut asked) && *paths_total == 0 && auto
            }
            _ => false,
        })
        .count()
}

/// The tone a chat draws a state word in (`Short::state`): the web's `data-tone` and the TUI's
/// color. A word with none is drawn plain.
pub fn tone(word: &str) -> Option<&'static str> {
    match word {
        "working" | "checking" => Some("working"),
        "failed" => Some("danger"),
        "landed" => Some("accent"),
        _ => None,
    }
}

/// A task that waits on `waiting`: the owner, its plan reviewed, the owner's hand, disk,
/// the usage limit, a slot for its checks or a check run.
fn waiting_on(
    dir: &TaskDir,
    record: &TaskRecord,
    waiting: &Waiting,
    entered: u64,
    now_ms: u64,
) -> Status {
    match waiting.on {
        WaitOn::LandStopped => words(
            "land_stopped",
            "Landing stopped",
            Some(entered),
            &waiting.reason,
            "Land it again when that is fixed.",
            now_ms,
        ),
        WaitOn::Owner if record.state == TaskState::Ready => words(
            "owner",
            "Waiting for your answer",
            Some(entered),
            &waiting.reason,
            "The work is ready and checked. Answer the question, or land it as it is.",
            now_ms,
        ),
        WaitOn::Owner => {
            match stop_reason(dir) {
                Some(reason) if reason == STOPPED_BY_REQUEST => words(
                    "stopped",
                    "Stopped",
                    Some(entered),
                    STOPPED_BY_REQUEST,
                    "Tell its chat to resume or close it.",
                    now_ms,
                ),
                Some(reason) => words(
                    "interrupted",
                    "Interrupted",
                    Some(entered),
                    &reason,
                    "Its chat resumes it or tells you why not.",
                    now_ms,
                ),
                // ^ A worker that answered blocked or idle while its task waits for another has
                // no question: the wait for that task is the status.
                None if owner_waits_after(dir, record) => after_wait(record, now_ms),
                None => words(
                    "owner",
                    "Waiting for your answer",
                    Some(entered),
                    &waiting.reason,
                    "Answer its chat; the worker goes on then.",
                    now_ms,
                ),
            }
        }
        // ^ The worker's turn ended on its run: no question, and no owner need.
        WaitOn::CheckRun => words(
            "checking",
            "Running checks",
            Some(entered),
            &waiting.reason,
            "Its answer is the worker's next turn.",
            now_ms,
        ),
        WaitOn::Plan => words(
            "plan",
            "Plan ready, waiting for you",
            Some(entered),
            "the worker wrote its plan",
            "Answer go or what to change, then the build starts.",
            now_ms,
        ),
        WaitOn::Hand => words(
            "hand",
            "Waiting for you to hand it back",
            Some(entered),
            "you work on it in its session and no agent runs",
            "Commit, then hand it back: its checks run and it lands as usual.",
            now_ms,
        ),
        WaitOn::Disk => words(
            "disk",
            "Waiting for disk space",
            Some(entered),
            &queue_words(record, &waiting.reason, "goes on first"),
            "It goes on by itself once there is space.",
            now_ms,
        ),
        // ^ A reason with no note beyond the queue is the queue alone; a note is what the Mac lacks (its
        // cores, memory or the most turns at once), which `queue_words` says.
        WaitOn::Load if queue(&waiting.reason).is_some_and(|queue| queue.note.is_none()) => words(
            "queue",
            "Waiting for its turn to start",
            Some(entered),
            &queue_words(record, &waiting.reason, "goes on first"),
            "It starts by itself once the turns ahead of it have.",
            now_ms,
        ),
        WaitOn::Load => words(
            "load",
            "Waiting for room on the Mac",
            Some(entered),
            &queue_words(record, &waiting.reason, "goes on first"),
            "Its turn starts by itself once the Mac has room.",
            now_ms,
        ),
        // ^ No elapsed time: it reads as the time left. The reason names the window and the
        // reset the account's record holds, which the provider confirmed.
        WaitOn::Limit => words(
            "limit",
            "Waiting for the usage limit",
            None,
            &queue_words(record, &waiting.reason, "goes on first"),
            "It goes on by itself when the account answers again, one task at a time.",
            now_ms,
        ),
        WaitOn::CheckSlot => slot(dir, record, &waiting.reason, entered, now_ms),
    }
}

/// A working task: the step it is on and what follows its result.
fn working(record: &TaskRecord, now_ms: u64) -> Status {
    let label = match record.steps.get(record.step as usize) {
        Some(step) => format!(
            "Working on {} ({} of {})",
            step.name,
            record.step + 1,
            record.steps.len()
        ),
        None => "Working".into(),
    };
    let next = if record.plan {
        "Its plan goes to its chat after its result."
    } else if record.checks.is_empty() {
        "It is ready after its result."
    } else {
        "Its checks run after its result."
    };
    words(
        "working",
        &label,
        None,
        "the worker runs its turn",
        next,
        now_ms,
    )
}

/// A failed task: how many of its checks failed after the worker's retries.
fn failed(dir: &TaskDir, result: Option<&Option<Value>>, now_ms: u64) -> Status {
    let outcomes = outcomes(dir, result);
    let failed = outcomes.iter().filter(|(_, o)| *o != "passed").count();
    match failed {
        0 => words(
            "failed",
            "Failed",
            None,
            "the worker could not finish",
            "Tell its chat what to do next.",
            now_ms,
        ),
        _ => words(
            "failed",
            "Failed",
            None,
            &format!(
                "{failed} of {} failed after the worker's retries",
                count(outcomes.len(), "check")
            ),
            "Tell its chat, so the worker fixes it.",
            now_ms,
        ),
    }
}

/// A task that waits for another to land (`wsx task after`), ready or with an idle worker.
fn after_wait(record: &TaskRecord, now_ms: u64) -> Status {
    let after = record.after.as_ref().expect("the caller checked `after`");
    let other = TaskDir::open(&record.project_id, after.task)
        .and_then(|dir| dir.read_record())
        .map_or("unknown", |other| other.state.as_str());
    words(
        "after",
        &format!("Waiting for #{} to land", after.task),
        Some(after.since_unix_ms),
        &format!("#{} is {other}", after.task),
        &format!(
            "{} When it lands, wsx sends the task its chat's next instruction. If it is closed instead, its chat is told.",
            because_sentence(after.because, after.task)
        ),
        now_ms,
    )
}

/// A ready task: its landing stopped, it is held, it waits for another task, the lead
/// reviews it, or the owner lands it.
fn ready(
    dir: &TaskDir,
    record: &TaskRecord,
    result: Option<&Option<Value>>,
    entered: u64,
    waits_on: Option<WaitsOn>,
    now_ms: u64,
) -> Status {
    // ^ A hold keeps a change from landing: a task that changed nothing is closed as any other.
    if let Some(hold) = record.hold.as_ref().filter(|_| !record.nothing_to_land()) {
        return words(
            "held",
            "Held",
            Some(entered),
            hold,
            "It lands only when you say so.",
            now_ms,
        );
    }
    if record.after.is_some() {
        return after_wait(record, now_ms);
    }
    let outcomes = outcomes(dir, result);
    let passed = outcomes.iter().filter(|(_, o)| *o == "passed").count();
    let mut checks = match outcomes.len() {
        0 => "no checks prove it".to_string(),
        total => format!("checks {passed} of {total} passed"),
    };
    if record.review_missing() {
        checks.push_str(&format!("; {}", super::REVIEW_MISSING));
    }
    if waits_on.is_some_and(|on| on.kind == Holder::Review) {
        return words(
            "review",
            "Ready, under review",
            Some(entered),
            &checks,
            "A reviewer reads the diff, then lands it or sends its findings to the worker.",
            now_ms,
        );
    }
    // ^ A review that ended without a land leaves the task to the owner: say why.
    if let Some((verdict, findings)) = last_review(dir, record.revision) {
        match (verdict, findings.first()) {
            (ReviewVerdict::Changes, Some(first)) => checks.push_str(&format!(
                "; the review still asks for changes: {}",
                clip(first, FACT_CHARS)
            )),
            (ReviewVerdict::Land, _) => {}
            (_, Some(why)) => checks.push_str(&format!(
                "; the review ended without a verdict: {}",
                clip(why, FACT_CHARS)
            )),
            _ => checks.push_str("; the review ended without a verdict"),
        }
    }
    let ask = ready_ask(dir, record, &outcomes);
    let mut checks = clip(&checks, FACT_CHARS);
    if !ask.lands.is_empty() {
        checks.push_str(&format!("; it lands {} {}", ask.lands, target(record)));
    }
    // ^ The label says what to do; the sentence says it after the time, so `rest` starts at
    // the checks.
    let mut status = words("ready", "Ready", Some(entered), "", "", now_ms);
    status.sentence.pop();
    status.sentence.push_str(&format!(": {}", ask.label));
    status.head_len = status.sentence.len();
    // ^ A label that is a question ends itself: no full stop after its mark.
    let stop = if ask.label.ends_with('?') { "" } else { "." };
    status.sentence.push_str(&format!(
        "{stop} {}.",
        upper_first(&checks).trim_end_matches('.')
    ));
    status.label = format!("Ready: {}", ask.label);
    // ^ A plain close ends it, not a land (`view::owner_actions`).
    if ask.close {
        status.kind = "unchanged";
    }
    status
}

/// What a ready task asks of the owner: the one place of these words. The chat's row, For you,
/// Home, the task's thread and its status all read them. ref: docs/tasks.md "Ready"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyAsk {
    /// After the task's number in its row: "check <the first item> · +1 more".
    pub row: String,
    /// After "Ready: " where the task is already open.
    pub label: String,
    /// The first line of the ask in the task's thread.
    pub head: String,
    /// "First: <item>", or what there is to know instead; empty for none.
    pub check: String,
    /// "2 commits, 3 files"; empty when nothing lands.
    pub lands: String,
    /// It changed nothing: a close ends it.
    pub close: bool,
    /// Its deliverable is a pull request: the owner merges it there, and the button then ends
    /// the task here (`Press::Merged`).
    pub merge: bool,
}

/// The longest "what it is" of a ready ask's line.
const READY_WHAT_CHARS: usize = 60;

/// "GitHub PR 33", or "its pull request" when the url has no number.
fn pull_request_name(pr: &PullRequest) -> String {
    pr.number()
        .map_or_else(|| "its pull request".into(), |n| format!("GitHub PR {n}"))
}

/// Where a ready task's change goes: "on main", "into #4" for a child, or "in GitHub PR 33".
pub fn target(record: &TaskRecord) -> String {
    match (&record.pull_request, record.parent) {
        (Some(pr), _) => format!("in {}", pull_request_name(pr)),
        (None, Some(parent)) => format!("into #{parent}"),
        (None, None) => format!("on {}", record.default_branch),
    }
}

/// `outcomes`: what wsx ran on the revision (`view::check_outcomes`).
pub fn ready_ask(
    dir: &TaskDir,
    record: &TaskRecord,
    outcomes: &[(String, &'static str)],
) -> ReadyAsk {
    let short = |text: &str| what(record.id, text).unwrap_or_default();
    let unchanged = record.nothing_to_land();
    let lands = match (record.paths_total, record.commits) {
        (0, _) => String::new(),
        (files, 0) => count(files as usize, "file"),
        (files, commits) => format!(
            "{}, {}",
            count(commits as usize, "commit"),
            count(files as usize, "file")
        ),
    };
    let merge = record.pull_request.is_some() && !unchanged;
    let ask = |row: &str, label: &str, head: &str, check: String| ReadyAsk {
        row: row.into(),
        label: label.into(),
        head: head.into(),
        check,
        lands: lands.clone(),
        close: false,
        merge,
    };
    if let Some(waiting) = &record.waiting {
        if waiting.on == WaitOn::LandStopped {
            return ask(
                "open: the land stopped",
                "the land stopped",
                "The land stopped.",
                short(&waiting.reason),
            );
        }
    }
    // ^ The head is one line, whatever the hold's or the finding's text.
    let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(hold) = record.hold.as_deref().filter(|_| !unchanged) {
        return ask(
            "open, try it, then Land",
            "try it, then Land",
            &format!("Try it, then Land: {}", line(hold)),
            short(hold),
        );
    }
    if let Some((verdict, findings)) = last_review(dir, record.revision) {
        let did = match verdict {
            ReviewVerdict::Land => None,
            ReviewVerdict::Changes => Some("the review did not pass"),
            ReviewVerdict::None => Some("the review gave no verdict"),
        };
        if let Some(did) = did {
            let first = findings.first().map_or("", String::as_str);
            let head = format!("{}: {}", upper_first(did), line(first));
            return ask(
                &format!("open: {did}"),
                did,
                head.trim_end_matches([':', ' ']),
                short(first),
            );
        }
    }
    let found = match unchanged {
        true => ask(
            "open and close it, it changed nothing",
            "close it, it changed nothing",
            "Close it: it changed nothing.",
            record.hold.as_deref().map(short).unwrap_or_default(),
        ),
        false => {
            let passed = outcomes.iter().filter(|(_, o)| *o == "passed").count();
            let ran = match outcomes.len() {
                0 => "no checks ran".to_string(),
                total if total == passed => "the checks passed".into(),
                total => format!("{passed} of {total} checks passed"),
            };
            // ^ What it is, in one line the owner reads without opening the task.
            let what = clip(
                &readable_title(dir, record).unwrap_or_else(|| format!("task #{}", record.id)),
                READY_WHAT_CHARS,
            );
            match &record.pull_request {
                Some(pr) => {
                    let name = pull_request_name(pr);
                    // ^ Only wsx's own checks prove anything here; GitHub's CI is not read.
                    let proof = match outcomes.len() {
                        0 => "no check proves it".to_string(),
                        _ => ran.clone(),
                    };
                    let head = format!("{name} ({what}): {proof}; merge it?");
                    ask(
                        &head,
                        &format!("{name}: merge it?"),
                        &head,
                        upper_first(&ran),
                    )
                }
                None => {
                    let decision = match load_task_config(&record.project_path)
                        .is_ok_and(|settings| settings.land_pr && record.parent.is_none())
                    {
                        true => format!("open a pull request into {}?", record.default_branch),
                        false => format!("land it {}?", target(record)),
                    };
                    let head = format!("{what}: {decision}");
                    ask(&head, &decision, &head, upper_first(&ran))
                }
            }
        }
    };
    let close = unchanged;
    ReadyAsk { close, ..found }
}

/// The checks after a result wait for the machine's check slot, since their `check_queued`.
/// A `check-run` never holds the task, so its queue is no status (docs/tasks.md "Check-run").
fn slot(dir: &TaskDir, record: &TaskRecord, reason: &str, entered: u64, now_ms: u64) -> Status {
    words(
        "check_slot",
        "Waiting for the check slot",
        Some(slot_since(dir, entered)),
        &queue_words(record, reason, "runs its checks now"),
        "Its checks start when the slot is free.",
        now_ms,
    )
}

/// When the run's `check_queued` was logged, else when the task entered its state.
fn slot_since(dir: &TaskDir, entered: u64) -> u64 {
    dir.last_entry(|entry| match entry.event {
        LogEvent::CheckQueued { .. } => Some(entry.unix_ms),
        _ => None,
    })
    .ok()
    .flatten()
    .unwrap_or(entered)
}

/// A queue reason as "#233 runs its checks now, 2 more tasks ahead; <note>"; any other reason as is.
fn queue_words(record: &TaskRecord, reason: &str, holder_does: &str) -> String {
    let Some(queue) = queue(reason) else {
        return reason.to_string();
    };
    let holder = match task_label(queue.holder) {
        Some((project, id)) if project == record.project => format!("#{id} {holder_does}"),
        Some((project, id)) => format!("{project} #{id} {holder_does}"),
        // ^ Every holder is a task (`Host::slot_label`): with no label, none holds the slot.
        None => queue.holder.to_string(),
    };
    let ahead = match (holder.is_empty(), queue.ahead) {
        (_, 0) => String::new(),
        (true, 1) => "1 task goes first".into(),
        (true, n) => format!("{n} tasks go first"),
        (false, 1) => ", 1 more task ahead".into(),
        (false, n) => format!(", {n} more tasks ahead"),
    };
    let first = format!("{holder}{ahead}");
    match queue.note {
        Some(note) if first.is_empty() => note.to_string(),
        Some(note) => format!("{first}; {note}"),
        None => first,
    }
}

fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// "<label> for <span>: <facts>. <next>"; facts and next may be empty. `kind`: `Status::kind`.
fn words(
    kind: &'static str,
    label: &str,
    since: Option<u64>,
    facts: &str,
    next: &str,
    now_ms: u64,
) -> Status {
    let mut sentence = label.to_string();
    if let Some(since) = since {
        sentence.push_str(&format!(" for {}", span(now_ms.saturating_sub(since))));
    }
    let head_len = sentence.len();
    // ^ The sentence has one line; `facts` keeps the whole text, a question for the owner.
    let facts = facts.trim().to_string();
    let shown = clip(&facts, FACT_CHARS);
    if !shown.is_empty() {
        sentence.push_str(": ");
        sentence.push_str(&shown);
    }
    if !sentence.ends_with(['.', '?', '!', '…']) {
        sentence.push('.');
    }
    if !next.is_empty() {
        sentence.push(' ');
        sentence.push_str(next);
    }
    Status {
        kind,
        label: label.to_string(),
        sentence,
        since_unix_ms: since,
        wait: None,
        waited_by: Vec::new(),
        waits_on: None,
        head_len,
        facts,
    }
}

/// A slot's queue reason, made by crates/wsx/src/task/slot.rs `try_take`:
/// "queued for the check slot behind demo t3 and 2 more".
pub(crate) struct Queue<'a> {
    /// The holders' labels; empty when no run holds a slot (the Mac's load holds this one).
    pub holder: &'a str,
    pub ahead: u32,
    /// Why it waits beyond the queue: urgency, the load.
    pub note: Option<&'a str>,
}

/// `queued for <slot>[ behind <holders>[ and <n> more]][; <n> more ahead][; <note>]` (`slot.rs`).
pub(crate) fn queue(reason: &str) -> Option<Queue<'_>> {
    let rest = reason.strip_prefix("queued for ")?;
    let (rest, note) = match rest.split_once("; ") {
        Some((rest, note)) => (rest, Some(note)),
        None => (rest, None),
    };
    let holder = rest.split_once(" behind ").map_or("", |(_, holder)| holder);
    let more = holder
        .rsplit_once(" and ")
        .and_then(|(holder, more)| Some((holder, more.strip_suffix(" more")?.parse().ok()?)));
    let (holder, ahead) = more.unwrap_or((holder, 0));
    // ^ No holder: the waiters ahead come first in the note.
    let (note, ahead) = match (holder.is_empty(), note) {
        (true, Some(note)) => {
            let (first, after) = note
                .split_once("; ")
                .map_or((note, None), |(first, after)| (first, Some(after)));
            match first.strip_suffix(" more ahead").map(str::parse) {
                Some(Ok(n)) => (after, n),
                _ => (Some(note), ahead),
            }
        }
        _ => (note, ahead),
    };
    Some(Queue {
        holder,
        ahead,
        note,
    })
}

/// A holder's label as the task it names: "demo t3" is ("demo", 3).
pub(crate) fn task_label(holder: &str) -> Option<(&str, u32)> {
    let (project, id) = holder.rsplit_once(" t")?;
    Some((project, id.parse().ok()?))
}

/// "Claude 5-hour limit, resets 03:20": the account's limit as the provider reported it.
/// Without a window the reset is wsx's own backoff: "Claude usage limit, tries again at 03:20".
pub fn limit_reason(adapter: &str, window: Option<&str>, until_ms: u64, now_ms: u64) -> String {
    let mut name = adapter.to_string();
    name[..1].make_ascii_uppercase();
    let time = resume_time(until_ms, now_ms);
    match window {
        Some("five_hour") => format!("{name} 5-hour limit, resets {time}"),
        Some("seven_day") => format!("{name} 7-day limit, resets {time}"),
        Some(window) => format!("{name} {} limit, resets {time}", window.replace('_', " ")),
        None => format!("{name} usage limit, tries again at {time}"),
    }
}

/// The time of day (and the date when it is not within a day) a wait ends.
pub fn resume_time(until_ms: u64, now_ms: u64) -> String {
    crate::routine::local::local_tm((until_ms / 1000) as i64).map_or_else(
        || {
            format!(
                "in {} min",
                until_ms.saturating_sub(now_ms).div_ceil(60_000)
            )
        },
        |tm| {
            let clock = format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
            match until_ms.saturating_sub(now_ms) < 20 * 3_600_000 {
                true => clock,
                false => format!("{} {} {clock}", MONTHS[tm.tm_mon as usize % 12], tm.tm_mday),
            }
        },
    )
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "45 min", "3 h 10 min", "2 d 4 h".
pub fn span(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "less than a minute".into(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} d {} h", minutes / 1440, minutes % 1440 / 60),
    }
}
