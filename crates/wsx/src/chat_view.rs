//! The open chat of chat mode (`wsx chat`): the chat, the chat rail of its project, the chat's tasks
//! and the task shown beside it, read from the project's ledger off the UI thread and read again
//! when a file of its task store changes. ref: docs/tasks.md "TUI"
use crate::action::Action;
use serde_json::Value;
use std::{
    cell::Cell,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use wsx_core::task::{
    ledger, owner,
    store::{self, Stamp},
    view, TaskState, WaitOn,
};

/// The chat rail's width, and the pane width from which it shows beside the chat: the chat
/// alone keeps its 100 columns and more (docs/tasks.md "TUI").
pub const RAIL_WIDTH: u16 = 24;
pub const RAIL_MIN: u16 = 130;
/// The pane width from which a task shows beside the chat, the chat at 40% of the rest.
pub const BESIDE_MIN: u16 = 120;

/// Where the keys go (docs/tasks.md "TUI"): the chat (its timeline or its message line,
/// `task_chat::Focus`), the task beside it, or the chat rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Chat,
    Task,
    Rail,
}

/// What an item of the chat rail opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RailTarget {
    /// The project's lead (`open_chat(None)`); the main chat's row is this item.
    Lead,
    Chat(String),
}

/// An item of the chat rail: its name, the counts its marks show, what it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailItem {
    pub title: String,
    pub counts: wsx_core::task::needs::ChatCounts,
    pub target: RailTarget,
}

/// How often the store's files are compared with the last read.
const CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// A check's answer: none when nothing is due, else the new stamp and the ledger read when it changed.
type Read = Option<(Stamp, Result<Value, String>)>;

/// The project's `overview.md` in a read-only scroll view, markdown as written (a mermaid
/// graph reads as the code block it is). ref: docs/tasks.md "TUI"
pub struct Overview {
    /// The file's text; none when the file is missing or unread.
    pub text: Result<Option<String>, String>,
    /// Lines down from the top.
    pub scroll: u16,
    /// ^ The furthest scroll and the height of the last frame, which `j` and a page use.
    pub max_scroll: Cell<u16>,
    pub height: Cell<u16>,
}

impl Overview {
    fn new(text: Result<Option<(String, u64)>, String>) -> Self {
        Self {
            text: text.map(|text| text.map(|(text, _)| text)),
            scroll: 0,
            max_scroll: Cell::new(0),
            height: Cell::new(0),
        }
    }

    /// One key. False when the view closes (`Esc` or `q`); the keys of the list or the
    /// chat under it do nothing meanwhile.
    pub fn key(&mut self, action: &Action) -> bool {
        let page = i32::from(self.height.get().saturating_sub(1).max(1));
        let delta = match action {
            Action::InputEscape | Action::Quit => return false,
            Action::NavigateDown | Action::InputChar('j') => 1,
            Action::NavigateUp | Action::InputChar('k') => -1,
            Action::PageDown => page,
            Action::PageUp => -page,
            _ => 0,
        };
        self.scroll =
            (i32::from(self.scroll) + delta).clamp(0, i32::from(self.max_scroll.get())) as u16;
        true
    }
}

/// One task of the project's ledger: an open one in the ledger's chain order, then a recent landed
/// or closed one. `chat` is the open chat that owns it (`chats::owner`), empty for a closed task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub id: u64,
    pub title: String,
    pub chat: String,
    pub state: String,
    /// The status label (wsx-core `task::status`) with where the task goes.
    pub status: String,
    /// Open, not a recent landed or closed task.
    pub open: bool,
    /// Where an open task stands in its chain (`flow.place`): the chain's head, and how far in.
    pub root: u64,
    pub depth: u8,
}

