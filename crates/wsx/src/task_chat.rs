//! The TUI's chat of one project, or another chat's (docs/tasks.md "Chats"): the
//! conversation, the waiting approvals, read off the UI thread when a file of the task store changes, and the
//! owner's message and decisions, also run off it. ref: docs/tasks.md "TUI"
use crate::{
    action::Action,
    attach::{self, Attached},
    keys::{self, Card, Cmd, Need, Screen},
    mentions::{self, Offer, Sources},
    open_file,
    refresh::{self, Due},
    ui::{
        chat_transcript::Lines,
        input::InputState,
        text_form::{self, dispatch_text_edit},
    },
};
use ratatui::text::Line;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io::Read as _,
    ops::Range,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::Duration,
};
use wsx_core::config::project::load_task_config;
use wsx_core::task::{
    call_socket,
    chat::{self, ChatRow, Page, Reading, RowKind, Speaker, TaskChip, Window},
    chat_host::{activity, pending_approvals, ChatEntry, ChatRequest, ChatResponse, Quote, Thread},
    media::{self, Kind},
    needs::{self, Ask, AskKind},
    no_host, owner,
    private_copy::{self, Changes},
    store::{self, ChatDir, Stamp},
    thread::{self, Opens},
    view, DeployKind, RunningDeploy,
};

/// Lines one wheel step scrolls.
const WHEEL_LINES: i32 = 3;
/// The host answers its status at once; a slower answer leaves the shown state as it was.
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);

/// What a link of the chat opens (docs/tasks.md "Session news", "Routines"): a session, as `S`
/// enters one, or a file of the main checkout in the chat's file view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Session(u64),
    File(String),
    /// A message's quote line: it goes to the quoted entry `id` in `thread`, that entry's
    /// place; with none, to `thread`, the task's whose ask it quotes.
    Quote {
        id: Option<u64>,
        thread: Option<String>,
    },
    /// The `Show` of a muted row (a talk with another chat): it opens the row's words, or folds
    /// them again. The row's key.
    More(String),
    /// A task named as `#N`: it opens the task beside the chat (`ChatScreen::task`).
    Task(u64),
    /// An image a message shows (`![alt](files/<path>)`, `![alt](task/<n>/<path>)`) or a sound it
    /// links (`[x](files/<path>.wav)`): Enter and a click open the file in the system's viewer (`open_file`). `task` is the open task whose
    /// working copy holds it; none is the main checkout.
    Image {
        task: Option<u32>,
        path: String,
    },
    /// A look's picture, by the path of its file: Enter and a click open it in the system's viewer.
    Look(String),
    /// A web address (`https:`, `http:`, `mailto:`): Enter and a click show it on the status line;
    /// a terminal that reads OSC 8 opens it from the text (`hyperlink`). wsx opens nothing itself.
    Url(String),
    /// A thread root's bar, or an open ask's way into its thread: it shows the thread in place
    /// of the chat (`ChatScreen::thread`). The row's key.
    Thread(String),
    /// The time of a deploy's end note: the Deploy sheet, the commits it shipped and the tasks it
    /// put live (`ChatScreen::open_deploy`). The row's key.
    Deploy(String),
}

/// The place of a row's thread bar among its links: after all of them (`links`, `chat_lines`).
pub const THREAD_LINK: usize = usize::MAX;
/// The time that names the link of the `replying` line, which is no row's.
const REPLYING: u64 = u64::MAX;

/// A fenced mermaid block that opens at `lines[0]` (not inside another fence): its source and
/// how many lines it takes, both fences included; an unclosed block runs to the end. The chat
/// draws it as a diagram with one link, its source (`diagram_key`).
pub fn mermaid_at(lines: &[&str]) -> Option<(String, usize)> {
    let lang = lines.first()?.trim_start().strip_prefix("```")?;
    if !lang
        .split_whitespace()
        .next()?
        .eq_ignore_ascii_case("mermaid")
    {
        return None;
    }
    let end = lines[1..]
        .iter()
        .position(|line| line.trim_start().starts_with("```"))
        .map(|at| at + 1);
    let body = &lines[1..end.unwrap_or(lines.len())];
    Some((body.join("\n"), end.map_or(lines.len(), |end| end + 1)))
}

/// A look's text in the TUI: each picture is the path of its file, right after the paragraph
/// before it as the look's stored `parts` order them; a look stored before parts has its paths
/// after its words.
pub fn with_picture_paths(row: &ChatRow, path_of: impl Fn(&str) -> String) -> String {
    use wsx_core::task::pictures::Part;
    let parts = if row.parts.is_empty() {
        let words = Part::Text {
            text: row.text.clone(),
        };
        let names = row
            .pictures
            .iter()
            .map(|name| Part::Picture { name: name.clone() });
        std::iter::once(words).chain(names).collect()
    } else {
        row.parts.clone()
    };
    let mut text = String::new();
    for part in &parts {
        match part {
            Part::Text { text: words } => {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(words);
            }
            Part::Picture { name } => {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&path_of(name));
            }
        }
    }
    text
}

/// A message's words as the chat shows them: the store paths of attached files read as their names.
pub fn shown_text(row: &ChatRow) -> String {
    let text = row.text.clone();
    let files = media::attached_files(&text);
    match text.rsplit_once(&format!("\n\n{}\n", media::ATTACHMENT_HEADER)) {
        Some((body, _)) if !files.is_empty() => {
            let names: Vec<String> = files.iter().map(|(_, name)| format!("`{name}`")).collect();
            format!("{body}\n\nAttached: {}", names.join(" "))
                .trim_start()
                .to_string()
        }
        _ => text,
    }
}

/// The `opened` key of the `nth` mermaid block of a message: its link shows the source.
pub fn diagram_key(row: &str, nth: usize) -> String {
    format!("{row}#diagram{nth}")
}

/// A message's links in order, as `chat_lines` draws them: a mermaid block is one link
/// (`Target::More` of its `diagram_key`), the markdown between them its own (`chat_markdown`).
fn message_targets(key: &str, text: &str) -> Vec<Target> {
    let mut found = Vec::new();
    let mut diagrams = 0;
    for segment in crate::ui::chat_markdown::segments(text) {
        match segment {
            crate::ui::chat_markdown::Segment::Mermaid(_) => {
                found.push(Target::More(diagram_key(key, diagrams)));
                diagrams += 1;
            }
            crate::ui::chat_markdown::Segment::Markdown(markdown) => {
                found.extend(crate::ui::chat_markdown::targets(&markdown))
            }
            crate::ui::chat_markdown::Segment::Picture(path) => found.push(Target::Look(path)),
        }
    }
    found
}

/// The links of a conversation: the message's time, the link's place in it and what it opens.
pub type Links = Vec<(u64, usize, Target)>;

/// The links of the conversation, oldest first: the message's time, the link's place in it and
/// what it opens. The time and place name a link while rows come and go.
pub fn links(rows: &[ChatRow], bars: &HashMap<String, String>, opened: &HashSet<String>) -> Links {
    let mut found = Vec::new();
    // ^ A queued message shows as one waiting line: it has no links.
    for row in rows.iter().filter(|row| !row.queued) {
        if row.kind == RowKind::Talk {
            found.push((row.unix_ms, 0, Target::More(row.key.clone())));
        }
        let bar = bars
            .contains_key(&row.key)
            .then(|| (row.unix_ms, THREAD_LINK, Target::Thread(row.key.clone())));
        if let Some(deploy) = &row.deploy {
            // ^ The tasks it put live open their threads; the time opens the sheet (`deploy_end_line`).
            let live = deploy
                .live
                .iter()
                .map(|id| Target::Thread(format!("task-{id}")));
            found.extend(
                live.chain([Target::Deploy(row.key.clone())])
                    .enumerate()
                    .map(|(nth, target)| (row.unix_ms, nth, target)),
            );
            continue;
        }
        if row.kind != RowKind::Message {
            found.extend(bar);
            continue;
        }
        // ^ A stand-in's reply the lead answered is one line, whose link unfolds it.
        if row.superseded_by.is_some() && !opened.contains(&row.key) {
            found.push((row.unix_ms, 0, Target::More(row.key.clone())));
            continue;
        }
        // ^ The quote is link 0 of its message; `chat_lines` counts the same way.
        let quoted = row.quoted.as_ref().map(|_| Target::Quote {
            id: row.quoted_id,
            thread: match row.quoted_id {
                Some(_) => row.quoted_thread.clone(),
                None => row.thread.clone(),
            },
        });
        // ^ The thread card is under the words: its link is the last.
        let about = row.about.as_ref();
        let about = about.map(|about| Target::Thread(about.thread.clone()));
        found.extend(
            quoted
                .into_iter()
                .chain(message_targets(&row.key, &shown_text(row)))
                .chain(about)
                .enumerate()
                .map(|(nth, target)| (row.unix_ms, nth, target)),
        );
        found.extend(bar);
    }
    found
}

/// Where the spinner turns in a thread's bar: drawn as it while the lead works, else dropped.
pub const SPINNING: &str = " \u{e0ff}";

/// The bar under each thread root the main chat shows, by row key (wsx-core `thread::bars`):
/// the thread's state, its replies and the newest one; a dot marks an unread reply.
fn thread_bars(all: &[ChatRow], shown: &[ChatRow]) -> HashMap<String, String> {
    let bars = thread::bars(all);
    // ^ The threads a running turn answers have the spinner's place after their state.
    let reading = thread::reading(all);
    shown
        .iter()
        .filter_map(|row| {
            // ^ A waiting task's row says it all while its thread holds only the ask itself.
            let only_ask =
                |bar: &thread::Bar| row.need.is_some() && bar.newest.key.starts_with("ask-");
            let text = match bars.get(row.key.as_str()).filter(|bar| !only_ask(bar)) {
                Some(bar) => format!(
                    "↳ {}{}{} · {} {} · {}: {}",
                    if bar.unread { "● " } else { "" },
                    state_words(bar.state),
                    match reading.contains(&Some(row.key.as_str())) {
                        true => SPINNING,
                        false => "",
                    },
                    bar.replies,
                    if bar.replies == 1 { "reply" } else { "replies" },
                    bar.newest.name.as_deref().unwrap_or("You"),
                    thread::bar_words(bar.newest)
                        .lines()
                        .next()
                        .unwrap_or_default()
                ),
                None => return None,
            };
            Some((row.key.clone(), text))
        })
        .collect()
}

/// The Threads list's lines: the active and quiet threads, with `past` the past ones too, and
/// how many past ones are left out: the list then ends with their "Past threads" line.
pub fn thread_list(rows: &[ChatRow], past: bool) -> (Vec<&ChatRow>, usize) {
    let mut list = thread::listed(rows);
    let all = list.len();
    list.retain(|row| past || row.life != Some(thread::ThreadLife::Past));
    let hidden = all - list.len();
    (list, hidden)
}

/// What a thread's state says, as the bar and the Threads list show it: the core's words, in
/// the terminal's lower case.
pub fn state_words(state: Option<thread::ThreadState>) -> String {
    state
        .unwrap_or(thread::ThreadState::Done)
        .words()
        .to_lowercase()
}

/// The project's media archive in place of the chat (`wsx_core::task::media`): one page after
/// another, newest first, filtered by kind and task. Uploads are the web's.
#[derive(Default)]
pub struct MediaList {
    pub items: Vec<media::Item>,
    pub selected: usize,
    pub kind: Option<Kind>,
    pub task: Option<u32>,
    /// The tasks the list has shown, newest first: the task filter steps through them.
    pub tasks: Vec<u32>,
    /// The cursor of the next page, if there is one.
    pub next: Option<String>,
    pub error: Option<String>,
}

impl MediaList {
    /// `t`: the next task of `tasks`, then all again.
    fn step_task(&mut self) {
        self.task = match self.task {
            None => self.tasks.first().copied(),
            Some(current) => {
                let at = self.tasks.iter().position(|task| *task == current);
                at.and_then(|at| self.tasks.get(at + 1)).copied()
            }
        };
    }

    /// `v`: all, images, videos, audio, all.
    fn step_kind(&mut self) {
        self.kind = match self.kind {
            None => Some(Kind::Image),
            Some(Kind::Image) => Some(Kind::Video),
            Some(Kind::Video) => Some(Kind::Audio),
            Some(Kind::Audio) => None,
        };
    }
}

/// A file shown in place of the chat, from its top.
pub struct FileView {
    pub name: String,
    pub lines: Vec<String>,
    /// ^ Lines of a unified diff, drawn in its colours.
    pub diff: bool,
    pub scroll: usize,
    /// ^ The furthest scroll the last frame could show.
    pub max_scroll: Cell<usize>,
}

/// The most a file view reads.
const FILE_BYTES: u64 = 256 * 1024;

/// The lines of `relative`, a file of `main` (never under `.git`, none through a link out of it),
/// at most `FILE_BYTES` of it.
/// The file `relative` of `root`, resolved: nothing under `.git`, no `..`, no symlink out of `root`.
fn inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    let normal = path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(name) if name != ".git"));
    if !normal {
        return Err("not a file of the project".into());
    }
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let real = root
        .join(path)
        .canonicalize()
        .map_err(|_| "no such file".to_string())?;
    if !real.starts_with(&root) || !real.is_file() {
        return Err("not a file of the project".into());
    }
    Ok(real)
}

/// What a `files/` link opens in the TUI: its lines, or (a file that is not text) a line saying where it is.
enum Opened {
    Lines(Vec<String>),
    Elsewhere(String),
}

/// A size as a person reads it: `812 B`, `48.2 KB`, `3.1 MB`.
fn human_size(size: u64) -> String {
    match size {
        0..=1023 => format!("{size} B"),
        1024..=1_048_575 => format!("{:.1} KB", size as f64 / 1024.0),
        _ => format!("{:.1} MB", size as f64 / 1_048_576.0),
    }
}

fn read_file(main: &Path, relative: &str) -> Result<Opened, String> {
    let real = inside(main, relative)?;
    let mut bytes = Vec::new();
    std::fs::File::open(&real)
        .and_then(|file| file.take(FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.contains(&0) {
        // ^ The viewer opens only pictures, PDFs, sound and video: the notice says where the file is.
        let size = real.metadata().map_or(0, |metadata| metadata.len());
        return Ok(Opened::Elsewhere(format!(
            "files/{relative} is not text ({}); it is at {}",
            human_size(size),
            real.display()
        )));
    }
    let cut = bytes.len() as u64 > FILE_BYTES;
    bytes.truncate(FILE_BYTES as usize);
    let mut lines: Vec<String> = String::from_utf8_lossy(&bytes)
        .lines()
        .map(|line| line.replace('\t', "    "))
        .collect();
    if cut {
        lines.push("… cut at 256 KiB".into());
    }
    Ok(Opened::Lines(lines))
}

/// What the owner decides: a task that waits (its looks show in its thread), a waiting
/// approval or an open question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// What a private chat's copy of the project changed: Enter shows it, A applies, D drops.
    Copy(Box<Changes>),
    /// Why that copy cannot be read; no key acts on it.
    Unread(String),
    /// A task that waits for the owner, one each: Enter opens its thread (`key`, `task-<n>`).
    Task {
        key: String,
        need: Box<Ask>,
    },
    Approval {
        id: String,
        label: String,
    },
    /// A reply that asks the owner (`chat::open_asks`); `key` is `ask-<id>`.
    Ask {
        id: u64,
        key: String,
        quote: String,
        /// The thread the question is answered in (`needs::Ask::thread`).
        thread: String,
    },
}

impl Item {
    fn id(&self) -> &str {
        match self {
            Self::Copy(_) | Self::Unread(_) => "changes",
            Self::Approval { id, .. } => id,
            Self::Ask { key, .. } | Self::Task { key, .. } => key,
        }
    }
}

/// Where keys go: the chat, the message line, the find line, or a y/N question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Chat,
    Compose,
    Find,
    /// A file of a link, in place of the chat.
    File,
    /// The project's media list, in place of the chat (`ChatScreen::media`).
    Media,
    /// The open and unread threads, in place of the chat (`ChatScreen::threads`).
    Threads,
    Confirm {
        id: String,
        label: String,
        approve: bool,
    },
    /// y/N before a private chat's changes are applied or dropped.
    ConfirmCopy {
        apply: bool,
        seal: String,
    },
}

/// Where the cursor of the messages stands: a card (its place in `items`) or a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Item(usize),
    Link((u64, usize)),
}

#[derive(Default)]
struct View {
    rows: Vec<ChatRow>,
    /// The rows of the whole chat's threads, newer or older than `rows` (`Window::Threads`).
    thread_rows: Vec<ChatRow>,
    /// The chat's name (`chats::shown_name`) and its agent's, the lead (`chats::lead_name`).
    shown: String,
    name: String,
    /// A private chat (`chats::is_private`): its heading says so.
    private: bool,
    items: Vec<Item>,
    activity: Option<String>,
    /// When the lead's usage limit lifts, while it lasts (wsx-core `chat::paused_until`).
    paused_until: Option<String>,
    /// The line over the message line while the lead is limited (wsx-core `chat::limit_line`).
    pub limit_line: Option<String>,
    /// The agent in use, as `view::agent_label` writes it.
    agent: Option<String>,
    /// The oldest message of the window read, where the page above it is read around.
    oldest: Option<u64>,
    /// The pictures of the rows' looks, decoded, by the path of their file.
    pictures: HashMap<String, Arc<crate::picture::Bitmap>>,
    /// The heads of the tasks the read was asked for (`ChatScreen::head_tasks`).
    heads: HashMap<u64, crate::ui::chat_head::Head>,
}

