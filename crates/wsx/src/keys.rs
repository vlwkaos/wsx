//! The keys of chat mode (`wsx chat`), one table per screen. The table owns three things: the key
//! that does a thing (`lookup`, which every handler asks), the footer's hint for it (`foot`, in the
//! table's order: the most important first) and its line in the `?` sheet (`help`). So a key
//! cannot work without a hint word and a help line (tests below). ref: docs/design/tui-keys
//!
//! Two modes: Normal, where letters act, and Write (a text field), where every key types. The
//! Write table lists the editing keys for the footer and the sheet; the field handles them itself.
use crate::action::{Action, Edit};
use wsx_core::task::needs::Press;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Chat,
    Task,
    Threads,
    Media,
    File,
    Confirm,
    /// Closing a chat that has changes not applied.
    Unapplied,
    Usage,
    Write,
}

/// A key, as the table names it: what a terminal sends, not what a mode makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    Char(char),
    Enter,
    Esc,
    Tab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Start,
    End,
}

impl Stroke {
    pub fn of(action: &Action) -> Option<Stroke> {
        Some(match action {
            Action::InputChar(c) => Stroke::Char(*c),
            Action::Select => Stroke::Enter,
            Action::InputEscape => Stroke::Esc,
            Action::InputTab => Stroke::Tab,
            Action::NavigateUp => Stroke::Up,
            Action::NavigateDown => Stroke::Down,
            Action::NavigateLeft => Stroke::Left,
            Action::NavigateRight => Stroke::Right,
            Action::PageUp => Stroke::PageUp,
            Action::PageDown => Stroke::PageDown,
            Action::InputEdit(Edit::LineStart) => Stroke::Start,
            Action::InputEdit(Edit::LineEnd) => Stroke::End,
            _ => return None,
        })
    }

    /// How the sheet and a hint write it.
    fn name(self) -> String {
        match self {
            Stroke::Char(' ') => "Space".into(),
            Stroke::Char(c) => c.to_string(),
            Stroke::Enter => "Enter".into(),
            Stroke::Esc => "Esc".into(),
            Stroke::Tab => "Tab".into(),
            Stroke::Up => "↑".into(),
            Stroke::Down => "↓".into(),
            Stroke::Left => "←".into(),
            Stroke::Right => "→".into(),
            Stroke::PageUp => "PgUp".into(),
            Stroke::PageDown => "PgDn".into(),
            Stroke::Start => "Home".into(),
            Stroke::End => "End".into(),
        }
    }
}

