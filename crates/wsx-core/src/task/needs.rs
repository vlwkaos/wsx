//! What a project needs from the owner: the one rule (`own_ask`), the one list of asks (`Ask`),
//! the task words (`word`) and their one reading (`Attention`) behind the web's For you and Home rows, the chat rows, the TUI's
//! items and Workspace marks, the ledger and the push. ref: docs/tasks.md "Asks"
use super::{
    chat,
    chat_host::{pending_approvals, waiting_approvals, ApprovalLine, ChatEntry, Thread},
    chats, checks, owner,
    status::{self, Holder},
    store::{self, ChatDir, TaskDir},
    thread, view, DeployKind, DeployRecord, TaskRecord, TaskState, WaitOn,
};
use crate::config::project::load_task_config;
use crate::model::workspace::TaskConfig;
use std::cell::OnceCell;
use std::collections::HashMap;

/// The word the owner reads for a task, by whose move it is; the store keeps the rest.
/// ref: docs/tasks.md "Words"
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    YourTurn,
    #[default]
    InProgress,
    /// Only the owner can move it on, and its lead has tried.
    Stopped,
    /// Landed, and deployed where the project has a deploy command.
    Live,
    /// Ended without landing: no list holds it.
    Closed,
}

impl Word {
    pub fn name(self) -> &'static str {
        match self {
            Self::YourTurn => "your_turn",
            Self::InProgress => "in_progress",
            Self::Stopped => "stopped",
            Self::Live => "live",
            Self::Closed => "closed",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::YourTurn => "Your turn",
            Self::InProgress => "In progress",
            Self::Stopped => "Stopped",
            Self::Live => "Live",
            Self::Closed => "Closed",
        }
    }
}

/// Which landed tasks of a project are live: all of them where it has no deploy command
/// (`tasks.deploy.command`), else those a successful deploy put live (`deploys.jsonl`).
#[derive(Debug, Clone, Default)]
pub struct Live(Option<Vec<DeployRecord>>);

impl Live {
    pub fn read(project_id: &str, settings: &TaskConfig) -> Self {
        Self(settings.deploy_command.is_some().then(|| {
            let mut records = store::read_deploys(project_id).unwrap_or_default();
            records.retain(|deploy| deploy.kind == DeployKind::Deploy && deploy.exit == Some(0));
            records
        }))
    }

    pub fn has(&self, record: &TaskRecord) -> bool {
        // ^ A task that changed nothing in the repository has nothing a deploy could carry.
        let Some(deploys) = self.0.as_ref().filter(|_| record.paths_total > 0) else {
            return true;
        };
        let started = |deploy: &DeployRecord| deploy.unix_ms.saturating_sub(deploy.duration_ms);
        let landed = record.state_unix_ms;
        deploys
            .iter()
            .enumerate()
            .any(|(nth, deploy)| match &deploy.live {
                Some(live) => {
                    // ^ Landed before the oldest deploy read: its own record is out of the window.
                    live.contains(&record.id) || (nth == 0 && landed <= started(deploy))
                }
                // ^ A record from before `live`: a deploy that started after the land has it.
                None => landed <= started(deploy),
            })
    }
}

/// The word of a task: `own` is what it asks by its record (`own_ask`), `asks` what the project
/// asks (its approvals, questions and To check items count too).
pub fn word(record: &TaskRecord, own: Option<AskKind>, asks: &[Ask], live: &Live) -> Word {
    let of_task = asks.iter().filter(|ask| ask.task == Some(record.id));
    let mut stopped = false;
    for kind in own.into_iter().chain(of_task.map(|ask| ask.kind)) {
        if kind != AskKind::Stopped {
            return Word::YourTurn;
        }
        stopped = true;
    }
    match record.state {
        _ if stopped => Word::Stopped,
        TaskState::Closed => Word::Closed,
        TaskState::Landed if live.has(record) => Word::Live,
        _ => Word::InProgress,
    }
}

/// What the owner does about an ask, the most urgent first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// Answer it.
    #[default]
    Question,
    /// Free the disk or sign in again; the task then goes on by itself.
    Fix,
    /// Say what a stopped task does: try again or close.
    Stopped,
    /// Approve or deny.
    Approval,
    /// Land a ready task, or close one that changed nothing.
    Land,
    /// Pass, fail or reply to a To check item.
    Check,
}

