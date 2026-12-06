//! The open chat of chat mode: the chat, the rail of its project, the chat's tasks over it and a
//! task's detail beside it, read-only. ref: docs/tasks.md "TUI"
use super::{
    text::{fit, hard_wrap, truncate_to_width, wrap_cells},
    theme,
};
use crate::chat_view::{ChatView, Overview, Region, TaskRow, BESIDE_MIN, RAIL_WIDTH};
use ratatui::{
    layout::Rect,
    prelude::Stylize,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Padding, Paragraph, Wrap},
    Frame,
};
use serde::Deserialize;
use serde_json::Value;
use wsx_core::task::usage::Usage;

/// The line under the task's title: a land or a hand waiting for `y`, what runs, or how the last
/// action ended; none when nothing.
fn action_line(view: &ChatView, width: usize) -> Option<Line<'static>> {
    let (words, color) = match (view.detail, view.confirm, &view.acting, &view.notice) {
        (Some(id), Some(what), ..) => (
            format!("{} #{id}? (y)es  (n)o", confirm_words(what)),
            theme::WARNING,
        ),
        (.., Some(doing), _) => (doing.clone(), theme::TEXT_MUTED),
        (.., Some((words, failed))) => (
            words.clone(),
            if *failed {
                theme::ERROR
            } else {
                theme::SUCCESS
            },
        ),
        _ => (String::new(), theme::TEXT),
    };
    (!words.is_empty())
        .then(|| Line::styled(truncate_to_width(&words, width), Style::default().fg(color)))
}

/// The actions the shown task allows (`owner_actions`), after the scroll.
pub fn detail_hints(view: &ChatView) -> Vec<String> {
    let actions = view.detail_actions();
    let has = |name| actions.contains(&name);
    let mut hints = vec!["(j/k)scroll".to_string()];
    for (shown, hint) in [
        (has("land"), "(L)and"),
        (has("answer"), "(a)nswer"),
        (has("handback"), "(H)and back"),
        (has("hand") && !has("handback"), "(H)and"),
    ] {
        if shown {
            hints.push(hint.into());
        }
    }
    hints
}

/// The open chat with the rail, its tasks and a task opened from it (docs/tasks.md "TUI"). The rail shows
/// from `RAIL_MIN` columns, the task beside the chat from `BESIDE_MIN`; narrower, the region with
/// the keys fills the pane. The width is kept for the keys (`ChatView::width`).
pub fn render(frame: &mut Frame, area: Rect, view: &ChatView) {
    let chat = &view.chat;
    view.width.set(area.width);
    let wide = area.width >= BESIDE_MIN;
    match view.focus() {
        Region::Rail if !view.rail_shown() => return render_rail(frame, area, view),
        Region::Task if !wide => return render_task_beside(frame, area, view),
        _ => {}
    }
    let mut rest = area;
    if view.rail_shown() {
        render_rail(
            frame,
            Rect {
                width: RAIL_WIDTH,
                ..area
            },
            view,
        );
        rest = Rect {
            x: area.x + RAIL_WIDTH,
            width: area.width - RAIL_WIDTH,
            ..area
        };
    }
    if view.task_beside() && wide {
        let chat_width = rest.width * 2 / 5;
        super::task_chat::render(
            frame,
            Rect {
                width: chat_width,
                ..rest
            },
            chat,
        );
        render_task_beside(
            frame,
            Rect {
                x: rest.x + chat_width,
                width: rest.width - chat_width,
                ..rest
            },
            view,
        );
    } else {
        super::task_chat::render(frame, rest, chat);
    }
    if view.tasks.is_some() {
        render_chat_tasks(frame, rest, view);
    }
}

