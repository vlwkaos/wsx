//! Chat mode (`wsx chat`): Home, the open chats of every project newest first, and the chat a row opens (`chat_view.rs`). Each project is
//! read (`needs::Home`, no git) off the UI thread and read again when a file of its task store changes.
//! ref: docs/tasks.md "TUI", docs/web-client-tasks.md "Home"
use crate::{
    action::Action,
    chat_areas::{Areas, Spot},
    chat_view::{ChatView, Region},
    keys::{self, Cmd},
    refresh::{self, Due},
    ui::{
        input::InputState,
        text_form::{dispatch_text_edit, TextForm},
    },
};
use serde_json::{json, Value};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
};
use wsx_core::config::project::load_task_config;
use wsx_core::task::{
    at_once, chats, chats_home, feed, ledger,
    needs::{self, ChatCounts},
    now_unix_ms, owner,
    store::{self, ChatDir, Stamp},
    usage,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The open chats, sidebar included.
    Home,
    /// What was last said in every place of every chat (`Said`, the web's Activity).
    Activity,
    /// Every project's routines, from the ledgers' `routines` (the web's Routines list).
    Routines,
}

/// One routine of a project's scheduler, as the ledger lists it (`ledger::routine_rows`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineRow {
    pub project: usize,
    pub name: String,
    pub enabled: bool,
    pub running: bool,
    /// The trigger in words (`routine::local::trigger_text`).
    pub trigger: String,
    /// The last run: its status, exit code and start; none for a routine that never ran.
    pub last: Option<(String, Option<i64>, u64)>,
}

/// One row of Home: an open chat that is listed (`chats_home::listed`), once, under the project it
/// runs in first (`chats::open_rows`, the web's Home row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRow {
    /// The chat's id and the index of its project in `Home::projects`.
    pub chat: String,
    pub project: usize,
    /// The shown name: the project's for its main chat, else the title or the id.
    pub shown: String,
    /// The name of the chat's agent (`chats::lead_name`).
    pub lead: String,
    /// The projects a chat that is not the project's main chat runs in, its own first.
    pub projects: Vec<String>,
    pub main: bool,
    pub counts: ChatCounts,
    pub last_unix_ms: u64,
    /// The row's second line (`line`) and whether it is an open question (`asks`).
    pub line: String,
    pub asks: bool,
    /// The thread of the chat's newest message, which Enter opens (`chats_home::row_message`).
    pub thread: Option<String>,
    /// A private chat (`chats::open_rows`): the row says so.
    pub private: bool,
    /// How many files of its copy of the project the owner has not applied (`private_copy`).
    pub unapplied: usize,
    /// The chat's lead is working now (its host's status, as the web's Home reads `busy`).
    pub busy: bool,
    /// The Home folder the owner put the chat in (`chats_home::folder`).
    pub folder: Option<String>,
}

/// One row of Activity: what was last said in one place of a chat (wsx-core `feed`).
#[derive(Debug, Clone)]
pub struct Said {
    /// The index of the chat's project in `Home::projects`.
    pub project: usize,
    /// The chat's id; none for the project's main chat.
    pub chat: Option<String>,
    /// The chat's shown name.
    pub shown: String,
    /// The projects a chat that is not its project's main chat runs in, as Chats shows them;
    /// empty for a main chat, whose name is its project's.
    pub projects: String,
    pub event: feed::Event,
}

/// The most rows Activity holds, as the web's.
const SAID: usize = 50;

/// The form of a chat's row: `R` renames the chat and its agent, `g` puts it in a folder.
pub struct LineForm {
    pub chat: String,
    pub folder: bool,
    /// The folder, or the chat's name and its agent's; a main chat has its agent's alone.
    pub fields: Vec<InputState>,
    /// The field that takes the keys.
    pub at: usize,
    /// The fields' values as the form opened: a name left as it reads is not saved.
    opened: Vec<String>,
}

impl LineForm {
    fn new(chat: String, folder: bool, fields: Vec<(&str, String)>) -> Self {
        let opened = fields.iter().map(|(_, value)| value.clone()).collect();
        let fields = fields
            .into_iter()
            .map(|(prompt, value)| InputState::with_value(prompt, value))
            .collect();
        Self {
            chat,
            folder,
            fields,
            at: 0,
            opened,
        }
    }

    fn save(&self) -> anyhow::Result<()> {
        if self.folder {
            let value = self.fields[0].value().trim();
            return chats_home::set_folder(&self.chat, (!value.is_empty()).then_some(value));
        }
        let changed = |at: usize| {
            let value = self.fields[at].value().trim();
            (value != self.opened[at]).then_some(value)
        };
        chats::rename(&self.chat, changed(0), changed(1)).map(drop)
    }
}

impl TextForm for LineForm {
    fn accepts_text(&self) -> bool {
        true
    }
    fn insert(&mut self, c: char) {
        self.fields[self.at].insert_char(c);
    }
    fn backspace(&mut self) {
        self.fields[self.at].backspace();
    }
    fn cursor_left(&mut self) {
        self.fields[self.at].cursor_left();
    }
    fn cursor_right(&mut self) {
        self.fields[self.at].cursor_right();
    }
    fn edit(&mut self, edit: crate::action::Edit) {
        self.fields[self.at].edit(edit);
    }
    fn focus_next(&mut self) {
        self.at = (self.at + 1) % self.fields.len();
    }
    fn focus_prev(&mut self) {
        self.at = (self.at + self.fields.len() - 1) % self.fields.len();
    }
}

/// What a project's last read gave: its `chats`, `for_you` and `routines`, as JSON rows.
#[derive(Default)]
struct Read {
    stamp: Option<Stamp>,
    ledger: Option<Value>,
}

/// A thread's answer: for each project the new stamp and rows, none when it did not change.
type Reads = Vec<Option<(Stamp, Result<Value, String>)>>;

/// The spend screen (`u`): every project's spend and Claude's limits, by day.
pub struct UsageView {
    pub spend: Option<Value>,
    /// The day rows show tokens, not cost (`u` again).
    pub tokens: bool,
    /// The agent the spend counts (`a`): an adapter or `adapter/model`; none for all.
    pub agent: Option<String>,
    pending: Option<mpsc::Receiver<Value>>,
}

pub struct Home {
    pub projects: Vec<(String, PathBuf)>,
    reads: Vec<Read>,
    pending: Option<mpsc::Receiver<Reads>>,
    asking: Option<mpsc::Receiver<HashSet<(usize, String)>>>,
    /// Read the stores in the next pass, not at the next `Read::Chats`.
    read_now: bool,
    pub screen: Screen,
    pub chats: Vec<ChatRow>,
    pub routines: Vec<RoutineRow>,
    /// What a routine action (`r` run now, `e` on or off) is doing, read off the UI thread.
    acting: Option<mpsc::Receiver<(String, bool)>>,
    pub selected: usize,
    /// Activity's rows, the newest first, and the read of them while one runs: they are read
    /// only while Activity shows.
    pub said: Vec<Said>,
    reading_said: Option<mpsc::Receiver<Result<Vec<Said>, String>>>,
    /// The chats whose lead is working, by project index and chat: the last check's answer.
    busy: HashSet<(usize, String)>,
    pub error: Option<String>,
    /// Whether every project was read once: before that Home says it loads.
    pub loaded: bool,
    /// The chat a row opened, over the screen it came from.
    pub view: Option<Box<ChatView>>,
    /// The chat New chat made and its project, until a read lists its row and selects it, or
    /// the owner selects a row or opens a chat: till then the chat shown stays (`sync_preview`).
    made: Option<(String, usize)>,
    /// The chat list was drawn as a sidebar in the last frame (`ui::home::render`): the chat of
    /// the selected row shows beside it (`sync_preview`).
    pub wide: Cell<bool>,
    /// What each region drew in the last frame, for the mouse (`chat_areas`).
    pub areas: Areas,
    /// Unsent message lines of the chats left, by project and chat (none: the lead).
    drafts: HashMap<String, HashMap<Option<String>, String>>,
    /// The New chat form (`n`) and the project it makes the chat in.
    pub new_chat: Option<(usize, crate::task_new_chat::NewChat)>,
    pub line: Option<LineForm>,
    /// The folders shown as their heading only.
    pub folded: HashSet<String>,
    /// A chat's close (`d`), waiting for `y`: the chat's index in `chats`.
    pub close_chat: Option<usize>,
    pub notice: Option<(String, bool)>,
    pub help: Option<crate::ui::help::HelpView>,
    pub usage: Option<UsageView>,
}

