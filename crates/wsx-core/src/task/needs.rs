//! What a project needs from the owner: the one rule (`stage`) and the one reading (`Attention`)
//! behind the web's Home row, the TUI's Workspace tree marks, the ledger and the chat rows. ref: docs/tasks.md "Landing", "To check", "TUI"
use super::{
    chat,
    chat_host::{pending_approvals, split_quote, waiting_approvals, ApprovalLine},
    chats, checks,
    status::{self, Holder},
    store::{self, TaskDir},
    view, TaskRecord, TaskState, WaitOn,
};
use std::collections::HashMap;

/// The states the owner sees (docs/web-client-tasks.md); the store keeps the rest. A task
/// that needs the owner says what kind of need it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Working,
    NeedsYou(NeedKind),
    Done,
    Closed,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::NeedsYou(_) => "needs_you",
            Self::Done => "done",
            Self::Closed => "closed",
        }
    }

    /// The kind of need, for a task that needs the owner.
    pub fn need(self) -> Option<NeedKind> {
        match self {
            Self::NeedsYou(kind) => Some(kind),
            _ => None,
        }
    }
}

/// The one rule for "the owner is needed": an open task needs the owner when it waits on the
/// owner (`status::waits_on`), on disk or on a failed sign-in, which nobody else can act on.
/// Every count, list, band and push of a task reads this. ref: docs/tasks.md "Status"
pub fn stage(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Stage {
    match record.state {
        TaskState::Landed => return Stage::Done,
        TaskState::Closed => return Stage::Closed,
        // ^ The owner works on it: not a need of the owner, and not done.
        _ if record.waits_on(WaitOn::Hand) => return Stage::Working,
        _ => {}
    }
    let kind = match status::waits_on(dir, record, land_auto).map(|on| on.kind) {
        Some(Holder::Owner) => match status::lead_ask(record) {
            // ^ The lead's question is a question, whatever stopped the task; a ready one's
            // keeps the Land button.
            Some(_) if record.state != TaskState::Ready => Some(NeedKind::Waiting),
            None if status::stopped(dir, record) => Some(NeedKind::Stopped),
            _ => NeedKind::of(record.state),
        },
        // ^ Only the owner can free the disk or sign an account in again. A usage limit ends by
        // itself.
        Some(Holder::Disk) => NeedKind::of(record.state),
        Some(Holder::Limit) if sign_in_asks_owner(record).is_some() => NeedKind::of(record.state),
        _ => None,
    };
    kind.map_or(Stage::Working, Stage::NeedsYou)
}

/// Whether a task that needs the owner is news for a push: an answer is asked of the owner, or
/// its account's sign-in failed and only the owner can fix it. Not a ready task (the page shows
/// it) or a stopped one (the reminder reaches it).
pub fn pushes(stage: Stage) -> bool {
    stage.need() == Some(NeedKind::Waiting)
}

/// When the failed sign-in of a task's account began, once it asks the owner: one failure from
/// the first try to the success, so a reader pushes it once (`pushes`). ref: docs/tasks.md "Agents"
pub fn sign_in_asks_owner(record: &TaskRecord) -> Option<u64> {
    store::sign_in_asks_owner(&store::account(&record.adapter, &record.model))
}

/// The kinds of need of an owner task, most urgent first (`rank`); an approval is the fourth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedKind {
    Waiting,
    Stopped,
    Land,
}

impl NeedKind {
    /// The kind of a task in a state that needs the owner.
    fn of(state: TaskState) -> Option<Self> {
        match state {
            TaskState::Waiting => Some(Self::Waiting),
            TaskState::Failed => Some(Self::Stopped),
            TaskState::Ready => Some(Self::Land),
            _ => None,
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Stopped => 1,
            Self::Land => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Stopped => "stopped",
            Self::Land => "land",
        }
    }
}

