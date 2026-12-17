//! A task's head at the top of its thread: the title, where the task stands (the model muted),
//! then what changed, what proves it and what is left open. A landed task's thread opens on it
//! (`Opens::Top`), as the web's does (docs/web-client-tasks.md "Task in its topic").
use super::{
    chat_view::state_color,
    text::{hard_wrap, wrap_cells},
    theme,
};
use ratatui::{
    prelude::Stylize,
    style::Style,
    text::{Line, Span},
};
use serde_json::Value;

/// What the head says, read from the ledger's row of the task (`ledger::closed_row`).
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct Head {
    pub id: u64,
    pub title: String,
    pub state: String,
    /// What the task waits for (`chat_view::status_words`), as the detail beside the chat says it.
    pub status: String,
    /// The agent and model words, drawn muted after the state.
    pub muted: String,
    pub changed: Vec<String>,
    pub proof: Vec<String>,
    pub left_open: Vec<String>,
}

impl Head {
    pub fn from_ledger(task: &Value) -> Option<Self> {
        let strings = |key: &str| -> Vec<String> {
            task[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect()
        };
        Some(Self {
            id: task["id"].as_u64()?,
            title: task["title"].as_str()?.to_string(),
            state: task["state"].as_str().unwrap_or_default().to_string(),
            status: crate::chat_view::status_words(task),
            muted: wsx_core::task::view::agent_label(&task["agent"]).unwrap_or_default(),
            changed: strings("changed"),
            proof: strings("evidence"),
            left_open: strings("left_open"),
        })
    }

    /// The head as lines `width` cells wide, a rule and a blank line last.
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let width = width.max(8);
        let mut lines: Vec<Line<'static>> = hard_wrap(&self.title, width)
            .into_iter()
            .map(|part| Line::styled(part, Style::default().fg(theme::TEXT).bold()))
            .collect();
        let color = match self.state.as_str() {
            "landed" => theme::SUCCESS,
            state => state_color(state),
        };
        let mut state = vec![
            Span::styled(
                format!("#{} ", self.id),
                Style::default().fg(theme::TEXT_MUTED),
            ),
            Span::styled(self.state.clone(), Style::default().fg(color)),
        ];
        // ^ A landed or closed row has none; the state says it.
        if !self.status.is_empty() && self.status != self.state {
            state.push(Span::raw(format!(" · {}", self.status)));
        }
        if !self.muted.is_empty() {
            state.push(Span::styled(
                format!("  {}", self.muted),
                Style::default().fg(theme::TEXT_MUTED),
            ));
        }
        lines.push(Line::from(state));
        for (label, items) in [
            ("What changed", &self.changed),
            ("Proof", &self.proof),
            ("Left open", &self.left_open),
        ] {
            if items.is_empty() {
                continue;
            }
            lines.push(Line::styled(
                label,
                Style::default().fg(theme::TEXT_SUBTLE).bold(),
            ));
            for item in items {
                for (at, part) in wrap_words(item, width.saturating_sub(4))
                    .into_iter()
                    .enumerate()
                {
                    let lead = if at == 0 { "  • " } else { "    " };
                    lines.push(Line::from(vec![
                        Span::styled(lead, Style::default().fg(theme::TEXT_SUBTLE)),
                        Span::raw(part),
                    ]));
                }
            }
        }
        lines.push(Line::styled(
            "─".repeat(width),
            Style::default().fg(theme::TEXT_SUBTLE),
        ));
        lines.push(Line::raw(""));
        lines
    }
}

/// `text` in lines of at most `width` cells, cut between words.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let cells: Vec<_> = text
        .chars()
        .map(|char| (char, None, Style::default()))
        .collect();
    wrap_cells(&cells, width)
        .into_iter()
        .map(|line| line.into_iter().map(|(char, ..)| char).collect::<String>())
        .map(|line| line.trim_end().to_string())
        .collect()
}