impl Home {
    pub fn new(projects: Vec<(String, PathBuf)>) -> Self {
        let mut home = Self {
            reads: projects.iter().map(|_| Read::default()).collect(),
            projects,
            pending: None,
            asking: None,
            read_now: false,
            screen: Screen::Home,
            chats: Vec::new(),
            routines: Vec::new(),
            acting: None,
            selected: 0,
            said: Vec::new(),
            reading_said: None,
            busy: HashSet::new(),
            error: None,
            loaded: false,
            view: None,
            made: None,
            wide: Cell::new(false),
            areas: Areas::default(),
            drafts: HashMap::new(),
            new_chat: None,
            line: None,
            folded: HashSet::new(),
            close_chat: None,
            notice: None,
            help: None,
            usage: None,
        };
        home.check();
        home
    }

    fn store(&self, project: usize) -> String {
        let (name, path) = &self.projects[project];
        store::project_id(name, path)
    }

    /// Start a check when none runs; the thread reads a project only when its stamp changed.
    fn check(&mut self) {
        let (tx, rx) = mpsc::sync_channel(1);
        let todo: Vec<_> = self
            .projects
            .iter()
            .zip(&self.reads)
            .map(|((name, path), read)| (name.clone(), path.clone(), read.stamp.clone()))
            .collect();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(read_homes(todo));
        });
        self.ask_busy();
    }

    /// Read Activity's rows off the UI thread, when it shows.
    fn read_said(&mut self) {
        if self.screen != Screen::Activity {
            return;
        }
        let chats: Vec<_> = self
            .chats
            .iter()
            .map(|row| {
                let (name, path) = self.projects[row.project].clone();
                let chat = (!row.main).then(|| row.chat.clone());
                let projects = if row.main {
                    String::new()
                } else {
                    row.projects.join(", ")
                };
                (row.project, name, path, chat, row.shown.clone(), projects)
            })
            .collect();
        let (tx, rx) = mpsc::sync_channel(1);
        self.reading_said = Some(rx);
        std::thread::spawn(move || {
            let read = || -> anyhow::Result<Vec<Said>> {
                let mut said = Vec::new();
                for (project, name, path, chat, shown, projects) in chats {
                    let store = store::project_id(&name, &path);
                    let dir = ChatDir::existing_in(&store, chat.as_deref())?;
                    let settings = load_task_config(&path).unwrap_or_default();
                    let events = feed::read(dir.as_ref(), (&name, &store), &settings)?;
                    said.extend(events.into_iter().map(|event| Said {
                        project,
                        chat: chat.clone(),
                        shown: shown.clone(),
                        projects: projects.clone(),
                        event,
                    }));
                }
                said.sort_by_key(|said| std::cmp::Reverse(said.event.unix_ms));
                said.truncate(SAID);
                Ok(said)
            };
            let _ = tx.send(read().map_err(|error| format!("{error:#}")));
        });
    }

    /// Whether Activity's rows are being read for the first time.
    pub fn reads_said(&self) -> bool {
        self.said.is_empty() && self.reading_said.is_some()
    }

    /// Ask each listed chat's host whether its lead works, all at once and apart from the
    /// ledger reads: a host that does not answer holds back neither them nor the other hosts.
    fn ask_busy(&mut self) {
        if self.asking.is_some() || self.chats.is_empty() {
            return;
        }
        let rows: Vec<(usize, String, bool, String)> = self
            .chats
            .iter()
            .map(|row| {
                let store = self.store(row.project);
                (row.project, row.chat.clone(), row.main, store)
            })
            .collect();
        let (tx, rx) = mpsc::sync_channel(1);
        self.asking = Some(rx);
        // ^ Not `task::at_once`: an ask that panics is dropped here, not carried to this thread.
        std::thread::spawn(move || {
            let busy: HashSet<(usize, String)> = std::thread::scope(|scope| {
                let asks: Vec<_> = rows
                    .iter()
                    .map(|(project, chat, main, store)| {
                        scope.spawn(move || {
                            crate::task_chat::ChatScreen::host_status(
                                store,
                                (!main).then_some(chat.as_str()),
                            )
                            .flatten()
                            .is_some_and(|status| status.busy)
                            .then(|| (*project, chat.clone()))
                        })
                    })
                    .collect();
                asks.into_iter()
                    .filter_map(|ask| ask.join().ok().flatten())
                    .collect()
            });
            let _ = tx.send(busy);
        });
    }

    /// Take finished reads and start the next check when due. True when something changed.
    pub fn poll(&mut self, due: Due) -> bool {
        // ^ The list reads on while a chat shows: the sidebar is the list.
        let mut changed = self.view.as_mut().is_some_and(|view| view.poll(due));
        changed |= self.sync_preview();
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(reads) => {
                    self.pending = None;
                    changed |= self.apply(reads);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        } else if std::mem::take(&mut self.read_now) || due.has(refresh::Read::Chats) {
            self.check();
        }
        if let Some(read) = self.reading_said.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.reading_said = None;
            // ^ The same place stays selected while newer words move it.
            let kept = self.selected_target();
            match read {
                Ok(said) => self.said = said,
                Err(error) => self.error = Some(error),
            }
            if self.screen == Screen::Activity {
                let at = (0..self.len()).find(|at| self.target(*at) == kept);
                self.selected = at.unwrap_or(0);
            }
            changed = true;
        }
        if let Some(rx) = &self.asking {
            match rx.try_recv() {
                Ok(busy) => {
                    self.asking = None;
                    changed |= self.set_busy(busy);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.asking = None,
            }
        }
        if let Some(rx) = &self.acting {
            if let Ok(words) = rx.try_recv() {
                self.acting = None;
                self.notice = Some(words);
                // ^ What the action changed shows at the next read.
                self.reads.iter_mut().for_each(|read| read.stamp = None);
                changed = true;
            }
        }
        changed | self.poll_usage(due)
    }

    /// A row or a chat on the screen shows a working lead: its mark turns (`Read::Animation`).
    pub fn shows_working(&self) -> bool {
        let chat = self.view.as_ref().is_some_and(|view| view.chat.busy);
        // ^ A chat covers the list, unless the list is the sidebar beside it.
        let listed = self.view.is_none() || self.wide.get();
        chat || (listed
            && match self.screen {
                Screen::Home => self.chats.iter().any(|row| row.busy),
                Screen::Activity | Screen::Routines => false,
            })
    }

    /// The chats whose lead works now; the rows mark them. True when that changed.
    pub fn set_busy(&mut self, busy: HashSet<(usize, String)>) -> bool {
        let changed = busy != self.busy;
        self.busy = busy;
        self.mark_busy();
        changed
    }

    fn mark_busy(&mut self) {
        for row in &mut self.chats {
            row.busy = self.busy.contains(&(row.project, row.chat.clone()));
        }
    }

    fn apply(&mut self, reads: Reads) -> bool {
        let mut changed = !self.loaded;
        self.error = None;
        for (read, new) in self.reads.iter_mut().zip(reads) {
            match new {
                Some((stamp, Ok(ledger))) => {
                    (read.stamp, read.ledger) = (Some(stamp), Some(ledger));
                    changed = true;
                }
                // ^ The last good read stays; the failure shows until a read succeeds.
                Some((_, Err(error))) => {
                    self.error = Some(error);
                    changed = true;
                }
                None => {}
            }
        }
        self.loaded = true;
        if changed {
            self.rebuild();
        }
        changed
    }

    /// The rows and items of the last reads. The selection follows its chat, not its position.
    fn rebuild(&mut self) {
        let before = self.selected_target();
        let ledgers: Vec<Option<&Value>> =
            self.reads.iter().map(|read| read.ledger.as_ref()).collect();
        self.chats = build(&self.projects, &ledgers);
        self.routines = routines_of(&ledgers);
        self.mark_busy();
        self.selected = before
            .and_then(|before| {
                (0..self.len()).find(|at| self.target(*at).as_ref() == Some(&before))
            })
            .unwrap_or(self.selected)
            .min(self.len().saturating_sub(1));
        if let Some(at) = self.made.as_ref().and_then(|(chat, project)| {
            let made = |row: &ChatRow| row.chat == *chat && row.project == *project;
            self.chats.iter().position(made)
        }) {
            self.point(at);
        }
        if self.tucked(self.selected) {
            self.selected = self.head(self.selected);
        }
        self.share_chats();
        self.read_said();
    }

    fn selected_target(&self) -> Option<(String, usize)> {
        self.target(self.selected)
    }

    /// What names the row at `at` while rows come and go.
    fn target(&self, at: usize) -> Option<(String, usize)> {
        match self.screen {
            Screen::Home => self
                .chats
                .get(at)
                .map(|row| (row.chat.clone(), row.project)),
            Screen::Activity => self.said.get(at).map(|said| {
                let chat = said.chat.as_deref().unwrap_or_default();
                let thread = said.event.thread.as_deref().unwrap_or_default();
                (format!("{chat}/{thread}"), said.project)
            }),
            Screen::Routines => self
                .routines
                .get(at)
                .map(|row| (row.name.clone(), row.project)),
        }
    }

    /// How many rows the screen lists.
    pub fn len(&self) -> usize {
        match self.screen {
            Screen::Home => self.chats.len(),
            Screen::Activity => self.said.len(),
            Screen::Routines => self.routines.len(),
        }
    }

    /// `Tab`: Home, Activity, Routines, Home again.
    pub fn switch(&mut self) {
        self.screen = match self.screen {
            Screen::Home => Screen::Activity,
            Screen::Activity => Screen::Routines,
            Screen::Routines => Screen::Home,
        };
        self.rebuild();
        self.point(0);
    }

    /// The row at `at` is the selected one.
    fn point(&mut self, at: usize) {
        (self.selected, self.made) = (at, None);
    }

    pub fn select(&mut self, delta: isize) {
        let last = self.len().saturating_sub(1);
        let mut at = self.selected.saturating_add_signed(delta).min(last);
        // ^ A folded folder is one row, its first chat's: the others are stepped over.
        while self.tucked(at) {
            let next = at.saturating_add_signed(delta.signum()).min(last);
            if next == at {
                at = self.head(at);
            } else {
                at = next;
            }
        }
        self.point(at);
    }

    /// The first row of the folder of chat row `at`; the rows of a folder are together.
    fn head(&self, at: usize) -> usize {
        let folder = &self.chats[at].folder;
        self.chats
            .iter()
            .position(|row| row.folder == *folder)
            .unwrap_or(at)
    }

    /// Whether chat row `at` of Home is out of sight in a folded folder.
    pub fn tucked(&self, at: usize) -> bool {
        self.screen == Screen::Home && self.is_folded(at) && self.head(at) != at
    }

    /// Whether chat row `at` stands for its folded folder.
    pub fn stands(&self, at: usize) -> bool {
        self.screen == Screen::Home && self.is_folded(at) && self.head(at) == at
    }

    fn is_folded(&self, at: usize) -> bool {
        let folder = self.chats.get(at).and_then(|row| row.folder.as_ref());
        folder.is_some_and(|folder| self.folded.contains(folder))
    }

    /// Fold or open the selected row's folder; with neither, the other of the two.
    fn fold(&mut self, fold: Option<bool>) {
        let Some(name) = self.selected_chat_row().and_then(|row| row.folder.clone()) else {
            return;
        };
        if fold.unwrap_or(!self.folded.contains(&name)) {
            self.folded.insert(name);
            self.selected = self.head(self.selected);
        } else {
            self.folded.remove(&name);
        }
    }

    fn open_line(&mut self, folder: bool) {
        let Some(row) = self.selected_chat() else {
            return;
        };
        let fields = match folder {
            true => vec![("folder: ", row.folder.clone().unwrap_or_default())],
            false => {
                vec![("name: ", row.shown.clone()), ("lead: ", row.lead.clone())]
            }
        };
        self.line = Some(LineForm::new(row.chat.clone(), folder, fields));
    }

    /// A key of the row's form: `Enter` saves as `wsx chat rename` and the web's folder sheet
    /// do (an empty field clears), a refusal keeps the form and says why.
    fn line_key(&mut self, action: &Action) {
        let Some(mut form) = self.line.take() else {
            return;
        };
        match action {
            Action::InputEscape => return,
            Action::Select => match form.save() {
                Ok(()) => {
                    self.notice = None;
                    self.read_now = true;
                    self.reads.iter_mut().for_each(|read| read.stamp = None);
                    return;
                }
                Err(error) => self.notice = Some((format!("{error:#}"), true)),
            },
            _ => {
                dispatch_text_edit(&mut form, action);
            }
        }
        self.line = Some(form);
    }

    /// One key on Home. True when the key leaves the screen for good (`q`, or `Esc` on
    /// Home): `wsx chat` ends.
    pub fn key(&mut self, action: &Action) -> bool {
        if let Some(usage) = &mut self.usage {
            if !usage.key(action, &self.projects) {
                self.usage = None;
            }
            return false;
        }
        if let Some(project) = self.new_chat.as_ref().map(|(project, _)| *project) {
            let store = self.store(project);
            let Some((_, form)) = &mut self.new_chat else {
                return false;
            };
            match form.key(action, &store) {
                crate::task_new_chat::Outcome::Open => {}
                crate::task_new_chat::Outcome::Cancel => self.new_chat = None,
                crate::task_new_chat::Outcome::Done(chat) => {
                    self.new_chat = None;
                    self.show_made(project, chat);
                }
            }
            return false;
        }
        if self.line.is_some() {
            self.line_key(action);
            return false;
        }
        if let Some(help) = &mut self.help {
            if !help.key(action) {
                self.help = None;
            }
            return false;
        }
        if self.close_chat.is_some() {
            self.close_chat_key(action);
            return false;
        }
        self.notice = None;
        match keys::lookup(keys::Screen::Home, &self.keys_ctx(), action) {
            Some(Cmd::Next) => self.select(1),
            Some(Cmd::Prev) => self.select(-1),
            Some(Cmd::Switch) => self.switch(),
            Some(Cmd::Open) => self.open_selected(),
            Some(Cmd::Help) => self.help = Some(Default::default()),
            Some(Cmd::Usage) => self.usage = Some(UsageView::new(&self.projects)),
            Some(Cmd::NewChat) => self.open_new_chat(),
            Some(Cmd::Dismiss) => self.dismiss_chat(),
            Some(Cmd::Fold) => match action {
                Action::NavigateLeft | Action::InputChar('h') => self.fold(Some(true)),
                _ => self.fold(None),
            },
            Some(Cmd::Edit) => self.open_line(false),
            Some(Cmd::Group) => self.open_line(true),
            Some(Cmd::Close) => {
                self.close_chat = self.selected_chat().map(|_| self.selected);
            }
            Some(Cmd::Back) => {
                self.screen = Screen::Home;
                self.rebuild();
                self.selected = 0;
            }
            Some(Cmd::Run) => self.routine_action(false),
            Some(Cmd::Toggle) => self.routine_action(true),
            Some(Cmd::Quit) => return true,
            _ => {}
        }
        false
    }

    /// Which rows of Home's table apply: the screen shown.
    pub fn keys_ctx(&self) -> keys::Ctx {
        keys::Ctx {
            page: match self.screen {
                Screen::Home => keys::Page::Home,
                Screen::Activity => keys::Page::Activity,
                Screen::Routines => keys::Page::Routines,
            },
            ..keys::Ctx::default()
        }
    }

    /// A popup or form of Home's own is open: it takes every key first.
    pub fn overlay(&self) -> bool {
        self.new_chat.is_some()
            || self.line.is_some()
            || self.close_chat.is_some()
            || self.help.is_some()
            || self.usage.is_some()
    }

    /// At a wide terminal the chat of the selected row shows beside the list, and follows it as
    /// it moves; the keys stay where they were (the sidebar's, when nothing was open). True when
    /// the chat shown changed.
    pub fn sync_preview(&mut self) -> bool {
        if !self.wide.get() || self.screen != Screen::Home || self.made.is_some() {
            return false;
        }
        let Some(row) = self
            .chats
            .get(self.selected)
            .filter(|_| !self.stands(self.selected))
        else {
            return false;
        };
        let (index, chat) = (row.project, (!row.main).then(|| row.chat.clone()));
        let shows = self
            .view
            .as_ref()
            .is_some_and(|view| view.shows(&self.projects[index].0, chat.as_deref()));
        if shows {
            return false;
        }
        let (region, sidebar) = self.view.as_ref().map_or((Region::Rail, true), |view| {
            (view.region, view.sidebar.get())
        });
        self.open(index, chat);
        // ^ The next frame draws the sidebar again; a key before it finds the same layout.
        if let Some(view) = &mut self.view {
            view.region = region;
            view.sidebar.set(sidebar);
        }
        true
    }

    /// A click or a wheel step, to the region drawn under the pointer (`Areas::at`): the wheel
    /// scrolls it, a click selects the row there, gives the keys to the region and, on a link,
    /// opens it as Enter does; on a row of Home it opens that chat. A popup or form of Home's own
    /// takes the wheel only. The app then enters a session link or shows a task link's task.
    pub fn mouse(&mut self, action: &Action) {
        // ^ The button held and let go: the selection in the messages follows, on its own frame.
        if let Action::MouseDrag { col, row } | Action::MouseUp { col, row } = *action {
            let Some(view) = &mut self.view else {
                return;
            };
            let at = self.areas.message_cell(col, row);
            match (action, at) {
                (Action::MouseUp { .. }, at) => view.chat.release(at),
                (_, Some((line, col))) => view.chat.drag(line, col),
                _ => {}
            }
            return;
        }
        let (col, row, wheel) = match *action {
            Action::MouseClick { col, row } => (col, row, None),
            Action::MouseScroll { col, row, delta } => (col, row, Some(delta)),
            _ => return,
        };
        let step = |delta: i8| match delta < 0 {
            true => Action::NavigateUp,
            false => Action::NavigateDown,
        };
        if self.overlay() {
            if let Some(delta) = wheel {
                self.key(&step(delta));
            }
            return;
        }
        let spot = self.areas.at(col, row);
        let Some(view) = &mut self.view else {
            // ^ Home alone: the list.
            match (spot, wheel) {
                (Some(Spot::List(_)), Some(delta)) => self.select(isize::from(delta)),
                (Some(Spot::List(Some(at))), None) => {
                    self.point(at);
                    self.open_selected();
                }
                (Some(Spot::Heading(at)), None) => {
                    self.point(at);
                    self.fold(None);
                }
                (Some(Spot::Heading(_)), Some(delta)) => self.select(isize::from(delta)),
                _ => {}
            }
            return;
        };
        if let Some(help) = &mut view.help {
            if let Some(delta) = wheel {
                help.key(&step(delta));
            }
            return;
        }
        match (spot, wheel) {
            (Some(Spot::List(_) | Spot::Heading(_)), Some(delta)) => {
                self.select(isize::from(delta));
                self.sync_preview();
            }
            (Some(Spot::Heading(at)), None) => {
                self.point(at);
                self.fold(None);
                self.sync_preview();
            }
            (Some(Spot::List(Some(at))), None) => {
                self.point(at);
                // ^ The sidebar's row: its chat shows beside it, and a click is an Enter on it.
                if self.stands(at) {
                    self.fold(Some(false));
                }
                self.sync_preview();
                if let Some(view) = &mut self.view {
                    view.region = Region::Chat;
                }
            }
            (Some(Spot::Messages { .. } | Spot::Chat | Spot::Newest), Some(delta)) => {
                view.chat.wheel(delta)
            }
            (Some(Spot::Offer(_)), Some(delta)) => {
                view.chat.key(&step(delta));
            }
            (Some(Spot::Offer(at)), None) => {
                view.region = Region::Chat;
                view.chat.pick(at);
            }
            (Some(Spot::Task), Some(delta)) => {
                view.scroll = view.scroll.saturating_add_signed(i16::from(delta));
            }
            (Some(Spot::Messages { line, col }), None) => {
                view.region = Region::Chat;
                let rows = usize::from(self.areas.messages.get().height);
                view.chat.press(self.areas.first.get(), rows, line, col);
            }
            (Some(Spot::Newest), None) => view.chat.go_newest(),
            (Some(Spot::Chat), None) => {
                view.region = Region::Chat;
                view.chat.give_keys();
            }
            (Some(Spot::Task), None) if view.task_beside() => view.region = Region::Task,
            _ => {}
        }
    }

    /// One key while the sidebar has the keys: the list's own, the chat beside it following the
    /// selection. `Enter` or `l` gives the keys to the chat, `Tab` shows the chats that wait for you. True when `wsx chat`
    /// ends (`Esc`).
    pub fn rail_key(&mut self, action: &Action) -> bool {
        match action {
            Action::Select | Action::NavigateRight | Action::InputChar('l')
                if self.screen == Screen::Home
                    && self.view.is_some()
                    && !self.stands(self.selected) =>
            {
                if let Some(view) = &mut self.view {
                    view.region = Region::Chat;
                }
                false
            }
            // ^ Esc from the sidebar goes to Home's own screen: the list, no chat beside it.
            Action::InputEscape if self.screen == Screen::Home && self.view.is_some() => {
                self.close_view();
                false
            }
            Action::InputTab | Action::InputBackTab => {
                self.switch();
                // ^ Home keeps the sidebar; Activity and Routines fill the screen.
                match self.screen {
                    Screen::Home => {
                        self.sync_preview();
                    }
                    Screen::Activity | Screen::Routines => self.close_view(),
                }
                false
            }
            _ => {
                let quit = self.key(action);
                self.sync_preview();
                quit
            }
        }
    }

    /// `r` runs the selected routine now, Space (`toggle`) turns it on or off: through wsxd's
    /// scheduler as the web's Routines list does, off the UI thread; the words of the answer
    /// come back through `poll`.
    fn routine_action(&mut self, toggle: bool) {
        let Some(row) = self.routines.get(self.selected).cloned() else {
            return;
        };
        let Some((_, path)) = self.projects.get(row.project).cloned() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        self.acting = Some(rx);
        std::thread::spawn(move || {
            use wsx_core::routine;
            let client = wsx_core::runtime::Client::local();
            let answer = match toggle {
                true => routine::set_enabled(&client, &path, &row.name, None, !row.enabled),
                false => routine::request(
                    &client,
                    &path,
                    routine::Action::Run {
                        name: row.name.clone(),
                    },
                ),
            };
            let words = match (&answer, toggle) {
                (Ok(_), true) => (
                    format!(
                        "{} turned {}",
                        row.name,
                        if row.enabled { "off" } else { "on" }
                    ),
                    false,
                ),
                (Ok(_), false) => (format!("{} started", row.name), false),
                (Err(error), _) => (format!("{}: {}", row.name, error.message), true),
            };
            let _ = tx.send(words);
        });
    }

    /// The chat of the selected row; none while the row stands for a folded folder, so no key
    /// acts on a chat out of sight.
    fn selected_chat(&self) -> Option<&ChatRow> {
        self.selected_chat_row()
            .filter(|_| !self.stands(self.selected))
    }

    fn selected_chat_row(&self) -> Option<&ChatRow> {
        (self.screen == Screen::Home)
            .then(|| self.chats.get(self.selected))
            .flatten()
    }

    /// `Enter`: the chat of the row.
    fn open_selected(&mut self) {
        match self.screen {
            Screen::Home if self.stands(self.selected) => self.fold(Some(false)),
            Screen::Home => {
                if let Some(row) = self.chats.get(self.selected) {
                    let chat = (!row.main).then(|| row.chat.clone());
                    let thread = row.thread.clone();
                    self.open(row.project, chat);
                    // ^ As the web's row: the thread the chat's newest message is in.
                    if let (Some(view), Some(thread)) = (&mut self.view, thread) {
                        view.chat.show_thread(thread);
                    }
                }
            }
            Screen::Activity => {
                let Some(said) = self.said.get(self.selected).cloned() else {
                    return;
                };
                self.open(said.project, said.chat);
                if let (Some(view), Some(thread)) = (&mut self.view, said.event.thread) {
                    view.chat.show_thread(thread);
                }
            }
            Screen::Routines => {}
        }
    }

    /// Nothing the owner is in the middle of: no form, popup or unsent line, here or in the chat
    /// shown. A new process (`follow_is_safe_now`) would lose any of them.
    pub fn is_idle(&self) -> bool {
        self.new_chat.is_none()
            && self.line.is_none()
            && self.close_chat.is_none()
            && self.help.is_none()
            && self.usage.is_none()
            && self
                .drafts
                .values()
                .flat_map(|chats| chats.values())
                .all(String::is_empty)
            && self.view.as_ref().is_none_or(|view| view.is_idle())
    }

    /// Show `chat` (none: the lead) of project `project` over the screen.
    pub fn open(&mut self, project: usize, chat: Option<String>) {
        // ^ A chat already shown goes with its unsent line kept. The list is not read again for
        // it: only Esc and a close ask for that.
        self.drop_view();
        self.made = None;
        let (name, path) = self.projects[project].clone();
        let drafts = self.drafts.remove(&name).unwrap_or_default();
        let view = ChatView::new(name, path, chat, drafts);
        self.view = Some(Box::new(view));
        self.share_chats();
    }

    /// The chat New chat just made: shown at once, selected when a read lists it.
    fn show_made(&mut self, project: usize, chat: String) {
        self.open(project, Some(chat.clone()));
        self.made = Some((chat, project));
    }

    /// The open chat's `@` list: every other listed chat.
    fn share_chats(&mut self) {
        let Some(view) = &mut self.view else {
            return;
        };
        view.chat.place_leads(
            self.chats
                .iter()
                .map(|row| (row.chat.clone(), self.projects[row.project].0.clone()))
                .collect(),
        );
        view.chat.mentions.chats = self
            .chats
            .iter()
            .map(|row| (row, &self.projects[row.project].0))
            .filter(|(row, project)| !view.shows(project, (!row.main).then_some(row.chat.as_str())))
            .map(|(row, project)| {
                let (chat, shown) = (row.chat.clone(), row.shown.clone());
                (chat, shown, row.lead.clone(), project.clone())
            })
            .collect();
    }

    /// `Esc` in the chat: back to the screen, keeping the unsent line.
    pub fn close_view(&mut self) {
        if self.drop_view() {
            // ^ What the chat changed shows at once.
            self.read_now = true;
            self.read_said();
        }
    }

    /// The open chat goes, its unsent lines kept; true when there was one.
    fn drop_view(&mut self) -> bool {
        let Some(view) = self.view.take() else {
            return false;
        };
        let (name, drafts) = view.into_drafts();
        self.drafts.insert(name, drafts);
        true
    }

    /// `n`: the New chat form in the selected row's project (the first without a row), whose
    /// `default` agent is that project's lead's.
    fn open_new_chat(&mut self) {
        let project = self.chats.get(self.selected).map_or(0, |row| row.project);
        let Some((_, path)) = self.projects.get(project) else {
            return;
        };
        let default = load_task_config(path).ok().and_then(|config| {
            wsx_core::task::view::agent_label(&serde_json::json!(
                wsx_core::task::view::default_agent(&config)
            ))
        });
        self.new_chat = Some((project, crate::task_new_chat::NewChat::new(default)));
    }

    /// `x` on a row: it leaves Home (`chats_home::dismiss`); the chat, its project and its tasks go
    /// on, and a new message brings the row back. The web's Dismiss.
    fn dismiss_chat(&mut self) {
        let Some(name) = self.selected_chat().map(|row| row.chat.clone()) else {
            return;
        };
        self.notice = Some(match chats_home::dismiss(&name, now_unix_ms()) {
            Ok(()) => (format!("Dismissed {name}"), false),
            Err(error) => (format!("{error:#}"), true),
        });
        self.read_now = true;
        self.reads.iter_mut().for_each(|read| read.stamp = None);
    }

    /// A key while a close waits: `y` or `Enter` closes the chat through `chats::close` (as
    /// `wsx chat close`), anything else drops it. With changes not applied, only `A` (apply, then
    /// close) and `D` (drop, then close) do.
    fn close_chat_key(&mut self, action: &Action) {
        let Some(row) = self.close_chat.take().and_then(|at| self.chats.get(at)) else {
            return;
        };
        let screen = match row.unapplied {
            0 => keys::Screen::Confirm,
            _ => keys::Screen::Unapplied,
        };
        let flag = match keys::lookup(screen, &keys::Ctx::default(), action) {
            Some(Cmd::Yes) => None,
            Some(Cmd::Apply) => Some("--apply"),
            Some(Cmd::Drop) => Some("--drop"),
            _ => return,
        };
        // ^ The CLI's own path: it hands the chat back to the main chat (`owner::close_chat`).
        let (name, project) = (row.chat.clone(), self.projects[row.project].0.clone());
        let argv = ["chat", "close", &name].into_iter().chain(flag);
        let argv = argv.map(String::from).collect();
        let closed = std::env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|wsx| owner::run_as_owner(&wsx, &project, argv));
        self.notice = Some(match closed {
            Ok(said) => (
                said["message"]
                    .as_str()
                    .map_or_else(|| format!("Closed {name}"), str::to_string),
                false,
            ),
            Err(said) => (said, true),
        });
        self.reads.iter_mut().for_each(|read| read.stamp = None);
    }

    /// The chat a close waits on and its files not applied.
    pub fn closing(&self) -> Option<(&str, usize)> {
        self.close_chat
            .and_then(|at| self.chats.get(at))
            .map(|row| (row.chat.as_str(), row.unapplied))
    }

    fn poll_usage(&mut self, due: Due) -> bool {
        let Some(view) = &mut self.usage else {
            return false;
        };
        view.poll(&self.projects, due)
    }
}