impl AskKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Fix => "fix",
            Self::Stopped => "stopped",
            Self::Approval => "approval",
            Self::Land => "land",
            Self::Check => "check",
        }
    }

    /// Where its buttons are drawn in its thread (`Card`): one answer for each kind, so a kind
    /// added later has to say where its ask lives.
    pub(super) fn card(self) -> Card {
        match self {
            Self::Check => Card::Item,
            Self::Approval => Card::Carrier,
            Self::Question | Self::Fix | Self::Stopped | Self::Land => Card::Reply,
        }
    }

    /// The ask of a task in a state that waits on the owner.
    fn of(state: TaskState) -> Option<Self> {
        match state {
            TaskState::Waiting => Some(Self::Question),
            TaskState::Failed => Some(Self::Stopped),
            TaskState::Ready => Some(Self::Land),
            _ => None,
        }
    }
}

/// Where an ask is drawn in its thread (`thread::mark_asks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Card {
    /// A To check item is a row of its thread already.
    Item,
    /// The row that carries the approval; else a row made for the ask.
    Carrier,
    /// The lead's reply that asks (`Ask::ask`); else a row made for the ask.
    Reply,
}

/// A button wsx puts on an ask's bubble; the choices the ask itself ends with are its `options`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    Deny,
    Approve,
    Dismiss,
    Land,
    Close,
}

impl AskKind {
    /// The one table of what each kind offers where it is answered, read by the web and the TUI.
    /// No default arm: a new kind does not compile until it says. `closes`: the task changed
    /// nothing; `in_task`: asked in a task's thread.
    pub fn buttons(self, closes: bool, in_task: bool) -> &'static [Press] {
        match self {
            Self::Approval => &[Press::Deny, Press::Approve],
            // ^ A task's question stands until its task goes on: only another one can be dropped.
            Self::Question if !in_task => &[Press::Dismiss],
            Self::Question => &[],
            Self::Land if closes => &[Press::Close],
            Self::Land => &[Press::Land],
            // ^ Its choices are its `options`.
            Self::Stopped => &[],
            // ^ The owner frees the disk or signs in; the task then goes on by itself.
            Self::Fix => &[],
            // ^ A To check item draws its own Pass, Fail and Reply (`checks`).
            Self::Check => &[],
        }
    }
}