/// The rows above the window read, paged in from the log as the chat is scrolled to its top
/// (docs/tasks.md "Log window").
#[derive(Default)]
struct Older {
    /// The find and the quoted message the rows were read for: a read for another drops them.
    read_for: (String, Option<u64>),
    /// The oldest message loaded.
    from: Option<u64>,
    /// Rows from before the window are among the loaded ones: a read of the window keeps them.
    paged: bool,
    /// The log has nothing older.
    done: bool,
    pending: Option<mpsc::Receiver<Result<View, String>>>,
}

/// `older`'s rows from before `rows`, then `rows`.
fn above(older: &[ChatRow], rows: Vec<ChatRow>) -> Vec<ChatRow> {
    let Some(first) = rows.first().map(|row| row.unix_ms) else {
        return rows;
    };
    let keys: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    let mut all: Vec<ChatRow> = older
        .iter()
        .filter(|row| row.unix_ms <= first && !keys.contains(row.key.as_str()))
        .cloned()
        .collect();
    all.extend(rows);
    all
}

/// "deploying 7f1d963c · 7m"; the minutes from the first full one (the web's `runningWords`).
fn deploy_words(run: &RunningDeploy, now_unix_ms: u64) -> String {
    let doing = match run.kind {
        DeployKind::Deploy => "deploying",
        DeployKind::Release => "releasing",
    };
    let commit = run.commit.get(..8).unwrap_or(&run.commit);
    match now_unix_ms.saturating_sub(run.since_unix_ms) / 60_000 {
        0 => format!("{doing} {commit}"),
        minutes => format!("{doing} {commit} · {minutes}m"),
    }
}

/// A check's answer: the host's status, and the store read again when a stamp changed.
struct Read {
    /// The find the view was read for (`ChatScreen::searched`).
    searched: String,
    /// The message the view was read around (`ChatScreen::around`).
    around: Option<u64>,
    /// The host's status; none when it did not answer in time, so running and busy stay.
    status: Option<Option<ChatResponse>>,
    /// The project's running deploy in words (`deploy_words`), read on each check.
    deploying: Option<String>,
    view: Option<(Stamp, Result<View, String>)>,
}

pub struct ChatScreen {
    pub project: String,
    /// Whose color each writer's name takes (`theme::Leads`); Home fills in the other chats' projects.
    leads: crate::ui::theme::Leads,
    /// The chat this one talks to; none is the lead.
    pub chat: Option<String>,
    main: PathBuf,
    store: String,
    /// The rows shown: the main chat, or the thread `thread` (wsx-core `thread`).
    pub rows: Vec<ChatRow>,
    /// Every row read, of the main chat and its threads.
    pub all: Vec<ChatRow>,
    older: Older,
    /// The thread shown in place of the main chat, by a row key in it; Esc goes back.
    pub thread: Option<String>,
    /// The bars of the shown rows (`thread_bars`), by row key.
    pub bars: HashMap<String, String>,
    /// The chat's name, read with the rows.
    shown: String,
    pub private: bool,
    /// The chat's agent's name, the lead, read with the rows.
    name: String,
    pub items: Vec<Item>,
    /// Every item read; `items` are the ones of the view (`show_items`).
    pub every: Vec<Item>,
    pub selected: usize,
    pub loaded: bool,
    /// The thread to open once the first read has its rows (`show_thread`).
    goto: Option<String>,
    pub running: bool,
    pub busy: bool,
    pub activity: Option<String>,
    pub paused_until: Option<String>,
    pub limit_line: Option<String>,
    /// The header's second line while a deploy or release of the project runs (`deploy_words`).
    pub deploying: Option<String>,
    pub agent: Option<String>,
    pub error: Option<String>,
    /// What the last message or decision answered; a failure stays until the next one.
    pub notice: Option<(String, bool)>,
    /// Lines up from the newest; 0 follows new lines.
    pub scroll: usize,
    /// ^ The furthest scroll the last frame could show, so `k` stops at the oldest line.
    pub max_scroll: Cell<usize>,
    /// What a drag selects in the messages, on the frame it began on (`ui::chat_select`).
    pub select: Option<crate::ui::chat_select::Select>,
    /// What a drag copied, for the app to put on the terminal's clipboard.
    pub copied: Option<String>,
    pub focus: Focus,
    /// The selected link, as `links` names it; Enter opens it.
    pub link: Option<(u64, usize)>,
    /// A session the owner opened by its link: the app enters it and clears this.
    pub session: Option<u64>,
    /// A task the owner opened by its `#N` link: chat mode shows it beside the chat and
    /// clears this.
    pub task: Option<u64>,
    pub file: Option<FileView>,
    pub media: Option<MediaList>,
    /// The Threads list in place of the chat (`T`): the selected line of `thread_list`.
    pub threads: Option<usize>,
    /// The rows the Threads list is made from: every thread of the chat, whatever its age.
    pub thread_rows: Vec<ChatRow>,
    /// The key of the open thread whose tasks the list holds (`(t)hreads` inside a thread that has
    /// tasks); none: the chat's Threads.
    pub threads_of: Option<String>,
    /// The list's "Past threads" line was opened.
    pub past_threads: bool,
    pub composer: InputState,
    /// How a message reaches the chat: `speak_to_lead`; a test puts its own.
    speak: Speak,
    /// Prompt history: how many of the owner's own messages back the box shows, and the draft
    /// typed before the first Up (`recall`).
    recalled: Option<(usize, String)>,
    /// What the next message carries, and what the one being sent carries until it has gone.
    pub files: Vec<Attached>,
    sending: Vec<Attached>,
    /// What the message being sent quotes, kept for a send that fails.
    sent_quote: Option<Quote>,
    /// What the message line's lists read, the selected entry, and whether Esc shut the list.
    pub mentions: Sources,
    pub offer: usize,
    offers_shut: bool,
    /// What `/` finds in the conversation, case-insensitive; empty when no find is on.
    pub find: InputState,
    /// The current match, counted from the oldest; a new query starts at the newest.
    pub found: usize,
    /// The chat's width and height in the last frame: a key finds matches as they are drawn.
    pub area: Cell<(usize, u16)>,
    /// `chat.page_entries`, as the last frame had it.
    pub page_entries: Cell<usize>,
    /// ^ The find the chat reads for: from the oldest message that shows it, so a find reaches
    /// every match (`Window::Find`, docs/tasks.md "TUI"); empty is the newest part.
    searched: String,
    /// The message a quote opened the chat at: the rows are the part of the log around it
    /// (`Window::Around`) until Esc reads the newest part again.
    pub around: Option<u64>,
    /// The row to scroll to once the read for `around` is in.
    jump_due: bool,
    /// The current match is still to be scrolled to: the log was not read for it yet.
    reveal_due: bool,
    /// The quoted message the chat went to: its heading is reversed.
    marked: Option<u64>,
    /// The muted rows shown open (`Target::More`), by key.
    opened: HashSet<String>,
    /// ^ The rows wrapped for the last width and link, until the rows change; the draw, a key
    /// and the find's count all read it, so a frame wraps nothing new.
    wrapped: RefCell<Option<Wrapped>>,
    /// What each of `rows` is made of, hashed once when the rows are set (`show_rows`): a row's
    /// layout is kept by it, so a frame does not format the row again.
    digests: Vec<u64>,
    /// The pictures the last read decoded, by the path of their file (`picture::load`), and the
    /// most rows one takes (`chat.picture_rows`, as the last frame had it).
    pub pictures: HashMap<String, Arc<crate::picture::Bitmap>>,
    pub picture_rows: Cell<usize>,
    /// The task heads the last read made, by task number (`set_heads`): the open thread's task's
    /// head is drawn above its first row (`head`).
    heads: HashMap<u64, crate::ui::chat_head::Head>,
    /// Where the last frame's top line was, to hold it while the lines around it change.
    view: RefCell<Option<Anchor>>,
    /// The scroll the last frame drew (`place`).
    pub drawn: Cell<usize>,
    /// Each row's lines, kept while the row, the width and what shows in it stand (`layout`): a
    /// scroll lays out nothing, a link step the two rows whose selection changed.
    layouts: RefCell<HashMap<u64, Arc<crate::ui::task_chat::RowLayout>>>,
    /// How many rows were laid out so far (a cache miss each), and how many of the newest rows
    /// the last frame wanted laid out; a find, the selected link and the marked row reach older.
    pub laid: Cell<usize>,
    /// The conversation's links (`links`), until its rows change.
    links_at: RefCell<Option<Arc<Links>>>,
    pub want: Cell<usize>,
    /// What the next message written in the open thread answers (`r` on a question).
    answering: Option<Quote>,
    /// What runs now ("Sending", "Failing c3"), until its answer comes.
    pub acting: Option<String>,
    stamp: Option<Stamp>,
    pending: Option<mpsc::Receiver<Read>>,
    answer: Option<mpsc::Receiver<Answer>>,
    /// Read in the next pass, not at the next `Read::Chats`.
    read_now: bool,
}

/// The chat's lines at one width with one link selected, the line of that link, and the
/// matches of the last query.
type Found = Arc<Vec<(usize, Range<usize>)>>;

struct Wrapped {
    width: usize,
    /// The first row laid out: the rows before it are older than the window.
    from: usize,
    link: Option<(u64, usize)>,
    marked: Option<u64>,
    /// The id of the selected card (`Item::id`).
    card: Option<String>,
    lines: Arc<Lines>,
    selected: Option<usize>,
    found: Option<(String, Found)>,
}

/// The row a frame's top line was in and how far into it, while the owner has not moved since:
/// the next frame keeps that line at the top (`ChatScreen::place`).
struct Anchor {
    key: String,
    offset: usize,
    /// `scroll` when the frame took this, and the scroll it drew.
    scroll: usize,
    drawn: usize,
}

/// An action's words, whether it failed, and a sent message to give back to the composer.
type Answer = (String, bool, Option<String>);

impl ChatScreen {
    /// The project that runs each other chat, by chat name: a lead keeps its project's color in every chat.
    pub fn place_leads(&mut self, peers: std::collections::HashMap<String, String>) {
        if self.leads.place(peers) {
            self.layouts.borrow_mut().clear();
        }
    }

    pub fn new(project: String, main: PathBuf, chat: Option<String>) -> Self {
        let store = store::project_id(&project, &main);
        // ^ The names before the first read, which reads them again.
        let shown = chat.clone().unwrap_or_else(|| project.clone());
        let mut chat = Self {
            name: shown.clone(),
            shown,
            private: false,
            leads: crate::ui::theme::Leads::new(&project),
            project,
            chat,
            main,
            store,
            rows: Vec::new(),
            all: Vec::new(),
            thread: None,
            bars: HashMap::new(),
            items: Vec::new(),
            every: Vec::new(),
            selected: 0,
            loaded: false,
            goto: None,
            running: false,
            busy: false,
            activity: None,
            paused_until: None,
            limit_line: None,
            deploying: None,
            agent: None,
            error: None,
            notice: None,
            scroll: 0,
            max_scroll: Cell::new(0),
            select: None,
            copied: None,
            focus: Focus::Chat,
            link: None,
            session: None,
            task: None,
            file: None,
            media: None,
            older: Older::default(),
            threads: None,
            thread_rows: Vec::new(),
            threads_of: None,
            past_threads: false,
            composer: InputState::new("> "),
            recalled: None,
            speak: speak_to_lead,
            files: Vec::new(),
            sending: Vec::new(),
            sent_quote: None,
            mentions: Sources::default(),
            offer: 0,
            offers_shut: false,
            find: InputState::new("/"),
            found: 0,
            area: Cell::new((0, 0)),
            page_entries: Cell::default(),
            searched: String::new(),
            around: None,
            jump_due: false,
            reveal_due: false,
            answering: None,
            marked: None,
            opened: HashSet::new(),
            wrapped: RefCell::new(None),
            digests: Vec::new(),
            pictures: HashMap::new(),
            picture_rows: Cell::new(16),
            heads: HashMap::new(),
            view: RefCell::new(None),
            drawn: Cell::new(0),
            layouts: RefCell::new(HashMap::new()),
            laid: Cell::new(0),
            links_at: RefCell::new(None),
            want: Cell::new(usize::MAX),
            acting: None,
            stamp: None,
            pending: None,
            answer: None,
            read_now: false,
        };
        chat.check();
        chat
    }

    /// A chat host's answer to its status: `Some(None)` when the chat's lead is not running, none
    /// when the host did not answer in time (what is shown stays). What the chat shows as working
    /// and what Home's rows mark (the web's `busy` reads the same call).
    pub fn host_status(store: &str, chat: Option<&str>) -> Option<Option<ChatResponse>> {
        let Some(dir) = ChatDir::existing_in(store, chat).ok().flatten() else {
            return Some(None);
        };
        match call_socket::<_, ChatResponse>(
            &dir.socket_path(),
            &ChatRequest::Status,
            STATUS_TIMEOUT,
        ) {
            Ok(status) => Some(Some(status)),
            Err(error) if no_host(&error) => Some(None),
            Err(_) => None,
        }
    }

