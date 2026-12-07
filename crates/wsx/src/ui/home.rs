//! Chat mode's Home and For you, the New chat form over them, and the usage screen (`u`).
//! ref: docs/tasks.md "TUI"
use super::{
    chat_view::muted,
    text::{fit, truncate_to_width, wrap_cells},
    theme,
};
use crate::{
    chat_view::Region,
    home::{Home, LineForm, Screen, UsageView},
};
use ratatui::{
    layout::Rect,
    prelude::Stylize,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Padding, Paragraph},
    Frame,
};
use serde::Deserialize;
use serde_json::Value;
use wsx_core::task::usage::{self, Usage};

pub fn render(frame: &mut Frame, area: Rect, home: &Home) {
    frame.render_widget(Clear, area);
    let inner = Rect {
        x: area.x.saturating_add(1),
        width: area.width.saturating_sub(2),
        ..area
    };
    let width = usize::from(inner.width);
    if let Some(usage) = &home.usage {
        return render_usage(frame, inner, usage);
    }
    let mut lines = note(home, width);
    lines.push(Line::raw(""));
    let chrome = lines.len();
    let listed = match home.screen {
        Screen::Home => chat_lines(home, width),
        Screen::ForYou => you_lines(home, width),
        Screen::Routines => routine_lines(home, width),
    };
    frame.render_widget(Paragraph::new(lines), inner);
    render_list(frame, below(inner, chrome), listed, home);
    if let Some((_, form)) = &home.new_chat {
        render_new_chat(frame, area, form, home.areas.composer_lines.get());
    }
}

/// `body` in `list`, scrolled to keep the `selected` line in view: the list scrolls, what is above stays.
fn render_list(frame: &mut Frame, list: Rect, listed: Listed, home: &Home) {
    let Listed {
        lines,
        selected,
        owners,
        headings,
    } = listed;
    let offset = selected.map_or(0, |line| {
        (line + 2).saturating_sub(usize::from(list.height))
    });
    frame.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), list);
    home.areas.list.set(list);
    home.areas.list_offset.set(offset);
    *home.areas.owners.borrow_mut() = owners;
    *home.areas.headings.borrow_mut() = headings;
}

/// A list's lines, the line of the selected row, and the row each line belongs to (the mouse's).
struct Listed {
    lines: Vec<Line<'static>>,
    selected: Option<usize>,
    owners: Vec<Option<usize>>,
    headings: Vec<usize>,
}

/// The sidebar's width at a terminal `total` columns wide: a quarter of it, as wide as a row's
/// two lines need and as narrow as leaves the chat its room.
pub fn sidebar_width(total: u16) -> u16 {
    (total / 4).clamp(28, 36)
}

/// The chat list as a sidebar: the chats only, every project's open chats newest first, as
/// Home lists them (`chat_lines`). One area of fixed width with its own full-height border on the
/// right, in the accent while the sidebar has the keys. ref: docs/tasks.md "TUI"
pub fn render_sidebar(frame: &mut Frame, area: Rect, home: &Home) {
    frame.render_widget(Clear, area);
    let focused = home
        .view
        .as_ref()
        .is_none_or(|view| view.focus() == Region::Rail);
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(if focused {
            theme::ACCENT
        } else {
            theme::TEXT_SUBTLE
        }))
        .padding(Padding::left(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let lines = note(home, usize::from(inner.width));
    let chrome = lines.len();
    let listed = chat_lines(home, usize::from(inner.width));
    frame.render_widget(Paragraph::new(lines), inner);
    render_list(frame, below(inner, chrome), listed, home);
}

fn below(area: Rect, rows: usize) -> Rect {
    let rows = (rows as u16).min(area.height);
    Rect {
        y: area.y + rows,
        height: area.height - rows,
        ..area
    }
}

/// The header row: `Home` and `For you` with what waits, the shown one as a chip; nothing while a
/// chat shows.
pub fn render_header(frame: &mut Frame, area: Rect, home: &Home) {
    if (home.view.is_none() || home.wide.get()) && home.usage.is_none() {
        frame.render_widget(Paragraph::new(tabs(home)), area);
    }
}

fn tabs(home: &Home) -> Line<'static> {
    let waiting = home.waiting();
    let tab = |name: String, shown: bool| match shown {
        true => Span::styled(format!(" {name} "), theme::group_chip(true)),
        false => Span::styled(format!(" {name} "), Style::default().fg(theme::TEXT)),
    };
    Line::from(vec![
        tab("Home".into(), home.screen == Screen::Home),
        Span::raw(" "),
        tab(
            match waiting {
                0 => "For you".into(),
                waiting => format!("For you {waiting}"),
            },
            home.screen == Screen::ForYou,
        ),
        Span::raw(" "),
        tab(
            match home.routines.iter().filter(|row| row.enabled).count() {
                0 => "Routines".into(),
                on => format!("Routines {on}"),
            },
            home.screen == Screen::Routines,
        ),
    ])
}

