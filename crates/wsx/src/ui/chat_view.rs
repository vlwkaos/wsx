//! The open chat of chat mode: the chat and a
//! task's detail beside it, read-only. ref: docs/tasks.md "TUI"
use super::{text::truncate_to_width, theme};
use crate::chat_areas::Areas;
use crate::chat_view::{ChatView, Region, TaskRow, BESIDE_MIN};
use ratatui::{
    layout::Rect,
    prelude::Stylize,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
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
            match (what, view.detail_merges()) {
                ("land", true) => format!("End #{id}: its pull request is merged? (y)es  (n)o"),
                _ => format!("{} #{id}? (y)es  (n)o", confirm_words(what)),
            },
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

/// The open chat with its tasks and a task opened from it (docs/tasks.md "TUI"). The task shows
/// beside the chat from `BESIDE_MIN` columns of the pane (the pane is what the sidebar leaves);
/// narrower, the region with the keys fills it. The width is kept for the keys (`ChatView::width`).
pub fn render(frame: &mut Frame, area: Rect, view: &ChatView, areas: &Areas) {
    let chat = &view.chat;
    view.width.set(area.width);
    let wide = area.width >= BESIDE_MIN;
    if view.focus() == Region::Task && !wide {
        areas.task.set(area);
        return render_task_beside(frame, area, view);
    }
    let rest = area;
    if view.task_beside() && wide {
        let chat_width = rest.width * 2 / 5;
        let (chat_area, task_area) = (
            Rect {
                width: chat_width,
                ..rest
            },
            Rect {
                x: rest.x + chat_width,
                width: rest.width - chat_width,
                ..rest
            },
        );
        areas.chat.set(chat_area);
        areas.task.set(task_area);
        super::task_chat::render(frame, chat_area, chat, areas);
        render_task_beside(frame, task_area, view);
    } else {
        areas.chat.set(rest);
        super::task_chat::render(frame, rest, chat, areas);
    }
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
/// wait for it, the agent, the checks in one line, the pictures shown, the summary and the status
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
                [
                    task["status"]["label"].as_str().map(str::to_string),
                    wsx_core::task::view::agent_label(&task["agent"]),
                ]
                .into_iter()
                .flatten()
                .map(|words| format!("  {words}"))
                .collect::<String>(),
                Style::default().fg(theme::TEXT_MUTED),
            ),
        ]),
    ];
    // ^ A landed task's report reads first, as the web's thread opens on it (docs/web-client-tasks.md
    // "Task in its topic"): what changed, what proves it, what is left (`ledger::closed_row`).
    for (name, key) in [
        ("Changed", "changed"),
        ("Proof", "evidence"),
        ("Left open", "left_open"),
    ] {
        let said = task[key].as_array().into_iter().flatten();
        for (nth, line) in said.filter_map(Value::as_str).enumerate() {
            let name = if nth == 0 { name } else { "" };
            lines.push(row(name, line.to_string()));
        }
    }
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
    // ^ Where it goes only when it says something: a workflow step or a parent task.
    if let Some(into) = flow["into"]
        .as_str()
        .filter(|_| !flow["step"].is_null() || !flow["parent"].is_null())
    {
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
    if let Some(pictures) = task["pictures"].as_u64().filter(|pictures| *pictures > 0) {
        lines.push(row(
            "Shown",
            format!("{pictures} picture{}", if pictures == 1 { "" } else { "s" }),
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
    // short screen keeps Checks, Shown and Result.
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
        "land" => "Put into main",
        "close" => "Close",
        "handback" => "Hand back",
        _ => "Take over",
    }
}

pub(super) fn state_color(state: &str) -> Color {
    match state {
        "waiting" | "failed" => theme::BLOCKED,
        "ready" | "open" => theme::DONE,
        "checking" | "working" => theme::WORKING,
        _ => theme::TEXT_MUTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines of a task's detail as text.
    fn texts(task: &Value) -> Vec<String> {
        detail(task, &[])
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    /// A landed task's detail reads what changed first: the state line (with the model), then
    /// Changed, Proof and Left open, before the checks; a task that lands on its own branch has no
    /// Goes row and no Agent row. ref: docs/web-client-tasks.md "Task in its topic"
    #[test]
    fn a_landed_tasks_detail_reads_what_changed_first() {
        let task = serde_json::json!({ "id": 640, "title": "Opens", "state": "landed",
            "status": { "label": "Landed" }, "agent": { "adapter": "claude", "model": "sonnet", "effort": "high" },
            "flow": { "into": null, "place": { "root": 640, "depth": 0 } },
            "checks": [{ "command": "cargo build", "outcome": "passed" }],
            "changed": ["A note opens the thread."], "evidence": ["nextest passed"], "left_open": ["The TUI."] });
        let lines = texts(&task);
        let at = |prefix: &str| {
            lines
                .iter()
                .position(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("no {prefix} line: {lines:#?}"))
        };
        assert!(lines[1].contains("sonnet high"), "{lines:#?}");
        assert!(at("State") < at("Changed") && at("Changed") < at("Proof"));
        assert!(at("Proof") < at("Left open") && at("Left open") < at("Checks"));
        assert!(lines.iter().all(|line| !line.starts_with("Agent")));
        let own = serde_json::json!({ "id": 2, "title": "Rows", "state": "working",
            "flow": { "into": "main", "place": { "root": 2, "depth": 0 } } });
        assert!(texts(&own).iter().all(|line| !line.starts_with("Goes")));
        let child = serde_json::json!({ "id": 3, "title": "Rows", "state": "working",
            "flow": { "into": "#2", "parent": 2, "place": { "root": 2, "depth": 1 } } });
        assert!(texts(&child)
            .iter()
            .any(|line| line.starts_with("Goes") && line.contains("into #2")));
        let landed_child = serde_json::json!({ "id": 3, "title": "Rows", "state": "landed",
            "flow": { "into": null, "parent": 2, "place": { "root": 2, "depth": 1 } } });
        assert!(texts(&landed_child)
            .iter()
            .all(|line| !line.starts_with("Goes") && !line.starts_with("Parent")));
    }

    /// A task that waits for another: what the owner needs first, one row each, then "Details";
    /// its Chain lists both with the shown one marked. ref: docs/tasks.md "TUI"
    #[test]
    fn a_waiting_tasks_detail_gives_its_reason_first_and_its_chain() {
        let task = serde_json::json!({ "id": 2, "title": "Rows", "state": "ready",
            "status": { "label": "Waiting for #1 to land" },
            "flow": { "after": { "task": 1, "because": "its checks fail" }, "into": "main",
                      "place": { "root": 1, "depth": 1 } },
            "checks": [{ "command": "cargo build", "outcome": "passed" },
                       { "command": "cargo nextest run", "outcome": "failed" }],
            "pictures": 1, "summary": "Rows show where each task goes." });
        let first = serde_json::json!({ "id": 1, "title": "Base", "state": "working",
            "flow": { "place": { "root": 1, "depth": 0 } } });
        let rows = crate::chat_view::rows(&serde_json::json!({ "open": [first, task.clone()] }));
        let lines: Vec<String> = detail(&task, &rows)
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect();
        let mut at = 0;
        for (label, words) in [
            ("State", "Waiting for #1 to land"),
            ("Waits on", "#1 to land, its checks fail"),
            ("Checks", "1 passed, 1 failed: cargo nextest run"),
            ("Shown", "1 picture"),
            ("Result", "Rows show where each task goes."),
            ("Chain", ""),
            ("  #1 Base", ""),
            ("> #2 Rows", ""),
            ("Details", ""),
        ] {
            at += lines[at..]
                .iter()
                .position(|line| {
                    line.trim_start().starts_with(label.trim_start()) && line.contains(words)
                })
                .unwrap_or_else(|| panic!("no {label} row from line {at}: {lines:#?}"))
                + 1;
        }
    }
}