    fn check(&mut self) {
        let (tx, rx) = mpsc::sync_channel(1);
        let (store, last, chat) = (self.store.clone(), self.stamp.clone(), self.chat.clone());
        let (searched, around) = (self.searched.clone(), self.around);
        let (main, project) = (self.main.clone(), self.project.clone());
        let head_tasks = self.head_tasks();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let dir = ChatDir::existing_in(&store, chat.as_deref()).ok().flatten();
            let status = Self::host_status(&store, chat.as_deref());
            // ^ Its minutes move, and a killed run changes no file: not behind the stamp.
            let deploying = store::running_deploy(&store)
                .map(|run| deploy_words(&run, wsx_core::task::now_unix_ms()));
            let now = store::stamp(&store);
            let view = (last.as_ref() != Some(&now)).then(|| {
                let window = Window::new(Some(&searched), None, around);
                let view = read(&project, &store, &main, dir.as_ref(), &window, &head_tasks)
                    .map_err(|error| format!("{error:#}"));
                (now, view)
            });
            let _ = tx.send(Read {
                searched,
                around,
                status,
                deploying,
                view,
            });
        });
    }

    /// Take a finished read or action and start the next check when due. True when the
    /// view changed.
    pub fn poll(&mut self, due: Due) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.answer {
            if let Ok((words, failed, unsent)) = rx.try_recv() {
                self.answer = None;
                self.acting = None;
                self.notice = Some((words, failed));
                // ^ A message that did not go keeps its words, quote and files for another try.
                let sent = std::mem::take(&mut self.sending);
                let quote = self.sent_quote.take();
                if unsent.is_some() {
                    self.answering = self.answering.take().or(quote);
                    self.files.splice(0..0, sent);
                }
                if let Some(text) = unsent.filter(|_| self.composer.value().is_empty()) {
                    self.composer = InputState::with_value("> ", text);
                }
                // ^ Read again at once: the action wrote the store.
                self.stamp = None;
                self.read_now = true;
                changed = true;
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(read) => {
                    self.pending = None;
                    changed |= self.apply(read);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        } else if std::mem::take(&mut self.read_now) || due.has(refresh::Read::Chats) {
            self.check();
        }
        if let Some(page) = self
            .older
            .pending
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            self.older.pending = None;
            changed |= self.add_older(page);
        }
        changed
    }

    /// Read the page above the loaded rows from the log (`Window::Around` the oldest of them),
    /// at any age the log keeps. One at a time, off the UI thread.
    fn page_older(&mut self) {
        let Some(from) = self
            .older
            .from
            .filter(|_| !self.older.done && self.older.pending.is_none())
        else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        self.older.pending = Some(rx);
        let (project, store, main) = (self.project.clone(), self.store.clone(), self.main.clone());
        let chat = self.chat.clone();
        let entries = self.page_entries.get().max(1);
        std::thread::spawn(move || {
            let dir = ChatDir::existing_in(&store, chat.as_deref()).ok().flatten();
            let window = Window::Around(from, entries);
            let page = read(&project, &store, &main, dir.as_ref(), &window, &[])
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(page);
        });
    }

    /// Put a page above the loaded rows. The view stays: a scroll counts from the newest line.
    fn add_older(&mut self, page: Result<View, String>) -> bool {
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                self.error = Some(error);
                return true;
            }
        };
        let more = page.oldest.is_some_and(|id| Some(id) < self.older.from);
        self.older.done = !more;
        if more {
            self.older.from = page.oldest;
        }
        let rows = above(&page.rows, self.all.clone());
        if rows.len() == self.all.len() {
            return false;
        }
        self.older.paged = true;
        self.all = rows;
        self.add_pictures(page.pictures);
        self.show_rows();
        true
    }

    /// Keep the pictures a read decoded with those of the rows paged in before, and only the ones
    /// a row still loaded names: a page above the window has its own, which the next read of the
    /// window does not hold.
    fn add_pictures(&mut self, found: HashMap<String, Arc<crate::picture::Bitmap>>) {
        let had = self.pictures.len();
        self.pictures.extend(found);
        let (all, threads) = (&self.all, &self.thread_rows);
        self.pictures
            .retain(|path, _| all.iter().chain(threads).any(|row| row.text.contains(path)));
        if self.pictures.len() != had {
            self.layouts.take();
        }
    }

    fn apply(&mut self, read: Read) -> bool {
        // ^ One owner, the host: a late answer is no news (docs/design/tui-refresh).
        let (running, busy) = read.status.map_or((self.running, self.busy), |status| {
            (
                status.is_some(),
                status.as_ref().is_some_and(|status| status.busy),
            )
        });
        let mut changed =
            (running, busy) != (self.running, self.busy) || read.deploying != self.deploying;
        // ^ The `replying` line comes and goes with the turn.
        if busy != self.busy {
            self.forget_layout();
        }
        (self.running, self.busy) = (running, busy);
        self.deploying = read.deploying;
        match read.view {
            None => {}
            Some((stamp, Ok(view))) => {
                self.every = view.items;
                self.show_items();
                let read_for = (read.searched.clone(), read.around);
                if read_for != self.older.read_for {
                    self.older = Older {
                        read_for,
                        ..Older::default()
                    };
                }
                let rows = if self.older.paged {
                    above(&self.all, view.rows)
                } else {
                    (self.older.from, self.older.done) = (view.oldest, false);
                    view.rows
                };
                self.thread_rows = view.thread_rows;
                if rows != self.all {
                    self.all = rows;
                }
                self.add_pictures(view.pictures);
                self.set_heads(view.heads);
                self.show_rows();
                self.private = view.private;
                if (&view.shown, &view.name) != (&self.shown, &self.name) {
                    (self.shown, self.name) = (view.shown, view.name);
                    self.forget_layout();
                }
                if self.reveal_due {
                    self.reveal();
                }
                if self.jump_due && read.around == self.around {
                    self.arrive();
                }
                self.set_activity(view.activity);
                self.paused_until = view.paused_until;
                self.limit_line = view.limit_line;
                self.agent = view.agent;
                // ^ A read for another find: read again.
                self.stamp =
                    (read.searched == self.searched && read.around == self.around).then_some(stamp);
                self.loaded = true;
                self.error = None;
                changed = true;
                if let Some(thread) = self.goto.take() {
                    self.open_thread(Some(thread));
                }
            }
            Some((_, Err(error))) => {
                self.error = Some(error);
                changed = true;
            }
        }
        changed
    }

    /// The chat's name: its title, else its id (the project's name for the first chat).
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// Show the main chat, or the thread `thread` names, from every row read. A thread's root
    /// shown in the chat has its bar (wsx-core `thread::in_main`).
    fn show_rows(&mut self) {
        let keys: HashSet<&str> = self.all.iter().map(|row| row.key.as_str()).collect();
        self.rows = match &self.thread {
            // ^ A thread older than the rows read is read with the list (`thread_rows`).
            Some(key) => {
                let own = thread::rows_of(&self.all, key);
                let own = if own.is_empty() {
                    thread::rows_of(&self.thread_rows, key)
                } else {
                    own
                };
                own.into_iter().cloned().collect()
            }
            None => self
                .all
                .iter()
                .filter(|row| thread::in_main(row, &keys))
                .cloned()
                .collect(),
        };
        self.digests = self
            .rows
            .iter()
            .map(|row| digest(&format!("{row:?}")))
            .collect();
        self.bars = match self.thread {
            Some(_) => HashMap::new(),
            None => thread_bars(&self.all, &self.rows),
        };
        self.forget_layout();
    }

    /// Show the thread of the row `key`, or the main chat again with none, from its newest row.
    fn open_thread(&mut self, key: Option<String>) {
        self.answering = None;
        // ^ Opening a thread with an unread reply reads it (`wsx chat read-thread`).
        let unread = key.as_deref().and_then(|key| {
            let root = self.root_of(key)?;
            root.unread.then(|| root.key.clone())
        });
        if let Some(root) = unread {
            let chat = self.chat.clone();
            self.run(format!("Reading {root}"), move |_, _, store| {
                let done = ChatDir::existing_in(&store, chat.as_deref()).and_then(|dir| {
                    let dir = dir.ok_or_else(|| anyhow::anyhow!("no chat"))?;
                    chat::mark_read(&dir, &root)
                });
                match done {
                    Ok(()) => (String::new(), false, None),
                    Err(error) => (format!("Not marked read: {error:#}"), true, None),
                }
            });
        }
        let opens = key.as_deref().and_then(|key| self.opens(key));
        self.thread = key;
        self.link = None;
        // ^ The thread's task heads are read from its folders: read now, not at the next change.
        if !self.head_tasks().is_empty() {
            self.read_again();
        }
        self.opens_at(opens);
        self.show_items();
        self.show_rows();
    }

    /// The root row of the thread `key` is in.
    fn root_of(&self, key: &str) -> Option<&ChatRow> {
        let rows = || self.all.iter().chain(&self.thread_rows);
        let root = rows().find(|row| row.key == key)?;
        let root = root.thread.as_deref().unwrap_or(&root.key);
        rows().find(|row| row.key == root)
    }

    /// Where the thread of `key` opens (`Opens`), by its root row.
    fn opens(&self, key: &str) -> Option<Opens> {
        self.root_of(key)?.opens
    }

    /// Scroll to where a thread opens: a landed or closed task at its head, anything else at its
    /// newest line, where its ask is.
    fn opens_at(&mut self, opens: Option<Opens>) {
        match opens {
            Some(Opens::Top) => {
                self.want.set(usize::MAX);
                self.scroll_to(usize::MAX / 4);
            }
            _ => self.scroll_to(0),
        }
    }

    /// The tasks of the open thread's root row: the heads the next read builds.
    fn head_tasks(&self) -> Vec<u32> {
        let root = self.thread.as_deref().and_then(|key| self.root_of(key));
        root.map_or_else(Vec::new, |root| {
            root.tasks.iter().map(|chip| chip.id).collect()
        })
    }

    /// The heads a read built (`head_row`), kept while the rows around them change.
    fn set_heads(&mut self, heads: HashMap<u64, crate::ui::chat_head::Head>) {
        if heads != self.heads {
            self.heads = heads;
            self.forget_layout();
            self.layouts.take();
        }
    }

    /// The head of the open thread's task: the first of its tasks a read made one for.
    fn head(&self) -> Option<&crate::ui::chat_head::Head> {
        let root = self.root_of(self.thread.as_deref()?)?;
        root.tasks
            .iter()
            .find_map(|chip| self.heads.get(&u64::from(chip.id)))
    }

    /// Open the thread `key` of a chat just opened: after its first read, which says whether the
    /// thread has a reply to mark read.
    pub fn show_thread(&mut self, key: String) {
        self.goto = Some(key);
    }

    /// The task the open page is of, when it was opened at a task's card (`task-<n>`, `thread::card_key`).
    pub fn thread_task(&self) -> Option<u32> {
        self.thread.as_deref()?.strip_prefix("task-")?.parse().ok()
    }

    /// What the task of the open thread asks, when it is more than a look.
    pub fn thread_need(&self) -> Option<&Ask> {
        let task = self.thread_task()?;
        self.every.iter().find_map(|item| match item {
            Item::Task { need, .. } if need.task == Some(task) && need.kind != AskKind::Look => {
                Some(&**need)
            }
            _ => None,
        })
    }

    /// The items under the chat: none while a task's card is open, else one for each task that waits, the
    /// approvals and the questions. The selection follows its item.
    fn show_items(&mut self) {
        let selected = self
            .items
            .get(self.selected)
            .map(|item| item.id().to_string());
        let task = self.thread_task();
        self.items = self
            .every
            .iter()
            .filter(|_| task.is_none())
            .cloned()
            .collect();
        self.selected = selected
            .and_then(|id| self.items.iter().position(|item| item.id() == id))
            .unwrap_or(self.selected)
            .min(self.items.len().saturating_sub(1));
    }

    /// The thread a message written now goes in: the root of the open thread.
    fn written_in(&self) -> Option<Thread> {
        thread::root_key(&self.all, self.thread.as_deref()?)
            .parse()
            .ok()
    }

    /// The name of the other side, the chat's agent: the lead.
    pub fn who(&self) -> &str {
        &self.name
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.items.get(self.selected)
    }

    /// The row that is `item`'s card in the chat: a task's own row, the lead's reply that asks, the
    /// reply an approval was asked under. One whose row is not in the chat,
    /// has no row: its lines stand after the last one (`ui::task_chat::card_lines`).
    fn card_row(&self, item: &Item) -> Option<usize> {
        match item {
            Item::Task { key, .. } => self.rows.iter().position(|row| &row.key == key),
            Item::Ask { id, .. } => self.rows.iter().position(|row| row.id == Some(*id)),
            Item::Approval { id, .. } => self
                .rows
                .iter()
                .rposition(|row| row.approvals.iter().any(|asked| asked == id)),
            Item::Copy(_) | Item::Unread(_) => None,
        }
    }

    /// The link drawn at column `col` of wrapped line `line`.
    fn link_at(&self, line: usize, col: usize) -> Option<(u64, usize)> {
        let cache = self.wrapped.borrow();
        let hits = cache.as_ref()?.lines.hits_at(line)?;
        hits.iter()
            .find(|(columns, _)| columns.contains(&col))
            .map(|(_, link)| *link)
    }

    /// The web links drawn on wrapped lines `from..to`: the line, the columns, the address and
    /// whether the link is the selected one (the terminal's hyperlinks, `hyperlink::emit`).
    pub fn urls_in(&self, from: usize, to: usize) -> Vec<(usize, Range<usize>, String, bool)> {
        let cache = self.wrapped.borrow();
        let Some(lines) = cache.as_ref().map(|cache| &cache.lines) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut urls = None;
        for line in from..to {
            for (columns, link) in lines.hits_at(line).into_iter().flatten() {
                let urls = urls.get_or_insert_with(|| self.links());
                if let Some((.., Target::Url(url))) =
                    urls.iter().find(|(ms, nth, _)| (*ms, *nth) == *link)
                {
                    out.push((line, columns.clone(), url.clone(), self.link == Some(*link)));
                }
            }
        }
        out
    }

    /// The pointer went down on the messages at `line`, `col`, of the `rows` lines in view from
    /// line `first`: a selection begins on that frame, and a click is told on release (`release`).
    pub fn press(&mut self, first: usize, rows: usize, line: usize, col: usize) {
        self.give_keys();
        let width = self.area.get().0;
        let (lines, _) = self.wrapped(width);
        let end = (first + rows).min(lines.len());
        self.select = Some(crate::ui::chat_select::Select::new(
            lines.slice(first, end),
            first,
            width,
            line,
            col,
        ));
    }

    /// The pointer moved with the button down, to `line`, `col`.
    pub fn drag(&mut self, line: usize, col: usize) {
        if let Some(select) = self.select.as_mut().filter(|select| !select.done) {
            select.drag(line, col);
        }
    }

    /// The button went up at `at`: a press that moved copied the words it selected, and stays lit
    /// until a key or the wheel; one that did not is a click.
    pub fn release(&mut self, at: Option<(usize, usize)>) {
        let Some(mut select) = self.select.take().filter(|select| !select.done) else {
            return;
        };
        if !select.moved() {
            if let Some((line, col)) = at {
                self.click_message(line, col);
            }
            return;
        }
        let text = select.text();
        if !text.is_empty() {
            let lines = text.lines().count();
            self.notice = Some((
                format!(
                    "Copied {lines} {} · Esc removes the highlight",
                    if lines == 1 { "line" } else { "lines" }
                ),
                false,
            ));
            self.copied = Some(text);
        }
        select.done = true;
        self.select = Some(select);
    }

    /// Back to the newest message: the chip over the messages, as `G` does.
    pub fn go_newest(&mut self) {
        if self.around.is_some() {
            self.newest();
        } else {
            self.scroll_to(0);
        }
    }

    /// A click on the chat's messages: the keys go to them, and on a link it opens as Enter does.
    pub fn click_message(&mut self, line: usize, col: usize) {
        self.give_keys();
        if let Some(link) = self.link_at(line, col) {
            self.link = Some(link);
            self.open_link();
        }
    }

    /// The keys go to the messages: a message line or a find in the middle is left as it is.
    pub fn give_keys(&mut self) {
        if matches!(self.focus, Focus::Compose | Focus::Find) {
            self.focus = Focus::Chat;
        }
    }

    /// The wheel: the messages scroll, the message line having the keys or not; a file or the
    /// media list in place of them scrolls by its own keys.
    pub fn wheel(&mut self, delta: i8) {
        self.select = None;
        let lines = i32::from(delta) * WHEEL_LINES;
        match self.focus {
            Focus::File => self.scroll_file(lines),
            Focus::Media => self.media_key(&match delta < 0 {
                true => Action::NavigateUp,
                false => Action::NavigateDown,
            }),
            // ^ Up shows older lines: the scroll counts up from the newest.
            _ => self.scroll_by(-lines),
        }
    }

    pub fn scroll_by(&mut self, delta: i32) {
        self.settle();
        self.scroll = self
            .scroll
            .saturating_add_signed(delta as isize)
            .min(self.max_scroll.get());
        // ^ At the top of what is loaded, every row of it laid out: the page above is read.
        if delta > 0 && self.scroll == self.max_scroll.get() && !self.partial() {
            self.page_older();
        }
    }

    /// The scroll is where the last frame drew the chat: while an anchor held the top line (`place`)
    /// that is not the number `scroll` holds. A move starts from what the owner saw.
    fn settle(&mut self) {
        let held = self
            .view
            .take()
            .filter(|anchor| anchor.scroll == self.scroll);
        if let Some(anchor) = held {
            self.scroll = anchor.drawn;
        }
    }

    /// Scroll to `scroll` lines up from the newest: the top line is a new one to hold.
    fn scroll_to(&mut self, scroll: usize) {
        self.scroll = scroll;
        self.view.take();
    }

    /// Run `act` off the UI thread unless an action runs; its answer comes through `poll`.
    fn run(
        &mut self,
        doing: String,
        act: impl FnOnce(String, PathBuf, String) -> Answer + Send + 'static,
    ) {
        if self.acting.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (project, main, store) = (self.project.clone(), self.main.clone(), self.store.clone());
        self.acting = Some(doing);
        self.notice = None;
        self.answer = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(act(project, main, store));
        });
    }

    /// Send the composer's text as `wsx chat say` does, starting the lead when needed.
    pub fn send(&mut self) {
        let text = self.composer.value().trim().to_string();
        if (text.is_empty() && self.files.is_empty()) || self.acting.is_some() {
            return;
        }
        // ^ The box empties now; a send that fails gives its words back in `poll`.
        self.composer = InputState::new("> ");
        self.recalled = None;
        let quote = self.answering.take();
        let thread = self.written_in();
        self.say(text, quote, thread);
    }

    /// Up and Down in the message line. Up on the first row of the box shows the owner's
    /// previous message of this log (the draft is kept), Down on the last line goes forward and
    /// at the end back to the draft; elsewhere the keys move the cursor between lines.
    fn recall(&mut self, older: bool) {
        let moved = self.composer.move_row(older, self.area.get().0.max(4));
        if moved {
            return;
        }
        let sent: Vec<&str> = self
            .rows
            .iter()
            .filter(|row| {
                row.kind == RowKind::Message
                    && row.author == Some(Speaker::Owner)
                    && !row.text.is_empty()
            })
            .map(|row| row.text.as_str())
            .collect();
        let back = self.recalled.as_ref().map_or(0, |(back, _)| *back);
        let back = if older {
            (back + 1).min(sent.len())
        } else {
            back.saturating_sub(1)
        };
        if back == self.recalled.as_ref().map_or(0, |(back, _)| *back) {
            return;
        }
        let draft = match self.recalled.take() {
            Some((_, draft)) => draft,
            None => self.composer.value().to_string(),
        };
        let text = if back == 0 {
            draft.clone()
        } else {
            sent[sent.len() - back].to_string()
        };
        self.composer = InputState::with_value("> ", text);
        self.recalled = (back > 0).then_some((back, draft));
    }

    /// Say `text` to the chat.
    fn say(&mut self, text: String, quote: Option<Quote>, thread: Option<Thread>) {
        self.newest();
        self.scroll_to(0);
        let chat = self.chat.clone();
        self.sending = std::mem::take(&mut self.files);
        self.sent_quote.clone_from(&quote);
        let files = self.sending.clone();
        let speak = self.speak;
        self.run("Sending".into(), move |project, main, _| {
            let unsent = text.clone();
            let said = attach::block(&files).and_then(|files| {
                speak(
                    &project,
                    &main,
                    chat.as_deref(),
                    format!("{text}{files}"),
                    quote,
                    thread,
                )
            });
            match said {
                Ok(response) if response.ok => ("Sent".into(), false, None),
                Ok(response) => (
                    format!("The chat refused it: {}", response.message),
                    true,
                    Some(unsent),
                ),
                Err(error) => (format!("Not sent: {error:#}"), true, Some(unsent)),
            }
        });
    }

    /// Reply: the thread of `key` opens with the message line focused (docs/design/task-threads/README.md).
    fn reply_in(&mut self, key: String, quote: Option<Quote>) {
        self.open_thread(Some(key));
        self.answering = quote;
        self.focus = Focus::Compose;
    }

    /// Dismiss the open question of reply `id`, as `wsx chat dismiss` does.
    fn dismiss(&mut self, id: u64) {
        let chat = self.chat.clone();
        self.run(format!("Dismissing {id}"), move |_, _, store| {
            let done = ChatDir::existing_in(&store, chat.as_deref()).and_then(|dir| {
                let dir = dir.ok_or_else(|| anyhow::anyhow!("no chat"))?;
                chat::dismiss(&dir, id, wsx_core::task::now_unix_ms())
            });
            match done {
                Ok(()) => ("Dismissed".into(), false, None),
                Err(error) => (format!("Not dismissed: {error:#}"), true, None),
            }
        });
    }

    /// The changed files, then each one's diff, in place of the chat.
    fn open_copy(&mut self, changes: &Changes) {
        let mut lines: Vec<String> = changes
            .files
            .iter()
            .map(|file| {
                let (added, removed) = (file.added, file.removed);
                format!("{:<8}{}  +{added} −{removed}", file.kind, file.path)
            })
            .collect();
        for file in &changes.files {
            lines.extend([String::new(), file.path.clone()]);
            lines.extend(file.patch.lines().map(|line| line.replace('\t', "    ")));
        }
        self.file = Some(FileView {
            name: "changes".into(),
            lines,
            diff: true,
            scroll: 0,
            max_scroll: Cell::new(0),
        });
        self.focus = Focus::File;
    }

    /// The Deploy sheet of the note `key`, in place of the chat as a file is (`FileView`): the
    /// tasks it put live, the commits it shipped and a failed run's output, as the web's sheet
    /// (`deploy.js`) and from the same read (`copy::deploy_view`).
    fn open_deploy(&mut self, key: &str) {
        let Some((row, deploy)) = self.all.iter().find_map(|row| {
            Some(row)
                .zip(row.deploy.as_ref())
                .filter(|(row, _)| row.key == key)
        }) else {
            self.notice = Some(("That deploy is no longer in the chat".into(), true));
            return;
        };
        let view = wsx_core::task::copy::deploy_view(
            &self.main,
            &self.store,
            &deploy.commit,
            deploy.since.as_deref(),
            deploy.at,
        );
        let title = match (deploy.release, deploy.ok) {
            (true, true) => "Released",
            (true, false) => "Release failed",
            (false, true) => "Deployed",
            (false, false) => "Deploy failed",
        };
        let mut lines = Vec::new();
        if !deploy.live.is_empty() {
            lines.push("Put live".to_string());
            for id in &deploy.live {
                let name = self.all.iter().find(|row| row.key == format!("task-{id}"));
                lines.push(format!(
                    "  {}",
                    name.and_then(|row| row.quote.clone())
                        .unwrap_or_else(|| format!("#{id}"))
                ));
            }
        }
        match view {
            Ok(view) => {
                if let Some(output) = view.output {
                    lines.extend(
                        ["Output".to_string()]
                            .into_iter()
                            .chain(output.lines().map(|line| format!("  {line}"))),
                    );
                }
                if !view.commits.is_empty() {
                    lines.push("Commits".to_string());
                    lines.extend(
                        view.commits
                            .iter()
                            .map(|commit| format!("  {}  {}", commit.id, commit.subject)),
                    );
                    if view.more {
                        lines.push("  \u{2026}".to_string());
                    }
                }
            }
            Err(error) => lines.push(format!("Not read: {error:#}")),
        }
        if lines.is_empty() {
            lines.push("Nothing is recorded for this deploy".into());
        }
        self.file = Some(FileView {
            name: format!(
                "{title} {} \u{b7} {}",
                deploy.commit.chars().take(8).collect::<String>(),
                crate::ui::task_chat::clock(row.unix_ms)
            ),
            lines,
            diff: false,
            scroll: 0,
            max_scroll: Cell::new(0),
        });
        self.focus = Focus::File;
    }

    /// Apply or drop the private chat's changes, as the web's card does.
    fn decide_copy(&mut self, apply: bool, seal: String) {
        self.focus = Focus::Chat;
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let doing = if apply { "Applying" } else { "Dropping" };
        self.run(format!("{doing} the changes"), move |project, main, _| {
            let done = if apply {
                std::env::current_exe()
                    .map_err(anyhow::Error::from)
                    .and_then(|exe| {
                        let launch = crate::task::launch_chat(&main);
                        let to = (project.as_str(), main.as_path());
                        owner::apply_copy(to, &exe, &chat, Some(&seal), launch)
                    })
                    .map(|files| format!("Applied {}", private_copy::files(files)))
            } else {
                owner::drop_copy(&chat)
                    .map(|files| format!("Dropped {}", private_copy::files(files)))
            };
            match done {
                Ok(said) => (said, false, None),
                Err(error) => (format!("{error:#}"), true, None),
            }
        });
    }

    /// The message line, focused, starting with `#id `: the owner answers about that task.
    pub fn mention(&mut self, id: u64) {
        self.composer = InputState::with_value("> ", format!("#{id} "));
        self.focus = Focus::Compose;
    }

    /// Approve or deny request `id` as `wsx chat approve` and `deny` do.
    pub fn decide(&mut self, id: String, approve: bool) {
        self.focus = Focus::Chat;
        let doing = if approve { "Approving" } else { "Denying" };
        self.run(format!("{doing} {id}"), move |project, main, _| {
            if !approve {
                return match owner::deny(&project, &main, &id, None) {
                    Ok(()) => (format!("{id} denied"), false, None),
                    Err(error) => (format!("{id} not denied: {error:#}"), true, None),
                };
            }
            let approved = std::env::current_exe()
                .map_err(anyhow::Error::from)
                .and_then(|exe| owner::approve(&project, &main, &id, &exe));
            match approved {
                Ok(done) => (
                    format!("{id} approved; {}", done.decided.outcome),
                    !done.ok(),
                    None,
                ),
                Err(error) => (format!("{id} not approved: {error:#}"), true, None),
            }
        });
    }
}

