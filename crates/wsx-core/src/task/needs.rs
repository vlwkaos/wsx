//! What a project needs from the owner: the one rule (`stage`) and the one reading (`Attention`)
//! behind the web's Home row, the TUI's Workspace tree marks, the ledger and the chat rows. ref: docs/tasks.md "Landing", "To check", "TUI"
use super::{
    chat,
    chat_host::{pending_approvals, waiting_approvals, ApprovalLine},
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
/// owner (`status::waits_on`), or on disk or the usage limit, which nobody else can act on. Every
/// count, list, band and push of a task reads this. ref: docs/tasks.md "Status"
pub fn stage(dir: &TaskDir, record: &TaskRecord, land_auto: bool) -> Stage {
    match record.state {
        TaskState::Landed => return Stage::Done,
        TaskState::Closed => return Stage::Closed,
        // ^ The owner works on it: not a need of the owner, and not done.
        _ if record.waits_on(WaitOn::Hand) => return Stage::Working,
        _ => {}
    }
    match status::waits_on(dir, record, land_auto) {
        Some(on) if matches!(on.kind, Holder::Owner | Holder::Disk | Holder::Limit) => {
            NeedKind::of(record.state).map_or(Stage::Working, Stage::NeedsYou)
        }
        _ => Stage::Working,
    }
}

/// Whether a task that needs the owner is news for a push: an answer is asked of the owner, or
/// its account's sign-in failed, which only the owner can fix (the task waits on its own agent,
/// docs/tasks.md "Agents"). Not a usage limit (the host continues by itself), a ready task (the
/// page shows it) or a failed one.
pub fn pushes(stage: Stage, record: &TaskRecord) -> bool {
    stage.need() == Some(NeedKind::Waiting)
        && (!record.waits_on(WaitOn::Limit) || sign_in_failed_since(record).is_some())
}

/// When the failed sign-in a waiting task's account is on record for began: one failure from
/// the first try to the success, so a reader pushes it once (`pushes`). ref: docs/tasks.md "Agents"
pub fn sign_in_failed_since(record: &TaskRecord) -> Option<u64> {
    store::sign_in_failed_since(&store::account(&record.adapter, &record.model))
}

/// The kinds of need of an owner task, most urgent first (`rank`); an approval is the fourth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedKind {
    Waiting,
    Failed,
    Land,
}

impl NeedKind {
    /// The kind of a task in a state that needs the owner.
    fn of(state: TaskState) -> Option<Self> {
        match state {
            TaskState::Waiting => Some(Self::Waiting),
            TaskState::Failed => Some(Self::Failed),
            TaskState::Ready => Some(Self::Land),
            _ => None,
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Failed => 1,
            Self::Land => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Land => "land",
        }
    }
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
    pub label: String,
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

impl Attention {
    pub fn read(project_id: &str, land_auto: bool) -> Self {
        let mut attention = Self::default();
        let dirs = chats::open_chats(project_id);
        let open = chats::open_names();
        let main = store::main_chat(project_id);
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
                Stage::NeedsYou(_) => counts.needs += 1,
                Stage::Done | Stage::Closed => continue,
            }
            counts.open += 1;
            if let (Some(owner), Some(kind)) = (owner, stage.need()) {
                let title = view::readable_title(&dir, &record).unwrap_or_default();
                attention.items.push(YouItem {
                    chat: owner.to_string(),
                    kind: kind.name(),
                    rank: kind.rank(),
                    task: Some(record.id),
                    label: format!("#{} {title}", record.id),
                    source: YouSource::Task(record.id),
                });
            }
        }
        let approvals = store::read_approvals(project_id).unwrap_or_default();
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
            for ask in chat::asking(dir, now).unwrap_or_default() {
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