impl UsageView {
    fn new(projects: &[(String, PathBuf)]) -> Self {
        let mut view = Self {
            spend: None,
            tokens: false,
            agent: None,
            pending: None,
        };
        view.read(projects);
        view
    }

    /// Sum every project's spend off the UI thread, for the agent chosen.
    fn read(&mut self, projects: &[(String, PathBuf)]) {
        let stores: Vec<(String, String)> = projects
            .iter()
            .map(|(name, path)| (name.clone(), store::project_id(name, path)))
            .collect();
        let filter = usage::Filter {
            agent: self.agent.clone(),
            ..usage::Filter::default()
        };
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(serde_json::json!(usage::all(
                &stores,
                now_unix_ms(),
                &filter
            )));
        });
    }

    fn poll(&mut self, projects: &[(String, PathBuf)], due: Due) -> bool {
        match self.pending.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(spend)) => {
                self.pending = None;
                self.spend = Some(spend);
                return true;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.pending = None,
            Some(Err(mpsc::TryRecvError::Empty)) => return false,
            None => {}
        }
        if self.pending.is_none() && due.has(refresh::Read::Usage) {
            self.read(projects);
        }
        false
    }

    /// One key: `u` flips the day rows between cost and tokens, `a` counts the next agent (after
    /// the last, all of them again), `Esc` or `q` closes. False when it closes.
    fn key(&mut self, action: &Action, projects: &[(String, PathBuf)]) -> bool {
        match keys::lookup(keys::Screen::Usage, &keys::Ctx::default(), action) {
            Some(Cmd::Back) => return false,
            Some(Cmd::Flip) => self.tokens = !self.tokens,
            Some(Cmd::Agent) => {
                let agents: Vec<String> = self
                    .spend
                    .as_ref()
                    .and_then(|spend| spend["agents"].as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|agent| agent.as_str().map(str::to_string))
                    .collect();
                let next = match &self.agent {
                    None => 0,
                    Some(agent) => agents
                        .iter()
                        .position(|each| each == agent)
                        .map_or(0, |at| at + 1),
                };
                self.agent = agents.get(next).cloned();
                self.read(projects);
            }
            _ => {}
        }
        true
    }
}