/// The one rule for what a task asks by its own record: an open task needs the owner when it
/// waits on the owner (`status::waits_on`), on disk or on a failed sign-in, which nobody else can
/// act on. Every count, list, band and push of a task reads this. ref: docs/tasks.md "Status"
pub fn own_ask(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Option<AskKind> {
    // ^ Ended, or the owner works on it by hand.
    if !record.state.is_open() || record.waits_on(WaitOn::Hand) {
        return None;
    }
    match status::waits_on(dir, record, land_auto).map(|on| on.kind) {
        Some(Holder::Owner) => match status::lead_ask(record) {
            // ^ The lead's question is a question, whatever stopped the task; a ready one's
            // keeps the Land button.
            Some(_) if record.state != TaskState::Ready => Some(AskKind::Question),
            None if status::stopped(dir, record) => Some(AskKind::Stopped),
            _ => AskKind::of(record.state),
        },
        // ^ Only the owner can free the disk or sign an account in again. A usage limit ends by
        // itself.
        Some(Holder::Disk) => Some(AskKind::Fix),
        Some(Holder::Limit) if sign_in_asks_owner(record).is_some() => Some(AskKind::Fix),
        _ => None,
    }
}

/// Whether what a task asks is news for a push: an answer, or what only the owner can fix. Not
/// a ready task (the page shows it) or a stopped one (the reminder reaches it).
pub fn pushes(own: Option<AskKind>) -> bool {
    matches!(own, Some(AskKind::Question | AskKind::Fix))
}

/// When the failed sign-in of a task's account began, once it asks the owner: one failure from
/// the first try to the success, so a reader pushes it once (`pushes`). ref: docs/tasks.md "Agents"
pub fn sign_in_asks_owner(record: &TaskRecord) -> Option<u64> {
    store::sign_in_asks_owner(&store::account(&record.adapter, &record.model))
}

/// One thing that waits for the owner. Derived at each read; nothing stores it. An ask always
/// says what the owner does: a line, and for all but a To check item a text or an action.
/// ref: docs/design/owner-state/README.md "The model"
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Ask {
    /// The open chat that owns it (`chats::owner`).
    pub chat: String,
    pub kind: AskKind,
    pub task: Option<u32>,
    /// The key of the thread it is answered in: `task-<n>`, else the thread of the message that
    /// asks (`reply-<id>`).
    pub thread: String,
    /// Its row: "#598: pick 4 layout choices", an approval's action, a question's line, a To
    /// check item.
    pub line: String,
    /// The task's title; empty without one.
    pub title: String,
    /// Of a task that waits to land (`status::ReadyAsk`): what to check first, and what lands.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub check: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lands: String,
    /// It changed nothing: its button is Close, not Land.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    pub since_unix_ms: u64,
    /// The ask whole, in markdown, its pictures as `task/<n>/<path>`; empty for a To check item.
    pub text: String,
    /// The choices the ask ends with, each a button that sends its words.
    pub options: Vec<String>,
    /// wsx's own buttons of its kind (`AskKind::buttons`).
    pub buttons: &'static [Press],
    /// The id of the reply that asks it: it is then the ask, and an answer quotes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<u64>,
    /// The approval's or the To check item's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// The longest "what to do" of a task's first line.
const ASK_CHARS: usize = 70;
/// How many choices make buttons, and the longest one.
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=6;
const OPTION_CHARS: usize = 80;
const PICTURES: [&str; 4] = [".png", ".jpg", ".jpeg", ".webp"];

/// The first line of `text` as "what to do": no markdown marks, no `#<n>:` of its own.
pub(super) fn what(task: u32, text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim())
        .find(|line| !line.is_empty())?;
    let own = format!("{task}");
    let line = line
        .strip_prefix(&own)
        .and_then(|rest| rest.strip_prefix(": ").or_else(|| rest.strip_prefix(' ')))
        .unwrap_or(line);
    Some(view::clip(&line.replace(['*', '`'], ""), ASK_CHARS))
}

/// `text` and the choices of the list it ends with; a list that is too long, too short or has a
/// long item is part of the words.
fn split_options(text: &str) -> (String, Vec<String>) {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let item = |line: &str| {
        let line = line.trim_end();
        let numbered = || {
            let (n, rest) = line.split_once(". ")?;
            (!n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit())).then_some(rest)
        };
        line.strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(numbered)
            .map(|rest| rest.replace(['*', '`'], "").trim().to_string())
    };
    let mut options: Vec<String> = lines.iter().rev().map_while(|line| item(line)).collect();
    options.reverse();
    let fits = OPTIONS.contains(&options.len())
        && options
            .iter()
            .all(|option| !option.is_empty() && option.chars().count() <= OPTION_CHARS);
    if !fits {
        return (text.trim().to_string(), Vec::new());
    }
    let words = lines[..lines.len() - options.len()].join("\n");
    (words.trim().to_string(), options)
}

/// The most pictures an ask shows: one thread is a conversation, not a gallery.
const ASK_PICTURES: usize = 4;

/// What the owner picks from, of the last result's To check items: the first picture of each
/// item, as markdown images the chat serves (`task/<n>/<path>`), at most `ASK_PICTURES`; the rest
/// are named by the folder they are in.
fn pictures(record: &TaskRecord, result: Option<&serde_json::Value>) -> String {
    let items = result.and_then(|result| result["result"]["human_verify"].as_array());
    let mut all: Vec<(String, &str)> = Vec::new();
    for item in items.into_iter().flatten() {
        let first = item["captures"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|capture| {
                let path = std::path::Path::new(capture.as_str()?);
                let path = path.strip_prefix(&record.working_copy).unwrap_or(path);
                let path = path.to_str().filter(|_| path.is_relative())?;
                PICTURES
                    .iter()
                    .any(|end| path.ends_with(end))
                    .then(|| path.to_string())
            });
        all.extend(first.map(|path| (path, item["check"].as_str().unwrap_or_default())));
    }
    let mut shown = String::new();
    for (path, check) in all.iter().take(ASK_PICTURES) {
        let alt = view::clip(check, ASK_CHARS);
        shown.push_str(&format!(
            "\n\n![{}](task/{}/{})",
            alt.replace(['[', ']'], ""),
            record.id,
            path.replace(' ', "%20")
        ));
    }
    if let Some((path, _)) = all.get(ASK_PICTURES) {
        let rest = all.len() - ASK_PICTURES;
        let folder = std::path::Path::new(path)
            .parent()
            .and_then(|dir| dir.to_str());
        shown.push_str(&format!(
            "\n\n{rest} more in `{}`",
            folder.filter(|dir| !dir.is_empty()).unwrap_or(".")
        ));
    }
    shown
}