/// The chat's own open tasks over it (`t`): number, title and status, the selected one marked.
fn render_chat_tasks(frame: &mut Frame, area: Rect, view: &ChatView) {
    let rows = view.chat_tasks();
    let popup = super::popup_upper(area, area.width.min(80), rows.len().max(1) as u16 + 2);
    frame.render_widget(Clear, popup);
    let hints = Line::styled(
        " Enter detail  Esc close ",
        Style::default().fg(theme::TEXT_MUTED),
    );
    frame.render_widget(
        super::popup_block(
            Line::from(" Tasks of this chat "),
            hints,
            Style::default().fg(theme::ACCENT),
        ),
        popup,
    );
    let width = usize::from(popup.width).saturating_sub(2);
    let selected = view.tasks.unwrap_or(0);
    let lines: Vec<Line> = if rows.is_empty() {
        vec![muted("No tasks")]
    } else {
        rows.iter()
            .enumerate()
            .map(|(at, row)| {
                // ^ The status gets what it needs up to 3/5 of the width, the title the rest.
                let longest = rows.iter().map(|row| row.status.chars().count()).max();
                let status = fit(&row.status, longest.unwrap_or(0).min(width * 3 / 5));
                let title = fit(
                    &format!("#{} {}", row.id, row.title),
                    width.saturating_sub(status.chars().count() + 1),
                );
                let line = Line::from(vec![
                    Span::styled(title, Style::default().fg(theme::TEXT)),
                    Span::raw(" "),
                    Span::styled(status, Style::default().fg(theme::TEXT_MUTED)),
                ]);
                match at == selected {
                    true => line.patch_style(theme::selected_row(false)),
                    false => line,
                }
            })
            .collect()
    };
    let body = Rect::new(
        popup.x + 1,
        popup.y + 1,
        popup.width.saturating_sub(2),
        popup.height.saturating_sub(2),
    );
    frame.render_widget(Paragraph::new(lines), body);
}

/// A chat's name, then the marks of its counts, in `width` cells: the list's chat rows and the
/// rail draw it alike.
fn named_with_marks(
    name: &str,
    counts: &wsx_core::task::needs::ChatCounts,
    width: usize,
    style: Style,
) -> Vec<Span<'static>> {
    let marks = super::workspace_tree::tray_marks(counts.running, counts.needs, counts.check);
    let marks_width: usize = marks.iter().map(|mark| mark.content.chars().count()).sum();
    let mut spans = vec![Span::styled(
        fit(name, width.saturating_sub(1 + marks_width)),
        style,
    )];
    spans.extend(marks);
    spans
}