/// What a key does. One name for the same act on every screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Next,
    Prev,
    Top,
    Newest,
    PageUp,
    PageDown,
    Open,
    In,
    Out,
    Back,
    Help,
    Quit,
    Write,
    Find,
    Media,
    Threads,
    Shell,
    Reply,
    Approve,
    Deny,
    Dismiss,
    Apply,
    Drop,
    Land,
    Close,
    Hand,
    Choose,
    NewChat,
    Edit,
    Group,
    Fold,
    Usage,
    Switch,
    Run,
    Toggle,
    OpenFile,
    FilterKind,
    FilterTask,
    Yes,
    No,
    /// Usage: the day rows' cost or tokens; the agent counted.
    Flip,
    Agent,
    /// Write only: the field's own keys.
    Typed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Card {
    #[default]
    None,
    Approval,
    Ask,
    Copy,
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Need {
    #[default]
    None,
    Land,
    Close,
    /// A pull request task: the owner merged it on the remote, and this ends the task.
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Home,
    Activity,
    Routines,
}

/// What is under the cursor: which rows of a table apply now.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// The selected card (none while a link is selected).
    pub item: Card,
    /// A card or a link is selected: Enter opens it.
    pub openable: bool,
    pub link: bool,
    pub finding: bool,
    /// Reading around a quoted message: Esc goes to the newest.
    pub around: bool,
    /// The task shows beside the chat while the chat has the keys.
    pub beside: bool,
    /// The open thread's task waits to land (or to close).
    pub need: Need,
    /// The task the press is for: the open thread's need, or the one beside the chat.
    pub task: Option<u32>,
    pub choices: usize,
    /// The task beside the chat: its owner actions, and a land or a hand being asked.
    pub land: bool,
    /// A pull request task: its land only ends it.
    pub merged: bool,
    pub close: bool,
    pub handback: bool,
    pub hand: bool,
    pub answer: bool,
    pub confirm: bool,
    pub page: Page,
    /// A list is open under the message line (`# @ /`).
    pub offers: bool,
    /// Which text field Write is in.
    pub field: Field,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Field {
    #[default]
    Message,
    Find,
    Form,
}

pub struct Key {
    pub cmd: Cmd,
    pub keys: &'static [Stroke],
    pub when: fn(&Ctx) -> bool,
    /// The footer's word, `(x)word` with the key inside it; empty: the sheet only. `{n}` is the
    /// count of choices.
    pub hint: &'static str,
    pub help: &'static str,
    /// The keys as the sheet writes them, where `keys` cannot say it (a chord, a range).
    pub label: &'static str,
    /// The owner's button this key presses: `{press}` in `hint` and `help` is its words, from
    /// wsx-core (`Press::label`, `label_for` when the footer knows the task).
    pub press: Option<Press>,
}

const fn key(
    cmd: Cmd,
    keys: &'static [Stroke],
    when: fn(&Ctx) -> bool,
    hint: &'static str,
    help: &'static str,
) -> Key {
    Key {
        cmd,
        keys,
        when,
        hint,
        help,
        label: "",
        press: None,
    }
}

fn always(_: &Ctx) -> bool {
    true
}

use Stroke::{Char as C, Down, End, Enter, Esc, Left, PageDown, PageUp, Right, Start, Tab, Up};

const DIGITS: &[Stroke] = &[C('1'), C('2'), C('3'), C('4'), C('5'), C('6')];

/// Home, Activity and Routines (the sidebar at a wide terminal shares them).
#[rustfmt::skip]
pub const HOME: &[Key] = &[
    key(Cmd::NewChat, &[C('n')], |c| c.page == Page::Home, "(n)ew chat", "New chat in the row's project: its name; the first message is its goal"),
    key(Cmd::Run, &[C('r')], |c| c.page == Page::Routines, "(r)un", "Run the routine now"),
    key(Cmd::Toggle, &[C(' ')], |c| c.page == Page::Routines, "(space)on/off", "Turn the routine on or off"),
    key(Cmd::Open, &[Enter, C('l'), Right], always, "(enter)open", "Open the chat; on a folder, open it; Enter or l goes in"),
    key(Cmd::Next, &[C('j'), Down], always, "(j/k)move", "Down"),
    key(Cmd::Prev, &[C('k'), Up], always, "", "Up"),
    key(Cmd::Help, &[C('?')], always, "(?)help", "This sheet"),
    key(Cmd::Quit, &[Esc, C('q')], |c| c.page == Page::Home, "(esc)quit", "Quit"),
    key(Cmd::Back, &[Esc], |c| c.page != Page::Home, "(esc)back", "Back to Home"),
    key(Cmd::Quit, &[C('q')], |c| c.page != Page::Home, "", "Quit"),
    key(Cmd::Close, &[C('c')], |c| c.page == Page::Home, "(c)lose", "Close the chat (y confirms; its log and notes stay)"),
    key(Cmd::Dismiss, &[C('d')], |c| c.page == Page::Home, "(d)ismiss", "Dismiss the row; a new message lists it again"),
    key(Cmd::Edit, &[C('e')], |c| c.page == Page::Home, "(e)dit", "Rename the chat and its lead; its agent (Tab: next field)"),
    key(Cmd::Group, &[C('g')], |c| c.page == Page::Home, "(g)roup", "Put the chat in a folder (empty: none)"),
    key(Cmd::Usage, &[C('u')], always, "(u)sage", "Usage of every project (u again: cost or tokens; a: agent)"),
    key(Cmd::Switch, &[Tab], always, "(tab)switch", "Home, Activity, Routines (Home keeps the sidebar)"),
    key(Cmd::Fold, &[C('h'), Left, C(' ')], |c| c.page == Page::Home, "", "Fold the row's folder (h, Left; Space folds or opens it)"),
];

/// The chat and a thread of it, the cursor in the messages.
#[rustfmt::skip]
pub const CHAT: &[Key] = &[
    key(Cmd::Approve, &[C('a')], |c| c.item == Card::Approval, "(a)pprove", "Approve the selected approval (y confirms)"),
    key(Cmd::Deny, &[C('d')], |c| c.item == Card::Approval, "(d)eny", "Deny the selected approval (y confirms)"),
    key(Cmd::Reply, &[C('r')], |c| c.item == Card::Ask, "(r)eply", "Reply to the selected question in its thread"),
    key(Cmd::Dismiss, &[C('d')], |c| c.item == Card::Ask, "(d)ismiss", "Dismiss the selected question"),
    key(Cmd::Apply, &[C('a')], |c| c.item == Card::Copy, "(a)pply", "Apply a private chat's changes (y confirms)"),
    key(Cmd::Drop, &[C('D')], |c| c.item == Card::Copy, "(D)rop", "Drop a private chat's changes (y confirms)"),
    Key { press: Some(Press::Land), ..key(Cmd::Land, &[C('L')], |c| c.need == Need::Land, "(L) {press}", "{press} (y confirms; for the task this thread was opened at)") },
    Key { press: Some(Press::Merged), ..key(Cmd::Land, &[C('L')], |c| c.need == Need::Merged, "(L) {press}", "{press} (y confirms; for the task this thread was opened at)") },
    Key { press: Some(Press::Close), ..key(Cmd::Close, &[C('c'), C('L')], |c| c.need == Need::Close, "(c) {press}", "{press} (y confirms; for the task this thread was opened at)") },
    Key { label: "1-6", ..key(Cmd::Choose, DIGITS, |c| c.choices > 0, "(1-{n})choose", "Send that choice of the thread's question") },
    key(Cmd::Open, &[Enter, C('l')], |c| c.openable, "(enter)open", "Open what is selected: a task, a question, changes, a link, a #n, a thread"),
    key(Cmd::Write, &[C('w'), C('i'), Enter], always, "(w)rite", "Write a message (Esc leaves it, the draft stays)"),
    key(Cmd::In, &[C('l')], |c| c.beside, "", "Give the keys to the task beside the chat"),
    key(Cmd::Back, &[Esc, C('h')], |c| c.finding || c.link, "(esc)clear", "Clear the find or the selected link"),
    key(Cmd::Back, &[Esc, C('h')], |c| c.around, "(esc)newest", "Back to the newest messages"),
    key(Cmd::Back, &[Esc, C('h')], always, "(esc)back", "Back one level: the thread, the task beside, the chat list, Home"),
    key(Cmd::Help, &[C('?')], always, "(?)help", "This sheet"),
    key(Cmd::Prev, &[C('k'), Up], always, "", "Up: the previous card or link, else a line; with a find kept, the older match"),
    key(Cmd::Next, &[C('j'), Down], always, "(j/k)move", "Down: the next card or link, else a line; with a find kept, the newer match"),
    key(Cmd::Find, &[C('f'), C('/')], always, "(f)ind", "Find in the chat (Enter keeps it, Esc clears it)"),
    key(Cmd::Threads, &[C('t')], always, "(t)hreads", "Threads of the chat"),
    key(Cmd::Media, &[C('m')], always, "(m)edia", "Media of the project"),
    key(Cmd::Shell, &[C('s')], always, "(s)hell", "Shell in the project's main checkout"),
    key(Cmd::Top, &[Start], always, "", "Oldest loaded message"),
    key(Cmd::Newest, &[End, C('G')], always, "", "Newest message"),
    key(Cmd::PageUp, &[PageUp], always, "", "Scroll a page up (the wheel scrolls too)"),
    key(Cmd::PageDown, &[PageDown], always, "", "Scroll a page down"),
];

/// The task beside the chat, while it has the keys.
#[rustfmt::skip]
pub const TASK: &[Key] = &[
    key(Cmd::Yes, &[C('y'), Enter], |c| c.confirm, "(y)es", "Do it"),
    key(Cmd::No, &[C('n'), Esc], |c| c.confirm, "(n)o", "Cancel"),
    Key { press: Some(Press::Land), ..key(Cmd::Land, &[C('L')], |c| !c.confirm && c.land, "(L) {press}", "{press} (y confirms)") },
    Key { press: Some(Press::Merged), ..key(Cmd::Land, &[C('L')], |c| !c.confirm && c.merged, "(L) {press}", "{press} (y confirms)") },
    Key { press: Some(Press::Close), ..key(Cmd::Close, &[C('c'), C('L')], |c| !c.confirm && c.close, "(c) {press}", "{press} (y confirms)") },
    key(Cmd::Reply, &[C('r')], |c| !c.confirm && c.answer, "(r)eply", "Answer in the chat's message line, the task's number in it"),
    key(Cmd::Hand, &[C('H')], |c| !c.confirm && c.handback, "(H)and back", "Hand the task back to its worker (y confirms)"),
    key(Cmd::Hand, &[C('H')], |c| !c.confirm && c.hand && !c.handback, "(H)and", "Hand the task to a worker (y confirms)"),
    key(Cmd::Shell, &[C('s')], |c| !c.confirm, "(s)hell", "Shell in the task's working copy"),
    key(Cmd::Help, &[C('?')], |c| !c.confirm, "(?)help", "This sheet"),
    key(Cmd::Out, &[C('h')], |c| !c.confirm, "", "Give the keys back to the chat; the task stays drawn"),
    key(Cmd::Back, &[Esc], |c| !c.confirm, "(esc)back", "Close the task"),
    key(Cmd::Prev, &[C('k'), Up], |c| !c.confirm, "", "Scroll up"),
    key(Cmd::Next, &[C('j'), Down], |c| !c.confirm, "(j/k)scroll", "Scroll down"),
];

#[rustfmt::skip]
pub const THREADS: &[Key] = &[
    key(Cmd::Open, &[Enter, C('l')], always, "(enter)open", "Open the thread; on the last line, the past threads"),
    key(Cmd::Help, &[C('?')], always, "(?)help", "This sheet"),
    key(Cmd::Back, &[Esc, C('h')], always, "(esc)back", "Back to the chat"),
    key(Cmd::Prev, &[C('k'), Up], always, "", "Up"),
    key(Cmd::Next, &[C('j'), Down], always, "(j/k)move", "Down"),
];

#[rustfmt::skip]
pub const MEDIA: &[Key] = &[
    key(Cmd::Open, &[Enter, C('l')], always, "(enter)details", "The item's details; on the last line, the next page"),
    key(Cmd::OpenFile, &[C('o')], always, "(o)pen", "Open the file in its app"),
    key(Cmd::FilterKind, &[C('f')], always, "(f)ilter", "Next kind: all, image, audio, ..."),
    key(Cmd::FilterTask, &[C('F')], always, "(F)ilter task", "Next task"),
    key(Cmd::Help, &[C('?')], always, "(?)help", "This sheet"),
    key(Cmd::Back, &[Esc, C('h')], always, "(esc)back", "Back to the chat"),
    key(Cmd::Prev, &[C('k'), Up], always, "", "Up"),
    key(Cmd::Next, &[C('j'), Down], always, "(j/k)move", "Down"),
    key(Cmd::Top, &[Start], always, "", "First item"),
    key(Cmd::Newest, &[End, C('G')], always, "", "Last item"),
];

#[rustfmt::skip]
pub const FILE: &[Key] = &[
    key(Cmd::Help, &[C('?')], always, "(?)help", "This sheet"),
    key(Cmd::Back, &[Esc, C('h')], always, "(esc)back", "Close"),
    key(Cmd::Prev, &[C('k'), Up], always, "", "Scroll up"),
    key(Cmd::Next, &[C('j'), Down], always, "(j/k)scroll", "Scroll down"),
    key(Cmd::Top, &[Start], always, "", "Top"),
    key(Cmd::Newest, &[End, C('G')], always, "", "End"),
];

/// A one-key question: approve, deny, land, apply, drop, close a chat.
#[rustfmt::skip]
pub const CONFIRM: &[Key] = &[
    key(Cmd::Yes, &[C('y'), Enter], always, "(y)es", "Do it"),
    key(Cmd::No, &[C('n'), Esc], always, "(n)o", "Cancel"),
];

/// The usage sheet over Home.
#[rustfmt::skip]
pub const USAGE: &[Key] = &[
    key(Cmd::Flip, &[C('u')], always, "(u)tokens", "Day rows: cost or tokens"),
    key(Cmd::Agent, &[C('a')], always, "(a)gent", "Count the next agent (after the last, all of them again)"),
    key(Cmd::Back, &[Esc, C('q')], always, "(esc)back", "Close the sheet"),
];

/// Closing a chat with changes not applied: the answer is not a plain yes.
#[rustfmt::skip]
pub const UNAPPLIED: &[Key] = &[
    key(Cmd::Apply, &[C('A')], always, "(A)pply", "Apply the changes, then close the chat"),
    key(Cmd::Drop, &[C('D')], always, "(D)rop", "Drop the changes, then close the chat"),
    key(Cmd::No, &[Esc], always, "(esc)cancel", "Keep the chat open (any other key too)"),
];

/// The message line, the find and the forms: every key types. Modifier keys only edit, each with a
/// plain path beside it.
#[rustfmt::skip]
pub const WRITE: &[Key] = &[
    key(Cmd::Typed, &[Enter], |c| c.field == Field::Message && !c.offers, "(enter)send", "Send the message"),
    key(Cmd::Typed, &[Tab, Enter], |c| c.field == Field::Message && c.offers, "(tab)pick", "Pick the entry of the # @ / list"),
    key(Cmd::Typed, &[Enter], |c| c.field == Field::Find, "(enter)keep", "Keep the find: its matches are the stops, j and k move over them"),
    key(Cmd::Typed, &[Enter], |c| c.field == Field::Form, "(enter)save", "Save the form"),
    key(Cmd::Typed, &[Tab], |c| c.field == Field::Form, "(tab)next", "Next field"),
    key(Cmd::Typed, &[Esc], always, "(esc)back", "Close the list, then back to Normal; the draft stays"),
    Key { label: "⌥Enter ^j", ..key(Cmd::Typed, &[], |c| c.field == Field::Message, "(⌥enter)new line", "New line (a line ending in \\ then Enter works with no modifier)") },
    Key { label: "↑ ↓", ..key(Cmd::Typed, &[Up, Down], |c| c.field == Field::Message, "(↑/↓)history", "Your earlier messages (the draft is kept); between lines of a longer text") },
    Key { label: "Home End ^a ^e", ..key(Cmd::Typed, &[Start, End], always, "", "Line start, line end") },
    Key { label: "⌥← ⌥→ ← →", ..key(Cmd::Typed, &[Left, Right], always, "", "By word; by letter") },
    Key { label: "^w ⌥⌫ ^u ^k ⌫", ..key(Cmd::Typed, &[], always, "", "Delete the word before, the line before, the line after; a letter") },
    Key { label: "⌫ at start", ..key(Cmd::Typed, &[], |c| c.field == Field::Message, "", "Drop the last attachment") },
    Key { label: "paste, drop", ..key(Cmd::Typed, &[], |c| c.field == Field::Message, "", "Text (a long one is attached as a file); a file is attached") },
    key(Cmd::Typed, &[PageUp, PageDown], |c| c.field == Field::Message, "", "Scroll the chat"),
];

pub fn table(screen: Screen) -> &'static [Key] {
    match screen {
        Screen::Home => HOME,
        Screen::Chat => CHAT,
        Screen::Task => TASK,
        Screen::Threads => THREADS,
        Screen::Media => MEDIA,
        Screen::File => FILE,
        Screen::Confirm => CONFIRM,
        Screen::Unapplied => UNAPPLIED,
        Screen::Usage => USAGE,
        Screen::Write => WRITE,
    }
}