/// The choices of a stopped task: each is sent to its chat as the owner's answer.
const STOPPED_CHOICES: [&str; 2] = ["Try again", "Close it"];

/// What a stopped task says: why in a line, and the whole the owner reads, which ends with what
/// its lead did. Never empty.
fn halted(dir: &TaskDir, record: &TaskRecord, summary: &str) -> (String, String) {
    let why = match &record.waiting {
        Some(waiting) if !waiting.reason.trim().is_empty() => waiting.reason.trim().to_string(),
        _ if record.state == TaskState::Failed => "it failed".into(),
        _ => "it cannot go on".into(),
    };
    let mut read = vec![why.clone()];
    if record.state == TaskState::Failed && !summary.trim().is_empty() {
        read.push(summary.trim().to_string());
    }
    // ^ A task of the owner's own has no lead, and someone's own stop asked none to try.
    let asked = status::wakes_its_chat(dir, record);
    match asked.then(|| status::lead_tried(record)).flatten() {
        Some(words) if words.trim().is_empty() => read.push("Its chat has not answered.".into()),
        Some(words) => read.push(format!("Its chat said: {}", words.trim())),
        None => {}
    }
    (why, read.join("\n\n"))
}

/// A task's own ask, `chat` still to be set.
fn task_ask(dir: &TaskDir, record: &TaskRecord, kind: AskKind) -> Ask {
    let result = view::read_result(dir);
    let summary = result
        .as_ref()
        .and_then(|result| result["result"]["summary"].as_str())
        .unwrap_or_default();
    let waiting = record.waiting.as_ref();
    let asked = record.state == TaskState::Ready && record.waits_on(WaitOn::Owner);
    let reason = waiting.map(|waiting| waiting.reason.as_str());
    // ^ A stop the lead could not answer is asked in the lead's own words.
    let lead = status::lead_ask(record);
    let led = lead.as_ref().map(|ask| ask.text.as_str());
    // ^ A question, the lead's or the result's own, keeps its words.
    let ready = (kind == AskKind::Land && led.is_none() && !asked).then(|| {
        let outcomes = result.as_ref().map(view::check_outcomes);
        status::ready_ask(dir, record, &outcomes.unwrap_or_default())
    });
    let halted = (kind == AskKind::Stopped).then(|| halted(dir, record, summary));
    let words = match kind {
        _ if led.is_some() => what(record.id, led.unwrap_or_default()),
        AskKind::Land if asked => what(record.id, reason.unwrap_or_default()),
        AskKind::Land => ready.as_ref().map(|ready| ready.row.clone()),
        AskKind::Stopped => halted
            .as_ref()
            .and_then(|(why, _)| what(record.id, &format!("stopped: {why}"))),
        AskKind::Fix if record.waits_on(WaitOn::Limit) => {
            Some(format!("sign {} in again", record.adapter))
        }
        AskKind::Fix => Some("free disk space".into()),
        _ => what(record.id, reason.unwrap_or_default()),
    };
    // ^ A question at the end of a done result is read with the whole summary above it.
    let whole = led.or_else(|| reason.filter(|_| !asked)).unwrap_or(summary);
    let (mut text, mut options) = split_options(whole);
    if let Some((_, read)) = halted {
        (text, options) = (read, STOPPED_CHOICES.map(str::to_string).to_vec());
    }
    if let Some(ready) = &ready {
        let lands = match ready.lands.as_str() {
            "" => String::new(),
            lands => format!("Lands {lands} {}.\n\n", status::target(record)),
        };
        text = format!("**{}**\n\n{lands}{text}", ready.head);
    }
    // ^ An open To check item shows its own pictures in the thread: not a second time here.
    let checked = checks::open_items(&record.project_id).unwrap_or_default();
    if !checked.iter().any(|item| item.task == record.id) {
        text.push_str(&pictures(record, result.as_ref()));
    }
    let (check, lands, close) = ready.map_or_else(Default::default, |ready| {
        (ready.check, ready.lands, ready.close)
    });
    Ask {
        chat: String::new(),
        kind,
        task: Some(record.id),
        thread: thread::task_key(record.id),
        line: format!(
            "#{}: {}",
            record.id,
            words.unwrap_or_else(|| "answer it".into())
        ),
        title: view::readable_title(dir, record).unwrap_or_default(),
        check,
        lands,
        close,
        since_unix_ms: lead.as_ref().map_or_else(
            || record.state_unix_ms.max(record.created_unix_ms),
            |ask| ask.unix_ms,
        ),
        text,
        options,
        // ^ Set once the ask's thread is known (`Attention::read`).
        buttons: &[],
        ask: lead.as_ref().map(|ask| ask.id),
        id: None,
    }
}