/// The conversation as rows (`chat_rows`), the open items then the waiting approvals, and
/// the lead's last step. No lead folder yet is an empty chat.
fn read(
    project: &str,
    store: &str,
    main: &Path,
    dir: Option<&ChatDir>,
    window: &Window,
    head_tasks: &[u32],
) -> anyhow::Result<View> {
    let settings = load_task_config(main).unwrap_or_default();
    let Reading {
        page: Page {
            log, entries, rows, ..
        },
        approvals,
        asks: owed,
        tasks,
    } = chat::read_for(dir, (project, store), &settings, window, |_| {})?;
    let home = settings.lead_shown_name(project);
    let (shown, name) = dir.map_or_else(
        || (project.to_string(), home.to_string()),
        |dir| {
            (
                wsx_core::task::chats::shown_name(dir, project),
                wsx_core::task::chats::lead_name(dir, settings.lead_name.as_deref()),
            )
        },
    );
    // ^ A fallback's while one runs, else the chat's own or the lead's (docs/tasks.md "Agents").
    let agent = dir
        .map(|dir| view::chat_agent(dir, &settings))
        .and_then(|agent| view::agent_label(&serde_json::json!(agent)));
    let mut rows = rows;
    // ^ The TUI shows no pixels: a look's pictures are the paths of their files.
    let mut pictures = HashMap::new();
    for row in rows.iter_mut().filter(|row| !row.pictures.is_empty()) {
        let dir = wsx_core::task::store::TaskDir::open(store, row.task.unwrap_or_default());
        if let Ok(dir) = &dir {
            for name in &row.pictures {
                if let Some(bitmap) = crate::picture::load(dir, name) {
                    pictures.insert(dir.file(name).display().to_string(), bitmap);
                }
            }
        }
        let path_of = |name: &str| {
            dir.as_ref().map_or_else(
                |_| name.to_string(),
                |dir| dir.file(name).display().to_string(),
            )
        };
        row.text = with_picture_paths(row, path_of);
    }
    let now = wsx_core::task::now_unix_ms();
    let asked = owner::asked(&approvals);
    let past_days = settings.chats_thread_past_days;
    thread::arrange(&mut rows, &owed, &asked, &tasks, now, past_days);
    // ^ A task is one item; its approval has its own key.
    let turns = needs::rows(&owed);
    let of_task = |turn: &Ask| turn.task.is_some();
    let mut items: Vec<Item> = turns
        .iter()
        .filter(|turn| of_task(turn) && turn.kind != AskKind::Approval)
        .filter_map(|turn| Some((turn, turn.task?)))
        .map(|(turn, task)| Item::Task {
            key: thread::card_key(task),
            need: Box::new(turn.clone()),
        })
        .collect();
    // ^ A private chat's own changes come first.
    match dir.map(private_copy::changes) {
        Some(Ok(Some(changes))) => items.insert(0, Item::Copy(Box::new(changes))),
        Some(Err(error)) => items.push(Item::Unread(format!(
            "the private chat's copy cannot be read: {error:#}"
        ))),
        _ => {}
    }
    items.extend(
        pending_approvals(&approvals)
            .into_iter()
            .map(|line| Item::Approval {
                id: line.id().to_string(),
                label: owner::approval_label(line),
            }),
    );
    // ^ A question a task's row asks is that row, never a second item.
    let questions = turns
        .iter()
        .filter(|turn| !of_task(turn) && turn.kind == AskKind::Question);
    items.extend(questions.filter_map(|turn| {
        let id = turn.ask?;
        Some(Item::Ask {
            id,
            key: format!("ask-{id}"),
            quote: turn.line.clone(),
            thread: turn.thread.clone(),
        })
    }));
    let limit_line = wsx_core::task::chat::limit_line(&log, &name);
    // ^ The Threads list is made from the whole log, the chat's rows from the window.
    let mut thread_rows = chat::read_for(
        dir,
        (project, store),
        &settings,
        &Window::Threads(&[]),
        |_| {},
    )?
    .page
    .rows;
    thread::arrange(&mut thread_rows, &owed, &asked, &tasks, now, past_days);
    Ok(View {
        rows,
        thread_rows,
        shown,
        name,
        private: dir.is_some_and(wsx_core::task::chats::is_private),
        items,
        activity: activity(&log).map(str::to_string),
        paused_until: wsx_core::task::chat::paused_until(&log),
        limit_line,
        agent,
        oldest: entries.iter().filter_map(ChatEntry::id).min(),
        pictures,
        heads: head_tasks
            .iter()
            .filter_map(|id| wsx_core::task::ledger::head_row(store, *id))
            .filter_map(|row| crate::ui::chat_head::Head::from_row(&row))
            .map(|head| (head.id, head))
            .collect(),
    })
}

/// Say `text` to the chat as `wsx chat say` does: project, its main path, the chat, the words, a
/// quote and a thread.
type Speak = fn(
    &str,
    &Path,
    Option<&str>,
    String,
    Option<Quote>,
    Option<Thread>,
) -> anyhow::Result<wsx_core::task::chat_host::ChatResponse>;

fn speak_to_lead(
    project: &str,
    main: &Path,
    chat: Option<&str>,
    text: String,
    quote: Option<Quote>,
    thread: Option<Thread>,
) -> anyhow::Result<wsx_core::task::chat_host::ChatResponse> {
    let exe = std::env::current_exe()?;
    owner::say(
        project,
        main,
        &exe,
        chat,
        crate::task::launch_chat(main),
        text,
        None,
        Vec::new(),
        quote,
        thread,
    )
}

impl ChatScreen {
    /// One key of the chat (input-mode actions: every character comes as `InputChar`).
    /// False when the chat closes.
    pub fn key(&mut self, action: &Action) -> bool {
        // ^ A key lets go of the selection; Esc only that.
        if self.select.take().is_some() && *action == Action::InputEscape {
            self.notice = None;
            return true;
        }
        // ^ A page is the chat's height less a line; it pages in the message line too.
        if matches!(self.focus, Focus::Chat | Focus::Compose) {
            let page = i32::from(self.area.get().1).saturating_sub(1).max(1);
            let delta = match action {
                Action::PageUp => page,
                Action::PageDown => -page,
                _ => 0,
            };
            if delta != 0 {
                self.scroll_by(delta);
                return true;
            }
        }
        match self.focus.clone() {
            Focus::Chat => return self.chat_key(action),
            Focus::Compose => match action {
                // ^ While a list shows, these keys are its own.
                Action::NavigateDown | Action::NavigateUp if !self.offers().is_empty() => {
                    let step = if *action == Action::NavigateDown {
                        1
                    } else {
                        -1
                    };
                    let last = self.offers().len() - 1;
                    self.offer = self.offer.saturating_add_signed(step).min(last);
                }
                Action::Select | Action::InputTab if !self.offers().is_empty() => {
                    self.pick(self.offer);
                }
                Action::InputEscape if !self.offers().is_empty() => self.offers_shut = true,
                // ^ A line that ends in `\` and Enter: a new line with no modifier key.
                Action::Select
                    if self.composer.value().ends_with('\\')
                        && self.composer.cursor == self.composer.value().len() =>
                {
                    self.recalled = None;
                    self.composer.backspace();
                    self.composer.insert_char('\n');
                }
                Action::Select => self.send(),
                Action::Paste(text) if self.attach(text) => {}
                Action::Paste(text) => {
                    // ^ A paste keeps its lines: the box holds more than one.
                    self.recalled = None;
                    text_form::paste_lines(text).for_each(|c| self.composer.insert_char(c));
                    (self.offer, self.offers_shut) = (0, false);
                }
                Action::InputBackspace if self.composer.cursor == 0 && !self.files.is_empty() => {
                    self.files.pop();
                }
                Action::InputNewline => {
                    self.recalled = None;
                    self.composer.insert_char('\n');
                }
                Action::InputEdit(edit) => {
                    self.recalled = None;
                    self.composer.edit(*edit);
                    (self.offer, self.offers_shut) = (0, false);
                }
                Action::NavigateUp => self.recall(true),
                Action::NavigateDown => self.recall(false),
                Action::InputEscape => {
                    self.answering = None;
                    self.focus = Focus::Chat
                }
                _ => {
                    self.recalled = None;
                    if dispatch_text_edit(&mut self.composer, action)
                        && !matches!(action, Action::NavigateLeft | Action::NavigateRight)
                    {
                        (self.offer, self.offers_shut) = (0, false);
                    }
                }
            },
            Focus::Find => match action {
                Action::Select => self.focus = Focus::Chat,
                Action::InputEscape => self.close_find(),
                _ => {
                    if dispatch_text_edit(&mut self.find, action) {
                        // ^ Each edit starts again at the newest match.
                        self.found = usize::MAX;
                        self.search();
                        self.reveal();
                    }
                }
            },
            Focus::Media => self.media_key(action),
            Focus::Threads => self.threads_key(action),
            Focus::File => match keys::lookup(Screen::File, &keys::Ctx::default(), action) {
                Some(Cmd::Back) => self.close_file(),
                Some(Cmd::Next) => self.scroll_file(1),
                Some(Cmd::Prev) => self.scroll_file(-1),
                Some(Cmd::Newest) => self.scroll_file(i32::MAX),
                Some(Cmd::Top) => self.scroll_file(i32::MIN),
                _ => {}
            },
            Focus::ConfirmCopy { apply, seal } => {
                match keys::lookup(Screen::Confirm, &keys::Ctx::default(), action) {
                    Some(Cmd::Yes) => self.decide_copy(apply, seal),
                    Some(Cmd::No) => self.focus = Focus::Chat,
                    _ => {}
                }
            }
            Focus::Confirm { id, approve, .. } => {
                match keys::lookup(Screen::Confirm, &keys::Ctx::default(), action) {
                    Some(Cmd::Yes) => self.decide(id, approve),
                    Some(Cmd::No) => self.focus = Focus::Chat,
                    _ => {}
                }
            }
        }
        true
    }

    /// Take a paste as files when it is one (`attach::from_paste`). False: it is text, also
    /// when the store refused it.
    fn attach(&mut self, text: &str) -> bool {
        match attach::from_paste(text) {
            Some(Ok(files)) => {
                self.files.extend(files);
                true
            }
            Some(Err(error)) => {
                self.notice = Some((format!("Pasted as text: {error:#}"), true));
                false
            }
            None => false,
        }
    }

    /// The list the word at the cursor opens (`#`, `@`, `/`), empty when none shows.
    pub fn offers(&self) -> Vec<Offer> {
        if self.focus != Focus::Compose || self.offers_shut {
            return Vec::new();
        }
        match mentions::typed(self.composer.value(), self.composer.cursor) {
            Some((mark, query, _)) => self.mentions.offers(mark, query, &self.main),
            None => Vec::new(),
        }
    }

    /// Type entry `at` of the list in place of the word that opened it.
    pub fn pick(&mut self, at: usize) {
        let Some(offer) = self.offers().into_iter().nth(at) else {
            return;
        };
        let cursor = self.composer.cursor;
        let Some((.., start)) = mentions::typed(self.composer.value(), cursor) else {
            return;
        };
        self.composer
            .buffer
            .replace_range(start..cursor, &offer.insert);
        self.composer.cursor = start + offer.insert.len();
        self.offer = 0;
    }

    /// What is under the cursor, for the key table (`keys::Ctx`): the chat's part of it; the task
    /// beside the chat is `ChatView::ctx`'s.
    pub fn ctx(&self) -> keys::Ctx {
        let item = match (self.link, self.selected_item()) {
            (Some(_), _) | (None, None) => Card::None,
            (None, Some(item)) => match item {
                Item::Approval { .. } => Card::Approval,
                Item::Ask { .. } => Card::Ask,
                Item::Copy(_) => Card::Copy,
                Item::Task { .. } => Card::Task,
                Item::Unread(_) => Card::None,
            },
        };
        let need = self.thread_need();
        keys::Ctx {
            item,
            link: self.link.is_some(),
            openable: self.link.is_some() || matches!(item, Card::Ask | Card::Copy | Card::Task),
            finding: !self.find.value().is_empty(),
            around: self.around.is_some(),
            need: match need.map_or(&[][..], |need| need.buttons) {
                [needs::Press::Close] => Need::Close,
                [needs::Press::Land] => Need::Land,
                [needs::Press::Merged] => Need::Merged,
                _ => Need::None,
            },
            task: need.and_then(|need| need.task),
            choices: need.map_or(0, |need| need.options.len()),
            offers: !self.offers().is_empty(),
            field: match self.focus {
                Focus::Find => keys::Field::Find,
                _ => keys::Field::Message,
            },
            ..keys::Ctx::default()
        }
    }

