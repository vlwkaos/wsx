// Delete confirmation dialog.

use crate::ui::{popup_block, popup_upper, theme};
use ratatui::{
    prelude::*,
    widgets::{Clear, Paragraph},
};

pub fn render_confirm(frame: &mut Frame, area: Rect, message: &str) {
    let width = 60_u16.min(area.width);
    // ^ Each line of the message wraps at the popup's inner width: the box grows with it, so a
    // narrow area never cuts the question off.
    let inner = width.saturating_sub(2).max(1) as usize;
    let lines: usize = message
        .lines()
        .map(|line| line.chars().count().div_ceil(inner).max(1))
        .sum();
    let popup = popup_upper(area, width, (lines as u16 + 2).max(6).min(area.height));

    frame.render_widget(Clear, popup);

    let hints = Line::from(vec![
        Span::styled(
            " y/Enter confirm",
            Style::default().fg(theme::SUCCESS).bold(),
        ),
        Span::styled("  n/Esc cancel ", Style::default().fg(theme::TEXT_MUTED)),
    ]);
    let block = popup_block(
        Line::from(" Confirm "),
        hints,
        Style::default().fg(theme::ERROR),
    );

    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let para = Paragraph::new(message).wrap(ratatui::widgets::Wrap { trim: true });
    frame.render_widget(para, inner);
}