/// The line under the tabs: a close waiting for `y`, how the last action ended, or a read that
/// failed; none when nothing.
fn note(home: &Home, width: usize) -> Vec<Line<'static>> {
    let (words, color) = match (home.closing(), &home.notice, &home.error) {
        (Some(chat), ..) => (
            format!("Close {chat}? Its log and notes stay; New chat with the same name opens it again. (y)es  (n)o"),
            theme::WARNING,
        ),
        (None, Some((words, failed)), _) => (
            words.clone(),
            if *failed { theme::ERROR } else { theme::SUCCESS },
        ),
        (None, None, Some(error)) => (format!("Could not read tasks: {error}"), theme::ERROR),
        _ => return Vec::new(),
    };
    // ^ Wrapped, not cut: a question ends with its keys. Six rows hold the longest question; a
    // longer error leaves the list its room.
    let cells: Vec<_> = words
        .chars()
        .map(|char| (char, None, Style::default()))
        .collect();
    wrap_cells(&cells, width)
        .into_iter()
        .take(6)
        .map(|line| {
            let words: String = line.into_iter().map(|(char, ..)| char).collect();
            Line::styled(words, Style::default().fg(color))
        })
        .collect()
}

/// How long ago `unix_ms` was, in one short word: 5m, 3h, 2d.
fn age(unix_ms: u64) -> String {
    let minutes = wsx_core::task::now_unix_ms().saturating_sub(unix_ms) / 60_000;
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=2879 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// A line of the empty screen: loading, or what to do.
fn empty(home: &Home, words: &str) -> Listed {
    let words = match (home.loaded, home.projects.is_empty()) {
        (_, true) => "No projects: run `wsx` and add one",
        (false, _) => "Loading chats",
        _ => words,
    };
    Listed {
        lines: vec![muted(words)],
        selected: None,
        owners: vec![None],
        headings: Vec::new(),
    }
}

/// Home's rows, two lines a chat as the web's: its name (the project's own for its main chat) and
/// its agent's, its marks and the time since its newest message; under it, after the projects of a
/// chat that is not a main chat, the most urgent need, else the last reply, else the goal. A
/// question's name is in the warning colour. The selected chat is one block over both lines.
fn chat_lines(home: &Home, width: usize) -> Listed {
    if home.chats.is_empty() {
        return empty(home, "No chats yet: (n)ew chat");
    }
    let mut lines = Vec::new();
    let (mut owners, mut headings, mut selected_at) = (Vec::new(), Vec::new(), 0);
    let foldered = home.chats.iter().any(|row| row.folder.is_some());
    // ^ A row is one cell short of the screen: the time ends there, so does the selection.
    let block = width.saturating_sub(1);
    for (at, row) in home.chats.iter().enumerate() {
        let selected = at == home.selected;
        if home.tucked(at) {
            continue;
        }
        if foldered && (at == 0 || home.chats[at - 1].folder != row.folder) {
            let line = folder_line(home, at, width);
            // ^ No folder's heading folds nothing: it is no row's.
            if row.folder.is_some() {
                headings.push(lines.len());
            }
            owners.push(row.folder.as_ref().map(|_| at));
            if home.stands(at) {
                if selected {
                    selected_at = lines.len();
                }
                lines.push(match selected {
                    true => selected_line(line),
                    false => line,
                });
                continue;
            }
            lines.push(line);
        }
        if selected {
            selected_at = lines.len();
        }
        owners.extend([Some(at); 2]);
        let marks = super::workspace_tree::tray_marks(
            row.counts.running,
            row.counts.needs,
            row.counts.check,
        );
        let marks_width: usize = marks.iter().map(Span::width).sum();
        let when = age(row.last_unix_ms);
        let right = marks_width + 1 + when.chars().count();
        let tone = |plain| match row.asks {
            true => theme::WARNING,
            false => plain,
        };
        let subtle = Style::default().fg(theme::TEXT_SUBTLE);
        let quiet = Style::default().fg(theme::TEXT_MUTED);
        // ^ The name and the agent's give way; "private" keeps its place, as the web's lock does.
        let private = if row.private { " private" } else { "" };
        let name_width = block.saturating_sub(right + private.len());
        let name = Span::styled(
            truncate_to_width(&row.shown, name_width),
            Style::default().fg(tone(theme::TEXT)).bold(),
        );
        let rest = name_width.saturating_sub(name.width());
        let lead = match row.lead.is_empty() {
            true => Span::raw(""),
            false => Span::styled(truncate_to_width(&format!(" · {}", row.lead), rest), quiet),
        };
        let rest = rest.saturating_sub(lead.width()) + private.len();
        let mut first = vec![name, lead, Span::styled(fit(private, rest), subtle)];
        first.extend(marks);
        first.push(Span::styled(format!(" {when}"), subtle));
        let projects = match row.main {
            true => "  ".to_string(),
            false => format!("  {} · ", row.projects.join(", ")),
        };
        let projects = Span::styled(truncate_to_width(&projects, block), quiet);
        // ^ A working lead is marked before the line, as the web's typing dots: session mode's
        // spinner in the working tone.
        let mark = Span::styled(
            match row.busy {
                true => format!("{} ", home.areas.spinner.get()),
                false => String::new(),
            },
            Style::default().fg(theme::WORKING),
        );
        let rest = block.saturating_sub(projects.width() + mark.width());
        let said = Span::styled(
            truncate_to_width(&row.line, rest),
            Style::default().fg(tone(theme::TEXT_MUTED)),
        );
        let pad = " ".repeat(rest.saturating_sub(said.width()));
        let both = [
            Line::from(first),
            Line::from(vec![projects, mark, said, Span::raw(pad)]),
        ];
        match selected {
            true => lines.extend(both.map(|line| line.patch_style(theme::selected_block()))),
            false => lines.extend(both),
        }
    }
    Listed {
        owners,
        headings,
        lines,
        selected: Some(selected_at),
    }
}

/// A folder's heading over its chats; folded, with their count and what waits in them.
fn folder_line(home: &Home, at: usize, width: usize) -> Line<'static> {
    let folder = &home.chats[at].folder;
    let name = folder.as_deref().unwrap_or("No folder");
    let folded = home.stands(at);
    let mark = match (folder, folded) {
        (None, _) => "",
        (Some(_), true) => "▸ ",
        (Some(_), false) => "▾ ",
    };
    let mut spans = vec![Span::styled(
        truncate_to_width(&format!("{mark}{name}"), width.saturating_sub(10)),
        Style::default().fg(theme::TEXT_MUTED).bold(),
    )];
    if folded {
        let rows = home.chats.iter().filter(|row| row.folder == *folder);
        let (mut count, mut running, mut needs, mut check) = (0, 0, 0, 0);
        for row in rows {
            count += 1;
            running += row.counts.running;
            needs += row.counts.needs;
            check += row.counts.check;
        }
        spans.push(Span::styled(
            format!(" ({count})"),
            Style::default().fg(theme::TEXT_SUBTLE),
        ));
        spans.extend(super::workspace_tree::tray_marks(running, needs, check));
    }
    Line::from(spans)
}