/// Each project whose stamp changed, read at once as `needs::Home` (the chats and what waits for
/// the owner, no git) with its routines, in the shape `build` and `routines_of` read.
fn read_homes(todo: Vec<(String, PathBuf, Option<Stamp>)>) -> Reads {
    let stamps: Vec<_> = todo
        .iter()
        .map(|(name, path, last)| {
            let now = store::stamp(&store::project_id(name, path));
            (last.as_ref() != Some(&now)).then_some(now)
        })
        .collect();
    let mut reads: Reads = todo.iter().map(|_| None).collect();
    let (mut ok, mut targets) = (Vec::new(), Vec::new());
    for (at, ((name, path, _), stamp)) in todo.iter().zip(stamps).enumerate() {
        let Some(stamp) = stamp else { continue };
        match load_task_config(path) {
            Ok(settings) => {
                ok.push((at, stamp));
                targets.push((store::project_id(name, path), settings.land_auto, path));
            }
            // ^ A project whose settings do not read shows the failure, as its ledger did.
            Err(error) => reads[at] = Some((stamp, Err(format!("{name}: {error}")))),
        }
    }
    // ^ Each project's rows and its routines (a round trip to wsxd) in one pass: no project's
    // request holds back another's.
    let homes = at_once(&targets, |(id, land_auto, path)| {
        (needs::Home::read(id, *land_auto), ledger::routines(path))
    });
    for ((at, stamp), (home, routines)) in ok.into_iter().zip(homes) {
        let ledger = json!({
            "chats": home.chats.iter().map(|(_, row)| json!(row)).collect::<Vec<_>>(),
            "for_you": needs::rows(&home.attention.asks),
            "routines": routines,
        });
        reads[at] = Some((stamp, Ok(ledger)));
    }
    reads
}

