use ratatui::{
    prelude::Stylize,
    style::{Color, Style},
};

// ^ Semantic wsx chrome. Explicit terminal-cell ANSI backgrounds remain content-owned.
const BACKGROUND: Color = Color::Rgb(8, 9, 11);
const PANEL: Color = Color::Rgb(14, 16, 20);
const PANEL_ACTIVE: Color = Color::Rgb(19, 22, 28);
/// What a drag selection in the chat's messages is lit with.
pub const SELECTION: Color = Color::Rgb(52, 84, 150);
const ROW_SELECTED: Color = Color::Rgb(36, 43, 55);
const ROW_MOVE: Color = Color::Rgb(27, 58, 49);
pub const TEXT: Color = Color::Rgb(224, 229, 237);
pub const TEXT_MUTED: Color = Color::Rgb(143, 152, 166);
pub const TEXT_SUBTLE: Color = Color::Rgb(99, 108, 123);
pub const ACCENT: Color = Color::Rgb(102, 153, 255);
/// The second accent: the bar of a post of wsx (the digest, `wsx task post`), apart from the asks bar's accent.
pub const SECONDARY: Color = Color::Rgb(184, 140, 240);
const ACCENT_MUTED: Color = Color::Rgb(92, 132, 208);
pub const SUCCESS: Color = Color::Rgb(88, 190, 112);
pub const WORKING: Color = Color::Rgb(137, 220, 158);
pub const IDLE: Color = Color::Rgb(226, 190, 118);
pub const DONE: Color = Color::Rgb(91, 199, 188);
/// A lead's color: one of four, from the name of its project, the same for every message it writes,
/// this chat's own lead's included. The owner's accent is not among them.
pub fn lead_color(project: &str) -> Color {
    let hash = project.chars().fold(0u32, |hash, char| {
        hash.wrapping_mul(31).wrapping_add(char as u32)
    });
    [
        IDLE,
        DONE,
        Color::Rgb(240, 137, 196),
        Color::Rgb(169, 209, 106),
    ][hash as usize % 4]
}

/// Whose color a message's writer takes: this chat's own lead has its project's, another chat's lead
/// the project that runs that chat (the web's `chatPlace`), so a lead has one color in its own chat
/// and in every other's. A chat no project is known for is colored by its bare name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Leads {
    own: String,
    /// Each other chat's name and the name of the project that runs it.
    peers: std::collections::HashMap<String, String>,
}

impl Leads {
    pub fn new(own: &str) -> Self {
        Self {
            own: own.into(),
            peers: Default::default(),
        }
    }

    /// Fill in the project of each chat; false when nothing changed.
    pub fn place(&mut self, peers: std::collections::HashMap<String, String>) -> bool {
        let changed = self.peers != peers;
        self.peers = peers;
        changed
    }

    /// The color of the writer with peer key `chat:<name>` (none: this chat's own lead).
    pub fn color(&self, peer: Option<&str>) -> Color {
        let Some(key) = peer else {
            return lead_color(&self.own);
        };
        let name = key.strip_prefix("chat:").unwrap_or(key);
        lead_color(self.peers.get(name).map_or(name, String::as_str))
    }
}
pub const BLOCKED: Color = Color::Rgb(234, 105, 126);
pub const UNKNOWN: Color = Color::Rgb(99, 108, 123);
pub const WARNING: Color = Color::Rgb(224, 151, 91);
pub const ERROR: Color = Color::Rgb(234, 105, 126);
pub const DIVIDER: Color = Color::Rgb(34, 39, 48);
const TOAST_BACKGROUND: Color = Color::Rgb(24, 28, 35);
const MODE_INPUT: Color = Color::Rgb(150, 126, 224);
const MODE_CONFIG: Color = Color::Rgb(184, 132, 224);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeBadge {
    Navigation,
    Terminal,
    Input,
    Confirm,
    Config,
    Move,
    Info,
    Routine,
}

// ^ [[wsx UI Patterns]] Backgrounds are bounded state affordances, never
// whole-surface defaults. Terminal ANSI backgrounds remain content-owned.
pub fn group_chip(active: bool) -> Style {
    if active {
        Style::default().fg(PANEL).bg(ACCENT).bold()
    } else {
        Style::default().fg(TEXT_MUTED).bg(PANEL_ACTIVE)
    }
}

pub fn terminal_titlebar() -> Style {
    Style::default().fg(TEXT).bg(PANEL_ACTIVE)
}