    /// One key of the chat's messages, as the table (`keys::CHAT`) names it. False: Esc with
    /// nothing left to close here, the chat is left.
    fn chat_key(&mut self, action: &Action) -> bool {
        let Some(cmd) = keys::lookup(Screen::Chat, &self.ctx(), action) else {
            return true;
        };
        let selected = self.selected_item().cloned();
        match (cmd, selected) {
            // ^ Esc clears a find, then a selected link, then the quote jump, then the thread.
            (Cmd::Back, _) if !self.find.value().is_empty() => self.close_find(),
            (Cmd::Back, _) if self.link.is_some() => self.link = None,
            (Cmd::Back, _) if self.around.is_some() => self.newest(),
            (Cmd::Back, _) if self.thread.is_some() => self.open_thread(None),
            (Cmd::Back, _) => return false,
            (Cmd::Find, _) => self.open_find(),
            (Cmd::Media, _) => self.open_media(),
            (Cmd::Threads, _) => {
                self.threads = Some(0);
                self.past_threads = false;
                // ^ Inside a thread that has tasks the list is that thread's tasks.
                self.threads_of = self
                    .thread
                    .clone()
                    .filter(|_| self.open_tasks().is_some_and(|tasks| !tasks.is_empty()));
                self.focus = Focus::Threads;
            }
            // ^ With a find kept the matches are the stops; else the cards and the links.
            (Cmd::Next | Cmd::Prev, _) => {
                let delta = if cmd == Cmd::Next { 1 } else { -1 };
                if !self.find.value().is_empty() {
                    self.step(delta);
                } else if !self.move_cursor(delta) {
                    self.scroll_by(-delta as i32);
                }
            }
            (Cmd::Newest, _) => self.go_newest(),
            (Cmd::Top, _) => {
                // ^ The oldest line of the whole conversation: all of it is laid out.
                self.want.set(usize::MAX);
                self.scroll_to(usize::MAX / 4);
            }
            (Cmd::Open, _) if self.link.is_some() => self.open_link(),
            (Cmd::Open, Some(Item::Task { key, .. })) => self.open_thread(Some(key)),
            (Cmd::Open, Some(Item::Copy(changes))) => self.open_copy(&changes),
            // ^ Enter on an open question opens its thread (docs/design/task-threads.md).
            (Cmd::Open, Some(Item::Ask { thread, .. })) => self.open_thread(Some(thread)),
            (Cmd::Write, _) => self.focus = Focus::Compose,
            // ^ A digit picks that choice of the thread's ask and sends its words.
            (Cmd::Choose, _) => {
                let Action::InputChar(digit) = action else {
                    return true;
                };
                let picked = self.thread_need().and_then(|need| {
                    let nth = usize::from(*digit as u8 - b'1');
                    let quote = Quote::Task {
                        task: need.task?,
                        line: need.line.clone(),
                    };
                    Some((need.options.get(nth)?.clone(), quote))
                });
                if let (Some((text, quote)), None) = (picked, &self.acting) {
                    let thread = self.written_in();
                    self.say(text, Some(quote), thread);
                }
            }
            (Cmd::Reply, Some(Item::Ask { id, thread, .. })) => {
                self.reply_in(thread, Some(Quote::Entry(id)))
            }
            (Cmd::Dismiss, Some(Item::Ask { id, .. })) => self.dismiss(id),
            (Cmd::Approve | Cmd::Deny, Some(Item::Approval { id, label })) => {
                self.focus = Focus::Confirm {
                    id,
                    label,
                    approve: cmd == Cmd::Approve,
                }
            }
            // ^ Capitals for the destructive: a mistyped letter does nothing to the project.
            (Cmd::Apply | Cmd::Drop, Some(Item::Copy(changes))) => {
                self.focus = Focus::ConfirmCopy {
                    apply: cmd == Cmd::Apply,
                    seal: changes.seal.clone(),
                }
            }
            // ^ The shell, the sheet, the land and the task beside are the chat view's.
            _ => {}
        }
        true
    }

    /// The cards and links the cursor stops on, oldest first.
    fn stops(&self) -> Vec<(Stop, (u64, usize))> {
        let mut stops: Vec<_> = self
            .links()
            .iter()
            .map(|(ms, nth, _)| (Stop::Link((*ms, *nth)), (*ms, *nth)))
            .collect();
        // ^ A card stands after the links of its row; one with no row stands last.
        stops.extend(
            self.items
                .iter()
                .enumerate()
                .filter(|(_, item)| !matches!(item, Item::Unread(_)))
                .map(|(at, item)| {
                    let ms = self
                        .card_row(item)
                        .map_or(u64::MAX, |row| self.rows[row].unix_ms);
                    (Stop::Item(at), (ms, usize::MAX))
                }),
        );
        stops.sort_by_key(|(_, key)| *key);
        stops
    }

    /// j and k: the cursor goes to the next card or link toward `delta` (-1 older, 1 newer) and
    /// shows it. False when none lies that way: the keys scroll a line instead.
    fn move_cursor(&mut self, delta: isize) -> bool {
        let stops = self.stops();
        let here = match self.link {
            Some(link) => Stop::Link(link),
            None => Stop::Item(self.selected),
        };
        let next = match stops.iter().position(|(stop, _)| *stop == here) {
            Some(at) => at
                .checked_add_signed(delta)
                .filter(|next| *next < stops.len()),
            None => (delta < 0).then(|| stops.len().checked_sub(1)).flatten(),
        };
        let Some((stop, _)) = next.and_then(|next| stops.get(next)) else {
            return false;
        };
        match *stop {
            Stop::Item(at) => (self.selected, self.link) = (at, None),
            Stop::Link(link) => self.link = Some(link),
        }
        let (lines, line) = self.wrapped(self.area.get().0);
        if let Some(line) = line {
            self.center(line, lines.len());
        }
        true
    }

    /// Open the selected link: a session is the app's to enter, a file shows in place of the chat.
    fn open_link(&mut self) {
        let target = self
            .links()
            .iter()
            .find(|(ms, nth, _)| Some((*ms, *nth)) == self.link)
            .map(|(.., target)| target.clone());
        match target {
            Some(Target::Session(id)) => self.session = Some(id),
            Some(Target::Task(id)) => self.task = Some(id),
            Some(Target::Url(url)) => self.notice = Some((url, false)),
            Some(Target::Image { task, path }) => {
                let opened = self
                    .image_path(task, &path)
                    .and_then(|file| open_file::file(&file));
                self.notice = Some(match opened {
                    Ok(()) => (format!("Opened {path}"), false),
                    Err(error) => (format!("{path}: {error}"), true),
                });
            }
            Some(Target::Look(path)) => {
                let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                self.notice = Some(match open_file::file(Path::new(&path)) {
                    Ok(()) => (format!("Opened {name}"), false),
                    Err(error) => (format!("{name}: {error}"), true),
                });
            }
            Some(Target::Thread(key)) => self.open_thread(Some(key)),
            Some(Target::Deploy(key)) => self.open_deploy(&key),
            Some(Target::File(path)) => match read_file(&self.main, &path) {
                Ok(Opened::Elsewhere(notice)) => self.notice = Some((notice, false)),
                Ok(Opened::Lines(lines)) => {
                    self.file = Some(FileView {
                        name: path,
                        lines,
                        diff: false,
                        scroll: 0,
                        max_scroll: Cell::new(0),
                    });
                    self.focus = Focus::File;
                }
                Err(error) => self.notice = Some((format!("files/{path}: {error}"), true)),
            },
            Some(Target::Quote {
                id: Some(id),
                thread,
                ..
            }) => self.show_quoted(id, thread),
            Some(Target::Quote { thread, .. }) => self.open_thread(thread),
            Some(Target::More(key)) => {
                if !self.opened.remove(&key) {
                    self.opened.insert(key);
                }
                self.forget_layout();
            }
            None => self.link = None,
        }
    }

    /// Show the quoted entry `id`, centered and marked, in its place `thread`: the log around
    /// it is read when the rows lack it.
    fn show_quoted(&mut self, id: u64, thread: Option<String>) {
        if !self.rows.iter().any(|row| row.id == Some(id)) && self.thread != thread {
            self.open_thread(thread);
        }
        self.marked = Some(id);
        self.forget_layout();
        if self.rows.iter().any(|row| row.id == Some(id)) {
            self.arrive();
        } else {
            // ^ The rows are a different part now: the selected link is not among them.
            self.around = Some(id);
            self.jump_due = true;
            self.link = None;
            self.read_again();
        }
    }

    /// Center the message of row `at`.
    fn center_row(&mut self, at: usize) {
        let (width, _) = self.area.get();
        let before: usize = (0..at)
            .map(|index| self.layout(index, width).lines.len())
            .sum();
        let after: usize = (at..self.rows.len())
            .map(|index| self.layout(index, width).lines.len())
            .sum();
        // ^ A message starts after the blank line that parts it from the one before.
        self.center(before + usize::from(at > 0), before + after);
    }

    /// Scroll to the marked row, which the rows now hold, or say the log lost it.
    fn arrive(&mut self) {
        self.jump_due = false;
        let Some(at) = self.rows.iter().position(|row| row.id == self.marked) else {
            self.notice = Some((
                "That message is no longer in the conversation.".into(),
                true,
            ));
            self.newest();
            return;
        };
        self.center_row(at);
    }

    /// Back to the newest part of the conversation, from a read around a quoted message.
    fn newest(&mut self) {
        if self.around.take().is_some() {
            self.scroll_to(0);
            self.read_again();
        }
        self.marked = None;
        self.jump_due = false;
        self.forget_layout();
    }

    fn close_file(&mut self) {
        self.file = None;
        // ^ A file opened from the media list returns to it.
        self.focus = if self.media.is_some() {
            Focus::Media
        } else {
            Focus::Chat
        };
    }

    /// The tasks of the open thread (`ChatRow::tasks` of its root), the owner's turn first.
    pub fn open_tasks(&self) -> Option<&[TaskChip]> {
        let key = self.thread.as_deref()?;
        let row = self.thread_rows.iter().find(|row| row.key == key)?;
        let root = row.thread.as_deref().unwrap_or(&row.key);
        self.thread_rows
            .iter()
            .find(|row| row.key == root)
            .map(|row| row.tasks.as_slice())
    }

    /// The Threads list's keys: j/k move, Enter opens the thread (inside a thread, its task's
    /// page), Esc goes back to the chat.
    fn threads_key(&mut self, action: &Action) {
        if self.threads_of.is_some() {
            return self.tasks_key(action);
        }
        let (list, hidden) = thread_list(&self.thread_rows, self.past_threads);
        let last = (list.len() + usize::from(hidden > 0)).saturating_sub(1);
        let Some(selected) = self.threads.as_mut() else {
            self.focus = Focus::Chat;
            return;
        };
        match keys::lookup(Screen::Threads, &keys::Ctx::default(), action) {
            Some(Cmd::Back) => {
                self.threads = None;
                self.focus = Focus::Chat;
            }
            Some(Cmd::Next) => *selected = (*selected + 1).min(last),
            Some(Cmd::Prev) => *selected = selected.saturating_sub(1),
            Some(Cmd::Open) => {
                // ^ The line after the threads: the past ones.
                if *selected == list.len() && hidden > 0 {
                    self.past_threads = true;
                    return;
                }
                let key = list.get(*selected).map(|row| row.key.clone());
                self.threads = None;
                self.focus = Focus::Chat;
                if key.is_some() {
                    self.open_thread(key);
                }
            }
            _ => {}
        }
    }

    /// The keys of a thread's task list (`threads_of`): the same as the Threads list's.
    fn tasks_key(&mut self, action: &Action) {
        let tasks: Vec<u32> = self
            .open_tasks()
            .map(|tasks| tasks.iter().map(|task| task.id).collect())
            .unwrap_or_default();
        let last = tasks.len().saturating_sub(1);
        let Some(selected) = self.threads.as_mut() else {
            self.focus = Focus::Chat;
            return;
        };
        match keys::lookup(Screen::Threads, &keys::Ctx::default(), action) {
            Some(Cmd::Back) => {
                self.threads = None;
                self.threads_of = None;
                self.focus = Focus::Chat;
            }
            Some(Cmd::Next) => *selected = (*selected + 1).min(last),
            Some(Cmd::Prev) => *selected = selected.saturating_sub(1),
            Some(Cmd::Open) => {
                let task = tasks.get(*selected).copied();
                self.threads = None;
                self.threads_of = None;
                self.focus = Focus::Chat;
                if let Some(task) = task {
                    self.open_thread(Some(wsx_core::task::thread::card_key(task)));
                }
            }
            _ => {}
        }
    }

    /// Show the project's media in place of the chat (`m`).
    fn open_media(&mut self) {
        self.media = Some(MediaList::default());
        self.focus = Focus::Media;
        self.read_media(false);
    }

    /// Read the list's first page again, or with `more` the next one after the last shown. The
    /// read is bounded (one page; the logs are read from their end) and runs on the key.
    fn read_media(&mut self, more: bool) {
        let Some(list) = &mut self.media else { return };
        let filter = media::Filter {
            task: list.task,
            kind: list.kind,
            before: more.then(|| list.next.clone()).flatten(),
            with_uploads: false,
        };
        match media::list(&self.store, &filter, &self.main) {
            Ok(page) => {
                if !more {
                    list.items.clear();
                    list.selected = 0;
                }
                for task in page.items.iter().filter_map(|item| item.task) {
                    if !list.tasks.contains(&task) {
                        list.tasks.push(task);
                    }
                }
                list.tasks.sort_unstable_by(|a, b| b.cmp(a));
                list.items.extend(page.items);
                list.next = page.next;
                list.error = None;
            }
            Err(error) => list.error = Some(format!("{error:#}")),
        }
    }

    fn media_key(&mut self, action: &Action) {
        let Some(list) = &mut self.media else {
            self.focus = Focus::Chat;
            return;
        };
        // ^ With a next page the line after the items is `Load more`: one cursor, Enter on it.
        let last = (list.items.len() + usize::from(list.next.is_some())).saturating_sub(1);
        match keys::lookup(Screen::Media, &keys::Ctx::default(), action) {
            Some(Cmd::Back) => {
                self.media = None;
                self.focus = Focus::Chat;
            }
            Some(Cmd::Next) => list.selected = (list.selected + 1).min(last),
            Some(Cmd::Prev) => list.selected = list.selected.saturating_sub(1),
            Some(Cmd::Newest) => list.selected = last,
            Some(Cmd::Top) => list.selected = 0,
            Some(Cmd::FilterKind) => {
                list.step_kind();
                self.read_media(false);
            }
            Some(Cmd::FilterTask) => {
                list.step_task();
                self.read_media(false);
            }
            Some(Cmd::Open) if list.selected == list.items.len() && list.next.is_some() => {
                self.read_media(true)
            }
            Some(Cmd::Open) => self.open_media_item(),
            Some(Cmd::OpenFile) => self.open_media_file(),
            _ => {}
        }
    }

    /// Enter: the selected item's details in place of the list, where its file is.
    fn open_media_item(&mut self) {
        let Some(item) = self
            .media
            .as_ref()
            .and_then(|list| list.items.get(list.selected))
        else {
            return;
        };
        let lines = self.media_details(item);
        self.file = Some(FileView {
            name: item.path.clone().unwrap_or_else(|| item.text.clone()),
            lines,
            diff: false,
            scroll: 0,
            max_scroll: Cell::new(0),
        });
        self.focus = Focus::File;
    }

    /// Where an image a message shows is: the main checkout's, or an open task's working copy.
    fn image_path(&self, task: Option<u32>, relative: &str) -> Result<PathBuf, String> {
        let root = match task {
            None => self.main.clone(),
            Some(task) => store::TaskDir::open(&self.store, task)
                .and_then(|dir| dir.read_record())
                .map(|record| record.working_copy)
                .map_err(|error| format!("task #{task}: {error:#}"))?,
        };
        inside(&root, relative)
    }

    /// Where a media item's file is: a capture in its task's folder, a linked or uploaded file in
    /// the main checkout. None when it has no path.
    fn media_path(&self, item: &media::Item) -> Option<PathBuf> {
        let path = item.path.as_deref()?;
        match item.source {
            media::Source::Capture => store::TaskDir::open(&self.store, item.task?)
                .ok()
                .map(|dir| dir.file(path)),
            _ => Some(self.main.join(path)),
        }
    }

    /// `o` on a media item: its file in the system's viewer.
    fn open_media_file(&mut self) {
        let Some(item) = self
            .media
            .as_ref()
            .and_then(|list| list.items.get(list.selected))
        else {
            return;
        };
        let opened = match (self.media_path(item), item.gone) {
            (_, true) => Err("the file is gone".to_string()),
            (None, _) => Err("this item has no file".to_string()),
            (Some(path), false) => open_file::file(&path),
        };
        self.notice = Some(match opened {
            Ok(()) => ("Opened the file".into(), false),
            Err(error) => (error, true),
        });
    }

    /// What a media item is and where its file is: the TUI shows no pixels, so the path is the
    /// way to the file.
    fn media_details(&self, item: &media::Item) -> Vec<String> {
        let mut lines = vec![item.text.clone(), String::new()];
        let kind = match item.kind {
            Kind::Image => "image",
            Kind::Video => "video",
            Kind::Audio => "audio",
        };
        let from = match item.source {
            media::Source::Capture => format!(
                "look{}",
                item.task
                    .map_or(String::new(), |task| format!(" of task #{task}")),
            ),
            media::Source::File => format!("linked by {}", item.who),
            media::Source::Upload => format!("uploaded by {}", item.who),
        };
        lines.push(format!("{kind}, {from}"));
        lines.push(format!("posted {} ago", age(item.unix_ms)));
        match (self.media_path(item), item.gone) {
            (Some(path), false) => lines.push(format!("file: {}", path.display())),
            (_, true) => lines.push("removed: the file is gone".into()),
            _ => {}
        }
        lines
    }