fn title_of(project_id: &str, task: u32) -> String {
    TaskDir::open(project_id, task)
        .ok()
        .and_then(|dir| view::readable_title(&dir, &dir.read_record().ok()?))
        .unwrap_or_default()
}

/// An approval's ask. One of a task is in the task's thread; any other in the thread of the
/// reply that asked it, else in one of its own.
fn approval_ask(dir: &ChatDir, line: &ApprovalLine, log: &[ChatEntry]) -> Option<Ask> {
    let ApprovalLine::Request {
        id,
        task,
        unix_ms,
        run,
        ..
    } = line
    else {
        return None;
    };
    let label = owner::approval_label(line);
    let why = run.as_ref().map_or("", |run| run.why.as_str());
    let thread = match (task, chat::asked_by(log, *unix_ms)) {
        (Some(task), _) => thread::task_key(*task),
        (None, Some(reply)) => thread::of_reply(log, reply),
        (None, None) => format!("approval-{id}"),
    };
    Some(Ask {
        chat: dir.chat.clone(),
        kind: AskKind::Approval,
        task: *task,
        thread,
        title: task.map_or_else(String::new, |task| title_of(&dir.project_id, task)),
        text: format!("{label}\n\n{why}").trim().to_string(),
        line: label,
        since_unix_ms: *unix_ms,
        id: Some(id.clone()),
        ..Ask::default()
    })
}

/// The For you list: one row for each thread that asks, with its most urgent ask; a thread of
/// To check items alone says how many. `asks` in `Attention`'s order. The one place a count of
/// "your turn" comes from.
pub fn rows(asks: &[Ask]) -> Vec<Ask> {
    let mut rows: Vec<Ask> = Vec::new();
    for ask in asks {
        let same = |other: &Ask| other.chat == ask.chat && other.thread == ask.thread;
        if rows.iter().any(same) {
            continue;
        }
        let mut row = ask.clone();
        if row.kind == AskKind::Check {
            let task = row.task.unwrap_or_default();
            let count = asks.iter().filter(|other| same(other)).count();
            let words = match count {
                1 => format!("check {}", what(task, &row.line).unwrap_or_default()),
                _ => format!("check {count} things"),
            };
            row.line = format!("#{task}: {words}");
            if count > 1 {
                row.id = None;
            }
        }
        rows.push(row);
    }
    rows
}

/// What an open chat has for the owner, as the Tasks, For you and To check marks count it, by
/// the one ownership rule (`chats::owner`): the tasks the chat made, its own approvals and open
/// questions, and the To check items of its tasks. ref: docs/web-client-tasks.md "Home"
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ChatCounts {
    pub running: usize,
    /// The Tasks tray: every open task, also one that waits, and the approved actions that run
    /// when a task lands.
    pub open: usize,
    /// The For you rows (`rows`), one per thread that asks.
    pub turns: usize,
    /// Of `turns`, those that ask more than a look at To check items.
    pub needs: usize,
    /// The open To check items.
    pub check: usize,
    /// Of `turns`, the questions.
    pub asks: usize,
}

impl ChatCounts {
    /// Whether anything waits for the owner.
    pub fn waits(&self) -> bool {
        self.needs + self.check > 0
    }
}