/// The chat of one project, opened from Home or For you. `chat` is the chat shown; the rest
/// reads the project's ledger for the rail, the chat's tasks and the task beside it.
pub struct ChatView {
    pub project: String,
    main: PathBuf,
    store: String,
    pub ledger: Option<Value>,
    pub rows: Vec<TaskRow>,
    pub error: Option<String>,
    /// The task whose detail shows, by number, and its scroll: beside the chat (`open_task`).
    pub detail: Option<u64>,
    /// Where the keys go.
    pub region: Region,
    /// The rail's items (`rail_list`) and the selected one.
    rail_list: Vec<RailItem>,
    pub rail: usize,
    /// The pane's width at the last frame: the layout follows it (`rail_shown`, `task_drawn`), and
    /// so do the keys that depend on what shows.
    pub width: Cell<u16>,
    /// Unsent message lines of the chats left (`stash_draft`), by chat; none is the lead.
    drafts: std::collections::HashMap<Option<String>, String>,
    pub scroll: u16,
    pub chat: Box<crate::task_chat::ChatScreen>,
    /// `t`: the chat's own tasks listed over it, and the selected one.
    pub tasks: Option<usize>,
    /// The project's overview, opened with `o`.
    pub overview: Option<Overview>,
    /// The `?` popup.
    pub help: Option<crate::ui::help::HelpView>,
    /// A land or a hand of the task shown, waiting for `y` (the action's name in `owner_actions`).
    pub confirm: Option<&'static str>,
    /// What an owner action of the detail is doing now, and how the last one ended (a failure
    /// stays until the next key).
    pub acting: Option<String>,
    pub notice: Option<(String, bool)>,
    answer: Option<mpsc::Receiver<(String, bool)>>,
    stamp: Option<Stamp>,
    pending: Option<mpsc::Receiver<Read>>,
    last_check: Instant,
}

impl ChatView {
    /// The view of `chat` (none: the lead) of `project`; `drafts` are the unsent lines of the
    /// project's chats left earlier.
    pub fn new(
        project: String,
        main: PathBuf,
        chat: Option<String>,
        drafts: std::collections::HashMap<Option<String>, String>,
    ) -> Self {
        let store = store::project_id(&project, &main);
        let screen = crate::task_chat::ChatScreen::new(project.clone(), main.clone(), chat);
        let mut drafts = drafts;
        let mut view = Self {
            project,
            main,
            store,
            ledger: None,
            rows: Vec::new(),
            error: None,
            detail: None,
            scroll: 0,
            chat: Box::new(screen),
            tasks: None,
            overview: None,
            help: None,
            confirm: None,
            region: Region::Chat,
            rail: 0,
            rail_list: rail_list(None),
            width: Cell::new(0),
            drafts: Default::default(),
            acting: None,
            notice: None,
            answer: None,
            stamp: None,
            pending: None,
            last_check: Instant::now(),
        };
        view.drafts = std::mem::take(&mut drafts);
        if let Some(draft) = view
            .drafts
            .remove(&view.chat_key(view.chat.chat.as_deref()))
        {
            view.chat.composer = crate::ui::input::InputState::with_value("> ", draft);
        }
        view.check();
        view
    }

    /// Leave the view: the project and the unsent lines of its chats, this one's included.
    /// Nothing the owner is in the middle of: no popup, no pending action, no unsent line and
    /// no find. A new process (`follow_is_safe_now`) would lose any of them.
    pub fn is_idle(&self) -> bool {
        self.tasks.is_none()
            && self.overview.is_none()
            && self.help.is_none()
            && self.confirm.is_none()
            && self.acting.is_none()
            && self.answer.is_none()
            && self.drafts.values().all(String::is_empty)
            && self.chat.composer.value().is_empty()
            && self.chat.find.value().is_empty()
    }

    pub fn into_drafts(mut self) -> (String, std::collections::HashMap<Option<String>, String>) {
        self.stash_draft();
        (self.project, self.drafts)
    }

    /// Start a check when none runs; the thread reads the ledger only when a stamp changed.
    fn check(&mut self) {
        let (tx, rx) = mpsc::sync_channel(1);
        let (project, main, store, last) = (
            self.project.clone(),
            self.main.clone(),
            self.store.clone(),
            self.stamp.clone(),
        );
        self.pending = Some(rx);
        self.last_check = Instant::now();
        std::thread::spawn(move || {
            let now = store::stamp(&store);
            let read = (last.as_ref() != Some(&now)).then(|| {
                let ledger = ledger::build_without_usage(&project, &main)
                    .map_err(|error| format!("{error:#}"));
                (now, ledger)
            });
            let _ = tx.send(read);
        });
    }

