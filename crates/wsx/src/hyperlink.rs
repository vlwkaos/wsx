//! OSC 8 hyperlinks for the web links of a chat message. Ratatui counts the printable bytes of an
//! escape in a cell's symbol as width, so a link cannot ride in the buffer: after a frame is
//! drawn, the runs of its web links are written once more in place, the same words in the same
//! look, inside the escape (`emit`). Only on terminals that are known to read it (`supported`).
//! ref: docs/tasks.md "TUI"
use std::io::{self, Write};

/// A web link's words as drawn: where, what they say, where they go, and whether the link is the
/// selected one (reversed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub row: u16,
    pub col: u16,
    pub text: String,
    pub url: String,
    pub selected: bool,
}

/// Whether this terminal opens an OSC 8 link on a click: iTerm2, WezTerm, kitty, Ghostty, foot,
/// VS Code's, Windows Terminal and VTE 0.50 or newer; not through tmux or screen.
pub fn supported(var: impl Fn(&str) -> Option<String>) -> bool {
    if var("TMUX").is_some() || var("STY").is_some() {
        return false;
    }
    let program = var("TERM_PROGRAM").unwrap_or_default();
    let term = var("TERM").unwrap_or_default();
    ["iTerm.app", "WezTerm", "ghostty", "vscode"].contains(&program.as_str())
        || ["kitty", "ghostty", "foot", "wezterm"]
            .iter()
            .any(|name| term.contains(name))
        || var("KITTY_WINDOW_ID").is_some()
        || var("WT_SESSION").is_some()
        || var("VTE_VERSION").is_some_and(|version| version.parse::<u32>().is_ok_and(|v| v >= 5000))
}

/// Write each run over what the frame drew there, inside the link; the cursor comes back.
pub fn emit(out: &mut impl Write, runs: &[Run]) -> io::Result<()> {
    if runs.is_empty() {
        return Ok(());
    }
    // ^ Save the cursor, as the frame left it (the message line's), and restore it after.
    write!(out, "\x1b7")?;
    for run in runs {
        // ^ The look of a link in the chat: accent and underlined, reversed when selected. This
        // write goes past ratatui's buffer, which drops control characters: a run with one in
        // its address or its words would reach the terminal as an escape, so it is not linked.
        if run
            .url
            .chars()
            .chain(run.text.chars())
            .any(char::is_control)
        {
            continue;
        }
        let reverse = if run.selected { ";7" } else { "" };
        write!(
            out,
            "\x1b[{};{}H\x1b]8;;{}\x1b\\\x1b[38;2;102;153;255;4{}m{}\x1b[0m\x1b]8;;\x1b\\",
            run.row + 1,
            run.col + 1,
            run.url,
            reverse,
            run.text
        )?;
    }
    write!(out, "\x1b8")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run is written inside its link, in place, and the cursor comes back.
    #[test]
    fn a_run_is_written_inside_its_link_and_the_cursor_returns() {
        let mut out = Vec::new();
        let run = Run {
            row: 4,
            col: 9,
            text: "the notes".into(),
            url: "https://example.com/n".into(),
            selected: false,
        };
        emit(&mut out, std::slice::from_ref(&run)).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.starts_with("\x1b7\x1b[5;10H\x1b]8;;https://example.com/n\x1b\\"),
            "{out:?}"
        );
        assert!(out.contains("the notes\x1b[0m\x1b]8;;\x1b\\"), "{out:?}");
        assert!(out.ends_with("\x1b8"), "{out:?}");
        // ^ An escape in a message's words or address is never written.
        for hostile in [
            Run {
                text: "the \x1b]0;owned\x07 notes".into(),
                ..run.clone()
            },
            Run {
                url: "https://example.com/\x1b\\".into(),
                ..run.clone()
            },
        ] {
            let mut screened = Vec::new();
            emit(&mut screened, &[hostile]).unwrap();
            assert_eq!(
                screened, b"\x1b7\x1b8",
                "only the cursor's save and restore"
            );
        }
        // ^ Nothing to link: nothing written, not even the cursor's save.
        let mut none = Vec::new();
        emit(&mut none, &[]).unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn only_terminals_that_read_the_escape_get_it() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            }
        };
        assert!(supported(env(&[("TERM_PROGRAM", "ghostty")])));
        assert!(supported(env(&[("TERM", "xterm-kitty")])));
        assert!(supported(env(&[("VTE_VERSION", "7200")])));
        assert!(!supported(env(&[("VTE_VERSION", "4000")])));
        assert!(!supported(env(&[("TERM", "xterm-256color")])));
        assert!(!supported(env(&[
            ("TERM_PROGRAM", "iTerm.app"),
            ("TMUX", "/tmp/t")
        ])));
    }
}