/// What `action` does on `screen` now: the first row of the table that has the key and applies.
pub fn lookup(screen: Screen, ctx: &Ctx, action: &Action) -> Option<Cmd> {
    let stroke = Stroke::of(action)?;
    table(screen)
        .iter()
        .find(|row| row.keys.contains(&stroke) && (row.when)(ctx))
        .map(|row| row.cmd)
}

/// The footer's hints for what is under the cursor, the most important first; `fit_hints` cuts
/// the end.
pub fn foot(screen: Screen, ctx: &Ctx) -> Vec<String> {
    table(screen)
        .iter()
        .filter(|row| !row.hint.is_empty() && (row.when)(ctx))
        .map(|row| {
            let press = row.press.map(|press| match ctx.task {
                Some(task) => press.label_for(task),
                None => press.label().to_string(),
            });
            row.hint
                .replace("{n}", &ctx.choices.to_string())
                .replace("{press}", &press.unwrap_or_default())
        })
        .collect()
}

/// The sheet's lines for `screen`: the keys, then what they do.
pub fn help(screen: Screen) -> Vec<String> {
    table(screen)
        .iter()
        .map(|row| {
            let keys = match row.label.is_empty() {
                true => row
                    .keys
                    .iter()
                    .map(|s| s.name())
                    .collect::<Vec<_>>()
                    .join(" "),
                false => row.label.to_string(),
            };
            let help = row
                .help
                .replace("{press}", row.press.map_or("", Press::label));
            format!("  {keys:<15}{help}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [Screen; 10] = [
        Screen::Home,
        Screen::Chat,
        Screen::Task,
        Screen::Threads,
        Screen::Media,
        Screen::File,
        Screen::Confirm,
        Screen::Unapplied,
        Screen::Usage,
        Screen::Write,
    ];

    #[test]
    fn every_key_has_a_help_line_and_a_hint_that_names_it() {
        for screen in SCREENS {
            for row in table(screen) {
                assert!(
                    !row.help.is_empty(),
                    "{screen:?} {:?} has no help line",
                    row.cmd
                );
                assert!(
                    !row.keys.is_empty() || !row.label.is_empty(),
                    "{screen:?} {:?} has no key",
                    row.cmd
                );
                if row.hint.is_empty() {
                    continue;
                }
                // ^ "(x)word": the key stands in front of its word, and is one of the row's keys.
                let (keys, word) = row
                    .hint
                    .strip_prefix('(')
                    .and_then(|h| h.split_once(')'))
                    .unwrap_or_else(|| panic!("hint {:?} is not (x)word", row.hint));
                assert!(!word.is_empty(), "hint {:?} has no word", row.hint);
                assert!(
                    !row.hint.contains(": ") && !row.hint.contains('^'),
                    "{:?}",
                    row.hint
                );
                // ^ Each key of the hint is one of the row's own, or its label's (a chord, a range);
                // `j/k` is the pair: the row has j, the table's other row has k.
                for part in keys.split('/') {
                    let own = row.keys.iter().any(|s| {
                        let name = s.name();
                        name == part
                            || (part.chars().count() > 1 && name.eq_ignore_ascii_case(part))
                    });
                    let pair = keys == "j/k"
                        && part == "k"
                        && table(screen)
                            .iter()
                            .any(|r| r.keys.contains(&Stroke::Char('k')));
                    let label = row.label.to_lowercase().contains(&part.to_lowercase())
                        || (part.starts_with("1-") && row.label == "1-6");
                    assert!(
                        own || pair || label,
                        "{screen:?}: hint {:?} names a key the row lacks",
                        row.hint
                    );
                }
            }
        }
    }

    #[test]
    fn the_land_and_close_hints_are_the_presses_words_with_the_task_named() {
        let foot = |need, task| {
            foot(
                Screen::Chat,
                &Ctx {
                    need,
                    task,
                    ..Ctx::default()
                },
            )
        };
        let hints = foot(Need::Land, Some(718));
        assert!(
            hints.contains(&"(L) Put #718 into main".to_string()),
            "{hints:?}"
        );
        let hints = foot(Need::Merged, Some(5));
        assert!(
            hints.contains(&"(L) I merged #5: end the task".to_string()),
            "{hints:?}"
        );
        let hints = foot(Need::Close, Some(5));
        assert!(
            hints.contains(&"(c) Close #5: it changed nothing".to_string()),
            "{hints:?}"
        );
        assert!(help(Screen::Chat).iter().any(|line| line
            .contains("Put into main (y confirms; for the task this thread was opened at)")));
    }

    #[test]
    fn no_action_key_outside_write_needs_a_modifier() {
        // ^ The table's strokes are plain keys; only Write lists chords, as labels.
        for screen in SCREENS.into_iter().filter(|s| *s != Screen::Write) {
            for row in table(screen) {
                assert!(
                    row.label.is_empty() || row.label == "1-6",
                    "{screen:?} {:?} lists a chord",
                    row.cmd
                );
            }
        }
    }

    #[test]
    fn an_approval_card_has_its_two_keys_ahead_of_the_rest() {
        let ctx = Ctx {
            item: Card::Approval,
            openable: false,
            ..Ctx::default()
        };
        let foot = foot(Screen::Chat, &ctx);
        assert_eq!(&foot[..3], ["(a)pprove", "(d)eny", "(w)rite"]);
        assert_eq!(
            lookup(Screen::Chat, &ctx, &Action::InputChar('d')),
            Some(Cmd::Deny)
        );
        let ask = Ctx {
            item: Card::Ask,
            ..Ctx::default()
        };
        assert_eq!(
            lookup(Screen::Chat, &ask, &Action::InputChar('d')),
            Some(Cmd::Dismiss)
        );
    }
}