/// The chat rail: "Chats", then an item a row, the open chat marked `▸` and the selected one
/// reversed while the rail has the keys, kept in view; each item's marks after its name. A rule
/// on its right side, in the accent while it has the keys.
fn render_rail(frame: &mut Frame, area: Rect, view: &ChatView) {
    frame.render_widget(Clear, area);
    let focused = view.focus() == Region::Rail;
    let color = if focused {
        theme::ACCENT
    } else {
        theme::TEXT_SUBTLE
    };
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(color))
        .padding(Padding::left(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let items = view.rail_items();
    let current = view.rail_current();
    let selected = view.rail.min(items.len().saturating_sub(1));
    let heading = vec![
        Line::styled("Chats", Style::default().fg(color).bold()),
        Line::raw(""),
    ];
    let (mut lines, mut selected_line) = (Vec::new(), 0);
    for (index, item) in items.iter().enumerate() {
        let mark = if current == Some(index) { "▸ " } else { "  " };
        let mut style = Style::default().fg(theme::TEXT);
        if focused && index == selected {
            style = style.add_modifier(Modifier::REVERSED);
            selected_line = lines.len();
        }
        lines.push(Line::from(named_with_marks(
            &format!("{mark}{}", item.title),
            &item.counts,
            width,
            style,
        )));
    }
    let heading_height = heading.len() as u16;
    frame.render_widget(Paragraph::new(heading), inner);
    // ^ More chats than rows: the selected one stays in view, as the chat's items do.
    let body = below(inner, usize::from(heading_height));
    let offset = (selected_line + 1).saturating_sub(usize::from(body.height)) as u16;
    frame.render_widget(Paragraph::new(lines).scroll((offset, 0)), body);
}

/// The task beside the chat (`ChatView::open_task`): its number and title, the action line,
/// then its detail, after a rule in the accent while it has the keys. ref: docs/tasks.md "TUI"
pub fn render_task_beside(frame: &mut Frame, area: Rect, view: &ChatView) {
    let Some(task) = view.detail_task() else {
        return;
    };
    frame.render_widget(Clear, area);
    let color = if view.focus() == Region::Task {
        theme::ACCENT
    } else {
        theme::TEXT_SUBTLE
    };
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(color));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let inner = Rect {
        x: inner.x.saturating_add(1),
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let width = inner.width as usize;
    let title = format!(
        "#{} {}",
        task["id"].as_u64().unwrap_or_default(),
        task["title"].as_str().unwrap_or_default()
    );
    let mut lines = vec![Line::styled(
        truncate_to_width(&title, width),
        Style::default().fg(color).bold(),
    )];
    lines.extend(action_line(view, width));
    lines.push(Line::raw(""));
    let chrome = lines.len();
    let body = Paragraph::new(detail(task, &view.rows))
        .wrap(Wrap { trim: false })
        .scroll((view.scroll, 0));
    frame.render_widget(Paragraph::new(lines), inner);
    frame.render_widget(body, below(inner, chrome));
}

/// The overview as written: headings bold, a fenced block (mermaid too) muted with its
/// fences subtle, long lines wrapped. `Overview <project>` and the lines shown, as `3-30/64`,
/// head it.
pub fn render_overview(frame: &mut Frame, area: Rect, project: &str, overview: &Overview) {
    frame.render_widget(Clear, area);
    let inner = Rect {
        x: area.x.saturating_add(1),
        width: area.width.saturating_sub(2),
        ..area
    };
    if inner.height < 3 || inner.width < 4 {
        return;
    }
    let width = inner.width as usize;
    let lines = match &overview.text {
        Ok(Some(text)) => overview_lines(text, width),
        Ok(None) => vec![muted("No overview yet")],
        Err(error) => vec![Line::styled(
            truncate_to_width(&format!("Could not read the overview: {error}"), width),
            Style::default().fg(theme::ERROR),
        )],
    };
    let height = inner.height - 2;
    let max_scroll = (lines.len() as u16).saturating_sub(height);
    overview.max_scroll.set(max_scroll);
    overview.height.set(height);
    let first = overview.scroll.min(max_scroll);
    let last = (first + height).min(lines.len() as u16);
    let position = format!("{}-{}/{}", first + 1, last, lines.len());
    let mut head = vec![Span::styled(
        "Overview",
        Style::default().fg(theme::ACCENT).bold(),
    )];
    let name = format!(" {project}");
    let used = "Overview".len() + Line::from(name.as_str()).width() + position.len();
    if used < width {
        head.push(Span::styled(name, Style::default().fg(theme::TEXT)));
        head.push(Span::raw(" ".repeat(width - used)));
    } else {
        head.push(Span::raw("  "));
    }
    head.push(Span::styled(
        position,
        Style::default().fg(theme::TEXT_MUTED),
    ));
    frame.render_widget(Paragraph::new(Line::from(head)), inner);
    frame.render_widget(Paragraph::new(lines).scroll((first, 0)), below(inner, 2));
}

/// The text's lines for `width` cells. A fenced block keeps its spaces and breaks at the
/// edge; other lines wrap at spaces.
fn overview_lines(text: &str, width: usize) -> Vec<Line<'static>> {
    let mut fenced = false;
    let mut lines = Vec::new();
    let source: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < source.len() {
        // ^ A mermaid block that draws in the width shows as its diagram, as in the chat
        // (`diagram::draw`); one that does not keeps its source below.
        if let Some((diagram, used)) = (!fenced)
            .then(|| crate::task_chat::mermaid_at(&source[at..]))
            .flatten()
        {
            if let Some(rows) = super::diagram::draw(&diagram, width) {
                at += used;
                lines.extend(
                    rows.into_iter()
                        .map(|row| Line::styled(row, Style::default().fg(theme::TEXT_MUTED))),
                );
                continue;
            }
        }
        let line = source[at];
        at += 1;
        let fence = line.trim_start().starts_with("```");
        let (style, pieces) = if fence {
            fenced = !fenced;
            (
                Style::default().fg(theme::TEXT_SUBTLE),
                vec![line.to_string()],
            )
        } else if fenced {
            (
                Style::default().fg(theme::TEXT_MUTED),
                hard_wrap(line, width),
            )
        } else if line.starts_with('#') {
            (Style::default().fg(theme::ACCENT).bold(), wrap(line, width))
        } else {
            (Style::default().fg(theme::TEXT), wrap(line, width))
        };
        lines.extend(
            pieces
                .into_iter()
                .map(|piece| Line::styled(truncate_to_width(&piece, width), style)),
        );
    }
    lines
}

