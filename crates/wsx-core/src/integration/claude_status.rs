use crate::runtime::AgentState;
use std::time::Duration;

pub const WORKING_EVENT_LEAD: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvidence {
    Idle,
    Working,
    Blocked,
}

pub fn classify(title: &str, text: &str) -> Option<TerminalEvidence> {
    if title_is_working(title) {
        return Some(TerminalEvidence::Working);
    }

    let recent = text
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>();
    // ^ A narrow pane wraps Claude's hint line ("… Esc" / "to cancel" at 40 columns,
    // Claude Code 2.1.309): match the words across rows.
    let lower = recent
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let visible_choice = lower.contains("enter to confirm")
        || lower.contains("enter to select")
        || lower.contains("arrow keys to navigate")
        || lower.contains("arrows to navigate")
        || lower.contains("↑/↓ to navigate")
        || lower.contains("↑↓ to navigate");
    // "Do you want to proceed?" for a command, "Do you want to create notes.txt?" and
    // "Do you want to make this edit to main.rs?" for a file.
    let visible_permission = lower.contains("do you want to ")
        && (lower.contains("1. yes")
            || lower.contains("2. yes")
            || lower.contains("2. no")
            || lower.contains("3. no"));
    if (lower.contains("esc to cancel") && (visible_choice || visible_permission))
        || (lower.contains("run a dynamic workflow?") && lower.contains("esc to cancel"))
    {
        return Some(TerminalEvidence::Blocked);
    }
    if title_is_idle(title) {
        return Some(TerminalEvidence::Idle);
    }

    // ^ No title (a live handoff before it kept one, or none set yet): the editor's prompt. Claude
    // 2.1.3xx draws it between two borders with up to seven footer rows below, so the prompt is
    // either among the last three rows or right under a border with another border below it; an
    // old prompt in the scrollback has neither.
    let border = |line: &&str| {
        let line = line.trim();
        !line.is_empty() && line.chars().all(|c| matches!(c, '─' | '━'))
    };
    // ^ A menu's choice (`❯ 1. Default` in /model) is no editor.
    let choice = |rest: &str| {
        let rest = rest.trim_start();
        let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        digits.len() < rest.len() && digits.starts_with('.')
    };
    let editor = recent.iter().enumerate().rev().any(|(at, line)| {
        line.trim_start()
            .strip_prefix('❯')
            .is_some_and(|rest| !choice(rest))
            && at > 0
            && border(&recent[at - 1])
            && recent[at + 1..].iter().any(border)
    });
    (editor
        || recent
            .iter()
            .rev()
            .take(3)
            .any(|line| line.trim_start().starts_with('❯')))
    .then_some(TerminalEvidence::Idle)
}

pub fn reconcile(
    event_state: AgentState,
    event_age: Duration,
    terminal: Option<TerminalEvidence>,
    interrupt_requested: bool,
) -> AgentState {
    match event_state {
        AgentState::Done | AgentState::Error | AgentState::Blocked => event_state,
        AgentState::Working => match terminal {
            Some(TerminalEvidence::Blocked) => AgentState::Blocked,
            Some(TerminalEvidence::Idle)
                if interrupt_requested && event_age >= WORKING_EVENT_LEAD =>
            {
                AgentState::Idle
            }
            _ => AgentState::Working,
        },
        AgentState::Idle | AgentState::Unknown => match terminal {
            Some(TerminalEvidence::Working) => AgentState::Working,
            Some(TerminalEvidence::Blocked) => AgentState::Blocked,
            Some(TerminalEvidence::Idle) => AgentState::Idle,
            None => event_state,
        },
    }
}

fn title_is_working(title: &str) -> bool {
    let Some(first) = title.trim_start().chars().next() else {
        return false;
    };
    matches!(first, '\u{2800}'..='\u{28ff}' | '◐' | '◓' | '◑' | '◒')
}

fn title_is_idle(title: &str) -> bool {
    title.trim_start().starts_with('✳')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifier_accepts_only_visible_claude_chrome() {
        for title in ["⠋ task", "◐ task"] {
            assert_eq!(classify(title, ""), Some(TerminalEvidence::Working));
        }
        assert_eq!(classify("✳ task", ""), Some(TerminalEvidence::Idle));
        assert_eq!(
            classify(
                "",
                "Do you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel"
            ),
            Some(TerminalEvidence::Blocked)
        );
        assert_eq!(
            classify("", "────────────────\n❯ "),
            Some(TerminalEvidence::Idle)
        );
        assert_eq!(
            classify(
                "✳ task",
                "Do you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel"
            ),
            Some(TerminalEvidence::Blocked)
        );
        assert_eq!(
            classify(
                "project",
                "❯ old prompt\nassistant output\nrunning tool\nstatus"
            ),
            None
        );
        assert_eq!(
            classify("project", "previous output said esc to cancel yesterday"),
            None
        );
        // ^ Claude 2.1.3xx after a live handoff that lost its title: a draft in the editor,
        // three footer rows below it.
        let footer = "✻ Worked for 14m 33s · done 7:55 AM\n──────\n❯ build both\n──────\n  [S] pyt>main\n  Opus 5.5 high\n  ⏵⏵ auto mode on";
        assert_eq!(classify("", footer), Some(TerminalEvidence::Idle));
        assert_eq!(
            classify(
                "",
                "❯ old prompt\nassistant output\n──────\nrunning tool\nstatus\nmore"
            ),
            None
        );
        assert_eq!(
            classify(
                "",
                "Select model\n──────\n❯ 1. Default\n  2. Opus\n──────\nEsc to exit\nfooter"
            ),
            None
        );
    }

    #[test]
    fn reconciliation_preserves_outcomes_and_requires_interrupt_for_idle() {
        let settled = WORKING_EVENT_LEAD + Duration::from_millis(1);
        assert_eq!(
            reconcile(
                AgentState::Working,
                settled,
                Some(TerminalEvidence::Idle),
                false
            ),
            AgentState::Working
        );
        assert_eq!(
            reconcile(
                AgentState::Working,
                Duration::ZERO,
                Some(TerminalEvidence::Idle),
                true
            ),
            AgentState::Working
        );
        assert_eq!(
            reconcile(
                AgentState::Working,
                settled,
                Some(TerminalEvidence::Idle),
                true
            ),
            AgentState::Idle
        );
        assert_eq!(
            reconcile(
                AgentState::Working,
                settled,
                Some(TerminalEvidence::Blocked),
                false
            ),
            AgentState::Blocked
        );
        assert_eq!(
            reconcile(
                AgentState::Idle,
                settled,
                Some(TerminalEvidence::Working),
                false
            ),
            AgentState::Working
        );
        for state in [AgentState::Done, AgentState::Error, AgentState::Blocked] {
            assert_eq!(
                reconcile(state, settled, Some(TerminalEvidence::Idle), true),
                state
            );
        }
        assert_eq!(
            reconcile(AgentState::Working, settled, None, true),
            AgentState::Working
        );
    }
}
