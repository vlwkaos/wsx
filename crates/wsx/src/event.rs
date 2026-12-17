use crate::action::{Action, Edit};
use anyhow::Result;
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyChord {
    code: KeyCode,
    modifiers: KeyModifiers,
    label: String,
}

impl KeyChord {
    fn parse(value: &str, modifier_required: bool) -> Option<Self> {
        let parts = value
            .split('+')
            .map(|part| part.trim().to_ascii_lowercase())
            .collect::<Vec<_>>();
        let (key, modifiers) = parts.split_last()?;
        let mut flags = KeyModifiers::empty();
        for modifier in modifiers {
            flags |= match modifier.as_str() {
                "ctrl" | "control" => KeyModifiers::CONTROL,
                "alt" => KeyModifiers::ALT,
                "shift" => KeyModifiers::SHIFT,
                "super" | "cmd" => KeyModifiers::SUPER,
                _ => return None,
            };
        }
        if modifier_required && flags.is_empty() {
            return None;
        }
        let code = match key.as_str() {
            "space" => KeyCode::Char(' '),
            "escape" | "esc" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            value if value.chars().count() == 1 => KeyCode::Char(value.chars().next()?),
            _ => return None,
        };
        let label = parts
            .iter()
            .map(|part| match part.as_str() {
                "ctrl" | "control" => "Ctrl".into(),
                "alt" => "Alt".into(),
                "shift" => "Shift".into(),
                "super" | "cmd" => "Super".into(),
                "space" => "Space".into(),
                "escape" | "esc" => "Esc".into(),
                "tab" => "Tab".into(),
                other => other.to_uppercase(),
            })
            .collect::<Vec<String>>()
            .join("+");
        Some(Self {
            code,
            modifiers: flags,
            label,
        })
    }

    fn matches(&self, key: KeyEvent) -> bool {
        key.code == self.code && key.modifiers == self.modifiers
    }

    fn matches_after_prefix(&self, key: KeyEvent, prefix: &Self) -> bool {
        self.code == key.code
            && (key.modifiers == self.modifiers
                || key.modifiers == self.modifiers | prefix.modifiers)
    }