/// A task that waits for the owner, as its one row says it in the chat, For you and the push, and
/// what its thread holds. Derived at each read; nothing stores it.
/// ref: docs/design/task-asks/README.md "Proposal"
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TaskNeed {
    pub task: u32,
    /// A `NeedKind::name`, or `check` for To check items alone.
    pub kind: &'static str,
    /// "#598: pick 4 layout choices".
    pub line: String,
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
    /// The ask whole, in markdown, its pictures as `task/<n>/<path>`; empty for To check items.
    pub text: String,
    /// The choices the ask ends with, each a button that sends its words.
    pub options: Vec<String>,
    /// The id of the lead's reply that asks it (`status::lead_ask`): it is then the ask, and an
    /// answer quotes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<u64>,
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

/// The captures of the last result's To check items that are pictures in the working copy, as
/// markdown images the chat serves (`task/<n>/<path>`).
fn pictures(record: &TaskRecord, result: Option<&serde_json::Value>) -> String {
    let items = result.and_then(|result| result["result"]["human_verify"].as_array());
    let mut shown = String::new();
    for item in items.into_iter().flatten() {
        for capture in item["captures"].as_array().into_iter().flatten() {
            let Some(path) = capture.as_str() else {
                continue;
            };
            let path = std::path::Path::new(path);
            let path = path.strip_prefix(&record.working_copy).unwrap_or(path);
            let Some(path) = path.to_str().filter(|_| path.is_relative()) else {
                continue;
            };
            if PICTURES.iter().any(|end| path.ends_with(end)) {
                let alt = view::clip(item["check"].as_str().unwrap_or_default(), ASK_CHARS);
                shown.push_str(&format!(
                    "\n\n![{}](task/{}/{})",
                    alt.replace(['[', ']'], ""),
                    record.id,
                    path.replace(' ', "%20")
                ));
            }
        }
    }
    shown
}

/// The choices of a stopped task: each is sent to its chat as the owner's answer.
const STOPPED_CHOICES: [&str; 2] = ["Try again", "Close it"];

/// What a stopped task says: why in a line, and the whole the owner reads, which ends with what
/// its lead did. Never empty.
fn halted(record: &TaskRecord, summary: &str) -> (String, String) {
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
    match status::lead_tried(record) {
        Some(words) if words.trim().is_empty() => read.push("Its chat has not answered.".into()),
        Some(words) => read.push(format!("Its chat said: {}", words.trim())),
        None => {}
    }
    (why, read.join("\n\n"))
}

fn task_need(dir: &TaskDir, record: &TaskRecord, kind: NeedKind) -> TaskNeed {
    let result = view::read_result(dir);
    let summary = result
        .as_ref()
        .and_then(|result| result["result"]["summary"].as_str())
        .unwrap_or_default();
    let waiting = record.waiting.as_ref();
    let asked = waiting.is_some_and(|waiting| waiting.on == WaitOn::Asks);
    let reason = waiting.map(|waiting| waiting.reason.as_str());
    // ^ A stop the lead could not answer is asked in the lead's own words.
    let lead = status::lead_ask(record);
    let led = lead.as_ref().map(|ask| split_quote(&ask.text).1);
    // ^ A question, the lead's or the result's own, keeps its words.
    let ready = (kind == NeedKind::Land && led.is_none() && !asked).then(|| {
        let outcomes = result.as_ref().map(view::check_outcomes);
        status::ready_ask(dir, record, &outcomes.unwrap_or_default())
    });
    let halted = (kind == NeedKind::Stopped).then(|| halted(record, summary));
    let words = match kind {
        _ if led.is_some() => what(record.id, led.unwrap_or_default()),
        NeedKind::Waiting => what(record.id, reason.unwrap_or_default()),
        NeedKind::Land if asked => what(record.id, reason.unwrap_or_default()),
        NeedKind::Land => ready.as_ref().map(|ready| ready.row.clone()),
        NeedKind::Stopped => halted
            .as_ref()
            .and_then(|(why, _)| what(record.id, &format!("stopped: {why}"))),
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
    TaskNeed {
        task: record.id,
        kind: kind.name(),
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
        ask: lead.as_ref().map(|ask| ask.id),
    }
}

/// The tasks that wait for the owner, one entry each, with the chat that owns it: a task that
/// needs an answer, a land or a look at a failure (`stage`), else the open To check items of a
/// task. ref: docs/design/task-asks/README.md "Proposal"
pub fn task_needs(project_id: &str, land_auto: bool) -> Vec<(String, TaskNeed)> {
    let approving = approving(&store::read_approvals(project_id).unwrap_or_default());
    let dirs = chats::open_chats(project_id);
    let open = chats::open_names();
    let main = store::main_chat(project_id);
    let owned = |chat: Option<&str>| {
        chats::owner(chat, &open, main.as_deref())
            .filter(|owner| dirs.iter().any(|dir| dir.chat == *owner))
            .map(str::to_string)
    };
    let mut needs = Vec::new();
    for (dir, record) in view::project_tasks(project_id).unwrap_or_default() {
        let Ok(record) = record else { continue };
        let Some(kind) = stage(&dir, &record, land_auto).need() else {
            continue;
        };
        if approving.contains(&record.id) {
            continue;
        }
        if let Some(chat) = owned(record.owner_chat()) {
            needs.push((chat, task_need(&dir, &record, kind)));
        }
    }
    let checked = checks::open_items(project_id).unwrap_or_default();
    for dir in &dirs {
        let viewer = chats::Viewer::named(&dir.chat, open.clone(), main.as_deref());
        let mine = chats::checks_of(project_id, checked.clone(), &viewer);
        for item in &mine {
            if needs.iter().any(|(_, need)| need.task == item.task) {
                continue;
            }
            let count = mine.iter().filter(|other| other.task == item.task).count();
            let words = match count {
                1 => format!("check {}", what(item.task, &item.check).unwrap_or_default()),
                _ => format!("check {count} things"),
            };
            let title = TaskDir::open(project_id, item.task)
                .ok()
                .and_then(|dir| view::readable_title(&dir, &dir.read_record().ok()?));
            needs.push((
                dir.chat.clone(),
                TaskNeed {
                    task: item.task,
                    kind: "check",
                    line: format!("#{}: {words}", item.task),
                    title: title.unwrap_or_default(),
                    check: String::new(),
                    lands: String::new(),
                    close: false,
                    since_unix_ms: item.added_unix_ms,
                    text: String::new(),
                    options: Vec::new(),
                    ask: None,
                },
            ));
        }
    }
    // ^ The most urgent kind first, then the one that has waited longest; To check items last.
    let rank = |kind: &str| match kind {
        "waiting" => 0,
        "stopped" => 1,
        "land" => 3,
        _ => 4,
    };
    needs.sort_by_key(|(_, need)| (rank(need.kind), need.since_unix_ms));
    needs
}

/// The rank of a pending approval among the kinds.
pub const APPROVAL_RANK: u8 = 2;

/// What an open chat has for the owner, as the Running, Needs you and To check pills count it,
/// by the one ownership rule (`chats::owner`): the tasks the chat made, its own approvals and open
/// questions, and the To check items of its tasks. ref: docs/web-client-tasks.md "Home"
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ChatCounts {
    pub running: usize,
    /// The Tasks tray: every open task, also one that waits, and the approved actions that run
    /// when a task lands.
    pub open: usize,
    pub needs: usize,
    pub check: usize,
    /// Of `needs`, the open questions.
    pub asks: usize,
}

impl ChatCounts {
    /// Whether anything waits for the owner.
    pub fn waits(&self) -> bool {
        self.needs + self.check > 0
    }
}

/// One thing that waits for the owner in a chat: the For you list's item, in the TUI, in
/// `ChatCounts` and in the web's overview, which adds its row fields to the `source` of each item
/// and builds no list of its own. `kind` is a task's `NeedKind::name`, or `approval`, `ask` or
/// `check`; `task` the task it is about.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct YouItem {
    pub chat: String,
    pub kind: &'static str,
    pub rank: u8,
    pub task: Option<u32>,
    /// A task's is its row's words (`TaskNeed::line`), with its `title` beside it.
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip)]
    pub source: YouSource,
}