/// The rows of Home from each project's read (`None`: not read yet). A chat is one row, under
/// its main project or the first project it runs in; Home lists the chats that are listed,
/// newest message first.
fn build(projects: &[(String, PathBuf)], ledgers: &[Option<&Value>]) -> Vec<ChatRow> {
    let mut chats = Vec::new();
    for (project, ((name, _), ledger)) in projects.iter().zip(ledgers).enumerate() {
        let Some(ledger) = ledger else {
            continue;
        };
        let need = |chat: &Value| {
            ledger["for_you"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|item| item["chat"] == chat["name"])
        };
        for chat in ledger["chats"].as_array().into_iter().flatten() {
            let own = chat["main"] == true || chat["projects"][0].as_str() == Some(name.as_str());
            let Some(id) = chat["name"].as_str().filter(|_| own) else {
                continue;
            };
            let shown = chat["shown"].as_str().unwrap_or(id).to_string();
            let counts: ChatCounts =
                serde_json::from_value(chat["counts"].clone()).unwrap_or_default();
            if chat["listed"].as_bool().unwrap_or(true) {
                let first = need(chat);
                chats.push(ChatRow {
                    chat: id.to_string(),
                    project,
                    projects: chat["projects"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|each| each.as_str().map(str::to_string))
                        .collect(),
                    lead: chat["lead"].as_str().unwrap_or_default().to_string(),
                    main: chat["main"] == true,
                    last_unix_ms: chat["last_unix_ms"].as_u64().unwrap_or(0),
                    line: line(chat, first, &counts),
                    asks: first.is_some_and(|item| item["kind"] == "question"),
                    thread: chat["message"]["thread"].as_str().map(str::to_string),
                    private: chat["private"] == true,
                    unapplied: chat["unapplied"].as_u64().unwrap_or(0) as usize,
                    busy: false,
                    folder: chat["folder"].as_str().map(str::to_string),
                    shown,
                    counts,
                });
            }
        }
    }
    chats.sort_by_key(|row| std::cmp::Reverse(row.last_unix_ms));
    // ^ Folders as the web's Home lists them: each where its newest chat is, no folder last.
    chats_home::sections(chats, |row| row.folder.clone())
        .into_iter()
        .flat_map(|section| section.items)
        .collect()
}