    fn scroll_file(&mut self, delta: i32) {
        if let Some(file) = &mut self.file {
            file.scroll = file
                .scroll
                .saturating_add_signed(delta as isize)
                .min(file.max_scroll.get());
        }
    }

    fn open_find(&mut self) {
        self.focus = Focus::Find;
    }

    /// Read again at once for the find's words (`Window::Find`) when they changed.
    fn search(&mut self) {
        let words = self.find.value().trim().to_string();
        if words != self.searched {
            self.searched = words;
            self.read_again();
        }
    }

    fn close_find(&mut self) {
        self.find = InputState::new("/");
        self.reveal_due = false;
        self.focus = Focus::Chat;
        // ^ Back to the newest part: its read drops the old rows, and the scroll counted
        // lines of the find's read.
        if !self.searched.is_empty() {
            self.scroll_to(0);
        }
        self.search();
    }

    /// Read the store at the next poll, whatever the stamp says.
    fn read_again(&mut self) {
        self.stamp = None;
        self.read_now = true;
    }

    /// The matches of the find as the last frame drew the chat: (line, byte range).
    pub fn matches(&self) -> Found {
        let (lines, _) = self.wrapped(self.area.get().0);
        let mut cache = self.wrapped.borrow_mut();
        let cache = cache.as_mut().expect("`wrapped` filled the cache");
        let query = self.find.value();
        match &cache.found {
            Some((asked, found)) if asked == query => found.clone(),
            _ => {
                let found = Arc::new(crate::ui::task_chat::find_in(&lines, query));
                cache.found = Some((query.to_string(), found.clone()));
                found
            }
        }
    }

    /// The chat's lines at `width` and the line of the selected link: wrapped once per rows,
    /// width and link.
    pub fn wrapped(&self, width: usize) -> (Arc<Lines>, Option<usize>) {
        let from = self.first_laid();
        let mut cache = self.wrapped.borrow_mut();
        let card = self.selected_item().map(|item| item.id().to_string());
        let fresh = cache.as_ref().is_some_and(|cache| {
            (cache.width, cache.from) == (width, from)
                && cache.link == self.link
                && cache.marked == self.marked
                && cache.card == card
        });
        if !fresh {
            let (mut lines, mut selected) = (Lines::default(), None);
            let lit = self.selected_item().and_then(|item| self.card_row(item));
            let mut lit_start = None;
            for index in from..self.rows.len() {
                let row = self.layout(index, width);
                selected = selected.or(row.selected.map(|line| lines.len() + line));
                // ^ The selected card's row is lit across the width, as a selected task row is.
                if lit == Some(index) {
                    lit_start = Some(lines.len());
                    let mut row = (*row).clone();
                    crate::ui::task_chat::light(&mut row.lines, width);
                    lines.push(Arc::new(row));
                } else {
                    lines.push(row);
                }
            }
            selected = selected.or(lit_start);
            // ^ What no row owns ends the log, in a part of its own.
            let mut tail = crate::ui::task_chat::RowLayout::default();
            let base = lines.len();
            if let Some((_, words, held)) = self.replying() {
                let on = self.link == Some((REPLYING, 0));
                let (line, columns) = crate::ui::task_chat::replying_line(&words, on, !held, width);
                tail.lines.push(Line::raw(""));
                if on {
                    selected = selected.or(Some(base + tail.lines.len()));
                }
                tail.hits
                    .insert(tail.lines.len(), vec![(columns, (REPLYING, 0))]);
                tail.lines.push(line);
            }
            // ^ The lead's turn holds a message of this place: its working line ends the log.
            if let Some(words) = self.working() {
                tail.lines.push(Line::raw(""));
                tail.lines
                    .push(crate::ui::task_chat::working_line(&words, width));
            }
            // ^ The items that have no row of their own stand after the last row, set apart by a blank line.
            if self.items.iter().any(|item| self.card_row(item).is_none()) {
                tail.lines.push(Line::raw(""));
            }
            for (at, item) in self.items.iter().enumerate() {
                if self.card_row(item).is_none() {
                    let on = at == self.selected;
                    let card = crate::ui::task_chat::card_lines(item, on, width);
                    if on {
                        selected = selected.or(Some(base + tail.lines.len()));
                    }
                    tail.lines.extend(card);
                }
            }
            if !tail.lines.is_empty() {
                lines.push(Arc::new(tail));
            }
            *cache = Some(Wrapped {
                width,
                from,
                link: self.link,
                marked: self.marked,
                card,
                lines: Arc::new(lines),
                selected,
                found: None,
            });
        }
        let cache = cache.as_ref().expect("filled above");
        (cache.lines.clone(), cache.selected)
    }

    /// The first row of the window: the newest `want` rows, and every row from the selected link's
    /// or the marked one's; a find reads the whole conversation.
    pub fn laid_from(&self) -> usize {
        self.wrapped.borrow().as_ref().map_or(0, |cache| cache.from)
    }

    fn first_laid(&self) -> usize {
        let total = self.rows.len();
        if !self.find.value().is_empty() {
            return 0;
        }
        let mut from = total.saturating_sub(self.want.get().max(1));
        let reach = |at: Option<usize>| at.map_or(total, |at| at);
        if let Some((ms, _)) = self.link {
            from = from.min(reach(self.rows.iter().position(|row| row.unix_ms == ms)));
        }
        if let Some(id) = self.marked {
            from = from.min(reach(self.rows.iter().position(|row| row.id == Some(id))));
        }
        from
    }

    /// What the lead's turn is at; the working line is in the layout, so a new step redraws it.
    fn set_activity(&mut self, activity: Option<String>) {
        if activity != self.activity {
            self.activity = activity;
            self.forget_layout();
        }
    }

    /// The rows or what they show changed: the lines and the links are read again.
    fn forget_layout(&self) {
        self.wrapped.take();
        self.links_at.take();
    }

    /// The conversation's links, oldest first (`links`), kept until the rows change: the hints
    /// and every key read them.
    pub fn links(&self) -> Arc<Links> {
        self.links_at
            .borrow_mut()
            .get_or_insert_with(|| {
                let mut found = links(&self.rows, &self.bars, &self.opened);
                if let Some((key, ..)) = self.replying() {
                    found.push((REPLYING, 0, Target::Thread(key)));
                }
                Arc::new(found)
            })
            .clone()
    }

    /// The log's last line while the lead's turn holds a message of the place shown (the main
    /// chat or the open thread) and has not answered it (wsx-core `thread::reading`): who works,
    /// at what, and the spinner.
    pub fn working(&self) -> Option<String> {
        (self.busy && thread::reading(&self.all).contains(&self.thread.as_deref())).then(|| {
            let doing = self.activity.as_deref().unwrap_or("thinking");
            format!("{} is working: {doing}{SPINNING}", self.who())
        })
    }

    /// The main chat's last line while the lead's turn answers in threads and not here
    /// (wsx-core `thread::replying`): the thread it opens and its words.
    fn replying(&self) -> Option<(String, String, bool)> {
        if self.thread.is_some() {
            return None;
        }
        let replying = thread::replying(&self.all).filter(|replying| self.busy || replying.held)?;
        let more = match replying.more {
            0 => String::new(),
            more => format!(" +{more}"),
        };
        // ^ A thread the usage limit holds: the wait in place of the spinner (`replying_line`).
        let words = if replying.held {
            format!(
                "↳ ◷ {} · waits in thread “{}”{more}",
                self.who(),
                replying.title
            )
        } else {
            format!("↳ {} · in thread “{}”{more}", self.who(), replying.title)
        };
        Some((replying.thread, words, replying.held))
    }

    /// Whether older rows are not laid out: the chat is longer than its window.
    pub fn partial(&self) -> bool {
        self.wrapped
            .borrow()
            .as_ref()
            .is_some_and(|cache| cache.from > 0)
    }

    /// The owner's skills by name, as the `/` list has them.
    pub(crate) fn skill_names(&self) -> Vec<String> {
        self.mentions.skill_names(&self.main)
    }

    /// Row `index` as lines at `width`: from the cache while nothing it shows changed.
    fn layout(&self, index: usize, width: usize) -> Arc<crate::ui::task_chat::RowLayout> {
        use std::hash::{Hash, Hasher};
        let row = &self.rows[index];
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        width.hash(&mut hasher);
        match self.digests.get(index) {
            Some(digest) => digest.hash(&mut hasher),
            None => format!("{row:?}").hash(&mut hasher),
        }
        // ^ What a row's lines also hold: the row above (a blank line parts them), its selected
        // link, the marked heading, the open diagrams and notes, its thread's bar.
        index
            .checked_sub(1)
            .map(|at| format!("{:?}{}", self.rows[at].kind, self.rows[at].queued))
            .hash(&mut hasher);
        self.link
            .filter(|(ms, _)| *ms == row.unix_ms)
            .hash(&mut hasher);
        (self.marked.is_some() && row.id == self.marked).hash(&mut hasher);
        let mut opened: Vec<&String> = self
            .opened
            .iter()
            .filter(|key| key.starts_with(&row.key))
            .collect();
        opened.sort();
        opened.hash(&mut hasher);
        self.bars.get(&row.key).hash(&mut hasher);
        (self.pictures.len(), self.picture_rows.get()).hash(&mut hasher);
        let head = (index == 0).then(|| self.head()).flatten();
        head.hash(&mut hasher);
        let key = hasher.finish();
        let mut layouts = self.layouts.borrow_mut();
        if let Some(found) = layouts.get(&key) {
            return found.clone();
        }
        // ^ Rows that came and went leave their lines behind: the cache starts again when it
        // holds many windows' worth.
        if layouts.len() > 4 * self.want.get().min(self.rows.len()).max(256) {
            layouts.clear();
        }
        let mut made = crate::ui::task_chat::row_lines(
            &self.rows,
            index,
            width,
            self.link,
            self.marked,
            &self.opened,
            &self.bars,
            &self.skill_names(),
            &self.leads,
            crate::ui::chat_picture::Pictures {
                bitmaps: &self.pictures,
                rows: self.picture_rows.get(),
            },
        );
        // ^ The head is the first lines of the first row: the lines under it move down by it.
        if let Some(head) = head {
            let mut top = head.lines(width);
            let by = top.len();
            top.append(&mut made.lines);
            made.lines = top;
            made.selected = made.selected.map(|line| line + by);
            made.hits = made
                .hits
                .into_iter()
                .map(|(line, hits)| (line + by, hits))
                .collect();
        }
        let made = Arc::new(made);
        self.laid.set(self.laid.get() + 1);
        layouts.insert(key, made.clone());
        made
    }

    /// Move `delta` matches, newer for +1, wrapping, and show the match.
    fn step(&mut self, delta: isize) {
        let count = self.matches().len();
        if count > 0 {
            let at = self.found.min(count - 1) as isize;
            self.found = (at + delta).rem_euclid(count as isize) as usize;
        }
        self.reveal();
    }

    /// The scroll a frame draws, from the rows' `lines` laid out from row `from`, `height` lines
    /// in view: the one `scroll` holds, unless the owner has not moved since the last frame, then
    /// the one that keeps the same line of the same row at the top while rows come, grow or
    /// shrink around it. The frame's top line is then the next frame's anchor.
    pub fn place(&self, lines: &Lines, from: usize, height: usize, most: usize) -> usize {
        let mut view = self.view.borrow_mut();
        let rows = self.rows.len().saturating_sub(from);
        let held = view
            .take()
            .filter(|anchor| anchor.scroll == self.scroll && self.scroll > 0)
            .and_then(|anchor| {
                let part = self.rows[from..]
                    .iter()
                    .position(|row| row.key == anchor.key)?;
                let top = lines.start_of(part)?
                    + (lines.lead(part) + anchor.offset)
                        .min(lines.part_len(part).saturating_sub(1));
                Some(lines.len().saturating_sub(top + height))
            });
        let scroll = held.unwrap_or(self.scroll).min(most);
        if scroll > 0 {
            let top = lines.len().saturating_sub(height + scroll);
            if let Some((part, offset)) = lines.part_at(top).filter(|(part, _)| *part < rows) {
                *view = Some(Anchor {
                    key: self.rows[from + part].key.clone(),
                    offset: offset.saturating_sub(lines.lead(part)),
                    scroll: self.scroll,
                    drawn: scroll,
                });
            }
        }
        self.drawn.set(scroll);
        scroll
    }

    /// Scroll so the current match sits mid-chat; `found` past the end means the newest.
    fn reveal(&mut self) {
        let matches = self.matches();
        let Some(last) = matches.len().checked_sub(1) else {
            self.reveal_due = !self.find.value().is_empty();
            return;
        };
        self.reveal_due = false;
        self.found = self.found.min(last);
        let total = self.wrapped(self.area.get().0).0.len();
        self.center(matches[self.found].0, total);
    }

    /// Scroll so `line` of `total` sits mid-chat.
    fn center(&mut self, line: usize, total: usize) {
        let height = usize::from(self.area.get().1);
        // ^ `scroll` counts lines up from the newest: the line's distance from the end, less half the chat.
        let below = total.saturating_sub(line + 1);
        let scroll = below.saturating_sub(height / 2);
        self.scroll_to(scroll.min(total.saturating_sub(height)));
    }
}