/// What waits for the owner and what runs in a project's open chats, read once: the asks and the
/// counts of every chat, by the one ownership rule (`chats::owner`). Every screen reads this, so
/// they cannot disagree. ref: docs/tasks.md "Asks"
#[derive(Debug, Clone, Default)]
pub struct Attention {
    /// Every ask of every open chat, the most urgent kind first, then the one that has waited
    /// longest.
    pub asks: Vec<Ask>,
    /// The counts of every open chat, by name.
    pub counts: HashMap<String, ChatCounts>,
    /// What no open chat owns (a project whose main chat is closed or unset): in the project's
    /// total, in no chat's row and in no For you row.
    pub unowned: ChatCounts,
    /// The word of every task of the project.
    pub words: HashMap<u32, Word>,
    /// Each open chat's tasks, by chat name.
    pub tasks: HashMap<String, Vec<TaskThread>>,
}

/// A task as its thread: what the Threads list needs of one with no row in the chat's window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskThread {
    pub id: u32,
    pub title: String,
    pub word: Word,
    /// When it came to its state.
    pub since_unix_ms: u64,
    /// "Landed" or "Closed": the line its thread keeps where Land or Close was.
    pub ended: Option<&'static str>,
}

impl TaskThread {
    /// What its thread is called: `#<n> <title>`.
    pub(super) fn name(&self) -> String {
        let name = format!("#{} {}", self.id, self.title);
        name.trim_end().to_string()
    }
}

/// The tasks with a pending approval of their own: such a task asks through the approval, with
/// Approve and Deny, and not a second time.
fn approving(approvals: &[ApprovalLine]) -> Vec<u32> {
    pending_approvals(approvals)
        .into_iter()
        .filter_map(|line| match line {
            ApprovalLine::Request { task, .. } => *task,
            _ => None,
        })
        .collect()
}