    /// Show another chat of the project: the lead (none) or a named one (docs/tasks.md "Chats").
    pub fn open_chat(&mut self, chat: Option<String>) {
        self.stash_draft();
        let mut open =
            crate::task_chat::ChatScreen::new(self.project.clone(), self.main.clone(), chat);
        if let Some(draft) = self.drafts.remove(&self.chat_key(open.chat.as_deref())) {
            open.composer = crate::ui::input::InputState::with_value("> ", draft);
        }
        *self.chat = open;
        self.tasks = None;
        self.detail = None;
    }

    /// Keep the open chat's unsent message line for its next open, in this view.
    pub fn stash_draft(&mut self) {
        let draft = self.chat.composer.value().to_string();
        if !draft.is_empty() {
            let key = self.chat_key(self.chat.chat.as_deref());
            self.drafts.insert(key, draft);
        }
    }

    /// `o`: the overview as it is now; a missing file or a failed read shows as words.
    pub fn open_overview(&mut self) {
        self.overview = Some(Overview::new(
            store::read_overview(&self.store).map_err(|error| format!("{error:#}")),
        ));
    }

    /// Take a finished read and start the next check when due. True when the view changed. The
    /// open chat reads its own log too (a read that finds the store unchanged is a stamp compare).
    pub fn poll(&mut self) -> bool {
        self.chat.poll() | self.poll_ledger()
    }