/// Every project's routines, in project order, from the ledgers' `routines` rows.
fn routines_of(ledgers: &[Option<&Value>]) -> Vec<RoutineRow> {
    let mut rows = Vec::new();
    for (project, ledger) in ledgers.iter().enumerate() {
        for row in ledger
            .and_then(|ledger| ledger["routines"].as_array())
            .into_iter()
            .flatten()
        {
            let Some(name) = row["name"].as_str() else {
                continue;
            };
            rows.push(RoutineRow {
                project,
                name: name.to_string(),
                enabled: row["enabled"].as_bool().unwrap_or(false),
                running: row["running"].as_bool().unwrap_or(false),
                trigger: row["trigger"].as_str().unwrap_or_default().to_string(),
                last: row["last"]["status"].as_str().map(|status| {
                    (
                        status.to_string(),
                        row["last"]["exit"].as_i64(),
                        row["last"]["unix_ms"].as_u64().unwrap_or(0),
                    )
                }),
            });
        }
    }
    rows
}

/// A row's second line, as the web's Home: the most urgent need in words; else the changes not
/// applied; else the goal; else the newest message; else that nothing needs the owner (or no task yet).
fn line(chat: &Value, need: Option<&Value>, counts: &ChatCounts) -> String {
    let text = |key: &str| chat[key].as_str().filter(|text| !text.is_empty());
    // ^ A reply and a goal are markdown: the row shows their words, not the link syntax.
    let plain = crate::ui::chat_markdown::plain;
    // ^ A private chat's changes wait for Apply or Drop.
    let unapplied = chat["unapplied"].as_u64().map(|count| {
        let files = wsx_core::task::private_copy::files(count as usize);
        format!("{files} not applied")
    });
    match (
        need.and_then(|item| item["line"].as_str()),
        unapplied,
        text("goal"),
        chat["message"]["text"]
            .as_str()
            .filter(|text| !text.is_empty()),
    ) {
        (Some(need), ..) => need.to_string(),
        (None, Some(unapplied), ..) => unapplied,
        (None, None, Some(goal), _) => plain(goal),
        (None, None, None, Some(reply)) => plain(reply),
        _ if counts.open == 0 => "No tasks yet".into(),
        _ => "Nothing needs you".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(name: &str, project: &str, main: bool, at: u64) -> Value {
        json!({ "name": name, "shown": name, "main": main, "projects": [project], "last_unix_ms": at,
                "counts": { "open": 1 }, "message": { "text": format!("{name} said") } })
    }

    /// Home's second line: the need, else the changes not applied, else the goal, else the last
    /// reply, else the counts line. ref: docs/tasks.md "Chats"
    #[test]
    fn a_rows_goal_comes_before_its_newest_message() {
        let counts = ChatCounts {
            open: 1,
            ..Default::default()
        };
        let mut row = chat("a", "p", false, 1);
        row["goal"] = json!("Keep the invoices exact");
        assert_eq!(line(&row, None, &counts), "Keep the invoices exact");
        let need = json!({ "line": "Task 3 waits" });
        assert_eq!(line(&row, Some(&need), &counts), "Task 3 waits");
        row["unapplied"] = json!(2);
        assert_eq!(line(&row, None, &counts), "2 files not applied");
        row["goal"] = json!("");
        row["unapplied"] = Value::Null;
        assert_eq!(line(&row, None, &counts), "a said");
        row["message"] = Value::Null;
        assert_eq!(line(&row, None, &counts), "Nothing needs you");
    }

    /// The TUI's Home reads each project once as `needs::Home` (no ledger, no git), only when its
    /// stamp changed, and keeps a project whose settings do not read as an error.
    /// ref: docs/web-client-tasks.md "Home"
    #[test]
    fn the_check_reads_changed_projects_as_needs_home() {
        let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.work")
            .join(format!("home-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).unwrap();
        // SAFETY: the tests of this binary run one process each (nextest); none reads it meanwhile.
        unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
        let project = |name: &str| {
            let path = state.join(name);
            std::fs::create_dir_all(&path).unwrap();
            (name.to_string(), path.canonicalize().unwrap(), None)
        };
        let todo = vec![project("alpha"), project("beta")];
        for (name, path, _) in &todo {
            let id = store::project_id(name, path);
            chats::create(&id, &format!("{name}-lead"), None, None, false).unwrap();
        }
        let reads = read_homes(todo.clone());
        for ((name, _, _), read) in todo.iter().zip(&reads) {
            let (_, ledger) = read.as_ref().expect("a first read reads");
            let ledger = ledger.as_ref().unwrap();
            assert_eq!(ledger["chats"][0]["name"], format!("{name}-lead"));
            assert_eq!(ledger["chats"][0]["main"], true);
            assert!(ledger["for_you"].is_array());
        }
        // ^ The same stamp reads nothing.
        let todo: Vec<_> = todo
            .into_iter()
            .zip(&reads)
            .map(|((name, path, _), read)| {
                (name, path, read.as_ref().map(|(stamp, _)| stamp.clone()))
            })
            .collect();
        assert!(read_homes(todo).iter().all(Option::is_none));
    }

    /// The Routines screen lists every project's routines, from the ledgers' `routines` rows.
    #[test]
    fn routines_are_read_from_each_projects_ledger() {
        let wsx = json!({ "routines": [
            { "name": "nightly", "enabled": true, "running": false, "trigger": "daily 06:00",
              "last": { "status": "failed", "exit": 1, "unix_ms": 1000 } },
            { "name": "weekly", "enabled": false, "running": false, "trigger": "weekly Mon 09:00", "last": null } ] });
        let rows = routines_of(&[Some(&wsx), None, Some(&json!({ "routines": [] }))]);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].project, rows[0].name.as_str(), rows[0].enabled),
            (0, "nightly", true)
        );
        assert_eq!(rows[0].last, Some(("failed".to_string(), Some(1), 1000)));
        assert_eq!(rows[1].last, None);
        assert_eq!(rows[1].trigger, "weekly Mon 09:00");
    }

    /// Home is one list of every project's open chats, newest first, a chat under its first project.
    #[test]
    fn home_lists_the_chats_of_every_project_newest_first() {
        let projects = vec![("wsx".into(), "/a".into()), ("app".into(), "/b".into())];
        let wsx = json!({ "chats": [chat("wsx", "wsx", true, 10), chat("shared", "app", false, 40)],
                          "for_you": [{ "chat": "wsx", "kind": "question", "line": "Friday or Monday?", "thread": "reply-3" }] });
        let app = json!({ "chats": [chat("app", "app", true, 30), chat("shared", "app", false, 40),
                                    json!({ "name": "gone", "shown": "gone", "projects": ["app"], "listed": false })] });
        let chats = build(&projects, &[Some(&wsx), Some(&app)]);
        let names: Vec<_> = chats
            .iter()
            .map(|row| (row.chat.as_str(), row.project))
            .collect();
        assert_eq!(names, [("shared", 1), ("app", 1), ("wsx", 0)]);
        assert_eq!(chats[2].line, "Friday or Monday?");
        assert!(chats[2].asks);
        assert_eq!(chats[1].line, "app said");
        // ^ A row opens the thread of the chat's newest message, whatever its second line says.
        let mut threaded = chat("wsx", "wsx", true, 50);
        threaded["goal"] = json!("Keep the invoices exact");
        threaded["message"] =
            json!({ "text": "You: in thread: #12 · ship it", "thread": "task-12" });
        let wsx = json!({ "chats": [threaded] });
        let chats = build(&projects[..1], &[Some(&wsx)]);
        assert_eq!(chats[0].line, "Keep the invoices exact");
        assert_eq!(chats[0].thread.as_deref(), Some("task-12"));
        // ^ With no goal the line is that same message, so the words and the thread are one entry.
        let mut bare = chat("wsx", "wsx", true, 50);
        bare["message"] = json!({ "text": "You: in thread: #12 · ship it", "thread": "task-12" });
        let wsx = json!({ "chats": [bare] });
        let chats = build(&projects[..1], &[Some(&wsx)]);
        assert_eq!(chats[0].line, "You: in thread: #12 · ship it");
        assert_eq!(chats[0].thread.as_deref(), Some("task-12"));
    }

    /// A wide Home keeps the chat New chat made beside the list until a read lists its row,
    /// which is then the selected one; the unsent line of the chat it covers is kept.
    #[test]
    fn a_new_chat_stays_shown_beside_a_wide_home() {
        let mut home = Home::new(vec![("wsx".into(), "/nonexistent".into())]);
        let list = |home: &mut Home, chats: Value| {
            home.reads[0].ledger = Some(json!({ "chats": chats }));
            home.rebuild();
        };
        let shown = |home: &Home| home.view.as_ref().and_then(|view| view.chat.chat.clone());
        home.wide.set(true);
        list(&mut home, json!([chat("wsx", "wsx", true, 20)]));
        assert!(home.sync_preview());
        home.view.as_mut().unwrap().chat.composer =
            crate::ui::input::InputState::with_value("> ", "half".into());
        home.show_made(0, "qa".into());
        assert!(!home.sync_preview(), "the new chat stays");
        assert_eq!(shown(&home).as_deref(), Some("qa"));
        let both = json!([chat("wsx", "wsx", true, 20), chat("qa", "wsx", false, 0)]);
        list(&mut home, both);
        assert_eq!(home.chats[home.selected].chat, "qa");
        assert!(!home.sync_preview());
        home.select(-1);
        assert!(home.sync_preview(), "the chat shown follows a move again");
        let view = home.view.as_ref().unwrap();
        assert_eq!(view.chat.composer.value(), "half");
        // ^ A chat the owner opened before the new one is listed is their selection.
        home.show_made(0, "docs".into());
        home.open(0, None);
        let mut all = vec![chat("wsx", "wsx", true, 20), chat("qa", "wsx", false, 0)];
        all.push(chat("docs", "wsx", false, 0));
        list(&mut home, Value::Array(all));
        assert_eq!(home.chats[home.selected].chat, "wsx");
    }

    /// Activity reads the newest line of each place from the chats' logs, and Enter opens the
    /// chat at that place.
    #[test]
    fn activity_lists_each_places_newest_line_and_enter_opens_it() {
        let _tmp_state = tempfile::tempdir().unwrap();
        let state = _tmp_state.path().to_path_buf();
        let main = state.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
        unsafe { std::env::set_var("WSX_HOME", &state) };
        let git = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&main)
            .status();
        assert!(git.unwrap().success());
        let project = store::project_id("demo", &main);
        // ^ The first chat is the project's main chat; `qa` is another one.
        chats::create(&project, "lead", None, None, false).unwrap();
        chats::create(&project, "qa", None, None, false).unwrap();
        let log = [
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
            json!({ "unix_ms": wsx_core::task::now_unix_ms(), "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        ];
        let dir = chats::open_chat("qa").unwrap();
        let lines: String = log.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(dir.path.join("log.jsonl"), lines).unwrap();

        let mut home = Home::new(vec![("demo".into(), main)]);
        let wait = |home: &mut Home, done: &dyn Fn(&Home) -> bool| {
            let started = std::time::Instant::now();
            while !done(home) {
                assert!(started.elapsed().as_secs() < 30, "{:?}", home.error);
                home.poll(Due::default());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait(&mut home, &|home| !home.chats.is_empty());
        home.switch();
        assert_eq!(home.screen, Screen::Activity);
        wait(&mut home, &|home| !home.said.is_empty());
        let said: Vec<_> = home
            .said
            .iter()
            .map(|said| (said.event.thread.as_deref(), said.event.line.as_str()))
            .collect();
        assert_eq!(
            said,
            [(Some("reply-2"), "#3 and #4."), (None, "Two tasks run.")]
        );
        assert!(home.said[0].event.unread);
        // ^ A chat that is not its project's main chat names its project, as its Chats row does.
        assert_eq!(home.said[0].projects, "demo");

        home.key(&Action::Select);
        wait(&mut home, &|home| {
            let view = home.view.as_ref();
            view.is_some_and(|view| view.chat.thread.as_deref() == Some("reply-2"))
        });
        // ^ The open chat's reader thread may still write under `state` as it goes: try again.
        drop(home);
        for attempt in 0..50 {
            match std::fs::remove_dir_all(&state) {
                Ok(()) => break,
                Err(error) if attempt == 49 => panic!("{error}"),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
    }

    /// `Tab` on Home goes to Activity, Routines, then Home; `Esc` is Home. A wide Home keeps its
    /// sidebar and the chat beside it follows the selection until Activity fills the screen.
    #[test]
    fn tab_cycles_home_activity_routines_and_keeps_the_sidebar() {
        let mut home = Home::new(vec![("wsx".into(), "/nonexistent".into())]);
        let chat = |name: &str, turns: u32, at: u64| {
            json!({ "name": name, "shown": name, "main": false, "projects": ["wsx"], "last_unix_ms": at,
                    "counts": { "turns": turns, "needs": turns } })
        };
        home.reads[0].ledger =
            Some(json!({ "chats": [chat("qa", 0, 30), chat("docs", 2, 20), chat("ops", 1, 10)] }));
        home.wide.set(true);
        home.rebuild();
        let names: Vec<_> = home.chats.iter().map(|row| row.chat.as_str()).collect();
        assert_eq!(
            names,
            ["qa", "docs", "ops"],
            "a need does not move or hide a row"
        );
        assert!(home.sync_preview(), "the chat beside follows the list");
        assert_eq!(home.view.as_ref().unwrap().chat.chat.as_deref(), Some("qa"));
        // ^ A key of the sidebar: Tab goes on to Activity, which fills the screen.
        home.rail_key(&Action::InputTab);
        assert_eq!((home.screen, home.view.is_none()), (Screen::Activity, true));
        home.switch();
        assert_eq!(home.screen, Screen::Routines);
        home.switch();
        assert_eq!((home.screen, home.chats.len()), (Screen::Home, 3));
        home.switch();
        home.key(&Action::InputEscape);
        assert_eq!((home.screen, home.chats.len()), (Screen::Home, 3));
    }
}