    fn key_event(&self) -> KeyEvent {
        KeyEvent::new(self.code, self.modifiers)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventMode {
    Normal,
    Input,
    /// Chat mode: a text field's own chords edit, every other chord does nothing.
    Chats,
    Workspace,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscapeSequence {
    prefix: KeyChord,
    suffix: Option<KeyChord>,
    pending_prefix: bool,
    pub label: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TerminalEscapeAction {
    Escape,
    Quit,
    ToggleSidebar,
    NextIdle,
    PrevIdle,
    NextActive,
    PrevActive,
    NextAttention,
    PrevAttention,
    NextSession,
    PrevSession,
    NextGroup,
    PrevGroup,
    Cancel,
    Forward(Vec<KeyEvent>),
    Pending,
}

#[derive(Debug, PartialEq, Eq)]
enum WorkspaceEscapeAction {
    Quit,
    Forward(KeyEvent),
    Pending,
}

impl EscapeSequence {
    pub fn parse(value: &str) -> Option<Self> {
        let parts = value.split_whitespace().collect::<Vec<_>>();
        if parts.is_empty() || parts.len() > 2 {
            return None;
        }
        let prefix = KeyChord::parse(parts[0], true)?;
        let suffix = match parts.get(1) {
            Some(part) => {
                let suffix = KeyChord::parse(part, false)?;
                if matches!(
                    suffix.code,
                    KeyCode::Char('a' | 'b' | 'i' | 'j' | 'k' | 'n' | 'q' | '{' | '}')
                ) {
                    return None;
                }
                Some(suffix)
            }
            None => None,
        };
        let label = suffix.as_ref().map_or_else(
            || prefix.label.clone(),
            |suffix| format!("{} {}", prefix.label, suffix.label),
        );
        Some(Self {
            prefix,
            suffix,
            pending_prefix: false,
            label,
        })
    }

    pub(crate) fn terminal_key(&mut self, key: KeyEvent) -> TerminalEscapeAction {
        if key.kind == KeyEventKind::Release {
            return TerminalEscapeAction::Pending;
        }
        let Some(suffix) = &self.suffix else {
            return if self.prefix.matches(key) {
                TerminalEscapeAction::Escape
            } else {
                TerminalEscapeAction::Forward(vec![key])
            };
        };
        if self.pending_prefix {
            self.pending_prefix = false;
            if self.matches_prefixed_escape(key) {
                TerminalEscapeAction::Cancel
            } else if self.prefix.matches(key) {
                TerminalEscapeAction::Forward(vec![self.prefix.key_event()])
            } else if self.matches_prefixed_char(key, 'q') {
                TerminalEscapeAction::Quit
            } else if self.matches_prefixed_char(key, 'b') {
                TerminalEscapeAction::ToggleSidebar
            } else if self.matches_prefixed_char(key, 'i') {
                TerminalEscapeAction::NextIdle
            } else if self.matches_prefixed_uppercase(key, 'I') {
                TerminalEscapeAction::PrevIdle
            } else if self.matches_prefixed_char(key, 'a') {
                TerminalEscapeAction::NextActive
            } else if self.matches_prefixed_uppercase(key, 'A') {
                TerminalEscapeAction::PrevActive
            } else if self.matches_prefixed_char(key, 'n') {
                TerminalEscapeAction::NextAttention
            } else if self.matches_prefixed_uppercase(key, 'N') {
                TerminalEscapeAction::PrevAttention
            } else if matches!(
                suffix.code,
                KeyCode::Char('h' | 'l') | KeyCode::Left | KeyCode::Right
            ) && suffix.matches_after_prefix(key, &self.prefix)
            {
                // Preserve an explicitly configured escape chord over newly restored aliases.
                TerminalEscapeAction::Escape
            } else if self.matches_prefixed_char(key, 'l')
                || self.matches_prefixed_code(key, KeyCode::Right)
                || self.matches_prefixed_char(key, 'j')
                || self.matches_prefixed_code(key, KeyCode::Down)
            {
                TerminalEscapeAction::NextSession
            } else if self.matches_prefixed_char(key, 'h')
                || self.matches_prefixed_code(key, KeyCode::Left)
                || self.matches_prefixed_char(key, 'k')
                || self.matches_prefixed_code(key, KeyCode::Up)
            {
                TerminalEscapeAction::PrevSession
            } else if self.matches_prefixed_shifted_char(key, '}') {
                TerminalEscapeAction::NextGroup
            } else if self.matches_prefixed_shifted_char(key, '{') {
                TerminalEscapeAction::PrevGroup
            } else if suffix.matches_after_prefix(key, &self.prefix) {
                TerminalEscapeAction::Escape
            } else {
                TerminalEscapeAction::Forward(vec![self.prefix.key_event(), key])
            }
        } else if self.prefix.matches(key) {
            self.pending_prefix = true;
            TerminalEscapeAction::Pending
        } else {
            TerminalEscapeAction::Forward(vec![key])
        }
    }

    fn workspace_key(&mut self, key: KeyEvent) -> WorkspaceEscapeAction {
        if key.kind == KeyEventKind::Release {
            return WorkspaceEscapeAction::Forward(key);
        }
        let Some(suffix) = &self.suffix else {
            return WorkspaceEscapeAction::Forward(key);
        };
        if self.pending_prefix {
            self.pending_prefix = false;
            if self.matches_prefixed_char(key, 'q') {
                WorkspaceEscapeAction::Quit
            } else if self.matches_prefixed_terminal_command(key)
                || suffix.matches_after_prefix(key, &self.prefix)
            {
                WorkspaceEscapeAction::Pending
            } else {
                WorkspaceEscapeAction::Forward(key)
            }
        } else if self.prefix.matches(key) {
            self.pending_prefix = true;
            WorkspaceEscapeAction::Pending
        } else {
            WorkspaceEscapeAction::Forward(key)
        }
    }

    fn matches_prefixed_escape(&self, key: KeyEvent) -> bool {
        self.matches_prefixed_code(key, KeyCode::Esc)
    }

    fn matches_prefixed_char(&self, key: KeyEvent, value: char) -> bool {
        self.matches_prefixed_code(key, KeyCode::Char(value))
    }

    fn matches_prefixed_code(&self, key: KeyEvent, code: KeyCode) -> bool {
        key.code == code && (key.modifiers.is_empty() || key.modifiers == self.prefix.modifiers)
    }

    fn matches_prefixed_shifted_char(&self, key: KeyEvent, value: char) -> bool {
        key.code == KeyCode::Char(value)
            && [
                KeyModifiers::NONE,
                KeyModifiers::SHIFT,
                self.prefix.modifiers,
                self.prefix.modifiers | KeyModifiers::SHIFT,
            ]
            .contains(&key.modifiers)
    }

    fn matches_prefixed_uppercase(&self, key: KeyEvent, value: char) -> bool {
        self.matches_prefixed_shifted_char(key, value)
    }

    fn matches_prefixed_terminal_command(&self, key: KeyEvent) -> bool {
        ['a', 'b', 'h', 'i', 'l', 'n']
            .into_iter()
            .any(|value| self.matches_prefixed_char(key, value))
            || ['A', 'I', 'N', '{', '}']
                .into_iter()
                .any(|value| self.matches_prefixed_shifted_char(key, value))
            || [KeyCode::Left, KeyCode::Right]
                .into_iter()
                .any(|code| self.matches_prefixed_code(key, code))
    }

    fn take_pending_prefix(&mut self) -> Option<KeyEvent> {
        if self.pending_prefix {
            self.pending_prefix = false;
            Some(self.prefix.key_event())
        } else {
            None
        }
    }

    fn matches_single(&self, key: KeyEvent) -> bool {
        self.suffix.is_none() && self.prefix.matches(key)
    }

    pub fn literal_key_event(&self) -> KeyEvent {
        self.prefix.key_event()
    }

    pub fn literal_label(&self) -> String {
        if self.suffix.is_some() {
            format!("{} {}", self.prefix.label, self.prefix.label)
        } else {
            format!("{} in Workspace", self.prefix.label)
        }
    }

    pub fn quit_label(&self) -> Option<String> {
        self.suffix
            .as_ref()
            .map(|_| format!("{} Q", self.prefix.label))
    }

    pub fn prefix_label(&self) -> &str {
        &self.prefix.label
    }

    pub fn session_navigation_label(&self) -> &'static str {
        match self.suffix.as_ref().map(|suffix| suffix.code) {
            Some(KeyCode::Char('h')) => "k/l",
            Some(KeyCode::Char('l')) => "h/j",
            _ => "h/l",
        }
    }

    pub fn suffix_label(&self) -> Option<&str> {
        self.suffix.as_ref().map(|suffix| suffix.label.as_str())
    }

    pub fn sidebar_label(&self) -> Option<String> {
        self.suffix
            .as_ref()
            .map(|_| format!("{} B", self.prefix.label))
    }

    pub fn is_pending(&self) -> bool {
        self.pending_prefix
    }

    pub fn reset(&mut self) {
        self.pending_prefix = false;
    }
}

pub fn poll_event(
    timeout: Duration,
    mode: EventMode,
    escape: &mut EscapeSequence,
) -> Result<Option<Action>> {
    if event::poll(timeout)? {
        let action = match event::read()? {
            Event::Key(key) if mode == EventMode::Terminal => match escape.terminal_key(key) {
                TerminalEscapeAction::Escape => Action::InputEscape,
                TerminalEscapeAction::Quit => Action::Quit,
                TerminalEscapeAction::ToggleSidebar => Action::ToggleTerminalSidebar,
                TerminalEscapeAction::NextIdle => Action::NextIdle,
                TerminalEscapeAction::PrevIdle => Action::PrevIdle,
                TerminalEscapeAction::NextActive => Action::NextActive,
                TerminalEscapeAction::PrevActive => Action::PrevActive,
                TerminalEscapeAction::NextAttention => Action::NextAttention,
                TerminalEscapeAction::PrevAttention => Action::PrevAttention,
                TerminalEscapeAction::NextSession => Action::NextSession,
                TerminalEscapeAction::PrevSession => Action::PrevSession,
                TerminalEscapeAction::NextGroup => Action::GroupNext,
                TerminalEscapeAction::PrevGroup => Action::GroupPrev,
                TerminalEscapeAction::Cancel => Action::None,
                TerminalEscapeAction::Forward(keys) if keys.len() == 1 => {
                    Action::TerminalKey(keys[0])
                }
                TerminalEscapeAction::Forward(keys) => Action::TerminalKeys(keys),
                TerminalEscapeAction::Pending => Action::None,
            },
            Event::Key(key) if mode == EventMode::Workspace && escape.matches_single(key) => {
                Action::LiteralEscape
            }
            Event::Key(key) if mode == EventMode::Workspace => match escape.workspace_key(key) {
                WorkspaceEscapeAction::Quit => Action::Quit,
                WorkspaceEscapeAction::Forward(key) => translate_key(key),
                WorkspaceEscapeAction::Pending => Action::None,
            },
            Event::Key(key) => {
                if mode == EventMode::Chats {
                    translate_chat_key(key)
                } else if mode == EventMode::Input {
                    translate_input_key(key)
                } else {
                    translate_key(key)
                }
            }
            Event::Mouse(mouse) if mode == EventMode::Terminal => escape
                .take_pending_prefix()
                .map_or(Action::TerminalMouse(mouse), |prefix| {
                    Action::TerminalPrefixedMouse(prefix, mouse)
                }),
            Event::Mouse(mouse) if mode == EventMode::Workspace => {
                escape.reset();
                // ^ A drag and a release are for the chat's selection only.
                match translate_mouse(mouse) {
                    Action::MouseDrag { .. } | Action::MouseUp { .. } => Action::None,
                    action => action,
                }
            }
            Event::Mouse(mouse) => translate_mouse(mouse),
            Event::Paste(text) if mode == EventMode::Terminal => match escape.take_pending_prefix()
            {
                Some(prefix) => Action::TerminalPrefixedPaste(prefix, text),
                None => Action::TerminalPaste(text),
            },
            Event::Paste(_) if mode == EventMode::Workspace => {
                escape.reset();
                Action::None
            }
            Event::Paste(text) if matches!(mode, EventMode::Input | EventMode::Chats) => {
                Action::Paste(text)
            }
            Event::Paste(_) => Action::None,
            Event::Resize(_, _) if mode == EventMode::Workspace => {
                escape.reset();
                Action::Resize
            }
            Event::Resize(_, _) => Action::Resize,
            Event::FocusGained => Action::FocusGained,
            _ => Action::None,
        };
        Ok(Some(action))
    } else {
        Ok(None)
    }
}

/// Chat mode: input mode's keys, but a chorded character (`^d`, `⌥x`) is no letter, so no action
/// outside Write needs or answers to a modifier. AltGr (both) still types its character.
pub(crate) fn translate_chat_key(key: KeyEvent) -> Action {
    let chord =
        key.modifiers.contains(KeyModifiers::CONTROL) != key.modifiers.contains(KeyModifiers::ALT);
    match translate_input_key(key) {
        Action::InputChar(_) if chord => Action::None,
        action => action,
    }
}

/// Input mode: only special keys are translated; all chars go to the buffer.
fn translate_input_key(key: KeyEvent) -> Action {
    // ^ The two chords a text field takes; any other modifier types as before.
    match (key.modifiers, key.code) {
        (KeyModifiers::ALT | KeyModifiers::SHIFT, KeyCode::Enter)
        | (KeyModifiers::CONTROL, KeyCode::Char('j')) => return Action::InputNewline,
        (KeyModifiers::CONTROL, KeyCode::Char('a')) => return Action::InputEdit(Edit::LineStart),
        (KeyModifiers::CONTROL, KeyCode::Char('e')) => return Action::InputEdit(Edit::LineEnd),
        (KeyModifiers::CONTROL, KeyCode::Char('w')) | (KeyModifiers::ALT, KeyCode::Backspace) => {
            return Action::InputEdit(Edit::DeleteWord)
        }
        (KeyModifiers::CONTROL, KeyCode::Char('u')) => {
            return Action::InputEdit(Edit::DeleteToStart)
        }
        (KeyModifiers::CONTROL, KeyCode::Char('k')) => return Action::InputEdit(Edit::DeleteToEnd),
        (KeyModifiers::ALT, KeyCode::Left | KeyCode::Char('b')) => {
            return Action::InputEdit(Edit::WordLeft)
        }
        (KeyModifiers::ALT, KeyCode::Right | KeyCode::Char('f')) => {
            return Action::InputEdit(Edit::WordRight)
        }
        _ => {}
    }
    match key.code {
        KeyCode::Home => Action::InputEdit(Edit::LineStart),
        KeyCode::End => Action::InputEdit(Edit::LineEnd),
        KeyCode::Enter => Action::Select,
        KeyCode::Esc => Action::InputEscape,
        KeyCode::Backspace => Action::InputBackspace,
        KeyCode::Tab => Action::InputTab,
        KeyCode::BackTab => Action::InputBackTab,
        KeyCode::Down => Action::NavigateDown,
        KeyCode::Up => Action::NavigateUp,
        KeyCode::Left => Action::NavigateLeft,
        KeyCode::Right => Action::NavigateRight,
        KeyCode::PageUp => Action::PageUp,
        KeyCode::PageDown => Action::PageDown,
        KeyCode::Char(c) => Action::InputChar(c),
        _ => Action::None,
    }
}

fn translate_mouse(mouse: MouseEvent) -> Action {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => Action::MouseClick {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::Drag(MouseButton::Left) => Action::MouseDrag {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::Up(MouseButton::Left) => Action::MouseUp {
            col: mouse.column,
            row: mouse.row,
        },
        MouseEventKind::ScrollUp | MouseEventKind::ScrollLeft => Action::MouseScroll {
            col: mouse.column,
            row: mouse.row,
            delta: -1,
        },
        MouseEventKind::ScrollDown | MouseEventKind::ScrollRight => Action::MouseScroll {
            col: mouse.column,
            row: mouse.row,
            delta: 1,
        },
        _ => Action::None,
    }
}

// ^ [[Keybindings]] Scope-specific meaning stays in dispatch, not translation.
fn translate_key(key: KeyEvent) -> Action {
    match (key.modifiers, key.code) {
        (KeyModifiers::NONE, KeyCode::Char('q')) => Action::Quit,
        (KeyModifiers::SHIFT, KeyCode::Char('Q')) | (KeyModifiers::NONE, KeyCode::Char('Q')) => {
            Action::HardQuit
        }
        (KeyModifiers::NONE, KeyCode::Char('j')) | (KeyModifiers::NONE, KeyCode::Down) => {
            Action::NavigateDown
        }
        (KeyModifiers::NONE, KeyCode::Char('k')) | (KeyModifiers::NONE, KeyCode::Up) => {
            Action::NavigateUp
        }
        (KeyModifiers::NONE, KeyCode::Char('h')) | (KeyModifiers::NONE, KeyCode::Left) => {
            Action::NavigateLeft
        }
        (KeyModifiers::NONE, KeyCode::Char('l')) | (KeyModifiers::NONE, KeyCode::Right) => {
            Action::NavigateRight
        }
        (KeyModifiers::NONE, KeyCode::Enter) => Action::Select,
        (KeyModifiers::NONE, KeyCode::Tab) => Action::InputTab,
        (KeyModifiers::NONE, KeyCode::PageUp) => Action::PageUp,
        (KeyModifiers::NONE, KeyCode::PageDown) => Action::PageDown,
        (KeyModifiers::SHIFT, KeyCode::Char('G')) | (KeyModifiers::NONE, KeyCode::Char('G')) => {
            Action::JumpEnd
        }
        (KeyModifiers::NONE, KeyCode::Char(' ')) => Action::Toggle,
        (KeyModifiers::NONE, KeyCode::Char('p')) => Action::AddProject,
        (KeyModifiers::NONE, KeyCode::Char('w')) => Action::AddWorktree,
        (KeyModifiers::NONE, KeyCode::Char('s')) => Action::AddSession,
        (KeyModifiers::SHIFT, KeyCode::Char('|')) | (KeyModifiers::NONE, KeyCode::Char('|')) => {
            Action::SplitPaneVertical
        }
        (KeyModifiers::NONE, KeyCode::Char('-')) => Action::SplitPaneHorizontal,
        (KeyModifiers::NONE, KeyCode::Char('u')) => Action::AddRoutine,
        (KeyModifiers::NONE, KeyCode::Char('d')) => Action::Delete,
        (KeyModifiers::NONE, KeyCode::Char('e')) => Action::Edit,
        (KeyModifiers::NONE, KeyCode::Char(',')) => Action::EditGlobalConfig,
        (KeyModifiers::NONE, KeyCode::Char('r')) => Action::SetAlias,
        (KeyModifiers::SHIFT, KeyCode::Char('R')) | (KeyModifiers::NONE, KeyCode::Char('R')) => {
            Action::Refresh
        }
        (KeyModifiers::NONE, KeyCode::Char('?')) => Action::Help,
        (KeyModifiers::NONE, KeyCode::Char('y')) => Action::ConfirmYes,
        (KeyModifiers::SHIFT, KeyCode::Char('H')) | (KeyModifiers::NONE, KeyCode::Char('H')) => {
            Action::ConfirmHalt
        }
        (KeyModifiers::NONE, KeyCode::Char('n')) => Action::NextAttention,
        (KeyModifiers::SHIFT, KeyCode::Char('N')) | (KeyModifiers::NONE, KeyCode::Char('N')) => {
            Action::PrevAttention
        }
        (KeyModifiers::NONE, KeyCode::Char('x')) => Action::DismissAttention,
        (KeyModifiers::NONE, KeyCode::Char('m')) => Action::EnterMove,
        (KeyModifiers::NONE, KeyCode::Char(']')) => Action::JumpProjectDown,
        (KeyModifiers::NONE, KeyCode::Char('[')) => Action::JumpProjectUp,
        (KeyModifiers::NONE, KeyCode::Char('a')) => Action::NextActive,
        (KeyModifiers::SHIFT, KeyCode::Char('A')) | (KeyModifiers::NONE, KeyCode::Char('A')) => {
            Action::PrevActive
        }
        (KeyModifiers::NONE, KeyCode::Char('i')) => Action::NextIdle,
        (KeyModifiers::SHIFT, KeyCode::Char('I')) | (KeyModifiers::NONE, KeyCode::Char('I')) => {
            Action::PrevIdle
        }
        (KeyModifiers::SHIFT, KeyCode::Char('C')) | (KeyModifiers::NONE, KeyCode::Char('C')) => {
            Action::SendCtrlC
        }
        (KeyModifiers::NONE, KeyCode::Char('g')) => Action::AssignGroup,
        (KeyModifiers::SHIFT, KeyCode::Char('P')) | (KeyModifiers::NONE, KeyCode::Char('P')) => {
            Action::ProfileNext
        }
        (KeyModifiers::NONE, KeyCode::Char('/')) => Action::SearchStart,
        (KeyModifiers::NONE, KeyCode::Char('v')) => Action::Panels,
        (KeyModifiers::SHIFT, KeyCode::Char('M')) | (KeyModifiers::NONE, KeyCode::Char('M')) => {
            Action::MachinePanels
        }
        (KeyModifiers::SHIFT, KeyCode::Char('S')) | (KeyModifiers::NONE, KeyCode::Char('S')) => {
            Action::Shell
        }
        (KeyModifiers::SHIFT, KeyCode::Char('L')) | (KeyModifiers::NONE, KeyCode::Char('L')) => {
            Action::Land
        }
        (KeyModifiers::SHIFT, KeyCode::Char('{')) | (KeyModifiers::NONE, KeyCode::Char('{')) => {
            Action::GroupPrev
        }
        (KeyModifiers::SHIFT, KeyCode::Char('}')) | (KeyModifiers::NONE, KeyCode::Char('}')) => {
            Action::GroupNext
        }
        (KeyModifiers::SHIFT, KeyCode::Char('T')) | (KeyModifiers::NONE, KeyCode::Char('T')) => {
            Action::GroupManager
        }
        (KeyModifiers::NONE, KeyCode::Esc) => Action::InputEscape,
        (KeyModifiers::NONE, KeyCode::Backspace) => Action::InputBackspace,
        _ => Action::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editing keys of a text field: a new line (`⌥⏎`, `⇧⏎`, `^j`), the line's ends, words and
    /// what to delete; a key of no chord still types its letter.
    #[test]
    fn a_text_field_reads_its_editing_chords() {
        let key = |code, modifiers| translate_input_key(KeyEvent::new(code, modifiers));
        let (ctrl, alt) = (KeyModifiers::CONTROL, KeyModifiers::ALT);
        for (got, want) in [
            (key(KeyCode::Enter, alt), Action::InputNewline),
            (
                key(KeyCode::Enter, KeyModifiers::SHIFT),
                Action::InputNewline,
            ),
            (key(KeyCode::Char('j'), ctrl), Action::InputNewline),
            (
                key(KeyCode::Home, KeyModifiers::NONE),
                Action::InputEdit(Edit::LineStart),
            ),
            (
                key(KeyCode::Char('a'), ctrl),
                Action::InputEdit(Edit::LineStart),
            ),
            (
                key(KeyCode::End, KeyModifiers::NONE),
                Action::InputEdit(Edit::LineEnd),
            ),
            (
                key(KeyCode::Char('e'), ctrl),
                Action::InputEdit(Edit::LineEnd),
            ),
            (key(KeyCode::Left, alt), Action::InputEdit(Edit::WordLeft)),
            (
                key(KeyCode::Char('b'), alt),
                Action::InputEdit(Edit::WordLeft),
            ),
            (key(KeyCode::Right, alt), Action::InputEdit(Edit::WordRight)),
            (
                key(KeyCode::Char('f'), alt),
                Action::InputEdit(Edit::WordRight),
            ),
            (
                key(KeyCode::Char('w'), ctrl),
                Action::InputEdit(Edit::DeleteWord),
            ),
            (
                key(KeyCode::Backspace, alt),
                Action::InputEdit(Edit::DeleteWord),
            ),
            (
                key(KeyCode::Char('u'), ctrl),
                Action::InputEdit(Edit::DeleteToStart),
            ),
            (
                key(KeyCode::Char('k'), ctrl),
                Action::InputEdit(Edit::DeleteToEnd),
            ),
            (
                key(KeyCode::Char('x'), KeyModifiers::NONE),
                Action::InputChar('x'),
            ),
        ] {
            assert_eq!(got, want);
        }
    }

    #[test]
    fn horizontal_navigation_requires_prefix_and_keeps_workspace_input_unchanged() {
        for (code, expected) in [
            (KeyCode::Char('l'), TerminalEscapeAction::NextSession),
            (KeyCode::Right, TerminalEscapeAction::NextSession),
            (KeyCode::Char('h'), TerminalEscapeAction::PrevSession),
            (KeyCode::Left, TerminalEscapeAction::PrevSession),
        ] {
            for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL] {
                let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
                let bare = KeyEvent::new(code, modifiers);
                assert_eq!(
                    sequence.terminal_key(bare),
                    TerminalEscapeAction::Forward(vec![bare])
                );
                assert_eq!(
                    sequence.terminal_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
                    TerminalEscapeAction::Pending
                );
                assert_eq!(sequence.terminal_key(bare), expected);
                assert!(!sequence.is_pending());
            }
            for modifiers in [KeyModifiers::SHIFT, KeyModifiers::ALT] {
                let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
                let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
                let key = KeyEvent::new(code, modifiers);
                assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
                assert_eq!(
                    sequence.terminal_key(key),
                    TerminalEscapeAction::Forward(vec![prefix, key])
                );
            }
            let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
            sequence.workspace_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
            assert_eq!(
                sequence.workspace_key(KeyEvent::new(code, KeyModifiers::NONE)),
                WorkspaceEscapeAction::Pending
            );
            assert!(!sequence.is_pending());
        }
    }

    #[test]
    fn escape_sequence_requires_a_modified_prefix_and_normalizes_its_label() {
        assert!(EscapeSequence::parse("space w").is_none());
        let sequence = EscapeSequence::parse("control+a w").unwrap();
        assert_eq!(sequence.label, "Ctrl+A W");
    }

    #[test]
    fn escape_sequence_reserves_terminal_command_suffixes() {
        for suffix in [
            "a", "shift+a", "b", "shift+b", "i", "shift+i", "j", "shift+j", "k", "shift+k", "n",
            "shift+n", "q", "shift+q", "{", "shift+{", "}", "shift+}",
        ] {
            assert!(
                EscapeSequence::parse(&format!("ctrl+a {suffix}")).is_none(),
                "{suffix} must be reserved"
            );
        }
        assert_eq!(
            EscapeSequence::parse("ctrl+a w").unwrap().quit_label(),
            Some("Ctrl+A Q".into())
        );
    }

    #[test]
    fn escape_sequence_forwards_unknown_suffix_and_doubles_literal_prefix() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
        assert_eq!(
            sequence.terminal_key(x),
            TerminalEscapeAction::Forward(vec![prefix, x])
        );
        assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
        assert_eq!(
            sequence.terminal_key(prefix),
            TerminalEscapeAction::Forward(vec![prefix])
        );
    }

    #[test]
    fn escape_sequence_flushes_pending_prefix_before_non_key_input() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
        assert_eq!(sequence.take_pending_prefix(), Some(prefix));
        assert_eq!(sequence.take_pending_prefix(), None);
    }

    #[test]
    fn escape_sequence_cancels_pending_prefix_on_escape_only() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let escape = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();

        assert_eq!(
            sequence.terminal_key(escape),
            TerminalEscapeAction::Forward(vec![escape])
        );
        assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
        assert_eq!(sequence.terminal_key(escape), TerminalEscapeAction::Cancel);
        assert!(!sequence.is_pending());
    }

    #[test]
    fn escape_sequence_focuses_workspace_on_suffix() {
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(
            sequence.terminal_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            TerminalEscapeAction::Pending
        );
        assert_eq!(
            sequence.terminal_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE)),
            TerminalEscapeAction::Escape
        );
    }

    #[test]
    fn escape_sequence_quits_on_prefixed_q_with_or_without_held_modifier() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();

        for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL] {
            assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
            assert_eq!(
                sequence.terminal_key(KeyEvent::new(KeyCode::Char('q'), modifiers)),
                TerminalEscapeAction::Quit
            );
        }
    }

    #[test]
    fn escape_sequence_toggles_sidebar_with_or_without_held_modifier() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();

        for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL] {
            assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
            assert_eq!(
                sequence.terminal_key(KeyEvent::new(KeyCode::Char('b'), modifiers)),
                TerminalEscapeAction::ToggleSidebar
            );
        }
        assert_eq!(sequence.sidebar_label(), Some("Ctrl+A B".into()));
    }

    #[test]
    fn escape_sequence_routes_state_and_sibling_navigation() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let cases = [
            (
                KeyCode::Char('i'),
                KeyModifiers::NONE,
                TerminalEscapeAction::NextIdle,
            ),
            (
                KeyCode::Char('i'),
                KeyModifiers::CONTROL,
                TerminalEscapeAction::NextIdle,
            ),
            (
                KeyCode::Char('I'),
                KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevIdle,
            ),
            (
                KeyCode::Char('I'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevIdle,
            ),
            (
                KeyCode::Char('a'),
                KeyModifiers::NONE,
                TerminalEscapeAction::NextActive,
            ),
            (
                KeyCode::Char('A'),
                KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevActive,
            ),
            (
                KeyCode::Char('A'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevActive,
            ),
            (
                KeyCode::Char('n'),
                KeyModifiers::NONE,
                TerminalEscapeAction::NextAttention,
            ),
            (
                KeyCode::Char('n'),
                KeyModifiers::CONTROL,
                TerminalEscapeAction::NextAttention,
            ),
            (
                KeyCode::Char('N'),
                KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevAttention,
            ),
            (
                KeyCode::Char('N'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                TerminalEscapeAction::PrevAttention,
            ),
            (
                KeyCode::Char('l'),
                KeyModifiers::NONE,
                TerminalEscapeAction::NextSession,
            ),
            (
                KeyCode::Right,
                KeyModifiers::CONTROL,
                TerminalEscapeAction::NextSession,
            ),
            (
                KeyCode::Char('h'),
                KeyModifiers::CONTROL,
                TerminalEscapeAction::PrevSession,
            ),
            (
                KeyCode::Left,
                KeyModifiers::NONE,
                TerminalEscapeAction::PrevSession,
            ),
            (
                KeyCode::Char('j'),
                KeyModifiers::NONE,
                TerminalEscapeAction::NextSession,
            ),
            (
                KeyCode::Down,
                KeyModifiers::CONTROL,
                TerminalEscapeAction::NextSession,
            ),
            (
                KeyCode::Char('k'),
                KeyModifiers::CONTROL,
                TerminalEscapeAction::PrevSession,
            ),
            (
                KeyCode::Up,
                KeyModifiers::NONE,
                TerminalEscapeAction::PrevSession,
            ),
        ];
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        for (code, modifiers, expected) in cases {
            assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
            assert_eq!(
                sequence.terminal_key(KeyEvent::new(code, modifiers)),
                expected
            );
        }
    }

    #[test]
    fn prefixed_braces_are_consumed_as_distinct_group_navigation_commands() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        let mut actions = Vec::new();

        for (character, modifiers) in [
            ('}', KeyModifiers::SHIFT),
            ('}', KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            ('{', KeyModifiers::SHIFT),
            ('{', KeyModifiers::CONTROL | KeyModifiers::SHIFT),
        ] {
            assert_eq!(sequence.terminal_key(prefix), TerminalEscapeAction::Pending);
            let action = sequence.terminal_key(KeyEvent::new(KeyCode::Char(character), modifiers));
            assert!(
                !matches!(action, TerminalEscapeAction::Forward(_)),
                "prefixed {character} with {modifiers:?} was forwarded"
            );
            actions.push(action);
        }

        assert_eq!(actions[0], actions[1]);
        assert_eq!(actions[2], actions[3]);
        assert_ne!(actions[0], actions[2]);
    }

    #[test]
    fn workspace_sequence_quits_consumes_commands_and_forwards_unknown_suffixes() {
        let prefix = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();

        for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL] {
            assert_eq!(
                sequence.workspace_key(prefix),
                WorkspaceEscapeAction::Pending
            );
            assert_eq!(
                sequence.workspace_key(KeyEvent::new(KeyCode::Char('q'), modifiers)),
                WorkspaceEscapeAction::Quit
            );
        }
        assert_eq!(
            sequence.workspace_key(prefix),
            WorkspaceEscapeAction::Pending
        );
        assert_eq!(
            sequence.workspace_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE)),
            WorkspaceEscapeAction::Pending
        );
        assert_eq!(
            sequence.workspace_key(prefix),
            WorkspaceEscapeAction::Pending
        );
        let edit = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE);
        assert_eq!(
            sequence.workspace_key(edit),
            WorkspaceEscapeAction::Forward(edit)
        );
        assert_eq!(translate_key(edit), Action::Edit);

        for (command, modifiers) in [
            ('a', KeyModifiers::NONE),
            ('A', KeyModifiers::SHIFT),
            ('b', KeyModifiers::NONE),
            ('i', KeyModifiers::NONE),
            ('I', KeyModifiers::SHIFT),
            ('n', KeyModifiers::NONE),
            ('N', KeyModifiers::SHIFT),
        ] {
            assert_eq!(
                sequence.workspace_key(prefix),
                WorkspaceEscapeAction::Pending
            );
            assert_eq!(
                sequence.workspace_key(KeyEvent::new(KeyCode::Char(command), modifiers)),
                WorkspaceEscapeAction::Pending
            );
        }

        for (key, action) in [
            (
                KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
                Action::NavigateDown,
            ),
            (
                KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
                Action::NavigateDown,
            ),
            (
                KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE),
                Action::NavigateUp,
            ),
            (
                KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
                Action::NavigateUp,
            ),
        ] {
            assert_eq!(
                sequence.workspace_key(prefix),
                WorkspaceEscapeAction::Pending
            );
            assert_eq!(
                sequence.workspace_key(key),
                WorkspaceEscapeAction::Forward(key)
            );
            assert_eq!(translate_key(key), action);
        }

        assert_eq!(
            sequence.workspace_key(prefix),
            WorkspaceEscapeAction::Pending
        );
        sequence.reset();
        let quit = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        assert_eq!(
            sequence.workspace_key(quit),
            WorkspaceEscapeAction::Forward(quit)
        );
    }

    #[test]
    fn single_chord_focus_behavior_has_no_prefixed_quit() {
        let chord = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::ALT);
        let mut sequence = EscapeSequence::parse("alt+g").unwrap();

        assert_eq!(sequence.quit_label(), None);
        assert_eq!(sequence.sidebar_label(), None);
        assert_eq!(sequence.terminal_key(chord), TerminalEscapeAction::Escape);
        assert_eq!(
            sequence.workspace_key(chord),
            WorkspaceEscapeAction::Forward(chord)
        );
    }

    #[test]
    fn escape_sequence_accepts_suffix_while_prefix_modifier_is_still_held() {
        let mut sequence = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(
            sequence.terminal_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            TerminalEscapeAction::Pending
        );
        assert_eq!(
            sequence.terminal_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)),
            TerminalEscapeAction::Escape
        );
    }

    #[test]
    fn uppercase_q_is_a_distinct_hard_quit_action() {
        assert_eq!(
            translate_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Action::Quit
        );
        let uppercase_q = KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::SHIFT);
        assert_eq!(translate_key(uppercase_q), Action::HardQuit);
        assert_eq!(translate_input_key(uppercase_q), Action::InputChar('Q'));
        assert_eq!(
            translate_input_key(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE)),
            Action::None
        );
        assert_eq!(
            translate_input_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE)),
            Action::None
        );

        let mut terminal_escape = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(
            terminal_escape.terminal_key(uppercase_q),
            TerminalEscapeAction::Forward(vec![uppercase_q])
        );
    }

    #[test]
    fn configured_horizontal_escape_suffix_wins_and_hint_advertises_a_working_alias() {
        for (suffix, label) in [('h', "k/l"), ('l', "h/j")] {
            let mut sequence = EscapeSequence::parse(&format!("ctrl+a {suffix}")).unwrap();
            assert_eq!(sequence.session_navigation_label(), label);
            for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL] {
                assert_eq!(
                    sequence.terminal_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
                    TerminalEscapeAction::Pending
                );
                assert_eq!(
                    sequence.terminal_key(KeyEvent::new(KeyCode::Char(suffix), modifiers)),
                    TerminalEscapeAction::Escape
                );
            }
        }
    }

    #[test]
    fn unprefixed_iteration_letters_are_forwarded_to_the_terminal() {
        let mut terminal_escape = EscapeSequence::parse("ctrl+a w").unwrap();
        for (value, modifiers) in [
            ('h', KeyModifiers::NONE),
            ('l', KeyModifiers::NONE),
            ('j', KeyModifiers::NONE),
            ('k', KeyModifiers::NONE),
            ('i', KeyModifiers::NONE),
            ('I', KeyModifiers::SHIFT),
            ('a', KeyModifiers::NONE),
            ('A', KeyModifiers::SHIFT),
        ] {
            let key = KeyEvent::new(KeyCode::Char(value), modifiers);
            assert_eq!(
                terminal_escape.terminal_key(key),
                TerminalEscapeAction::Forward(vec![key])
            );
        }
    }

    #[test]
    fn c_has_no_workspace_command_but_remains_terminal_input() {
        let c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE);
        assert_eq!(translate_key(c), Action::None);

        let mut terminal_escape = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(
            terminal_escape.terminal_key(c),
            TerminalEscapeAction::Forward(vec![c])
        );
    }

    #[test]
    fn comma_opens_global_config_only_from_workspace_translation() {
        let comma = KeyEvent::new(KeyCode::Char(','), KeyModifiers::NONE);
        assert_eq!(translate_key(comma), Action::EditGlobalConfig);

        let mut terminal_escape = EscapeSequence::parse("ctrl+a w").unwrap();
        assert_eq!(
            terminal_escape.terminal_key(comma),
            TerminalEscapeAction::Forward(vec![comma])
        );
    }

    #[test]
    fn workspace_removes_send_text_but_keeps_interrupt_and_group_assignment() {
        let send = KeyEvent::new(KeyCode::Char('S'), KeyModifiers::SHIFT);
        let interrupt = KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT);
        let assign = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        // ^ `S` is a chat's shell now; Workspace dispatch ignores it.
        assert_eq!(translate_key(send), Action::Shell);
        assert_eq!(translate_key(interrupt), Action::SendCtrlC);
        assert_eq!(translate_key(assign), Action::AssignGroup);
    }

    #[test]
    fn workspace_mouse_wheel_preserves_header_coordinates_and_direction() {
        let up = translate_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 12,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            up,
            Action::MouseScroll {
                col: 12,
                row: 0,
                delta: -1,
            }
        );
    }

    #[test]
    fn pane_split_keys_are_direct_workspace_actions() {
        assert_eq!(
            translate_key(KeyEvent::new(KeyCode::Char('|'), KeyModifiers::SHIFT)),
            Action::SplitPaneVertical
        );
        assert_eq!(
            translate_key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE)),
            Action::SplitPaneHorizontal
        );
    }
}