/// What an item is made of: the task, the request (its id), the open question or the To check
/// item (its id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YouSource {
    Task(u32),
    Approval(String),
    Ask(chat::OpenAsk),
    Check(String),
}

/// What waits for the owner and what runs in a project's open chats, read once: the For you
/// items and the pill counts of every chat, by the one ownership rule (`chats::owner`). The
/// web's overview and Home, the TUI's Workspace marks, the ledger and the chat rows all read
/// this, so they cannot disagree. ref: docs/tasks.md "Status"
#[derive(Debug, Clone, Default)]
pub struct Attention {
    /// The tasks that need the owner (by `rank`), then the approvals, questions and To check
    /// items, each in the chat that owns it.
    pub items: Vec<YouItem>,
    /// The counts of every open chat, by name.
    pub counts: HashMap<String, ChatCounts>,
    /// What no open chat owns (a project whose main chat is closed or unset): in the project's
    /// total, in no chat's row and in no For you item.
    pub unowned: ChatCounts,
}

/// The tasks with a pending approval of their own: such a task's one row is the approval's,
/// with Approve and Deny.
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
        // ^ The lead's questions that are a task's row: not an item of their own.
        let mut told: Vec<(String, u64)> = Vec::new();
        for (dir, record) in view::project_tasks(project_id).unwrap_or_default() {
            let Ok(record) = record else { continue };
            // ^ A task no open chat owns is nobody's item, but the project's marks count it.
            let owner = chats::owner(record.owner_chat(), &open, main.as_deref())
                .filter(|owner| dirs.iter().any(|dir| dir.chat == *owner));
            let stage = stage(&dir, &record, land_auto);
            let counts = match owner {
                Some(owner) => attention.counts.entry(owner.to_string()).or_default(),
                None => &mut attention.unowned,
            };
            match stage {
                Stage::Working => counts.running += 1,
                Stage::NeedsYou(_) if approving.contains(&record.id) => {}
                Stage::NeedsYou(_) => counts.needs += 1,
                Stage::Done | Stage::Closed => continue,
            }
            counts.open += 1;
            if let (Some(owner), Some(kind)) = (owner, stage.need()) {
                told.extend(status::lead_ask(&record).map(|ask| (owner.to_string(), ask.id)));
                if approving.contains(&record.id) {
                    continue;
                }
                let need = task_need(&dir, &record, kind);
                attention.items.push(YouItem {
                    chat: owner.to_string(),
                    kind: kind.name(),
                    rank: kind.rank(),
                    task: Some(record.id),
                    label: need.line,
                    title: Some(need.title),
                    source: YouSource::Task(record.id),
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
            let counts = attention.counts.entry(dir.chat.clone()).or_default();
            let mut push = |kind, rank, task, label, source| {
                match kind {
                    "check" => counts.check += 1,
                    _ => counts.needs += 1,
                }
                if kind == "ask" {
                    counts.asks += 1;
                }
                attention.items.push(YouItem {
                    chat: dir.chat.clone(),
                    kind,
                    rank,
                    task,
                    label,
                    title: None,
                    source,
                });
            };
            owned_pending += requests(pending_approvals(&own));
            owned_waiting += requests(waiting_approvals(&own));
            for line in pending_approvals(&own) {
                let label = super::owner::approval_label(line);
                let source = YouSource::Approval(line.id().to_string());
                push("approval", APPROVAL_RANK, None, label, source);
            }
            let mut asks = chat::asking(dir, now).unwrap_or_default();
            asks.retain(|ask| !told.contains(&(dir.chat.clone(), ask.id)));
            for ask in asks {
                push("ask", 0, None, ask.quote.clone(), YouSource::Ask(ask));
            }
            let mine = chats::checks_of(project_id, checked.clone(), &viewer);
            owned_checks += mine.len();
            for item in mine {
                let source = YouSource::Check(item.id);
                push("check", 4, Some(item.task), item.check, source);
            }
            // ^ The approved actions run when their task lands: a running item of the chat.
            for line in waiting_approvals(&own) {
                if matches!(line, ApprovalLine::Request { .. }) {
                    counts.running += 1;
                    counts.open += 1;
                }
            }
        }
        // ^ What no open chat owns still counts in the project's marks.
        let loose = requests(pending_approvals(&approvals)).saturating_sub(owned_pending);
        let waiting = requests(waiting_approvals(&approvals)).saturating_sub(owned_waiting);
        attention.unowned.needs += loose;
        attention.unowned.running += waiting;
        attention.unowned.open += waiting;
        attention.unowned.check += checked.len().saturating_sub(owned_checks);
        attention
            .items
            .sort_by_key(|item| (item.rank, item.kind == "check"));
        attention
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
                needs: all.needs + own.needs,
                check: all.check + own.check,
                asks: all.asks + own.asks,
            })
    }
}