/// `text` broken at spaces into lines of at most `width` cells.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let cells: Vec<_> = text.chars().map(|char| (char, None)).collect();
    wrap_cells(&cells, width)
        .into_iter()
        .map(|line| line.into_iter().map(|(char, _)| char).collect())
        .collect()
}

fn below(area: Rect, rows: usize) -> Rect {
    let rows = (rows as u16).min(area.height);
    Rect {
        y: area.y + rows,
        height: area.height - rows,
        ..area
    }
}

pub(super) fn muted(text: &str) -> Line<'static> {
    Line::styled(text.to_string(), Style::default().fg(theme::TEXT_MUTED))
}

/// One task's ledger entry: first what the owner needs at a glance, one labeled row each
/// (state and status, what it waits on, where it goes, its parent, children and the tasks that
/// wait for it, the agent, the checks in one line, To check, the summary and the status
/// sentence), then under "Details" the rest: usage, each check and a closed task's memo.
/// ref: docs/tasks.md "TUI"
fn detail(task: &Value, rows: &[TaskRow]) -> Vec<Line<'static>> {
    let label = |text: &str| {
        Span::styled(
            format!("{text:<10}"),
            Style::default().fg(theme::TEXT_SUBTLE),
        )
    };
    let row = |name: &str, text: String| Line::from(vec![label(name), Span::raw(text)]);
    let state = task["state"].as_str().unwrap_or_default().to_string();
    let flow = &task["flow"];
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                task["title"].as_str().unwrap_or_default().to_string(),
                Style::default().fg(theme::TEXT).bold(),
            ),
            Span::styled(
                format!("  #{}", task["id"].as_u64().unwrap_or_default()),
                Style::default().fg(theme::TEXT_MUTED),
            ),
        ]),
        Line::from(vec![
            label("State"),
            Span::styled(state.clone(), Style::default().fg(state_color(&state))),
            Span::styled(
                task["status"]["label"]
                    .as_str()
                    .map(|status| format!("  {status}"))
                    .unwrap_or_default(),
                Style::default().fg(theme::TEXT_MUTED),
            ),
        ]),
    ];
    // ^ Held, after, step and parent: wsx-core `view::flow`, as the web's sheet.
    let waits: Vec<String> = [
        flow["after"]["task"].as_u64().map(|after| {
            format!(
                "#{after} to land, {}",
                flow["after"]["because"].as_str().unwrap_or_default()
            )
        }),
        flow["held"].as_str().map(|held| format!("held: {held}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !waits.is_empty() {
        lines.push(row("Waits on", waits.join(", ")));
    }
    if let Some(into) = flow["into"].as_str() {
        let step = flow["step"]["name"].as_str().map(|name| {
            format!(
                "{name} {}/{}, then ",
                flow["step"]["at"], flow["step"]["of"]
            )
        });
        lines.push(row(
            "Goes",
            format!("{}into {into}", step.unwrap_or_default()),
        ));
    } else if let Some(parent) = flow["parent"].as_u64() {
        lines.push(row("Parent", format!("#{parent}")));
    }
    if let Some(agent) = wsx_core::task::view::agent_label(&task["agent"]) {
        lines.push(row("Agent", agent));
    }
    let checks = task["checks"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    fn outcome(check: &Value) -> &str {
        check["outcome"].as_str().unwrap_or_default()
    }
    if !checks.is_empty() {
        let failed: Vec<String> = checks
            .iter()
            .filter(|check| outcome(check) != "passed")
            .map(|check| check["command"].as_str().unwrap_or_default().to_string())
            .collect();
        let mut words = format!("{} passed", checks.len() - failed.len());
        if !failed.is_empty() {
            words += &format!(", {} failed: {}", failed.len(), failed.join(", "));
        }
        lines.push(row("Checks", words));
    }
    if let Some(items) = task["human_verify"].as_u64().filter(|items| *items > 0) {
        lines.push(row(
            "To check",
            format!("{items} item{}", if items == 1 { "" } else { "s" }),
        ));
    }
    // ^ The ledger's summary is its first line, cut (`ledger::open_row`).
    if let Some(summary) = task["summary"]
        .as_str()
        .filter(|text| !text.trim().is_empty())
    {
        lines.push(row("Result", summary.to_string()));
    }
    if let Some(status) = task["status"]["sentence"].as_str() {
        lines.push(row("Next", status.to_string()));
    }
    // ^ The chain this task is in, in the list's order: what it waits for above it, what waits
    // for it below (wsx-core `task::chains`), the open one marked. After the glance rows, so a
    // short screen keeps Checks, To check and Result.
    let id = task["id"].as_u64().unwrap_or_default();
    let chain = crate::chat_view::chain_of(rows, id);
    if chain.len() > 1 {
        lines.push(Line::from(label("Chain")));
        for step in chain {
            let (mark, color) = if step.id == id {
                ("> ", theme::TEXT)
            } else {
                ("  ", theme::TEXT_MUTED)
            };
            lines.push(Line::from(vec![
                Span::raw(format!("{}{mark}", "  ".repeat(usize::from(step.depth)))),
                Span::styled(
                    format!("#{} {}", step.id, step.title),
                    Style::default().fg(color),
                ),
                Span::styled(
                    format!("  {}", step.status),
                    Style::default().fg(theme::TEXT_MUTED),
                ),
            ]));
        }
    }
    // ^ One scroll deeper: what the rows above sum up.
    let mut more: Vec<Line<'static>> = Vec::new();
    if let Some(spent) = Usage::deserialize(&task["usage"])
        .ok()
        .filter(|usage| usage.turns > 0)
    {
        let mut line = spent.line();
        // ^ The keep-warm turns that the turn count holds. ref: docs/tasks.md "Context rotation"
        if spent.pings > 0 {
            line += &format!(
                " · {} ping{}",
                spent.pings,
                if spent.pings == 1 { "" } else { "s" }
            );
        }
        more.push(row("Usage", line));
    }
    for check in checks {
        let outcome = outcome(check);
        let color = if outcome == "passed" {
            theme::SUCCESS
        } else {
            theme::ERROR
        };
        more.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(format!("{outcome:<10}"), Style::default().fg(color)),
            Span::raw(check["command"].as_str().unwrap_or_default().to_string()),
        ]));
    }
    if let Some(memo) = task["memo"].as_str().filter(|text| !text.trim().is_empty()) {
        more.push(Line::styled(
            "Memo",
            Style::default().fg(theme::ACCENT).bold(),
        ));
        more.extend(memo.lines().map(|line| Line::raw(line.to_string())));
    }
    if !more.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            "Details",
            Style::default().fg(theme::TEXT_SUBTLE).bold(),
        ));
        lines.extend(more);
    }
    lines
}

/// The question's verb for an action that asks first.
fn confirm_words(what: &str) -> &'static str {
    match what {
        "pass" => "Pass and land",
        "land" => "Land",
        "handback" => "Hand back",
        _ => "Take over",
    }
}

fn state_color(state: &str) -> Color {
    match state {
        "waiting" | "failed" => theme::BLOCKED,
        "ready" | "open" => theme::DONE,
        "checking" | "working" => theme::WORKING,
        _ => theme::TEXT_MUTED,
    }
}