    fn poll_ledger(&mut self) -> bool {
        // ^ A thread that died without an answer ends the action too, or no key could run another.
        let ended = match self.answer.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(answer)) => Some(answer),
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                Some(("The action ended without an answer".into(), true))
            }
            _ => None,
        };
        let changed = ended.is_some();
        if ended.is_some() {
            self.answer = None;
            self.acting = None;
            self.notice = ended;
        }
        if let Some(rx) = &self.pending {
            return changed
                | match rx.try_recv() {
                    Ok(read) => {
                        self.pending = None;
                        read.is_some_and(|(stamp, ledger)| self.apply(stamp, ledger))
                    }
                    Err(mpsc::TryRecvError::Empty) => false,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.pending = None;
                        false
                    }
                };
        }
        if self.last_check.elapsed() >= CHECK_INTERVAL {
            self.check();
        }
        changed
    }

    fn apply(&mut self, stamp: Stamp, ledger: Result<Value, String>) -> bool {
        match ledger {
            Ok(ledger) => {
                self.rows = rows(&ledger);
                self.ledger = Some(ledger);
                self.rail_list = rail_list(self.ledger.as_ref());
                // ^ The ledger's open and recent tasks, not the rows' own: the detail follows its task.
                if let Some(id) = self.detail.filter(|_| self.detail_task().is_none()) {
                    self.task_gone(id);
                }
                self.error = None;
                self.stamp = Some(stamp);
            }
            // ^ The last good read stays; the failure shows until a read succeeds.
            Err(error) => self.error = Some(error),
        }
        true
    }

    /// The chat shown, by its id: the lead is the project's main chat.
    fn shown_chat(&self) -> Option<&str> {
        self.chat.chat.as_deref().or_else(|| self.main_chat())
    }

    /// The open tasks the shown chat owns, in the ledger's order (`chats::owner`).
    pub fn chat_tasks(&self) -> Vec<&TaskRow> {
        let owner = self.shown_chat();
        self.rows
            .iter()
            .filter(|row| row.open && Some(row.chat.as_str()) == owner)
            .collect()
    }

    /// `t`: the chat's tasks over it, the first selected.
    pub fn open_tasks(&mut self) {
        self.tasks = Some(0);
    }

    /// One key on the chat's tasks: `j`/`k` move, `Enter` shows the task (beside the chat),
    /// `Esc` closes the list.
    pub fn tasks_key(&mut self, action: &Action) {
        let ids: Vec<u64> = self.chat_tasks().iter().map(|row| row.id).collect();
        let Some(at) = self.tasks else {
            return;
        };
        let last = ids.len().saturating_sub(1);
        match action {
            Action::NavigateDown | Action::InputChar('j') => self.tasks = Some((at + 1).min(last)),
            Action::NavigateUp | Action::InputChar('k') => self.tasks = Some(at.saturating_sub(1)),
            Action::Select => {
                self.tasks = None;
                if let Some(id) = ids.get(at) {
                    self.open_task(*id);
                }
            }
            Action::InputEscape | Action::Quit | Action::InputChar('t') => self.tasks = None,
            _ => {}
        }
    }

    /// Where `S` opens a shell: the shown task's working copy with its worker's pane while the
    /// task has the keys, else the project's main checkout.
    pub fn shell_target(&self) -> Result<(PathBuf, Option<u64>), String> {
        let Some(id) = self.detail.filter(|_| self.focus() == Region::Task) else {
            return Ok((self.main.clone(), None));
        };
        let record = u32::try_from(id)
            .map_err(anyhow::Error::from)
            .and_then(|id| store::TaskDir::open(&self.store, id))
            .and_then(|dir| dir.read_record())
            .map_err(|error| format!("t{id}: {error:#}"))?;
        if !record.working_copy.is_dir() {
            return Err(format!("t{id} has no working copy"));
        }
        Ok((record.working_copy, record.pane_id))
    }
    /// The ledger entry of the task whose detail shows.
    pub fn detail_task(&self) -> Option<&Value> {
        let id = self.detail?;
        let ledger = self.ledger.as_ref()?;
        ["open", "recent"]
            .iter()
            .filter_map(|key| ledger[key].as_array())
            .flatten()
            .find(|task| task["id"].as_u64() == Some(id))
    }

    /// The owner's actions on the task whose detail shows: the web's rule (`owner_actions`),
    /// read off the ledger row.
    pub fn detail_actions(&self) -> Vec<&'static str> {
        let Some(task) = self.detail_task() else {
            return Vec::new();
        };
        let Ok(state) = serde_json::from_value::<TaskState>(task["state"].clone()) else {
            return Vec::new();
        };
        let waiting = serde_json::from_value::<WaitOn>(task["waiting"]["on"].clone()).ok();
        view::owner_actions(state, waiting, task["status"]["kind"].as_str())
    }

    /// One key in a task's detail. False when it is not an action's key. A land or a hand
    /// asks first (`y` runs it, `n` or `Esc` drops it); `a` opens the chat with the
    /// task's number in the message line, as the web's Answer does.
    pub fn detail_key(&mut self, action: &Action) -> bool {
        let Some(id) = self.detail else {
            return false;
        };
        self.notice = None;
        if let Some(what) = self.confirm {
            if matches!(action, Action::ConfirmYes | Action::Select) {
                self.confirm = None;
                self.run(id, what);
            } else if matches!(
                action,
                Action::NextAttention | Action::InputEscape | Action::Quit
            ) {
                self.confirm = None;
            }
            return true;
        }
        let actions = self.detail_actions();
        let offered =
            |names: &[&'static str]| names.iter().copied().find(|name| actions.contains(name));
        match action {
            Action::Land => self.confirm = offered(&["land"]),
            Action::ConfirmHalt => self.confirm = offered(&["handback", "hand"]),
            Action::NextActive => {
                if actions.contains(&"answer") {
                    // ^ The answer goes to the chat's message line.
                    self.chat.mention(id);
                    self.region = Region::Chat;
                }
            }
            _ => return false,
        }
        true
    }

    /// Show task `id` beside the chat, keys on it; a number the ledger does not list says so in
    /// the chat.
    pub fn open_task(&mut self, id: u64) {
        self.detail = Some(id);
        self.scroll = 0;
        self.confirm = None;
        self.notice = None;
        self.region = Region::Task;
        // ^ Before the first read lands, `apply` checks the number.
        if self.ledger.is_some() && self.detail_task().is_none() {
            self.task_gone(id);
        }
    }

    /// Task `id`, shown, is not in the ledger: close it, and say so in the chat.
    fn task_gone(&mut self, id: u64) {
        self.detail = None;
        self.region = Region::Chat;
        self.chat.notice = Some((format!("No task #{id} in this project"), true));
    }

    /// A task shows beside the chat (its ledger row is read).
    pub fn task_beside(&self) -> bool {
        self.detail_task().is_some()
    }
    /// The region that takes the keys while the chat is open: the rail, the task (once its row
    /// is read), else the chat.
    pub fn focus(&self) -> Region {
        match self.region {
            Region::Rail => Region::Rail,
            Region::Task if self.task_beside() => Region::Task,
            _ => Region::Chat,
        }
    }

    /// The rail shows beside the chat (the pane is `RAIL_MIN` wide).
    pub fn rail_shown(&self) -> bool {
        self.width.get() >= RAIL_MIN
    }

    /// The task beside the chat is drawn: beside it from `BESIDE_MIN`, else in the chat's place
    /// while it has the keys.
    pub fn task_drawn(&self) -> bool {
        self.task_beside() && (self.width.get() >= BESIDE_MIN || self.focus() == Region::Task)
    }

    /// One key on the task beside the chat: `Esc` closes it, `tab` gives the keys on, `j`/`k`
    /// scroll, and the detail's actions run (`detail_key`). The chat takes typing (its input
    /// mode), so the detail's letters come as characters: `L`, `H`, `a`, and `y`/`n` for a
    /// question.
    pub fn task_key(&mut self, action: &Action) {
        if self.confirm.is_none() {
            match action {
                Action::InputEscape | Action::Quit => {
                    self.detail = None;
                    self.region = Region::Chat;
                    return;
                }
                // ^ The cycle of `tab`: chat, task, rail (when drawn), chat.
                Action::InputTab => {
                    self.region = if self.rail_shown() {
                        Region::Rail
                    } else {
                        Region::Chat
                    };
                    return;
                }
                Action::NavigateDown | Action::InputChar('j') => {
                    self.scroll = self.scroll.saturating_add(1);
                    return;
                }
                Action::NavigateUp | Action::InputChar('k') => {
                    self.scroll = self.scroll.saturating_sub(1);
                    return;
                }
                _ => {}
            }
        }
        let action = match action {
            Action::InputChar('L') => &Action::Land,
            Action::InputChar('H') => &Action::ConfirmHalt,
            Action::InputChar('a') => &Action::NextActive,
            Action::InputChar('y') => &Action::ConfirmYes,
            Action::InputChar('n') => &Action::NextAttention,
            action => action,
        };
        self.detail_key(action);
    }
    /// The rail's items, built at each ledger read (`rail_list`).
    pub fn rail_items(&self) -> &[RailItem] {
        &self.rail_list
    }

    /// The main chat's name, as the ledger marks it.
    fn main_chat(&self) -> Option<&str> {
        self.ledger.as_ref().and_then(main_chat)
    }

    /// A chat by its key: the main chat's name is the lead (none), as `open_chat(None)`
    /// opens it.
    fn chat_key(&self, chat: Option<&str>) -> Option<String> {
        chat.filter(|name| Some(*name) != self.main_chat())
            .map(str::to_string)
    }

    /// The rail item of the open chat.
    pub fn rail_current(&self) -> Option<usize> {
        let open = self.chat_key(self.chat.chat.as_deref());
        self.rail_list.iter().position(|item| match &item.target {
            RailTarget::Lead => open.is_none(),
            RailTarget::Chat(name) => open.as_deref() == Some(name.as_str()),
        })
    }

    /// `^g`: the keys go to the rail, its open chat selected.
    pub fn focus_rail(&mut self) {
        self.rail = self.rail_current().unwrap_or(0);
        self.region = Region::Rail;
    }

    /// One key on the rail: `j`/`k` move, `Enter` opens the item (another chat closes the task
    /// beside this one), `Esc` or `tab` gives the keys back to the chat.
    pub fn rail_key(&mut self, action: &Action) {
        let last = self.rail_list.len().saturating_sub(1);
        match action {
            Action::NavigateDown | Action::InputChar('j') => self.rail = (self.rail + 1).min(last),
            Action::NavigateUp | Action::InputChar('k') => self.rail = self.rail.saturating_sub(1),
            Action::InputEscape | Action::InputTab => self.region = Region::Chat,
            Action::Select => {
                self.rail = self.rail.min(last);
                self.region = Region::Chat;
                if self.rail_current() == Some(self.rail) {
                    return;
                }
                match self
                    .rail_list
                    .get(self.rail)
                    .map(|item| item.target.clone())
                {
                    Some(RailTarget::Lead) => self.open_chat(None),
                    Some(RailTarget::Chat(name)) => self.open_chat(Some(name)),
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Run the owner action `what` of task `id` as the CLI does, off the UI thread; its
    /// answer comes through `poll`.
    fn run(&mut self, id: u64, what: &'static str) {
        if self.acting.is_some() {
            return;
        }
        let doing = match what {
            "land" => "Landing",
            "hand" => "Taking over",
            _ => "Handing back",
        };
        let argv = view::action_argv(what, id);
        let project = self.project.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.acting = Some(format!("{doing} #{id}…"));
        self.answer = Some(rx);
        std::thread::spawn(move || {
            let answer = std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|wsx| owner::run_as_owner(&wsx, &project, argv));
            let _ = tx.send(match answer {
                Ok(done) => (
                    done["message"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("#{id} {what} done")),
                    false,
                ),
                Err(error) => (format!("#{id} not done: {error}"), true),
            });
        });
    }
}

/// The project's tasks as the ledger has them (wsx-core `task::chains`: bands, then chains, a task
/// before the tasks that wait for it): the open ones with the chat that owns each, then the recent
/// landed and closed ones, newest first. Nothing here sorts or counts again.
pub fn rows(ledger: &Value) -> Vec<TaskRow> {
    let list = |key: &str| ledger[key].as_array().cloned().unwrap_or_default();
    let row = |task: &Value, open: bool| TaskRow {
        id: task["id"].as_u64().unwrap_or_default(),
        chat: task["chat"].as_str().unwrap_or_default().to_string(),
        title: task["title"].as_str().unwrap_or_default().to_string(),
        state: task["state"].as_str().unwrap_or_default().to_string(),
        // ^ The words of wsx-core `task::status` (docs/tasks.md "Status"), with where it goes
        // (`flow.phrase`: held, after, step, children, into), as the web's row.
        status: [&task["status"]["label"], &task["flow"]["phrase"]]
            .iter()
            .filter_map(|word| word.as_str().filter(|word| !word.is_empty()))
            .collect::<Vec<_>>()
            .join(" · "),
        open,
        root: task["flow"]["place"]["root"].as_u64().unwrap_or_default(),
        depth: task["flow"]["place"]["depth"].as_u64().unwrap_or_default() as u8,
    };
    list("open")
        .iter()
        .map(|task| row(task, true))
        .chain(list("recent").iter().map(|task| row(task, false)))
        .collect()
}

/// The open tasks of `id`'s chain, in the list's order (the rows with its head's number).
pub fn chain_of(rows: &[TaskRow], id: u64) -> Vec<&TaskRow> {
    let Some(root) = rows.iter().find(|row| row.id == id && row.root != 0) else {
        return Vec::new();
    };
    rows.iter().filter(|row| row.root == root.root).collect()
}

/// The main chat's name in `ledger`'s chats.
fn main_chat(ledger: &Value) -> Option<&str> {
    ledger["chats"]
        .as_array()?
        .iter()
        .find(|chat| chat["main"].as_bool() == Some(true))?["name"]
        .as_str()
}

/// The chat rail (docs/tasks.md "TUI"): the lead (with the main chat's counts), then the project's
/// other open chats with their counts, newest message first.
fn rail_list(ledger: Option<&Value>) -> Vec<RailItem> {
    let mut items = vec![RailItem {
        title: "Lead".into(),
        counts: Default::default(),
        target: RailTarget::Lead,
    }];
    let Some(ledger) = ledger else {
        return items;
    };
    let mut chats: Vec<&Value> = ledger["chats"].as_array().into_iter().flatten().collect();
    chats.sort_by_key(|chat| std::cmp::Reverse(chat["last_unix_ms"].as_u64().unwrap_or(0)));
    for chat in chats {
        let counts = serde_json::from_value(chat["counts"].clone()).unwrap_or_default();
        if chat["main"] == true {
            items[0].counts = counts;
        } else if let Some(name) = chat["name"].as_str() {
            items.push(RailItem {
                title: chat["shown"].as_str().unwrap_or(name).to_string(),
                counts,
                target: RailTarget::Chat(name.to_string()),
            });
        }
    }
    items
}