/// A selected line of one row (a For you item, a folded folder): the row style, and every word in
/// the text color, which every mark's color would otherwise lose on the selection.
fn selected_line(line: Line<'static>) -> Line<'static> {
    let spans: Vec<Span> = line
        .spans
        .into_iter()
        .map(|span| span.fg(theme::TEXT))
        .collect();
    Line::from(spans).patch_style(theme::selected_row(false))
}

/// The Routines list: a row for each routine of every project, its project first: the name, how
/// it is triggered with On or Off, and the last run in words (`failed (exit 1) 5h ago`, `never
/// run`), as the web's Routines list reads them.
fn routine_lines(home: &Home, width: usize) -> Listed {
    if home.routines.is_empty() {
        return empty(home, "No routines: `wsx routine add`");
    }
    let mut lines = Vec::new();
    for (at, row) in home.routines.iter().enumerate() {
        let project = home
            .projects
            .get(row.project)
            .map_or("", |(name, _)| name.as_str());
        let last = match &row.last {
            None => "never run".to_string(),
            Some((status, exit, unix_ms)) => {
                let exit = exit
                    .filter(|code| *code != 0)
                    .map_or(String::new(), |code| format!(" (exit {code})"));
                format!("{status}{exit} {} ago", age(*unix_ms))
            }
        };
        let (dot, tone) = match (&row.last, row.enabled, row.running) {
            (_, _, true) => ("●", theme::WORKING),
            (_, false, _) => (" ", theme::TEXT_SUBTLE),
            (Some((status, ..)), ..) if status != "succeeded" => ("●", theme::ERROR),
            _ => ("●", theme::SUCCESS),
        };
        let words = format!(
            "{project} · {}  {} · {}  {last}",
            row.name,
            row.trigger,
            if row.enabled { "On" } else { "Off" }
        );
        let mut line = Line::from(vec![
            Span::styled(format!("{dot} "), Style::default().fg(tone)),
            Span::styled(
                truncate_to_width(&words, width.saturating_sub(2)),
                Style::default().fg(theme::TEXT),
            ),
        ]);
        if at == home.selected {
            line = selected_line(line);
        }
        lines.push(line);
    }
    Listed {
        owners: (0..lines.len()).map(Some).collect(),
        headings: Vec::new(),
        lines,
        selected: Some(home.selected),
    }
}

/// The For you list: a band per chat, an item a line under it with the mark of its kind.
fn you_lines(home: &Home, width: usize) -> Listed {
    if home.items.is_empty() {
        return empty(home, "Nothing waits for you");
    }
    let (mut lines, mut chosen, mut owners) = (Vec::new(), 0, Vec::new());
    for (at, item) in home.items.iter().enumerate() {
        let new_band = at == 0 || {
            let before = &home.items[at - 1];
            (&before.chat, before.project) != (&item.chat, item.project)
        };
        if new_band {
            if at > 0 {
                lines.push(Line::raw(""));
            }
            let mut heading = vec![Span::styled(
                truncate_to_width(&item.shown, width.saturating_sub(2)),
                Style::default().fg(theme::TEXT).bold(),
            )];
            if home.is_busy(item.project, &item.chat) {
                heading.push(Span::styled(
                    format!(" {}", home.areas.spinner.get()),
                    Style::default().fg(theme::WORKING),
                ));
            }
            lines.push(Line::from(heading));
            // ^ A band's heading and the gap above it belong to no item.
            owners.resize(lines.len(), None);
        }
        let (mark, color) = match item.kind.as_str() {
            "ask" => ("?", theme::WARNING),
            "check" => ("✓", theme::ACCENT),
            _ => ("!", theme::WARNING),
        };
        let mut line = Line::from(vec![
            Span::styled(format!("  {mark} "), Style::default().fg(color)),
            Span::styled(
                truncate_to_width(&item.label, width.saturating_sub(4)),
                Style::default().fg(theme::TEXT),
            ),
        ]);
        if at == home.selected {
            chosen = lines.len();
            line = selected_line(line);
        }
        lines.push(line);
        owners.push(Some(at));
    }
    Listed {
        lines,
        selected: Some(chosen),
        owners,
        headings: Vec::new(),
    }
}

/// The spend of every project: Claude's limits, today and over 7 days with the chats' share, then
/// the days. The agent `a` picked is named on the first line.
fn render_usage(frame: &mut Frame, inner: Rect, usage: &UsageView) {
    let width = usize::from(inner.width);
    let agent = usage
        .agent
        .as_deref()
        .map_or(String::new(), |agent| format!("{agent}: "));
    let mut lines = vec![Line::from(vec![
        Span::styled("Usage", Style::default().fg(theme::ACCENT).bold()),
        Span::styled(
            format!(" {agent}all projects"),
            Style::default().fg(theme::TEXT),
        ),
    ])];
    match &usage.spend {
        None => lines.push(muted("Loading usage")),
        Some(spend) => {
            lines.extend(limit_line(&spend["limits"], width));
            lines.extend(
                project_usage(spend, "All projects ")
                    .map(|spent| muted(&truncate_to_width(&spent, width))),
            );
            lines.push(Line::raw(""));
            lines.extend(usage_rows(spend, width, usage.tokens));
        }
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The form of a chat's row (`LineForm`), a line per field.
pub fn render_line_form(frame: &mut Frame, area: Rect, form: &LineForm) {
    let both = form.fields.len() > 1;
    let rows = form.fields.len() as u16;
    let popup = super::popup_upper(area, area.width.min(64), 2 + rows);
    frame.render_widget(Clear, popup);
    let title = match (form.folder, both) {
        (true, _) => format!(" Folder of {} ", form.chat),
        (false, true) => " Rename chat and lead ".to_string(),
        (false, false) => " Rename lead ".to_string(),
    };
    let next = if both { "  Tab next" } else { "" };
    let hints = Line::from(vec![
        Span::styled(" Enter save", Style::default().fg(theme::TEXT)),
        Span::styled(
            format!("{next}  empty clears  Esc cancel "),
            Style::default().fg(theme::TEXT_MUTED),
        ),
    ]);
    frame.render_widget(
        super::popup_block(Line::from(title), hints, Style::default().fg(theme::ACCENT)),
        popup,
    );
    if popup.width < 4 || popup.height < 2 + rows {
        return;
    }
    for (row, state) in form.fields.iter().enumerate() {
        let body = Rect::new(popup.x + 1, popup.y + 1 + row as u16, popup.width - 2, 1);
        let text = format!("{}{}", state.prompt, state.buffer);
        let at = state.prompt.len() + state.cursor;
        let (lines, cursor, _) = super::text::soft_wrap(&text, at, usize::from(body.width), 1);
        frame.render_widget(Paragraph::new(lines.join("")), body);
        if row == form.at {
            let x = body.x + cursor.0.min(body.width.saturating_sub(1));
            frame.set_cursor_position((x, body.y));
        }
    }
}

/// The New chat form over the list: a line each for the name, the goal and, when the config
/// has entries, the agent; a refusal under them. ref: docs/tasks.md "TUI"
pub fn render_new_chat(
    frame: &mut Frame,
    area: Rect,
    form: &crate::task_new_chat::NewChat,
    most: usize,
) {
    // ^ The name and the goal wrap at the form's width (`chat.composer_lines` rows at most), the
    // form growing by the rows they take; the cursor is on the wrapped row it is at.
    let inner_width = usize::from(area.width.min(64)).saturating_sub(2).max(1);
    let wrapped = |state: &crate::ui::input::InputState| {
        let text = format!("{}{}", state.prompt, state.buffer);
        let at = state.prompt.len() + state.cursor;
        super::text::soft_wrap(&text, at, inner_width, most)
    };
    let (name, goal) = (wrapped(&form.name), wrapped(&form.goal));
    let fields = (name.0.len() + goal.0.len()) as u16;
    let rows = form.agents_rows() as u16 + 1 + fields.saturating_sub(2);
    let popup = super::popup_upper(area, area.width.min(64), 4 + rows);
    frame.render_widget(Clear, popup);
    let hints = Line::from(vec![
        Span::styled(" Enter create", Style::default().fg(theme::TEXT)),
        Span::styled(
            "  Tab next  Esc cancel ",
            Style::default().fg(theme::TEXT_MUTED),
        ),
    ]);
    frame.render_widget(
        super::popup_block(
            Line::from(" New chat "),
            hints,
            Style::default().fg(theme::ACCENT),
        ),
        popup,
    );
    if popup.width < 4 || popup.height < 4 {
        return;
    }
    let width = popup.width as usize - 2;
    let field = |at: usize, text: String| {
        let style = if form.focus == at {
            Style::default().fg(theme::ACCENT)
        } else {
            Style::default().fg(theme::TEXT)
        };
        Line::styled(truncate_to_width(&text, width), style)
    };
    let mut lines: Vec<Line> = Vec::new();
    for (at, (rows, _, _)) in [&name, &goal].into_iter().enumerate() {
        lines.extend(rows.iter().map(|row| field(at, row.clone())));
    }
    if form.agents_rows() == 4 {
        lines.push(field(2, format!("agent: {}", form.agent_words())));
        let private = match (form.private, form.agent_is_local()) {
            (true, _) => "on (its words stay on this Mac)",
            (false, true) => "off",
            (false, false) => "off (needs a local agent)",
        };
        lines.push(field(3, format!("private: {private}")));
    }
    let (note, refused) = form.note();
    lines.push(Line::styled(
        truncate_to_width(&note, width),
        Style::default().fg(if refused {
            theme::ERROR
        } else {
            theme::TEXT_MUTED
        }),
    ));
    let body = Rect::new(popup.x + 1, popup.y + 1, popup.width - 2, popup.height - 2);
    frame.render_widget(Paragraph::new(lines), body);
    // ^ The cursor: the goal's rows come after the name's.
    let cursor = match form.focus {
        0 => Some((name.1 .0, name.1 .1)),
        1 => Some((goal.1 .0, name.0.len() as u16 + goal.1 .1)),
        _ => None,
    };
    if let Some((col, row)) = cursor {
        frame.set_cursor_position((body.x + col.min(body.width.saturating_sub(1)), body.y + row));
    }
}

/// A legend, then one row per day, newest first: its date, a stacked bar on one scale, its
/// cost; with `tokens` its kinds of token, their sum and the cache hit rate (cache read /
/// (input + cache read + cache write)), as the web's Usage sheet shows them.
fn usage_rows(spend: &Value, width: usize, tokens: bool) -> Vec<Line<'static>> {
    let Some(days) = spend["days"].as_array() else {
        return Vec::new();
    };
    let kinds: &[Kind] = if tokens { &USAGE_TOKENS } else { &USAGE_PARTS };
    let group = if tokens { "usage" } else { "parts" };
    let amount_of = |day: &Value, key: &str| day[group][key].as_u64().unwrap_or(0);
    let total = |day: &Value| -> u64 { kinds.iter().map(|(_, key, _)| amount_of(day, key)).sum() };
    let format = |amount: u64| {
        if tokens {
            usage::tokens(amount)
        } else {
            usage::usd(amount)
        }
    };
    let hit_rate = |day: &Value| {
        let [input, read, write] = [0, 1, 2].map(|kind| amount_of(day, USAGE_TOKENS[kind].1));
        match input + read + write {
            0 => "-".to_string(),
            all => format!("{}%", (100.0 * read as f64 / all as f64).round()),
        }
    };
    let most = days.iter().map(total).max().unwrap_or(0).max(1);
    let rate_width = if tokens { RATE_WIDTH } else { 0 };
    let track = width
        .saturating_sub(DATE_WIDTH + AMOUNT_WIDTH + rate_width + 1)
        .max(1);
    // ^ Only the words that fit: a wrapped legend would push the tasks down.
    let mut room = width;
    let mut legend: Vec<Span> = kinds
        .iter()
        .map_while(|(word, _, color)| {
            let text = format!("■ {word} ");
            room = room.checked_sub(text.chars().count())?;
            Some(Span::styled(text, Style::default().fg(*color)))
        })
        .collect();
    if tokens && room >= "hit rate".len() {
        legend.push(Span::styled(
            "hit rate",
            Style::default().fg(theme::TEXT_MUTED),
        ));
    }
    let mut lines = vec![Line::from(legend)];
    for day in days {
        let date =
            wsx_core::routine::local::local_tm((day["day_ms"].as_u64().unwrap_or(0) / 1000) as i64)
                .map_or_else(String::new, |tm| {
                    let name = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                    format!("{} {:>2}", name[tm.tm_wday as usize % 7], tm.tm_mday)
                });
        let mut spans = vec![Span::styled(
            format!("{date:<DATE_WIDTH$}"),
            Style::default().fg(theme::TEXT_SUBTLE),
        )];
        let mut used = 0;
        for (_, key, color) in kinds {
            let amount = amount_of(day, key);
            if amount > 0 {
                let cells = ((amount as usize * track) / most as usize)
                    .max(1)
                    .min(track - used);
                used += cells;
                spans.push(Span::styled("█".repeat(cells), Style::default().fg(*color)));
            }
        }
        spans.push(Span::raw(" ".repeat(track.saturating_sub(used) + 1)));
        let mut amount = format!("{:>AMOUNT_WIDTH$}", format(total(day)));
        if tokens {
            amount += &format!("{:>RATE_WIDTH$}", hit_rate(day));
        }
        spans.push(Span::styled(amount, Style::default().fg(theme::TEXT_MUTED)));
        lines.push(Line::from(spans));
    }
    lines
}

/// A spend (`usage::project`'s or `usage::all`'s): "Today $3.42 (lead $0.80) · 7 days
/// $21.10 (lead $4.02)", after `prefix`.
fn project_usage(spend: &Value, prefix: &str) -> Option<String> {
    let spent = |window: &str| {
        let cost = |who: &str| {
            Usage::deserialize(&spend[window][who]).map_or(0, |usage| usage.cost_micro_usd)
        };
        let manager = cost("manager");
        format!(
            "{} (chats {})",
            usage::usd(cost("workers") + manager),
            usage::usd(manager)
        )
    };
    spend.is_object().then(|| {
        format!(
            "{prefix}Today {} · 7 days {}",
            spent("today"),
            spent("week")
        )
    })
}

/// Claude's limit state (`usage::limits`): "Claude limit 5 hours 25%, resets 14:00 · 7 days
/// 47%, resets Nov 8 10:00", a window's status after its share unless it is `allowed`; in
/// the warning color while one warns, the error color while one refuses.
fn limit_line(limits: &Value, width: usize) -> Option<Line<'static>> {
    let limit = limits.as_array()?.first()?;
    let now = wsx_core::task::now_unix_ms();
    let mut worst = "allowed";
    let windows: Vec<String> = limit["windows"]
        .as_array()?
        .iter()
        .map(|window| {
            let kind = window["kind"].as_str().unwrap_or("");
            let status = window["status"].as_str().unwrap_or("");
            if status == "rejected" || (status == "warning" && worst == "allowed") {
                worst = status;
            }
            let mut words = match kind {
                "five_hour" => "5 hours".to_string(),
                "seven_day" => "7 days".to_string(),
                kind => kind.replace('_', " "),
            };
            if let Some(used) = window["utilization"].as_f64() {
                words += &format!(" {}%", (used * 100.0).round());
            }
            if !status.is_empty() && status != "allowed" {
                words += &format!(" {status}");
            }
            let resets = window["resets_ms"].as_u64().unwrap_or(0);
            format!(
                "{words}, resets {}",
                wsx_core::task::status::resume_time(resets, now)
            )
        })
        .collect();
    let color = match worst {
        "rejected" => theme::ERROR,
        "warning" => theme::WARNING,
        _ => theme::TEXT_MUTED,
    };
    Some(Line::styled(
        truncate_to_width(&format!("Claude limit {}", windows.join(" · ")), width),
        Style::default().fg(color),
    ))
}

/// One kind of a day's amount: its legend word, its key in the ledger's day (`parts` for
/// cost, `usage` for tokens) and its fixed color.
type Kind = (&'static str, &'static str, ratatui::style::Color);

/// The parts of a day's spend, as `usage.rs` names them.
const USAGE_PARTS: [Kind; 7] = [
    ("build", "build", theme::ACCENT),
    ("plan", "plan", theme::WARNING),
    ("context", "context", theme::DONE),
    ("review", "review", theme::IDLE),
    ("memo", "memo", theme::BLOCKED),
    ("other", "other", theme::SUCCESS),
    ("manager", "manager", theme::TEXT_MUTED),
];

/// The kinds of token of a day, as the web's Tokens chart (`usage.js` KINDS) takes them.
const USAGE_TOKENS: [Kind; 4] = [
    ("input", "input_tokens", theme::ACCENT),
    ("cache read", "cache_read_tokens", theme::WARNING),
    ("cache write", "cache_creation_tokens", theme::DONE),
    ("output", "output_tokens", theme::IDLE),
];

/// The width of a day row's date, its amount and, for tokens, the cache hit rate.
const DATE_WIDTH: usize = 7;

const AMOUNT_WIDTH: usize = 9;

const RATE_WIDTH: usize = 5;