impl Attention {
    pub fn read(project_id: &str, land_auto: bool) -> Self {
        let mut attention = Self::default();
        let dirs = chats::open_chats(project_id);
        let open = chats::open_names();
        let main = store::main_chat(project_id);
        let approvals = store::read_approvals(project_id).unwrap_or_default();
        let approving = approving(&approvals);
        // ^ The lead's questions that are a task's ask: not an ask of their own.
        let mut told: Vec<(String, u64)> = Vec::new();
        // ^ Each task and what it asks by its record: its word needs the project's other asks too.
        let mut tasks: Vec<(TaskRecord, Option<AskKind>)> = Vec::new();
        for (dir, record) in view::project_tasks(project_id).unwrap_or_default() {
            let Ok(record) = record else { continue };
            // ^ A task no open chat owns is nobody's ask, but the project's marks count it.
            let owner = chats::owner(record.owner_chat(), &open, main.as_deref())
                .filter(|owner| dirs.iter().any(|dir| dir.chat == *owner));
            let own = own_ask(&dir, &record, land_auto);
            tasks.push((record.clone(), own));
            // ^ The word is set once every ask is known.
            if let Some(owner) = owner {
                let thread = TaskThread {
                    id: record.id,
                    title: view::readable_title(&dir, &record).unwrap_or_default(),
                    word: Word::default(),
                    since_unix_ms: record.state_unix_ms,
                    ended: match record.state {
                        TaskState::Landed => Some("Landed"),
                        TaskState::Closed => Some("Closed"),
                        _ => None,
                    },
                };
                let own = attention.tasks.entry(owner.to_string()).or_default();
                own.push(thread);
            }
            if !record.state.is_open() {
                continue;
            }
            let counts = match owner {
                Some(owner) => attention.counts.entry(owner.to_string()).or_default(),
                None => &mut attention.unowned,
            };
            counts.open += 1;
            counts.running += usize::from(own.is_none());
            let Some(kind) = own else { continue };
            let Some(owner) = owner else {
                counts.needs += usize::from(!approving.contains(&record.id));
                continue;
            };
            told.extend(status::lead_ask(&record).map(|ask| (owner.to_string(), ask.id)));
            if !approving.contains(&record.id) {
                attention.asks.push(Ask {
                    chat: owner.to_string(),
                    ..task_ask(&dir, &record, kind)
                });
            }
        }
        let checked = checks::open_items(project_id).unwrap_or_default();
        let now = super::now_unix_ms();
        let requests = |lines: Vec<&ApprovalLine>| {
            lines
                .into_iter()
                .filter(|line| matches!(line, ApprovalLine::Request { .. }))
                .count()
        };
        let (mut owned_pending, mut owned_waiting, mut owned_checks) = (0, 0, 0);
        for dir in &dirs {
            let viewer = chats::Viewer::named(&dir.chat, open.clone(), main.as_deref());
            let own = chats::approvals_of(approvals.clone(), &viewer);
            owned_pending += requests(pending_approvals(&own));
            owned_waiting += requests(waiting_approvals(&own));
            // ^ Read only for an ask whose thread the log decides.
            let log = OnceCell::new();
            let log = || {
                log.get_or_init(|| chat::read_chat(dir, &chat::Window::Tail).unwrap_or_default())
            };
            for line in pending_approvals(&own) {
                attention.asks.extend(approval_ask(dir, line, log()));
            }
            let mut asked = chat::asking(dir, now).unwrap_or_default();
            asked.retain(|ask| !told.contains(&(dir.chat.clone(), ask.id)));
            for ask in asked {
                let thread = ask.thread.unwrap_or(Thread::Reply(ask.id));
                attention.asks.push(Ask {
                    chat: dir.chat.clone(),
                    task: match thread {
                        Thread::Task(task) => Some(task),
                        _ => None,
                    },
                    thread: thread.to_string(),
                    text: ask.text.trim().to_string(),
                    line: ask.quote,
                    since_unix_ms: ask.unix_ms,
                    ask: Some(ask.id),
                    ..Ask::default()
                });
            }
            let mine = chats::checks_of(project_id, checked.clone(), &viewer);
            owned_checks += mine.len();
            for item in mine {
                attention.asks.push(Ask {
                    chat: dir.chat.clone(),
                    kind: AskKind::Check,
                    task: Some(item.task),
                    thread: thread::task_key(item.task),
                    title: title_of(project_id, item.task),
                    line: item.check,
                    since_unix_ms: item.added_unix_ms,
                    id: Some(item.id),
                    ..Ask::default()
                });
            }
            let counts = attention.counts.entry(dir.chat.clone()).or_default();
            // ^ The approved actions run when their task lands: a running item of the chat.
            let waiting = requests(waiting_approvals(&own));
            counts.running += waiting;
            counts.open += waiting;
        }
        attention
            .asks
            .sort_by_key(|ask| (ask.kind, ask.since_unix_ms));
        for ask in attention
            .asks
            .iter()
            .filter(|ask| ask.kind == AskKind::Check)
        {
            attention.counts.entry(ask.chat.clone()).or_default().check += 1;
        }
        for row in rows(&attention.asks) {
            let counts = attention.counts.entry(row.chat).or_default();
            counts.turns += 1;
            counts.needs += usize::from(row.kind != AskKind::Check);
            counts.asks += usize::from(row.kind == AskKind::Question);
        }
        // ^ What no open chat owns still counts in the project's marks.
        let loose = requests(pending_approvals(&approvals)).saturating_sub(owned_pending);
        let waiting = requests(waiting_approvals(&approvals)).saturating_sub(owned_waiting);
        attention.unowned.needs += loose;
        attention.unowned.running += waiting;
        attention.unowned.open += waiting;
        attention.unowned.check += checked.len().saturating_sub(owned_checks);
        for ask in &mut attention.asks {
            let in_task = ask.thread.starts_with("task-");
            ask.buttons = ask.kind.buttons(ask.close, in_task);
        }
        let settings = tasks
            .first()
            .map(|(record, _)| load_task_config(&record.project_path).unwrap_or_default());
        let live =
            settings.map_or_else(Live::default, |settings| Live::read(project_id, &settings));
        attention.words = tasks
            .iter()
            .map(|(record, own)| (record.id, word(record, *own, &attention.asks, &live)))
            .collect();
        for thread in attention.tasks.values_mut().flatten() {
            thread.word = attention.words.get(&thread.id).copied().unwrap_or_default();
        }
        attention
    }

    /// The asks of one chat.
    pub fn of(&self, chat: &str) -> Vec<Ask> {
        let own = self.asks.iter().filter(|ask| ask.chat == chat);
        own.cloned().collect()
    }

    /// The counts of all the project's open chats and what none owns, together: the Workspace
    /// row's marks.
    pub fn total(&self) -> ChatCounts {
        self.counts
            .values()
            .chain([&self.unowned])
            .fold(ChatCounts::default(), |all, own| ChatCounts {
                running: all.running + own.running,
                open: all.open + own.open,
                turns: all.turns + own.turns,
                needs: all.needs + own.needs,
                check: all.check + own.check,
                asks: all.asks + own.asks,
            })
    }
}