// ^ docs/terminal-context.md: one role per title level, used nowhere else in the row.
pub fn terminal_project() -> Style {
    Style::default().fg(ACCENT).bg(ROW_SELECTED).bold()
}

/// A worktree is a group heading: accent text on the bar itself, never a chip.
pub fn terminal_worktree(current: bool) -> Style {
    if current {
        Style::default().fg(ACCENT).bold()
    } else {
        Style::default().fg(ACCENT_MUTED)
    }
}

/// A session is an item: a chip that always starts with its state icon.
pub fn terminal_session(current: bool) -> Style {
    if current {
        Style::default().fg(TEXT).bg(ROW_SELECTED).bold()
    } else {
        Style::default().fg(TEXT_MUTED).bg(PANEL)
    }
}

pub fn terminal_group_rule() -> Style {
    Style::default().fg(TEXT_SUBTLE)
}

pub fn terminal_context() -> Style {
    Style::default().fg(TEXT_MUTED)
}

pub fn stale_project() -> Style {
    Style::default().fg(TEXT_MUTED)
}

pub fn group_scroll_control() -> Style {
    Style::default().fg(TEXT_MUTED).bold()
}

pub fn selected_row(move_mode: bool) -> Style {
    Style::default()
        .fg(TEXT)
        .bg(if move_mode { ROW_MOVE } else { ROW_SELECTED })
        .bold()
}

/// The background of `selected_row` alone, for a row whose words keep their own colours.
pub fn selected_block() -> Style {
    Style::default().bg(ROW_SELECTED)
}

pub fn accent_selection() -> Style {
    Style::default().fg(BACKGROUND).bg(ACCENT)
}

pub fn terminal_selection() -> Style {
    Style::default().fg(BACKGROUND).bg(ACCENT)
}

pub fn mode_badge(role: ModeBadge) -> Style {
    let background = match role {
        ModeBadge::Navigation => ACCENT,
        ModeBadge::Terminal => DONE,
        ModeBadge::Input => MODE_INPUT,
        ModeBadge::Confirm => BLOCKED,
        ModeBadge::Config => MODE_CONFIG,
        ModeBadge::Move => WORKING,
        ModeBadge::Info => TEXT_MUTED,
        ModeBadge::Routine => SUCCESS,
    };
    Style::default().fg(BACKGROUND).bg(background).bold()
}

pub fn toast_surface() -> Style {
    Style::default().bg(TOAST_BACKGROUND)
}

pub fn toast_accent(accent: Color) -> Style {
    Style::default().bg(accent)
}

pub fn scrollbar_track() -> Style {
    Style::default().fg(DIVIDER)
}

pub fn scrollbar_thumb() -> Style {
    Style::default().fg(TEXT_MUTED)
}

pub fn agent_label() -> Style {
    Style::default().fg(TEXT_MUTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brightness(color: Color) -> u16 {
        match color {
            Color::Rgb(red, green, blue) => red as u16 + green as u16 + blue as u16,
            _ => panic!("semantic theme colors must use explicit RGB values"),
        }
    }

    #[test]
    fn background_and_text_roles_keep_their_brightness_order() {
        assert!(brightness(BACKGROUND) < brightness(PANEL));
        assert!(brightness(PANEL) < brightness(PANEL_ACTIVE));
        assert!(brightness(PANEL_ACTIVE) < brightness(ROW_SELECTED));
        assert!(brightness(TEXT_SUBTLE) < brightness(TEXT_MUTED));
        assert!(brightness(TEXT_MUTED) < brightness(TEXT));
    }

    #[test]
    fn stale_project_style_is_muted_and_keeps_the_row_background_clear() {
        let stale = stale_project();

        assert_eq!(stale.fg, Some(TEXT_MUTED));
        assert_eq!(stale.bg, None);
        assert_ne!(stale, Style::default().fg(TEXT));
        assert_eq!(selected_row(false).fg, Some(TEXT));
        assert_ne!(stale.fg, selected_row(false).fg);
    }

    #[test]
    fn chrome_backgrounds_flow_through_semantic_theme_roles() {
        let ui_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        for entry in std::fs::read_dir(ui_dir).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for (line_number, line) in source.lines().enumerate() {
                if !line.contains(".bg(") || path.file_name().unwrap() == "theme.rs" {
                    continue;
                }
                let terminal_ansi_background = path.file_name().unwrap() == "preview.rs"
                    && line.contains("style = style.bg(Color::Rgb");
                assert!(
                    terminal_ansi_background,
                    "direct chrome background at {}:{}",
                    path.display(),
                    line_number + 1
                );
            }
        }
    }
}