/// A hash of `text`: what a row's layout is kept by.
fn digest(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// How long ago `unix_ms` was, in one short word: 5m, 3h, 2d.
pub(crate) fn age(unix_ms: u64) -> String {
    let minutes = wsx_core::task::now_unix_ms().saturating_sub(unix_ms) / 60_000;
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=2879 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

#[cfg(test)]
mod bench;
#[cfg(test)]
mod view_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use wsx_core::task::chat::{chat_rows, Names};

    /// A file that is not text opens as a line a reader can act on: its size in a unit that is not
    /// zero for a small file, and where it is.
    #[test]
    fn a_binary_file_is_told_by_size_and_place() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.bin"), [0u8; 700]).unwrap();
        std::fs::write(dir.path().join("big.bin"), vec![0u8; 3 * 1024 * 1024]).unwrap();
        let notice = |name| match read_file(dir.path(), name).unwrap() {
            Opened::Elsewhere(notice) => notice,
            Opened::Lines(_) => panic!("{name} is text"),
        };
        let small = notice("x.bin");
        assert!(
            small.starts_with("files/x.bin is not text (700 B); it is at "),
            "{small}"
        );
        assert!(small.contains("x.bin") && small.contains('/'), "{small}");
        assert!(notice("big.bin").contains("(3.0 MB)"));
    }

    /// A look's pictures are file paths in the TUI: each right after its paragraph, in the order
    /// the look stored; a look stored without parts keeps its words first.
    #[test]
    fn a_looks_picture_path_follows_its_paragraph() {
        use wsx_core::task::pictures::Part;
        let part = |text: &str| Part::Text { text: text.into() };
        let shot = |name: &str| Part::Picture { name: name.into() };
        let mut row = ChatRow::line("look".into(), 1, "one\n\ntwo".into());
        row.pictures = vec!["a.png".into(), "b.png".into()];
        let path = |name: &str| format!("/t/{name}");
        assert_eq!(
            with_picture_paths(&row, path),
            "one\n\ntwo\n/t/a.png\n/t/b.png"
        );
        row.parts = vec![part("one"), shot("a.png"), part("two"), shot("b.png")];
        assert_eq!(
            with_picture_paths(&row, path),
            "one\n/t/a.png\n\ntwo\n/t/b.png"
        );
    }

    /// A chat of `count` short messages by the owner, drawn at 60x20 by `draw`.
    pub(super) fn short_chat(count: u64) -> (ChatScreen, Vec<ChatEntry>) {
        let log: Vec<ChatEntry> = (1..=count)
            .map(|id| {
                serde_json::from_value(serde_json::json!({ "unix_ms": 100 + id, "kind": "message",
                    "id": id, "from": "owner", "text": format!("message {id}") }))
                .unwrap()
            })
            .collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        (chat, log)
    }

    pub(super) fn drawn(chat: &ChatScreen, areas: &crate::chat_areas::Areas) -> Vec<String> {
        let mut screen =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 20)).unwrap();
        screen
            .draw(|frame| crate::ui::task_chat::render(frame, frame.area(), chat, areas))
            .unwrap();
        let buffer = screen.backend().buffer();
        (0..20)
            .map(|y| (0..60).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    /// The top line of the view stays where it is while rows come after it, and a view at the
    /// newest line follows them; a move after that starts from what was drawn.
    #[test]
    fn a_view_scrolled_up_holds_its_top_row_while_new_rows_come() {
        let (mut chat, mut log) = short_chat(40);
        let areas = crate::chat_areas::Areas::default();
        areas.composer_lines.set(5);
        areas.window_margin.set(40);
        drawn(&chat, &areas);
        chat.scroll_by(30);
        let before = drawn(&chat, &areas);
        let more = |log: &mut Vec<ChatEntry>, id: u64| {
            log.push(
                serde_json::from_value(serde_json::json!({ "unix_ms": 100 + id, "kind": "message",
                    "id": id, "from": "owner", "text": format!("message {id}") }))
                .unwrap(),
            );
        };
        for id in 41..=43 {
            more(&mut log, id);
        }
        let refs: Vec<&ChatEntry> = log.iter().collect();
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        // ^ The chip on the last row counts the lines below, which is what grew.
        let unchipped = |rows: Vec<String>| -> Vec<String> {
            rows.into_iter()
                .map(|row| row.split('↓').next().unwrap_or_default().to_string())
                .collect()
        };
        assert_eq!(
            unchipped(drawn(&chat, &areas)),
            unchipped(before.clone()),
            "rows after the view move nothing in it"
        );
        // ^ The scroll the owner moves on is the one drawn: one line more is one line up.
        chat.scroll_by(1);
        let up = drawn(&chat, &areas);
        assert_ne!(up, before);
        assert_eq!(
            up[3..15],
            before[2..14],
            "one line up shifts the view by one line"
        );
        // ^ At the newest line the view follows the rows that come.
        chat.scroll_by(-1_000);
        assert_eq!(chat.scroll, 0);
        let last = |lines: &[String]| lines.iter().any(|line| line.contains("message 43"));
        assert!(last(&drawn(&chat, &areas)));
        more(&mut log, 44);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        assert!(drawn(&chat, &areas)
            .iter()
            .any(|line| line.contains("message 44")));
    }

    /// A link step lays out and rebuilds nothing but the rows whose selection changed: the others
    /// are the very layouts of the frame before.
    #[test]
    fn a_link_step_keeps_the_layouts_of_the_other_rows() {
        let (mut chat, _) = short_chat(20);
        let width = 58;
        chat.want.set(100);
        let kept: Vec<_> = (0..chat.rows.len())
            .map(|at| chat.layout(at, width))
            .collect();
        chat.wrapped(width);
        chat.link = Some((chat.rows[5].unix_ms, 0));
        chat.wrapped(width);
        let same = |at: usize| Arc::ptr_eq(&kept[at], &chat.layout(at, width));
        assert!(
            same(0) && same(10) && same(19),
            "rows apart from the link keep their layouts"
        );
    }

    /// `(t)hreads` inside a thread that has tasks lists those tasks (the owner's turn first) and Enter opens
    /// the task's page; in the chat it is the Threads list, where such a task is no row of its own but a chip.
    #[test]
    fn threads_inside_a_thread_lists_its_tasks() {
        use wsx_core::task::needs::{TopicTask, Word};
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            serde_json::json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let task = |id, word| TopicTask {
            id,
            title: format!("Task {id}"),
            word,
            since_unix_ms: 130,
            ended: None,
            topic: Thread::Reply(2),
        };
        let tasks = [task(5, Word::InProgress), task(6, Word::Stopped)];
        thread::arrange(&mut rows, &[], &[], &tasks, 200, 3);
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.thread_rows = rows.clone();
        chat.all = rows;
        chat.show_rows();
        chat.focus = Focus::Chat;
        // ^ In the chat: the Threads list holds the thread, not its tasks.
        chat.key(&Action::InputChar('t'));
        assert!(chat.threads.is_some() && chat.threads_of.is_none());
        let listed: Vec<&str> = thread_list(&chat.thread_rows, false)
            .0
            .iter()
            .map(|row| row.key.as_str())
            .collect();
        assert_eq!(listed, ["reply-2"]);
        chat.key(&Action::InputEscape);
        // ^ In the thread: its tasks, the stopped one first; the second is selected and opens.
        chat.thread = Some("reply-2".into());
        chat.key(&Action::InputChar('t'));
        assert_eq!(chat.threads_of.as_deref(), Some("reply-2"));
        assert_eq!(chat.open_tasks().unwrap()[0].id, 6);
        chat.key(&Action::InputChar('j'));
        chat.key(&Action::Select);
        assert_eq!(chat.thread.as_deref(), Some("task-5"));
        assert!(chat.threads.is_none() && chat.threads_of.is_none());
        assert_eq!(chat.focus, Focus::Chat);
    }

    /// A chat of `ChatScreen::new` with these as the owner's messages, and a `speak` that
    /// refuses or takes the message without starting a lead.
    fn chat_that_said(said: &[&str], speak: Speak) -> ChatScreen {
        let log: Vec<ChatEntry> = said
            .iter()
            .enumerate()
            .map(|(n, text)| {
                serde_json::from_value(serde_json::json!({
                    "unix_ms": 1000 + n, "kind": "message", "id": n + 1, "from": "owner", "text": text,
                }))
                .unwrap()
            })
            .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        chat.speak = speak;
        chat.focus = Focus::Compose;
        chat.area.set((40, 10));
        chat
    }

    fn type_in(chat: &mut ChatScreen, text: &str) {
        for c in text.chars() {
            chat.key(&Action::InputChar(c));
        }
    }

    fn answer(ok: bool) -> Speak {
        if ok {
            |_, _, _, _, _, _| Ok(response(true))
        } else {
            |_, _, _, _, _, _| Ok(response(false))
        }
    }

    fn response(ok: bool) -> ChatResponse {
        ChatResponse {
            ok,
            id: None,
            busy: false,
            message: "no lead".into(),
            binary: None,
        }
    }

    fn settle(chat: &mut ChatScreen) {
        let started = Instant::now();
        while chat.acting.is_some() {
            assert!(started.elapsed() < Duration::from_secs(20), "no answer");
            chat.poll(Due::default());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Enter on a typed message empties the box at once; a send the chat refuses gives its words,
    /// quote and files back, and one it takes leaves the box empty.
    #[test]
    fn enter_empties_the_box_and_a_refused_send_gives_it_all_back() {
        let tmp = tempfile::tempdir().unwrap();
        // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
        unsafe { std::env::set_var("WSX_HOME", tmp.path()) };
        let site = tmp.path().join("config/web");
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(
            site.join("wsx.toml"),
            include_str!("../../../docs/examples/wsx.site.toml").replace("<tailnet>", "example"),
        )
        .unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            site.join("wsx.toml"),
            std::os::unix::fs::PermissionsExt::from_mode(0o600),
        )
        .unwrap();
        let mut chat = chat_that_said(&[], answer(true));
        type_in(&mut chat, "hello lead");
        chat.key(&Action::Select);
        assert_eq!(chat.composer.value(), "");
        settle(&mut chat);
        assert_eq!(chat.composer.value(), "");
        assert_eq!(chat.notice, Some(("Sent".into(), false)));

        let mut chat = chat_that_said(&[], answer(false));
        chat.answering = Some(Quote::Entry(7));
        chat.key(&Action::Paste("long words\n".repeat(40)));
        assert_eq!(chat.files.len(), 1, "{:?}", chat.notice);
        type_in(&mut chat, "hello lead");
        chat.key(&Action::Select);
        assert_eq!(chat.composer.value(), "");
        assert!(chat.files.is_empty() && chat.answering.is_none());
        settle(&mut chat);
        assert_eq!(chat.composer.value(), "hello lead");
        assert_eq!(chat.answering, Some(Quote::Entry(7)));
        assert_eq!(chat.files.len(), 1);
        assert!(chat.notice.is_some_and(|(_, failed)| failed));
    }

    /// Up on the first line of the text shows the owner's previous message of the log, Down goes
    /// forward and at the end back to the draft; the history stops at both ends.
    #[test]
    fn up_and_down_walk_the_owners_messages_and_keep_the_draft() {
        let mut chat = chat_that_said(&["first", "second", "third"], answer(true));
        type_in(&mut chat, "my draft");
        let shown = |chat: &ChatScreen| chat.composer.value().to_string();
        for want in ["third", "second", "first", "first"] {
            chat.key(&Action::NavigateUp);
            assert_eq!(shown(&chat), want);
        }
        for want in ["second", "third", "my draft", "my draft"] {
            chat.key(&Action::NavigateDown);
            assert_eq!(shown(&chat), want);
        }
        // ^ In an empty box Up recalls too; a recalled message is sent as any text.
        chat.key(&Action::InputBackspace);
        assert_eq!(shown(&chat), "my draf");
        chat.composer = InputState::new("> ");
        chat.key(&Action::NavigateUp);
        assert_eq!(shown(&chat), "third");
        // ^ A new line in a recalled message is an edit: Down keeps it, the draft is not put back.
        chat.key(&Action::InputNewline);
        type_in(&mut chat, "more");
        chat.key(&Action::NavigateDown);
        assert_eq!(shown(&chat), "third\nmore");
    }

    /// The editing keys act on the message line by its lines and words, and a paste keeps its
    /// lines.
    #[test]
    fn the_message_line_edits_by_line_and_word_and_a_paste_keeps_its_lines() {
        use crate::action::Edit::*;
        fn edit(chat: &mut ChatScreen, edit: crate::action::Edit) {
            chat.key(&Action::InputEdit(edit));
        }
        let mut chat = chat_that_said(&[], answer(true));
        chat.key(&Action::Paste("alpha beta\r\ngamma delta\n\n".into()));
        assert_eq!(chat.composer.value(), "alpha beta\ngamma delta");
        edit(&mut chat, DeleteWord);
        assert_eq!(chat.composer.value(), "alpha beta\ngamma ");
        edit(&mut chat, LineStart);
        assert_eq!(chat.composer.cursor, 11);
        edit(&mut chat, WordRight);
        edit(&mut chat, WordRight);
        edit(&mut chat, DeleteToStart);
        assert_eq!(chat.composer.value(), "alpha beta\n");
        edit(&mut chat, WordLeft);
        assert_eq!(chat.composer.cursor, 6);
        edit(&mut chat, DeleteToEnd);
        assert_eq!(chat.composer.value(), "alpha \n");
        edit(&mut chat, DeleteToEnd);
        assert_eq!(chat.composer.value(), "alpha ");
        edit(&mut chat, LineEnd);
        assert_eq!(chat.composer.cursor, 6);
    }

    /// In a multi-line text the keys move the cursor between its lines; history starts on the
    /// first line, and forward on the last.
    #[test]
    fn up_and_down_move_between_the_lines_of_a_multi_line_text() {
        let mut chat = chat_that_said(&["old"], answer(true));
        type_in(&mut chat, "one");
        chat.key(&Action::InputNewline);
        type_in(&mut chat, "two2");
        chat.key(&Action::InputNewline);
        type_in(&mut chat, "3");
        chat.key(&Action::NavigateUp);
        assert_eq!(chat.composer.value(), "one\ntwo2\n3");
        assert_eq!(chat.composer.cursor, 5);
        // ^ The column is the drawn one: the first row starts after the prompt, so column 1 of the
        // row below is under the prompt and the cursor goes to the line's start.
        chat.key(&Action::NavigateUp);
        assert_eq!(chat.composer.cursor, 0);
        chat.key(&Action::NavigateUp);
        assert_eq!(chat.composer.value(), "old");
        chat.key(&Action::NavigateDown);
        assert_eq!(chat.composer.value(), "one\ntwo2\n3");
        chat.key(&Action::NavigateUp);
        assert_eq!(chat.composer.cursor, 5);
        chat.key(&Action::NavigateDown);
        assert_eq!(chat.composer.cursor, 10);
        chat.key(&Action::NavigateDown);
        assert_eq!(chat.composer.value(), "one\ntwo2\n3");
    }

    /// Scrolling to the top of what is loaded reads the page above it from the log, back to the
    /// first message, and the lines in view stay where they are.
    #[test]
    fn scrolling_past_the_loaded_top_reads_older_entries_and_the_view_stays() {
        let _tmp_home = tempfile::tempdir().unwrap();
        let home = _tmp_home.path().to_path_buf();
        let main = home.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
        unsafe { std::env::set_var("WSX_HOME", &home) };
        let dir = ChatDir::open_as(&store::project_id("demo", &main), "paging").unwrap();
        for id in 1..=450 {
            let message = serde_json::json!({ "kind": "message", "id": id, "from": "owner",
                                              "text": format!("message {id}") });
            dir.append(serde_json::from_value(message).unwrap())
                .unwrap();
        }
        let mut chat = ChatScreen::new("demo".into(), main, Some("paging".into()));
        let wait = |chat: &mut ChatScreen, done: &dyn Fn(&ChatScreen) -> bool| {
            let started = Instant::now();
            while !done(chat) {
                assert!(started.elapsed() < Duration::from_secs(20), "no read");
                chat.poll(Due::default());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut chat, &|chat| chat.loaded);
        let areas = crate::chat_areas::Areas::default();
        areas.composer_lines.set(5);
        areas.window_margin.set(40);
        areas.page_entries.set(100);
        let mut screen =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 20)).unwrap();
        let mut draw = |chat: &ChatScreen| -> Vec<String> {
            screen
                .draw(|frame| crate::ui::task_chat::render(frame, frame.area(), chat, &areas))
                .unwrap();
            let buffer = screen.backend().buffer();
            (0..20)
                .map(|y| (0..60).map(|x| buffer[(x, y)].symbol()).collect())
                .collect()
        };
        let first = |chat: &ChatScreen| chat.rows.first().and_then(|row| row.id);
        draw(&chat);
        assert_eq!(first(&chat), Some(251), "the newest {} entries", 200);
        // ^ Page keys up to the top of what is loaded.
        while chat.older.pending.is_none() {
            chat.scroll_by(100);
            draw(&chat);
        }
        let before = draw(&chat);
        assert!(
            before.iter().any(|line| line.contains("message 251")),
            "{before:#?}"
        );
        wait(&mut chat, &|chat| chat.older.pending.is_none());
        assert_eq!(first(&chat), Some(151), "one page of `page_entries` older");
        assert_eq!(draw(&chat), before, "the lines in view stay");
        // ^ A later read of the newest part keeps what was paged in.
        let loaded = chat.rows.len();
        chat.stamp = None;
        chat.read_now = true;
        wait(&mut chat, &|chat| chat.stamp.is_some());
        assert_eq!(chat.rows.len(), loaded);
        // ^ And on to the first message of the log.
        let started = Instant::now();
        while first(&chat) != Some(1) {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "{:?}",
                first(&chat)
            );
            chat.scroll_by(100);
            draw(&chat);
            chat.poll(Due::default());
        }
        assert_eq!(chat.rows.len(), 450);
    }

    /// A private chat's changes are an item: Enter lists its files and patches, `A` and `D` ask
    /// first, and `y` applies what was shown or drops the copy.
    #[test]
    fn a_private_chats_changes_are_listed_then_applied_or_dropped_by_key() {
        use wsx_core::task::chats;
        let _tmp_home = tempfile::tempdir().unwrap();
        let home = _tmp_home.path().to_path_buf();
        let main = home.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
        unsafe { std::env::set_var("WSX_HOME", &home) };
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                .arg(&main)
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(main.join("run.sh"), "echo start\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "start"]);
        let project = store::project_id("demo", &main);
        chats::create(&project, "secret", None, None, false).unwrap();
        let dir = chats::open_chat("secret").unwrap();
        let (copy, _) = private_copy::ensure(&dir, &main).unwrap().unwrap();
        std::fs::write(copy.join("run.sh"), "echo new\n").unwrap();
        std::fs::write(copy.join("note.md"), "note\n").unwrap();
        let in_main = || std::fs::read_to_string(main.join("run.sh")).unwrap();

        let mut chat = ChatScreen::new("demo".into(), main.clone(), Some("secret".into()));
        let wait = |chat: &mut ChatScreen, done: &dyn Fn(&ChatScreen) -> bool| {
            let started = Instant::now();
            while !done(chat) {
                assert!(started.elapsed() < Duration::from_secs(20), "no read");
                chat.poll(Due::default());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let shown = |chat: &ChatScreen| match chat.items.first() {
            Some(Item::Copy(changes)) => Some((changes.files.len(), changes.seal.clone())),
            _ => None,
        };
        let key = |chat: &mut ChatScreen, key: char| chat.key(&Action::InputChar(key));
        wait(&mut chat, &|chat| shown(chat).is_some());
        chat.focus = Focus::Chat;
        let (files, seal) = shown(&chat).unwrap();
        assert_eq!(files, 2);

        chat.key(&Action::Select);
        assert_eq!(chat.focus, Focus::File);
        let listed = &chat.file.as_ref().unwrap().lines;
        for part in ["note.md", "run.sh", "+echo new", "-echo start"] {
            assert!(listed.iter().any(|line| line.contains(part)), "{listed:?}");
        }
        chat.key(&Action::InputEscape);
        assert_eq!(chat.focus, Focus::Chat);

        // ^ A drop is a capital: a mistyped `d` does nothing to the project; `n` writes nothing.
        key(&mut chat, 'd');
        assert!(!matches!(chat.focus, Focus::ConfirmCopy { .. }));
        key(&mut chat, 'a');
        let asked = Focus::ConfirmCopy { apply: true, seal };
        assert_eq!(chat.focus, asked);
        key(&mut chat, 'n');
        assert_eq!(
            (&chat.focus, in_main().as_str()),
            (&Focus::Chat, "echo start\n")
        );

        // ^ The copy moves while the question waits: `y` writes nothing.
        key(&mut chat, 'a');
        std::fs::write(copy.join("run.sh"), "echo later\n").unwrap();
        key(&mut chat, 'y');
        wait(&mut chat, &|chat| chat.notice.is_some());
        assert!(chat.notice.take().unwrap().1, "refused");
        assert_eq!(in_main(), "echo start\n");

        let before = asked;
        wait(&mut chat, &|chat| {
            shown(chat).is_some_and(|(_, seal)| before != Focus::ConfirmCopy { apply: true, seal })
        });
        key(&mut chat, 'a');
        key(&mut chat, 'y');
        wait(&mut chat, &|chat| {
            chat.notice.is_some() && shown(chat).is_none()
        });
        assert!(!chat.notice.take().unwrap().1, "applied");
        assert_eq!(in_main(), "echo later\n");
        assert!(main.join("note.md").exists() && !private_copy::exists(&dir));

        let (copy, _) = private_copy::ensure(&dir, &main).unwrap().unwrap();
        std::fs::write(copy.join("run.sh"), "echo unwanted\n").unwrap();
        chat.stamp = None;
        chat.read_now = true;
        wait(&mut chat, &|chat| shown(chat).is_some());
        key(&mut chat, 'D');
        assert!(matches!(
            chat.focus,
            Focus::ConfirmCopy { apply: false, .. }
        ));
        key(&mut chat, 'y');
        wait(&mut chat, &|chat| {
            chat.notice.is_some() && shown(chat).is_none()
        });
        assert_eq!(in_main(), "echo later\n");
        assert!(!private_copy::exists(&dir));
    }

    /// The TUI draws wsx-core's threads: the chat leaves a thread's replies out and shows the
    /// root's bar, a link; Enter on it shows the thread, Esc the chat again.
    /// A chat of 20,000 messages lays out the window, not the conversation: the first frame, a
    /// scroll and a link step each lay out only the rows they need (`laid` counts the rows laid
    /// out), and the times are printed (`-- --nocapture`).
    #[test]
    fn a_long_chat_lays_out_only_the_rows_in_view_and_what_changed() {
        let log: Vec<ChatEntry> = (0..20_000)
            .map(|n| {
                let text = match n % 50 {
                    0 => format!("message {n} see #7 and [the notes](https://example.com/{n})"),
                    _ => format!("message {n}: **bold** and `code` words that wrap around the line a little"),
                };
                serde_json::from_value(serde_json::json!({
                    "unix_ms": 1000 + n, "kind": "message", "id": n + 1, "from": "owner", "text": text,
                }))
                .unwrap()
            })
            .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let started = Instant::now();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        let rows = started.elapsed();
        let (width, height, margin) = (78, 28u16, 40);
        chat.area.set((width, height));
        let started = Instant::now();
        chat.want.set(usize::from(height) + margin);
        let (lines, _) = chat.wrapped(width);
        let first_frame = started.elapsed();
        assert_eq!(
            chat.laid.get(),
            usize::from(height) + margin,
            "the first frame lays out the window"
        );
        assert!(lines.len() >= usize::from(height));
        // ^ A scroll of 100 lines asks for 100 rows more: those are laid out, the others are kept.
        let started = Instant::now();
        chat.scroll = 100;
        chat.want.set(100 + usize::from(height) + margin);
        chat.wrapped(width);
        let scrolled = started.elapsed();
        assert_eq!(chat.laid.get(), 100 + usize::from(height) + margin);
        let again = chat.laid.get();
        chat.wrapped(width);
        assert_eq!(chat.laid.get(), again, "the same frame lays out nothing");
        // ^ `[` selects the newest link: its row alone changes. `[` again moves to the next one
        // older: the row it leaves and the row it reaches change, nothing else.
        chat.scroll = 0;
        chat.want.set(usize::from(height) + margin);
        chat.wrapped(width);
        let before = chat.laid.get();
        let started = Instant::now();
        assert!(chat.key(&Action::InputChar('[')));
        chat.wrapped(width);
        let first_link = started.elapsed();
        let first_cost = chat.laid.get() - before;
        let before = chat.laid.get();
        let started = Instant::now();
        assert!(chat.key(&Action::InputChar('[')));
        chat.wrapped(width);
        let link_step = started.elapsed();
        let step_cost = chat.laid.get() - before;
        eprintln!(
            "20000 messages: rows read {rows:?}, first frame {first_frame:?} ({} rows laid), scroll 100 {scrolled:?}, first link {first_link:?} ({first_cost} rows), link step {link_step:?} ({step_cost} rows)",
            usize::from(height) + margin
        );
        assert!(
            first_cost <= 3 && step_cost <= 3,
            "a link step lays out the rows it changed: {first_cost}, {step_cost}"
        );
        assert!(
            chat.laid.get() < 400,
            "nothing laid out the other rows: {}",
            chat.laid.get()
        );
    }

    /// Scrolling past what is laid out lays out the older rows, and the line in view stays put:
    /// a scroll counts from the newest line, so more rows above change nothing below.
    #[test]
    fn scrolling_past_the_laid_out_top_lays_out_older_rows_and_the_view_stays() {
        let log: Vec<ChatEntry> = (0..600)
            .map(|n| {
                serde_json::from_value(serde_json::json!({
                    "unix_ms": 1000 + n, "kind": "message", "id": n + 1, "from": "owner", "text": format!("message {n}"),
                }))
                .unwrap()
            })
            .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        let (width, height) = (78, 20usize);
        let text = |chat: &ChatScreen, scroll: usize| -> Vec<String> {
            let (lines, _) = chat.wrapped(width);
            let end = lines.len() - scroll;
            lines
                .slice(end.saturating_sub(height), end)
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect()
                })
                .collect()
        };
        chat.want.set(height + 40);
        let newest = text(&chat, 0);
        assert!(
            chat.partial() && chat.laid.get() == height + 40,
            "only the window is laid out"
        );
        // ^ The view at a scroll near the laid-out top, then the same scroll with every row laid out.
        let laid_lines = chat.wrapped(width).0.len();
        let near_top = laid_lines - height - 3;
        let before = text(&chat, near_top);
        chat.want.set(usize::MAX);
        assert_eq!(
            text(&chat, near_top),
            before,
            "older rows laid out leave the view as it was"
        );
        assert_eq!(text(&chat, 0), newest);
        assert!(
            !chat.partial() && chat.laid.get() == 600,
            "all rows are laid out now"
        );
        // ^ `g` goes to the oldest line of all of it.
        chat.want.set(height + 40);
        chat.area.set((width, height as u16));
        chat.max_scroll.set(usize::MAX);
        assert!(chat.key(&Action::InputEdit(crate::action::Edit::LineStart)));
        let total = chat.wrapped(width).0.len();
        let oldest = text(&chat, total - height);
        assert!(
            oldest.iter().any(|line| line.contains("message 0")),
            "{oldest:?}"
        );
    }

    #[test]
    fn a_replys_thread_card_opens_that_thread() {
        let log: ChatEntry = serde_json::from_value(serde_json::json!(
            { "unix_ms": 100, "kind": "reply", "id": 5, "answers": [], "text": "Merged.", "about": "reply-9" }
        ))
        .unwrap();
        let rows = chat_rows(&[&log], &[], &[], &[], &Names { own: "Atlas" });
        let found = links(&rows, &HashMap::new(), &HashSet::new());
        assert_eq!(found, [(100, 0, Target::Thread("reply-9".into()))]);
    }

    /// The log ends with the lead's working line while its turn holds a message of the place
    /// shown, and with none when the turn is on a thread's message and this is the main chat.
    #[test]
    fn the_log_ends_with_a_working_line_where_the_lead_holds_a_message() {
        let mut chat = chat_that_said(&["status?", "and in the thread"], answer(true));
        chat.name = "Atlas".into();
        let read = |chat: &mut ChatScreen, id: u64, thread: Option<&str>| {
            let row = chat.all.iter_mut().find(|row| row.id == Some(id)).unwrap();
            row.message_state = Some(thread::MessageState::Read);
            row.thread = thread.map(Into::into);
        };
        assert_eq!(chat.working(), None);
        chat.busy = true;
        assert_eq!(
            chat.working(),
            None,
            "a turn that holds no message of this place"
        );
        read(&mut chat, 1, None);
        assert_eq!(
            chat.working().map(|words| words.replace(SPINNING, "")),
            Some("Atlas is working: thinking".into())
        );
        let (lines, _) = chat.wrapped(80);
        let last: String = lines
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert!(last.starts_with("Atlas is working"), "{last}");
        let last = |chat: &ChatScreen| -> String {
            let (lines, _) = chat.wrapped(80);
            lines
                .last()
                .unwrap()
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        };
        assert!(last(&chat).contains("working: thinking"), "{}", last(&chat));
        // ^ The log's line follows the lead's steps: the layout is kept between reads, so a step must redraw it.
        chat.set_activity(Some("Edit".into()));
        assert!(chat.working().unwrap().contains("working: Edit"));
        assert!(last(&chat).contains("working: Edit"), "{}", last(&chat));
        chat.busy = false;
        assert_eq!(chat.working(), None);
        // ^ A message of a thread: the thread's log has the line, the main chat's has none.
        chat.busy = true;
        chat.all.iter_mut().for_each(|row| row.message_state = None);
        read(&mut chat, 2, Some("task-3"));
        assert_eq!(chat.working(), None);
        chat.thread = Some("task-3".into());
        assert!(chat.working().is_some());
    }

    /// A deploy's end note opens the threads of the tasks it put live and, by its time, the Deploy
    /// sheet with those tasks, the commits it shipped and a failed run's output.
    #[test]
    fn a_deploy_note_opens_the_tasks_it_put_live_and_the_commits_it_shipped() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(repo.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q"]);
        for subject in ["first change", "second change"] {
            git(&["commit", "-q", "--allow-empty", "-m", subject]);
        }
        let (newest, oldest) = (git(&["rev-parse", "HEAD"]), git(&["rev-parse", "HEAD~1"]));
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "deploy_ended", "release": false, "ok": true,
                                "commit": newest, "since": oldest, "live": [640, 7] }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), repo.path().to_path_buf(), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        let found = links(&chat.rows, &chat.bars, &chat.opened);
        assert_eq!(
            found
                .iter()
                .map(|(_, nth, target)| (*nth, target.clone()))
                .collect::<Vec<_>>(),
            [
                (0, Target::Thread("task-640".into())),
                (1, Target::Thread("task-7".into())),
                (2, Target::Deploy(chat.rows[0].key.clone())),
            ]
        );
        // ^ Enter on a task opens its thread, on the time the sheet, and Esc closes it.
        chat.link = Some((100, 1));
        chat.key(&Action::Select);
        assert_eq!(chat.thread.as_deref(), Some("task-7"));
        chat.key(&Action::InputEscape);
        assert_eq!(chat.thread, None);
        chat.link = Some((100, 2));
        chat.key(&Action::Select);
        assert_eq!(chat.focus, Focus::File);
        let sheet = chat.file.as_ref().unwrap();
        assert!(sheet.name.starts_with("Deployed "), "{}", sheet.name);
        assert_eq!(sheet.lines[..3], ["Put live", "  #640", "  #7"]);
        assert_eq!(sheet.lines[3], "Commits");
        assert!(
            sheet.lines[4].ends_with("second change"),
            "{:?}",
            sheet.lines
        );
        assert_eq!(sheet.lines.len(), 5, "only since..commit is shipped");
        chat.key(&Action::InputEscape);
        assert_eq!(chat.focus, Focus::Chat);
    }

    #[test]
    fn a_roots_bar_opens_its_thread_and_esc_goes_back() {
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            serde_json::json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
            serde_json::json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        chat.show_rows();
        let keys = |chat: &ChatScreen| -> Vec<String> {
            chat.rows.iter().map(|row| row.key.clone()).collect()
        };
        assert_eq!(keys(&chat), ["message-1", "reply-2"]);
        assert_eq!(
            chat.bars["reply-2"],
            "↳ done · 2 replies · Atlas: #3 and #4."
        );
        let (ms, nth, _) = links(&chat.rows, &chat.bars, &chat.opened)
            .into_iter()
            .find(|(.., target)| *target == Target::Thread("reply-2".into()))
            .unwrap();
        chat.link = Some((ms, nth));
        chat.scroll = 3;
        // ^ A reload keeps where the reader is; opening a thread starts at its newest row.
        chat.show_rows();
        assert_eq!((chat.scroll, chat.link), (3, Some((ms, nth))));
        chat.open_link();
        assert_eq!(keys(&chat), ["reply-2", "message-3", "reply-4"]);
        assert_eq!((chat.scroll, chat.link), (0, None));
        // ^ A message written here goes in the thread and quotes nothing.
        assert_eq!(
            (chat.written_in(), chat.answering.clone()),
            (Some(Thread::Reply(2)), None)
        );
        assert!(chat.key(&Action::InputEscape));
        assert_eq!(
            (chat.thread.as_deref(), keys(&chat)),
            (None, vec!["message-1".to_string(), "reply-2".to_string()])
        );
    }

    /// A page opened at a task's card (`task-<n>`) is the topic's page: what is written there goes
    /// in the topic, so a task the lead makes in answer has a topic.
    #[test]
    fn a_message_written_at_a_task_of_a_topic_goes_in_the_topic() {
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            serde_json::json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "One task runs." }),
            serde_json::json!({ "unix_ms": 120, "kind": "reply", "id": 5, "answers": [], "text": "Done.", "thread": "reply-2" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let root = chat
            .all
            .iter_mut()
            .find(|row| row.key == "reply-2")
            .unwrap();
        root.tasks = vec![wsx_core::task::chat::TaskChip {
            id: 7,
            title: "Seven".into(),
            word: wsx_core::task::needs::Word::InProgress,
        }];
        // ^ A task with no row in the window (its chip says it): a link to it opens the topic.
        for key in ["task-7", "reply-5", "reply-2"] {
            chat.thread = Some(key.into());
            assert_eq!(chat.written_in(), Some(Thread::Reply(2)), "{key}");
        }
        // ^ A task's card is a row of its topic.
        let mut card = ChatRow::line("task-7".into(), 115, "#7".into());
        card.thread = Some("reply-2".into());
        chat.all.push(card);
        for key in ["task-7", "reply-5", "reply-2"] {
            chat.thread = Some(key.into());
            assert_eq!(chat.written_in(), Some(Thread::Reply(2)), "{key}");
        }
    }

    /// `r` on a question opens its thread with the message line focused, and the next message
    /// quotes that one bubble; a message written otherwise quotes nothing.
    #[test]
    fn r_makes_the_message_quote_the_one_thing_picked() {
        // ^ The second entry of one turn asks: Reply quotes it, not the first.
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "reply", "id": 5, "answers": [3], "text": "Done." }),
            serde_json::json!({ "unix_ms": 100, "kind": "reply", "id": 6, "answers": [4], "asks": true, "text": "One list.\nShould I go with B?" }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 7, "from": "owner", "text": "yes", "quote": 6, "thread": "reply-6" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.every = vec![Item::Ask {
            id: 6,
            key: "ask-6".into(),
            quote: "One list.".into(),
            thread: "reply-6".into(),
        }];
        chat.show_items();
        assert!(chat.key(&Action::InputChar('r')));
        assert_eq!(
            (chat.thread.as_deref(), chat.answering.clone()),
            (Some("reply-6"), Some(Quote::Entry(6)))
        );
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let sent = rows.iter().find(|row| row.key == "message-7").unwrap();
        assert_eq!(
            (sent.quoted.as_deref(), sent.quoted_id),
            (Some("One list."), Some(6))
        );
    }

    /// While the lead reads a message of a thread and none of the main chat's, the chat ends in
    /// a line that names the thread; a click on it opens the thread.
    #[test]
    fn the_chat_ends_in_the_thread_being_answered_and_a_click_opens_it() {
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            serde_json::json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let read = |chat: &mut ChatScreen, id| {
            let row = chat.all.iter_mut().find(|row| row.id == Some(id));
            row.unwrap().message_state = Some(thread::MessageState::Read);
            chat.show_rows();
        };
        (chat.name, chat.busy) = ("Atlas".into(), true);
        read(&mut chat, 3);
        assert_eq!(
            chat.replying(),
            Some((
                "reply-2".into(),
                "↳ Atlas · in thread “Two tasks run.”".into(),
                false
            ))
        );
        let (lines, _) = chat.wrapped(80);
        chat.click_message(lines.len() - 1, 0);
        assert_eq!(chat.thread.as_deref(), Some("reply-2"));
        // ^ The main chat answered too: its own typing says it.
        chat.thread = None;
        read(&mut chat, 1);
        assert_eq!(chat.replying(), None);
        // ^ The usage limit holds the thread's message: the line names it with the wait, no turn needed.
        chat.busy = false;
        chat.paused_until = Some("14:00".into());
        let held = |chat: &mut ChatScreen, id, state| {
            let row = chat.all.iter_mut().find(|row| row.id == Some(id));
            row.unwrap().message_state = Some(state);
            chat.show_rows();
        };
        held(&mut chat, 1, thread::MessageState::Answered);
        held(&mut chat, 3, thread::MessageState::Held);
        assert_eq!(
            chat.replying(),
            Some((
                "reply-2".into(),
                "↳ ◷ Atlas · waits in thread “Two tasks run.”".into(),
                true
            ))
        );
    }

    /// `T` lists the threads that ask the owner or wait for the lead, the one the lead has not
    /// answered first; Enter opens the selected thread, Esc goes back to the chat.
    #[test]
    fn t_lists_the_open_threads_and_enter_opens_one() {
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            serde_json::json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.all = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        thread::set_life(&mut chat.all, 200, 3);
        chat.thread_rows = chat.all.clone();
        chat.show_rows();
        assert_eq!(
            chat.bars["reply-2"],
            "↳ lead working · 1 reply · You: which?"
        );
        assert!(chat.key(&Action::InputChar('t')));
        assert_eq!(
            (chat.threads, matches!(chat.focus, Focus::Threads)),
            (Some(0), true)
        );
        assert!(chat.key(&Action::Select));
        assert_eq!(
            (chat.threads, chat.thread.as_deref()),
            (None, Some("reply-2"))
        );
    }
}
