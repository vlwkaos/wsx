//! The chat: the conversation with the newest at the bottom, the owner's open
//! items as cards in it and the message line last. ref: docs/tasks.md "TUI"
use super::{
    chat_markdown::{self, Segment},
    chat_view::muted,
    diagram,
    text::{self, cells, hard_wrap, text_in, truncate_to_width, wrap_cells},
    theme,
};
use crate::chat_areas::Areas;
use crate::mentions::Offer;
use crate::task_chat::{diagram_key, ChatScreen, Focus, Item, SPINNING, THREAD_LINK};
use ratatui::{
    layout::Rect,
    prelude::Stylize,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
    Frame,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use wsx_core::task::chat::{ChatRow, RowKind, Speaker, TaskChip};
use wsx_core::task::chat_host::Level;
use wsx_core::task::thread::MessageState;

pub fn render(frame: &mut Frame, area: Rect, chat: &ChatScreen, areas: &Areas) {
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
    let top = vec![
        heading(chat, width),
        status(chat, width, areas.spinner.get()),
    ];
    // ^ The message line keeps the heading's rows: in a short pane it has the rows left.
    let rows_left = usize::from(inner.height.saturating_sub(top.len() as u16)).max(1);
    let (composed, cursor) = composer(chat, width, rows_left, areas.composer_lines.get());
    let composer_height = composed.len() as u16;
    let room = inner
        .height
        .saturating_sub(top.len() as u16 + composer_height);
    // ^ The message line's list takes at most a third of the height, above the line, under a rule
    // that parts it from the messages.
    let offers = chat.offers();
    let offers_height = (offers.len() as u16).min((room / 3).max(1));
    let rule = u16::from(offers_height > 0 && room > offers_height);
    let chat_height = room - offers_height - rule;
    chat.area.set((width, chat_height));
    chat.page_entries.set(areas.page_entries.get());
    if let Some(file) = &chat.file {
        return render_file(frame, inner, file, top);
    }
    if let Some(list) = &chat.media {
        return render_media(frame, inner, list, top);
    }
    if let Some(selected) = chat.threads {
        if chat.threads_of.is_some() {
            return render_thread_tasks(frame, inner, chat, selected, top);
        }
        return render_threads(frame, inner, chat, selected, top);
    }
    // ^ The rows to lay out: the view, what is scrolled past and a margin of rows more (every
    // row is at least a line, so these rows hold more lines than that).
    let height = usize::from(chat_height);
    if chat.want.get() != usize::MAX || chat.scroll < usize::MAX / 8 {
        chat.want.set(
            chat.scroll
                .saturating_add(height)
                .saturating_add(areas.window_margin.get()),
        );
    }
    let (lines, _) = chat.wrapped(width);
    let matches = chat.matches();
    // ^ Only the lines in view are copied and marked; the scroll is a `usize`, as a whole-log
    // chat has more lines than a `u16` counts.
    // ^ Older rows not laid out yet: the scroll may go on, and the next frame lays them out.
    let max_scroll = match chat.partial() {
        true => lines.len(),
        false => lines.len().saturating_sub(height),
    };
    chat.max_scroll.set(max_scroll);
    let scroll = chat.scroll.min(max_scroll);
    let first = lines.len().saturating_sub(height + scroll);
    let end = (first + height).min(lines.len());
    let mut lines_shown = lines[first..end].to_vec();
    // ^ Every match reversed, the current one also in a color (docs/tasks.md "TUI").
    let current = chat.found.min(matches.len().saturating_sub(1));
    let from = matches.partition_point(|(line, _)| *line < first);
    for (index, (line, range)) in matches.iter().enumerate().skip(from) {
        if *line >= end {
            break;
        }
        let mut style = Style::default().add_modifier(Modifier::REVERSED);
        if index == current {
            style = style.fg(theme::IDLE).bold();
        }
        let line = &mut lines_shown[line - first];
        *line = mark(std::mem::take(line), range.clone(), style);
    }
    // ^ A cached layout holds the spinner's place; the frame draws it, after the matches whose
    // columns count that place.
    let spin = match chat.busy {
        true => format!(" {}", areas.spinner.get()),
        false => String::new(),
    };
    for span in lines_shown.iter_mut().flat_map(|line| &mut line.spans) {
        if span.content.contains(SPINNING) {
            span.content = span.content.replace(SPINNING, &spin).into();
        }
    }
    let body = if lines.is_empty() {
        vec![muted(if !chat.loaded {
            "Loading the chat"
        } else {
            "No messages yet. Press i to write a message"
        })]
    } else {
        lines_shown
    };
    let row = |y: u16, height: u16| Rect {
        y: inner.y + y,
        height,
        ..inner
    };
    let top_height = top.len() as u16;
    frame.render_widget(Paragraph::new(top), row(0, top_height));
    // ^ Newest at the bottom: a short chat sits on the message line, not under the heading.
    let shown = (body.len() as u16).min(chat_height);
    let messages = row(top_height + chat_height - shown, shown);
    frame.render_widget(Paragraph::new(body), messages);
    areas.messages.set(messages);
    areas.first.set(first);
    // ^ The web links in view, as the terminal's hyperlinks write them after the frame.
    if shown > 0 {
        let top = messages.y;
        let mut runs = areas.urls.borrow_mut();
        for (line, columns, url, selected) in chat.urls_in(first, end) {
            let text = text_in(
                lines[line].spans.iter().map(|span| span.content.as_ref()),
                &columns,
            );
            runs.push(crate::hyperlink::Run {
                row: top + (line - first) as u16,
                col: messages.x + columns.start as u16,
                text,
                url,
                selected,
            });
        }
    }
    let composer_top = inner.height - composer_height;
    frame.render_widget(Paragraph::new(composed), row(composer_top, composer_height));
    if offers_height > 0 {
        let area = row(composer_top - offers_height, offers_height);
        if rule > 0 {
            let line = Line::styled("─".repeat(width), Style::default().fg(theme::TEXT_SUBTLE));
            frame.render_widget(Paragraph::new(line), row(area.y - inner.y - 1, rule));
        }
        let chosen = chat.offer.min(offers.len() - 1);
        let offset = (chosen + 1).saturating_sub(usize::from(offers_height));
        let lines: Vec<Line> = offers
            .iter()
            .enumerate()
            .skip(offset)
            .take(usize::from(offers_height))
            .map(|(at, offer)| offer_line(offer, width, at == chosen))
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
        areas.offers.set(area);
        areas.offers_offset.set(offset);
    }
    if let Some((column, line)) = cursor {
        frame.set_cursor_position((
            inner.x + column.min(inner.width - 1),
            inner.y + composer_top + line,
        ));
    }
}

/// The Threads list in place of the chat: two lines for each thread, in `thread::listed`'s order, a
/// quiet one muted: its state's mark and its first words, how long ago its newest message was at
/// the line's end, then under it the state's word and what was said last in it (`ChatRow::last`).
/// The past ones are behind the last line.
fn render_threads(
    frame: &mut Frame,
    inner: Rect,
    chat: &ChatScreen,
    selected: usize,
    mut top: Vec<Line<'static>>,
) {
    let width = inner.width as usize;
    let height = usize::from(inner.height.saturating_sub(top.len() as u16));
    let (list, past) = crate::task_chat::thread_list(&chat.all, chat.past_threads);
    top[1] = Line::styled(
        truncate_to_width(&format!("Threads  {}", list.len()), width),
        Style::default().fg(theme::TEXT_MUTED),
    );
    let mut lines: Vec<Line> = Vec::new();
    if list.is_empty() && past == 0 {
        lines.push(Line::styled(
            "No threads",
            Style::default().fg(theme::TEXT_MUTED),
        ));
    }
    // ^ A row is two lines, three with its task chips: the list starts where the selected row still fits.
    let rows_height = |row: &ChatRow| 2 + usize::from(!row.tasks.is_empty());
    let mut first = selected.min(list.len().saturating_sub(1));
    let mut used = list.get(first).map_or(0, |row| rows_height(row));
    while first > 0 && used + rows_height(list[first - 1]) <= height {
        first -= 1;
        used += rows_height(list[first]);
    }
    for (index, row) in list.iter().enumerate().skip(first) {
        if lines.len() + rows_height(row) > height {
            break;
        }
        let mark = thread_mark(row);
        let words = row
            .quote
            .as_deref()
            .unwrap_or(&row.text)
            .lines()
            .next()
            .unwrap_or_default();
        let style = if index == selected {
            theme::selected_row(false)
        } else if row.life != Some(wsx_core::task::thread::ThreadLife::Active) {
            Style::default().fg(theme::TEXT_MUTED)
        } else {
            Style::default()
        };
        // ^ The age ends the first line, as the web's row has it; an unread thread's words are bold.
        let age = crate::task_chat::age(row.last.as_ref().map_or(row.unix_ms, |last| last.unix_ms));
        let room = width.saturating_sub(4 + 1 + cells(&age));
        let title = truncate_to_width(words, room);
        let pad = " ".repeat(room.saturating_sub(cells(&title)));
        let title_style = match row.unread {
            true => style.bold(),
            false => style,
        };
        lines.push(Line::from(vec![
            Span::styled(if index == selected { "▸ " } else { "  " }, style),
            Span::styled(format!("{} ", mark.glyph), style.fg(mark.color).bold()),
            Span::styled(format!("{title}{pad} "), title_style),
            Span::styled(age, style.fg(theme::TEXT_SUBTLE)),
        ]));
        let room = width.saturating_sub(4 + cells(&mark.word) + cells(" · "));
        let said = row.last.as_ref().map_or_else(String::new, |last| {
            let words = match &last.who {
                Some(who) => format!("{who}: {}", last.line),
                None => last.line.clone(),
            };
            format!(" · {}", truncate_to_width(&words, room))
        });
        lines.push(Line::from(vec![
            Span::styled("    ", style),
            Span::styled(mark.word, style.fg(mark.color)),
            Span::styled(said, style.fg(theme::TEXT_MUTED)),
        ]));
        if !row.tasks.is_empty() {
            lines.push(task_chips(&row.tasks, width, style));
        }
    }
    if past > 0 && lines.len() < height {
        let style = match selected == list.len() {
            true => theme::selected_row(false),
            false => Style::default().fg(theme::TEXT_MUTED),
        };
        let words = format!("Past threads  {past}");
        let mark = if selected == list.len() { "▸ " } else { "  " };
        lines.push(Line::styled(format!("{mark}{words}"), style));
    }
    frame.render_widget(
        Paragraph::new(top.clone()),
        Rect {
            height: top.len() as u16,
            ..inner
        },
    );
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            y: inner.y + top.len() as u16,
            height: height as u16,
            ..inner
        },
    );
}

/// A thread's tasks as chips on one line, at most three (`#6 #5 #7`) and `+N` for the rest: each
/// number in the colour of its state.
fn task_chips(tasks: &[TaskChip], width: usize, style: Style) -> Line<'static> {
    let mut spans = vec![Span::styled("    ", style)];
    for task in tasks.iter().take(MAX_CHIPS) {
        spans.push(Span::styled(
            format!("{} ", word_mark(task.word).0),
            style.fg(word_mark(task.word).1),
        ));
        spans.push(Span::styled(format!("#{}  ", task.id), style));
    }
    if tasks.len() > MAX_CHIPS {
        spans.push(Span::styled(
            format!("+{}", tasks.len() - MAX_CHIPS),
            style.fg(theme::TEXT_MUTED),
        ));
    }
    let mut line = Line::from(spans);
    while line.width() > width && line.spans.len() > 1 {
        line.spans.pop();
    }
    line
}

/// The most task chips on a thread's row.
const MAX_CHIPS: usize = 3;

/// A task's glyph and colour in a list, from its word (the web's `wordTone`).
fn word_mark(word: wsx_core::task::needs::Word) -> (&'static str, ratatui::style::Color) {
    use wsx_core::task::needs::Word;
    match word {
        Word::YourTurn | Word::Stopped => ("◐", theme::BLOCKED),
        Word::InProgress => ("●", theme::WORKING),
        Word::Live | Word::Closed => ("✓", theme::TEXT_MUTED),
    }
}

/// A thread's tasks in place of the chat (`(t)hreads` inside the thread): a line for each task, the number
/// and title, the state's word under it, the selected one marked; Enter opens the task's page.
fn render_thread_tasks(
    frame: &mut Frame,
    inner: Rect,
    chat: &ChatScreen,
    selected: usize,
    mut top: Vec<Line<'static>>,
) {
    let width = inner.width as usize;
    let height = usize::from(inner.height.saturating_sub(top.len() as u16));
    let tasks = chat.open_tasks().unwrap_or_default();
    top[1] = Line::styled(
        truncate_to_width(&format!("Tasks  {}", tasks.len()), width),
        Style::default().fg(theme::TEXT_MUTED),
    );
    let fit = (height / 2).max(1);
    let first = (selected + 1).saturating_sub(fit);
    let mut lines: Vec<Line> = Vec::new();
    for (index, task) in tasks.iter().enumerate().skip(first).take(fit) {
        let style = match index == selected {
            true => theme::selected_row(false),
            false => Style::default(),
        };
        let (glyph, color) = word_mark(task.word);
        let title = truncate_to_width(
            &format!("#{} {}", task.id, task.title),
            width.saturating_sub(4),
        );
        lines.push(Line::from(vec![
            Span::styled(if index == selected { "▸ " } else { "  " }, style),
            Span::styled(format!("{glyph} "), style.fg(color).bold()),
            Span::styled(title, style),
        ]));
        lines.push(Line::from(vec![
            Span::styled("    ", style),
            Span::styled(task.word.words(), style.fg(color)),
        ]));
    }
    frame.render_widget(
        Paragraph::new(top.clone()),
        Rect {
            height: top.len() as u16,
            ..inner
        },
    );
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            y: inner.y + top.len() as u16,
            height: height as u16,
            ..inner
        },
    );
}

/// The media list in place of the chat: the filters on the line under the heading, then a row
/// for each item (kind, task, verdict or poster, age, text), the selected one marked.
fn render_media(
    frame: &mut Frame,
    inner: Rect,
    list: &crate::task_chat::MediaList,
    mut top: Vec<Line<'static>>,
) {
    let width = inner.width as usize;
    let height = usize::from(inner.height.saturating_sub(top.len() as u16));
    let kind = match list.kind {
        None => "all",
        Some(wsx_core::task::media::Kind::Image) => "images",
        Some(wsx_core::task::media::Kind::Video) => "videos",
    };
    let task = list
        .task
        .map_or("all tasks".to_string(), |task| format!("#{task}"));
    let more = if list.next.is_some() { "+" } else { "" };
    top[1] = Line::styled(
        truncate_to_width(
            &format!(
                "Media  {kind}  {task}  {}/{}{more}",
                (list.selected + 1).min(list.items.len()),
                list.items.len()
            ),
            width,
        ),
        Style::default().fg(theme::TEXT_MUTED),
    );
    let mut lines: Vec<Line> = Vec::new();
    if let Some(error) = &list.error {
        lines.push(Line::styled(
            truncate_to_width(error, width),
            Style::default().fg(theme::ERROR),
        ));
    } else if list.items.is_empty() {
        lines.push(Line::styled(
            "No media",
            Style::default().fg(theme::TEXT_MUTED),
        ));
    }
    // ^ The selected row stays in view: the window ends at it once it is past the first screen.
    let first = (list.selected + 1).saturating_sub(height);
    for (index, item) in list.items.iter().enumerate().skip(first).take(height) {
        let selected = index == list.selected;
        let marker = if selected { "▸ " } else { "  " };
        let kind = match item.kind {
            wsx_core::task::media::Kind::Image => "img",
            wsx_core::task::media::Kind::Video => "vid",
        };
        let state = if item.gone {
            "removed".to_string()
        } else {
            item.who.clone()
        };
        let task = item.task.map_or("-".to_string(), |task| format!("#{task}"));
        let head = format!("{marker}{kind} {task:<5} {state:<9} ");
        let text = truncate_to_width(&item.text, width.saturating_sub(head.chars().count()));
        let style = if selected {
            theme::selected_row(false)
        } else if item.gone {
            Style::default().fg(theme::TEXT_MUTED)
        } else {
            Style::default()
        };
        lines.push(Line::styled(format!("{head}{text}"), style));
    }
    // ^ The line after the items, while another page is read: Enter on it reads it.
    if list.next.is_some() && lines.len() < height {
        let selected = list.selected == list.items.len();
        let style = match selected {
            true => theme::selected_row(false),
            false => Style::default().fg(theme::TEXT_MUTED),
        };
        let marker = if selected { "▸ " } else { "  " };
        lines.push(Line::styled(format!("{marker}Load more"), style));
    }
    frame.render_widget(
        Paragraph::new(top.clone()),
        Rect {
            height: top.len() as u16,
            ..inner
        },
    );
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            y: inner.y + top.len() as u16,
            height: height as u16,
            ..inner
        },
    );
}

/// A link's file in place of the chat, from its scroll; the name and the position on the line
/// under the heading.
fn render_file(
    frame: &mut Frame,
    inner: Rect,
    file: &crate::task_chat::FileView,
    mut top: Vec<Line<'static>>,
) {
    let width = inner.width as usize;
    let height = inner.height.saturating_sub(top.len() as u16);
    let lines: Vec<Line> = file
        .lines
        .iter()
        .flat_map(|line| {
            let style = match file.diff {
                true => super::review::diff_line_style(line),
                false => Style::default(),
            };
            let cells: Vec<text::Cell> = line.chars().map(|char| (char, None, style)).collect();
            wrap_cells(&cells, width).into_iter().map(move |cells| {
                Line::styled(
                    cells.into_iter().map(|(char, ..)| char).collect::<String>(),
                    style,
                )
            })
        })
        .collect();
    let max = lines.len().saturating_sub(usize::from(height));
    file.max_scroll.set(max);
    let first = file.scroll.min(max);
    let shown = (first + usize::from(height)).min(lines.len());
    top[1] = Line::styled(
        truncate_to_width(
            &format!("files/{}  {shown}/{}", file.name, lines.len()),
            width,
        ),
        Style::default().fg(theme::TEXT_MUTED),
    );
    frame.render_widget(
        Paragraph::new(top.clone()),
        Rect {
            height: top.len() as u16,
            ..inner
        },
    );
    frame.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(first)
                .take(usize::from(height))
                .collect::<Vec<_>>(),
        ),
        Rect {
            y: inner.y + top.len() as u16,
            height,
            ..inner
        },
    );
}

/// the chat's name on the left, then its project (another chat), its agent's name and the agent in
/// use, muted; what waits for the owner as one count on the right; another chat has none.
fn heading(chat: &ChatScreen, width: usize) -> Line<'static> {
    // ^ One count of what waits for the owner, not one for each kind.
    let counts = match (&chat.chat, chat.every.len()) {
        (None, n) if n > 0 => format!("{n} for you"),
        _ => String::new(),
    };
    // ^ The chat is titled by its name, its agent is not (docs/tasks.md "Chats").
    let who = match chat.thread {
        Some(_) => format!("{} › Thread", chat.shown()),
        None => chat.shown().to_string(),
    };
    let who = match chat.private {
        true => format!("{who} (private)"),
        false => who,
    };
    let who = truncate_to_width(&who, width / 2);
    // ^ The agent in use now, after the project (docs/tasks.md "Agents").
    let agent = chat
        .agent
        .as_ref()
        .map_or(String::new(), |agent| format!(" · {agent}"));
    let project = truncate_to_width(
        &match chat.chat {
            Some(_) => format!(" · {} · {} (lead){agent}", chat.project, chat.who()),
            None => format!(" · {} (lead){agent}", chat.who()),
        },
        width.saturating_sub(Line::from(who.as_str()).width() + counts.len() + 2),
    );
    let used =
        Line::from(who.as_str()).width() + Line::from(project.as_str()).width() + counts.len();
    Line::from(vec![
        Span::styled(who, Style::default().fg(theme::ACCENT).bold()),
        Span::styled(project, Style::default().fg(theme::TEXT_MUTED)),
        Span::raw(" ".repeat(width.saturating_sub(used).max(2))),
        Span::styled(counts, Style::default().fg(theme::TEXT_MUTED)),
    ])
}

/// A read failure, else what the last action said, else what runs, else the pause of a usage
/// limit (the header's second line on the web). The line is there when empty too, so nothing under
/// it moves. A running deploy is not here: the key bar says it (`ui::status_deploy`).
fn status(chat: &ChatScreen, width: usize, spinner: char) -> Line<'static> {
    let (text, color) = if let Some(error) = &chat.error {
        (format!("Could not read the chat: {error}"), theme::ERROR)
    } else if let Some(doing) = &chat.acting {
        (format!("{doing}…"), theme::WORKING)
    } else if let Some((words, failed)) = &chat.notice {
        let color = if *failed {
            theme::ERROR
        } else {
            theme::TEXT_MUTED
        };
        (words.clone(), color)
    } else if chat.busy && chat.working().is_none() {
        // ^ Where the log ends with the working line, the header does not say it twice.
        let doing = chat.activity.as_deref().unwrap_or("thinking");
        let working = format!("{spinner} {} (lead) is working: {doing}", chat.who());
        (working, theme::WORKING)
    } else if let Some(until) = &chat.paused_until {
        (
            format!("{} limited until {until}", chat.who()),
            theme::TEXT_MUTED,
        )
    } else {
        (String::new(), theme::TEXT_MUTED)
    };
    Line::styled(truncate_to_width(&text, width), Style::default().fg(color))
}

/// A deploy's end: its mark (✓ done in the success color, ✗ failed in the error color), the words
/// muted with each `#n` it put live a link (its thread), then the time, a link to the Deploy
/// sheet (`Target::Deploy`), as the web's `DeployNote`. The links' columns by their place: the
/// tasks in the order of `deploy.live`, the time after them; `selected` is the one reversed.
fn deploy_end_line(
    row: &ChatRow,
    width: usize,
    selected: Option<usize>,
) -> (Line<'static>, Vec<(Range<usize>, usize)>) {
    let live = row.deploy.as_ref().map_or(&[][..], |deploy| &deploy.live);
    let (mark, words) = row
        .text
        .split_at(row.text.chars().next().map_or(0, char::len_utf8));
    let color = match mark {
        "\u{2713}" => theme::SUCCESS,
        _ => theme::ERROR,
    };
    let muted = Style::default().fg(theme::TEXT_MUTED);
    let (sep, time) = (" \u{b7} ", format!("{} \u{203a}", clock(row.unix_ms)));
    let mut spans = vec![Span::styled(mark.to_string(), Style::default().fg(color))];
    let mut hits = Vec::new();
    let mut column = cells(mark);
    let mut room = width
        .saturating_sub(column + cells(sep) + cells(&time))
        .saturating_sub(1);
    let mut put = |piece: &str, nth: Option<usize>| {
        let piece = truncate_to_width(piece, room);
        let taken = cells(&piece);
        if taken == 0 {
            return;
        }
        if let Some(nth) = nth {
            hits.push((column..column + taken, nth));
        }
        let style = nth.map_or(muted, |nth| link_style(selected == Some(nth)));
        spans.push(Span::styled(piece, style));
        (column, room) = (column + taken, room - taken);
    };
    // ^ The words in pieces: a `#n` the deploy put live is a link, the rest is muted.
    let mut rest = words;
    while !rest.is_empty() {
        let task = rest.match_indices('#').find_map(|(at, _)| {
            let (id, len) = task_of(&rest[at..])?;
            Some((at, len, live.iter().position(|task| *task == id)?))
        });
        match task {
            Some((at, len, nth)) => {
                put(&rest[..at], None);
                put(&rest[at..at + len], Some(nth));
                rest = &rest[at + len..];
            }
            None => {
                put(rest, None);
                break;
            }
        }
    }
    let nth = live.len();
    spans.push(Span::styled(sep, muted));
    let taken = cells(&time);
    hits.push((column + cells(sep)..column + cells(sep) + taken, nth));
    spans.push(Span::styled(time, link_style(selected == Some(nth))));
    (Line::from(spans), hits)
}

/// The task a `#n` at the start of `text` names, and the length of that name.
fn task_of(text: &str) -> Option<(u32, usize)> {
    let digits = text.strip_prefix('#')?;
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    Some((digits[..len].parse().ok()?, len + 1))
}

/// The main chat's last line while the lead answers in a thread (`ChatScreen::replying`), a
/// link ending in `›`: the line and the columns a click takes.
pub fn replying_line(
    words: &str,
    on: bool,
    spin: bool,
    width: usize,
) -> (Line<'static>, Range<usize>) {
    let spinner = if spin { SPINNING } else { "" };
    let text = truncate_to_width(words, width.saturating_sub(cells(spinner) + 2).max(1));
    let columns = 0..cells(&text) + cells(spinner);
    let style = match on {
        true => link_style(on),
        false => Style::default().fg(theme::TEXT_MUTED),
    };
    (
        Line::styled(format!("{text}{spinner} ›"), style),
        columns.start..columns.end + 2,
    )
}

/// The log's last line while the lead works (`ChatScreen::working`), in the working color.
pub fn working_line(words: &str, width: usize) -> Line<'static> {
    Line::styled(
        truncate_to_width(words, width),
        Style::default().fg(theme::WORKING),
    )
}

/// "14:05" in this machine's zone.
pub fn clock(unix_ms: u64) -> String {
    wsx_core::routine::local::local_tm((unix_ms / 1000) as i64).map_or_else(String::new, |tm| {
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    })
}

/// One row as lines (`ChatScreen::wrapped` lays out the rows in view and keeps each row's lines): a
/// message as its author, tag and time, then its words wrapped under them; each event,
/// limit or note as one muted line (`chat_rows`). A link shows its words underlined, the selected one reversed; the second
/// value is the line of the selected link. The heading of the `marked` message is reversed.
/// `bars`: a thread's bar under its root, by row key (`ChatScreen::bars`), a link. `skills`: the
/// names a message's skill words are read against. `leads`: whose color each writer's name takes, this chat's own
/// lead's included (`theme::Leads`).
#[allow(clippy::too_many_arguments)]
pub fn row_lines(
    rows: &[ChatRow],
    index: usize,
    width: usize,
    selected: Option<(u64, usize)>,
    marked: Option<u64>,
    opened: &HashSet<String>,
    bars: &HashMap<String, String>,
    skills: &[String],
    leads: &theme::Leads,
) -> RowLayout {
    let mut hits = Hits::new();
    // ^ A thread's bar: one line under its row, the row's last link.
    let bar_line = |lines: &mut Vec<Line<'static>>,
                    selected_line: &mut Option<usize>,
                    hits: &mut Hits,
                    row: &ChatRow| {
        let Some(bar) = bars.get(&row.key) else {
            return;
        };
        let on = selected == Some((row.unix_ms, THREAD_LINK));
        if on {
            *selected_line = Some(lines.len());
        }
        let link = link_style(on);
        let text = truncate_to_width(bar, width.saturating_sub(2).max(1));
        hits.entry(lines.len())
            .or_default()
            .push((2..2 + cells(&text), (row.unix_ms, THREAD_LINK)));
        // ^ The state word has its tone, as the web's bar count has (`state_color`).
        let state = crate::task_chat::state_words(row.thread_state);
        let marked = format!("{state}{SPINNING}");
        let word = if text.contains(&marked) {
            &marked
        } else {
            &state
        };
        let spans = match split_bar(&text, word) {
            Some([arrow, dot, word, rest]) => vec![
                Span::raw("  "),
                Span::styled(arrow, link),
                Span::styled(dot, link.fg(theme::ACCENT)),
                Span::styled(word, link.fg(state_color(row.thread_state)).bold()),
                Span::styled(rest, link),
            ],
            None => vec![Span::raw("  "), Span::styled(text, link)],
        };
        lines.push(Line::from(spans));
    };
    // ^ A stand-in's reply names itself ("Stand-in · <model>", wsx-core `ChatRow::name`): no lead's role.
    let role = |row: &ChatRow| {
        (row.author == Some(Speaker::Agent) && row.provisional.is_none())
            .then(|| Span::styled(" (lead)", Style::default().fg(theme::TEXT_SUBTLE)))
    };
    let mut lines = Vec::new();
    let mut selected_line = None;
    let row = &rows[index];
    'row: {
        let before = index.checked_sub(1).map(|at| &rows[at]);
        let color = match &row.author {
            _ if row.provisional.is_some() => theme::TEXT_MUTED,
            Some(Speaker::Owner) => theme::ACCENT,
            Some(Speaker::Peer(party)) => leads.color(Some(&party.key())),
            _ => leads.color(None),
        };
        let name = row.name.clone().unwrap_or_default();
        if row.queued {
            // ^ A message the held lead has not taken: one marked line at the end, in the
            // owner's color, as the web's queue above the composer shows it.
            if before.is_some_and(|before| !before.queued) {
                lines.push(Line::raw(""));
            }
            let head = format!("{name}  waiting  ");
            let room = width.saturating_sub(cells(&head)).max(1);
            lines.push(Line::from(vec![
                Span::styled(format!("{name}  "), Style::default().fg(color).bold()),
                Span::styled("waiting  ", Style::default().fg(theme::TEXT_SUBTLE)),
                Span::styled(
                    truncate_to_width(&row.text.replace('\n', " "), room),
                    Style::default().fg(theme::TEXT_SUBTLE),
                ),
            ]));
            break 'row;
        }
        if row.kind != RowKind::Message && !row.asked.is_empty() {
            // ^ A decided approval's line in its task's thread.
            approval_lines(&mut lines, row, width);
            break 'row;
        }
        if row.kind != RowKind::Message {
            // ^ Lines after a message start apart from it, at the author's column.
            if before.is_some_and(|before| before.kind == RowKind::Message) {
                lines.push(Line::raw(""));
            }
            if row.deploy.is_some() {
                let nth = selected
                    .filter(|(ms, _)| *ms == row.unix_ms)
                    .map(|(_, nth)| nth);
                let (line, columns) = deploy_end_line(row, width, nth);
                if nth.is_some() {
                    selected_line = Some(lines.len());
                }
                for (columns, nth) in columns {
                    hits.entry(lines.len())
                        .or_default()
                        .push((columns, (row.unix_ms, nth)));
                }
                lines.push(line);
                break 'row;
            }
            let on = selected == Some((row.unix_ms, 0));
            if on {
                selected_line = Some(lines.len());
            }
            let (muted, link) = muted_lines(row, width, opened.contains(&row.key), on, leads);
            if let Some(columns) = link {
                hits.entry(lines.len())
                    .or_default()
                    .push((columns, (row.unix_ms, 0)));
            }
            lines.extend(muted);
            bar_line(&mut lines, &mut selected_line, &mut hits, row);
            break 'row;
        }
        if index > 0 {
            lines.push(Line::raw(""));
        }
        // ^ A stand-in's reply the lead answered is one line; its link unfolds it (`links`).
        if row.superseded_by.is_some() && !opened.contains(&row.key) {
            let on = selected == Some((row.unix_ms, 0));
            if on {
                selected_line = Some(lines.len());
            }
            let words = format!(
                "\u{25b8} {} \u{b7} answered by the lead \u{b7} {} \u{203a}",
                row.name.as_deref().unwrap_or("Stand-in"),
                clock(row.unix_ms)
            );
            let words = truncate_to_width(&words, width);
            hits.entry(lines.len())
                .or_default()
                .push((0..cells(&words), (row.unix_ms, 0)));
            lines.push(Line::styled(words, link_style(on)));
            break 'row;
        }
        // ^ A reply that asks is set off like a thin border: a bar in the accent; a post of wsx (the digest, `wsx task post`) has its bar in the secondary color, unless it asks. Its name keeps the speaker's color, as the accent is the owner's.
        // A level of a post (`--level warn|bad`) names itself in the heading and colours the
        // bar: warning, error.
        let level_color = row.level.map(|level| match level {
            Level::Warn => theme::WARNING,
            Level::Bad => theme::ERROR,
        });
        let bar = if row.asks {
            Some(theme::ACCENT)
        } else {
            level_color.or_else(|| row.post.then_some(theme::SECONDARY))
        };
        let mut name_style = Style::default().fg(color).bold();
        if marked.is_some() && row.id == marked {
            name_style = name_style.add_modifier(Modifier::REVERSED);
        }
        let mut heading = vec![Span::styled(name, name_style)];
        heading.extend(role(row));
        if let Some(tag) = &row.tag {
            heading.push(Span::styled(
                format!("  {tag}"),
                Style::default().fg(theme::TEXT_SUBTLE),
            ));
        }
        heading.push(Span::styled(
            format!("  {}", clock(row.unix_ms)),
            Style::default().fg(theme::TEXT_SUBTLE),
        ));
        let stands = match row.message_state {
            // ^ Sent: a light check; read by the lead: a heavy one.
            Some(MessageState::Waiting) => Some(" ✓"),
            Some(MessageState::Read) => Some(" ✔"),
            _ => None,
        };
        heading.extend(stands.map(|words| Span::raw(words).fg(theme::TEXT_MUTED)));
        // ^ The lead's usage limit holds this message where it was written (wsx-core `MessageState::Held`).
        if row.message_state == Some(MessageState::Held) {
            heading.push(Span::styled(
                "  \u{25f7} waits for the lead",
                Style::default().fg(theme::IDLE),
            ));
        }
        if let Some((level, color)) = row.level.zip(level_color) {
            heading.push(Span::styled(
                format!("  {}", level.word()),
                Style::default().fg(color).bold(),
            ));
        }
        lines.push(Line::from(heading));
        // ^ A leading quote is one compact line, link 0 of the message: Enter goes to the
        // quoted message. ref: `links`
        let mut nth = 0;
        if let Some(quote) = &row.quoted {
            let on = selected == Some((row.unix_ms, 0));
            let style = match on {
                true => Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::UNDERLINED | Modifier::REVERSED),
                false => Style::default().fg(theme::TEXT_SUBTLE),
            };
            if on {
                selected_line = Some(lines.len());
            }
            let shown = truncate_to_width(quote, width.saturating_sub(4).max(1));
            hits.entry(lines.len())
                .or_default()
                .push((4..4 + cells(&shown), (row.unix_ms, 0)));
            lines.push(Line::from(vec![
                Span::styled("  ▎ ", Style::default().fg(theme::TEXT_SUBTLE)),
                Span::styled(shown, style),
            ]));
            nth = 1;
        }
        let body = crate::task_chat::shown_text(row);
        let mut diagrams = 0;
        for segment in chat_markdown::segments(&body) {
            let shown = match segment {
                // ^ A mermaid block is drawn when it fits (`diagram::draw`), its source one link
                // under it; one that does not draw is that link alone, which says why. The link
                // shows the source.
                // `links` counts the block as one link the same way (`message_targets`).
                Segment::Mermaid(diagram) => {
                    let key = diagram_key(&row.key, diagrams);
                    diagrams += 1;
                    let room = width.saturating_sub(2).max(1);
                    let open = opened.contains(&key);
                    let count = diagram.lines().count();
                    let drawn = diagram::draw(&diagram, room);
                    let mark = if open { "▾" } else { "▸" };
                    let label = match &drawn {
                        Ok(drawn) if drawn.turned => {
                            format!("{mark} mermaid source ({count} lines), drawn top to bottom")
                        }
                        Err(Some(why)) if !open => format!("▸ diagram not drawn: {why}"),
                        Err(None) if !open => {
                            format!("▸ diagram not drawn (mermaid, {count} lines)")
                        }
                        _ => format!("{mark} mermaid source ({count} lines)"),
                    };
                    let muted = Style::default().fg(theme::TEXT_MUTED);
                    let plain = |text: String| -> Vec<text::Cell> {
                        text.chars().map(|char| (char, None, muted)).collect()
                    };
                    let rows = drawn.map(|drawn| drawn.rows).unwrap_or_default();
                    let mut shown: Vec<Vec<text::Cell>> = rows
                        .iter()
                        .map(|row| {
                            (row.spans.iter())
                                .flat_map(|span| {
                                    span.content.chars().map(|char| (char, None, span.style))
                                })
                                .collect()
                        })
                        .collect();
                    shown.push(
                        truncate_to_width(&label, room)
                            .chars()
                            .map(|char| (char, Some(nth), link_style(false)))
                            .collect(),
                    );
                    nth += 1;
                    if open {
                        shown.extend(
                            diagram
                                .lines()
                                .flat_map(|line| hard_wrap(line, room))
                                .map(plain),
                        );
                    }
                    shown
                }
                Segment::Markdown(markdown) => {
                    let room = width.saturating_sub(2).max(1);
                    let (shown, links) = chat_markdown::render(&markdown, room, nth, skills);
                    nth += links;
                    shown
                }
            };
            push_shown(
                &mut lines,
                &mut selected_line,
                &mut hits,
                shown,
                bar,
                row.unix_ms,
                selected,
            );
        }
        if let Some(about) = &row.about {
            let place = match about.thread.strip_prefix("task-") {
                Some(task) => format!("#{task}"),
                None => "Thread".into(),
            };
            let words = about.words.as_deref().unwrap_or("Open thread");
            let card = format!("▎ {place} · {words}");
            let card = truncate_to_width(&card, width.saturating_sub(2).max(1));
            let cells = card
                .chars()
                .map(|char| (char, Some(nth), link_style(false)))
                .collect();
            push_shown(
                &mut lines,
                &mut selected_line,
                &mut hits,
                vec![cells],
                bar,
                row.unix_ms,
                selected,
            );
        }
        approval_lines(&mut lines, row, width);
        bar_line(&mut lines, &mut selected_line, &mut hits, row);
    }
    RowLayout {
        lines,
        selected: selected_line,
        hits,
    }
}

/// One row's lines, the line (among them) of the selected link, and its links' columns by line.
#[derive(Default, Clone)]
pub struct RowLayout {
    pub lines: Vec<Line<'static>>,
    pub selected: Option<usize>,
    pub hits: Hits,
}

/// Where the links of a line are, by line: the columns each takes and the link (a message's time
/// and its place in the message, as `ChatScreen::link`). A click reads it (`ChatScreen::link_at`).
pub type Hits = HashMap<usize, Vec<(Range<usize>, (u64, usize))>>;

/// What each approval a row asked came to, under its words: waiting, its id (the keys are the
/// items' `y` and `n`); decided, the line that stays.
fn approval_lines(lines: &mut Vec<Line<'static>>, row: &ChatRow, width: usize) {
    for asked in &row.asked {
        let (words, color) = match &asked.done {
            None => (
                format!("Your turn · {} ({})", asked.label, asked.approval),
                theme::BLOCKED,
            ),
            Some(done) => {
                let color = match asked.failed {
                    true => theme::ERROR,
                    false => theme::TEXT_MUTED,
                };
                (format!("{done} · {}", clock(asked.unix_ms)), color)
            }
        };
        for wrapped in hard_wrap(&words, width.saturating_sub(2).max(1)) {
            lines.push(Line::styled(
                format!("  {wrapped}"),
                Style::default().fg(color),
            ));
        }
    }
}

/// A message's shown lines after its bar (or indent), links styled and the selected one's line
/// noted. A link keeps the style of its words and gains the reversed one while it is selected.
fn push_shown(
    lines: &mut Vec<Line<'static>>,
    selected_line: &mut Option<usize>,
    hits: &mut Hits,
    shown: Vec<Vec<text::Cell>>,
    bar: Option<Color>,
    unix_ms: u64,
    selected: Option<(u64, usize)>,
) {
    for part in shown {
        let mut spans = vec![match bar {
            Some(color) => Span::styled("│ ", Style::default().fg(color)),
            None => Span::raw("  "),
        }];
        let mut column = 2;
        for (link, style, run) in chunk_by_style(&part) {
            let style = match link {
                None => style,
                Some(link) => {
                    let on = selected == Some((unix_ms, link));
                    if on {
                        *selected_line = Some(lines.len());
                    }
                    hits.entry(lines.len())
                        .or_default()
                        .push((column..column + cells(&run), (unix_ms, link)));
                    match on {
                        true => style.add_modifier(Modifier::REVERSED),
                        false => style,
                    }
                }
            };
            column += cells(&run);
            spans.push(Span::styled(run, style));
        }
        lines.push(Line::from(spans));
    }
}

/// A thread's mark in the Threads list, as the web's (`thread-mark.js`): the glyph and colour
/// the sessions' rows use for the same meaning, and a short word. A thread says its state, a
/// task's thread the task's word.
struct Mark {
    glyph: &'static str,
    color: Color,
    word: String,
}

fn thread_mark(row: &ChatRow) -> Mark {
    use wsx_core::task::needs::Word;
    use wsx_core::task::thread::ThreadState;
    let (glyph, color, word) = match (row.word, row.thread_state) {
        (Some(Word::YourTurn), _) | (None, Some(ThreadState::YourTurn)) => {
            ("●", theme::IDLE, "your turn")
        }
        (Some(Word::InProgress), _) => ("◉", theme::WORKING, "in progress"),
        (Some(Word::Stopped), _) => ("◐", theme::BLOCKED, "stopped"),
        (Some(Word::Live), _) => ("✓", theme::SUCCESS, "live"),
        (Some(Word::Closed), _) => ("✕", theme::UNKNOWN, "closed"),
        (None, Some(ThreadState::LeadWorking)) => ("◉", theme::WORKING, "working"),
        (None, Some(ThreadState::Held)) => ("◔", theme::TEXT_SUBTLE, "waiting"),
        (None, Some(ThreadState::Done) | None) => ("✓", theme::TEXT_SUBTLE, "done"),
    };
    Mark {
        glyph,
        color,
        word: word.to_string(),
    }
}

/// A thread state's tone, as the web's bar shows it: your turn in the attention color, the lead working in the working color, done in the accent.
fn state_color(state: Option<wsx_core::task::thread::ThreadState>) -> Color {
    use wsx_core::task::thread::ThreadState;
    match state {
        Some(ThreadState::YourTurn) => theme::IDLE,
        Some(ThreadState::LeadWorking) => theme::WORKING,
        Some(ThreadState::Held) => theme::IDLE,
        _ => theme::ACCENT,
    }
}

/// A thread's bar cut at its state word: what comes before the unread dot, the dot with its
/// space (or none), the word and the rest. None when the word is not there (a cut line).
fn split_bar(text: &str, word: &str) -> Option<[String; 4]> {
    let at = text.find(word)?;
    let (before, rest) = (&text[..at], &text[at + word.len()..]);
    let (arrow, dot) = before.split_at(before.rfind('●').unwrap_or(before.len()));
    Some([arrow, dot, word, rest].map(String::from))
}

/// A link's look: accent and underlined, reversed while it is the selected one.
fn link_style(on: bool) -> Style {
    let style = Style::default()
        .fg(theme::ACCENT)
        .add_modifier(Modifier::UNDERLINED);
    match on {
        true => style.add_modifier(Modifier::REVERSED),
        false => style,
    }
}

/// Where the other chat's name sits in a talk card's head (`shown`, which starts with the card's `tag`,
/// "with <name>"): the last match inside the tag, never a letter of "with" when the name is a part of
/// it. None when the name was cut off.
fn name_in_head(tag: &str, name: &str, shown: &str) -> Option<usize> {
    let at = tag.rfind(name)?;
    (shown.get(at..at + name.len()) == Some(name)).then_some(at)
}

/// A muted row: an event line or a note as one line; a talk as its heading and `Show`, which
/// shows its words wrapped under it. `on`: the row's `Show` is the selected link.
fn muted_lines(
    row: &ChatRow,
    width: usize,
    open: bool,
    on: bool,
    leads: &theme::Leads,
) -> (Vec<Line<'static>>, Option<Range<usize>>) {
    let faint = Style::default().fg(theme::TEXT_MUTED);
    let more = row.kind == RowKind::Talk;
    let word = match open {
        false => "Show",
        true => "Hide",
    };
    let link = link_style(on);
    // ^ A task that waits for the owner: what to do first, what to check, then what lands.
    if let Some(about) = &row.need {
        let what = truncate_to_width(&row.text, width);
        let state =
            crate::task_chat::state_words(Some(wsx_core::task::thread::ThreadState::YourTurn));
        let rest = truncate_to_width(&format!(" · {about}"), width.saturating_sub(state.len()));
        let mut lines = vec![Line::styled(what, Style::default().fg(theme::TEXT).bold())];
        if let Some(check) = &row.note {
            lines.push(Line::styled(truncate_to_width(check, width), faint));
        }
        lines.push(Line::from(vec![
            Span::styled(state, Style::default().fg(theme::IDLE)),
            Span::styled(rest, faint),
        ]));
        return (lines, None);
    }
    // ^ A limit's note says its cause once (`why`, a URL and a model id): it wraps, as the web's status line does.
    if row.kind == RowKind::Note && row.key.starts_with("limit-") {
        let cells: Vec<text::Cell> = row.text.chars().map(|char| (char, None, faint)).collect();
        let lines = wrap_cells(&cells, width.max(1))
            .into_iter()
            .map(|part| {
                Line::styled(
                    part.into_iter().map(|(char, ..)| char).collect::<String>(),
                    faint,
                )
            })
            .collect();
        return (lines, None);
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let words = match row.kind {
        RowKind::Talk => {
            let count = row.said.len();
            let noun = if count == 1 { "message" } else { "messages" };
            let span = match (row.said.first(), row.said.last()) {
                (Some(first), Some(last)) if clock(first.unix_ms) != clock(last.unix_ms) => {
                    format!(" · {}–{}", clock(first.unix_ms), clock(last.unix_ms))
                }
                (_, Some(last)) => format!(" · {}", clock(last.unix_ms)),
                _ => String::new(),
            };
            format!(
                "{} · {count} {noun}{span}",
                row.tag.clone().unwrap_or_default()
            )
        }
        _ => row.text.clone(),
    };
    let style = match row.danger {
        true => Style::default().fg(theme::ERROR),
        false => faint,
    };
    if !words.is_empty() {
        let used: usize = spans.iter().map(|span| span.width()).sum();
        let room = width.saturating_sub(used + if more { word.len() + 2 } else { 0 });
        let shown = truncate_to_width(&words.replace('\n', " "), room.max(1));
        // ^ The other chat's name in its color, as the web's card head draws it.
        let name = row
            .name
            .as_deref()
            .filter(|name| row.kind == RowKind::Talk && !name.is_empty());
        let tag = row.tag.as_deref().unwrap_or_default();
        let peer_key = match &row.author {
            Some(Speaker::Peer(party)) => Some(party.key()),
            _ => None,
        };
        match name.and_then(|name| name_in_head(tag, name, &shown).map(|at| (at, name.len()))) {
            Some((at, len)) => {
                spans.push(Span::styled(shown[..at].to_string(), style));
                spans.push(Span::styled(
                    shown[at..at + len].to_string(),
                    Style::default().fg(leads.color(peer_key.as_deref())),
                ));
                spans.push(Span::styled(shown[at + len..].to_string(), style));
            }
            None => spans.push(Span::styled(shown, style)),
        }
    }
    let mut columns = None;
    if more {
        spans.push(Span::raw("  "));
        let start: usize = spans.iter().map(|span| span.width()).sum();
        columns = Some(start..start + word.len());
        spans.push(Span::styled(word, link));
    }
    let mut lines = vec![Line::from(spans)];
    if open && more {
        // ^ Each message as `Name: text`, the whole text, the name in its lead's color: the card opened looks as
        // the web's does, with no label of its own.
        for said in &row.said {
            let color = leads.color(said.peer.as_deref());
            let head = format!("{}: ", said.name);
            let indent = " ".repeat(2 + head.chars().count());
            let mut first = true;
            for paragraph in said.text.lines() {
                let cells: Vec<text::Cell> = paragraph
                    .chars()
                    .map(|char| (char, None, Style::default()))
                    .collect();
                for part in wrap_cells(&cells, width.saturating_sub(indent.len()).max(1)) {
                    let text: String = part.into_iter().map(|(char, ..)| char).collect();
                    let lead_in = match std::mem::take(&mut first) {
                        true => vec![
                            Span::raw("  "),
                            Span::styled(head.clone(), Style::default().fg(color).bold()),
                        ],
                        false => vec![Span::raw(indent.clone())],
                    };
                    let mut spans = lead_in;
                    spans.push(Span::styled(text, Style::default().fg(theme::TEXT)));
                    lines.push(Line::from(spans));
                }
            }
            // ^ Its way and time under it, as the web's card: `to <chat>` when the lead wrote, `from <chat>`
            // when that chat did.
            let way = if said.peer.is_some() { "from" } else { "to" };
            let with = row.name.as_deref().unwrap_or_default();
            lines.push(Line::styled(
                format!("  {way} {with} · {}", clock(said.unix_ms)),
                faint,
            ));
        }
    }
    (lines, columns)
}

/// `cells` as runs of one link (or none) and one style: the link's index, the style and the text.
pub(super) fn chunk_by_style(cells: &[text::Cell]) -> Vec<(Option<usize>, Style, String)> {
    let mut runs: Vec<(Option<usize>, Style, String)> = Vec::new();
    for (char, link, style) in cells {
        match runs.last_mut() {
            Some((last, was, text)) if last == link && was == style => text.push(*char),
            _ => runs.push((*link, *style, char.to_string())),
        }
    }
    runs
}

/// Where `query` shows in `lines`, case-insensitive: each match's line and byte range in
/// the line's text, oldest first. An empty query finds nothing.
pub fn find_in(lines: &[Line], query: &str) -> Vec<(usize, Range<usize>)> {
    let query = query.to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        // ^ A lower-case letter can take other bytes than its capital: map each byte of the
        // lower-case text back to the byte of its character in the line.
        let (mut lower, mut at) = (String::new(), Vec::new());
        for (byte, char) in text.char_indices() {
            for low in char.to_lowercase() {
                at.extend(std::iter::repeat_n(byte, low.len_utf8()));
                lower.push(low);
            }
        }
        at.push(text.len());
        let mut from = 0;
        while let Some(start) = lower[from..].find(&query) {
            let (start, end) = (from + start, from + start + query.len());
            // ^ The end is the next character's start, so a matched character stays whole.
            let stop = at[end..].iter().find(|&&byte| byte > at[end - 1]).copied();
            found.push((index, at[start]..stop.unwrap_or(text.len())));
            from = end;
        }
    }
    found
}

/// `line` with the bytes `range` of its text in `style` over their own.
fn mark(line: Line<'static>, range: Range<usize>, style: Style) -> Line<'static> {
    let mut spans = Vec::new();
    let mut offset = 0;
    for span in line.spans {
        let (start, end) = (offset, offset + span.content.len());
        offset = end;
        let (from, to) = (range.start.clamp(start, end), range.end.clamp(start, end));
        if from == to {
            spans.push(span);
            continue;
        }
        let text = span.content.as_ref();
        for (part, lit) in [
            (&text[..from - start], false),
            (&text[from - start..to - start], true),
            (&text[to - start..], false),
        ] {
            if !part.is_empty() {
                let own = if lit {
                    span.style.patch(style)
                } else {
                    span.style
                };
                spans.push(Span::styled(part.to_string(), own));
            }
        }
    }
    Line { spans, ..line }
}

/// One item as lines in the chat, for an item that has no row of its own: an approval, a task and
/// an open question as one line. `on`: the item the keys act on, lit across the width.
pub fn card_lines(item: &Item, on: bool, width: usize) -> Vec<Line<'static>> {
    let marker = if on { "▸ " } else { "  " };
    let mut lines = match item {
        Item::Copy(changes) => vec![Line::from(vec![
            Span::raw(marker),
            // ^ No colour of its own: the selected row's ink reads on its fill.
            Span::raw(format!("{:<10}", "changes")),
            Span::raw(truncate_to_width(
                &changes.summary(),
                width.saturating_sub(12),
            )),
        ])],
        Item::Unread(words) => vec![Line::from(vec![
            Span::raw(marker),
            Span::styled(
                truncate_to_width(words, width.saturating_sub(2)),
                Style::default().fg(theme::BLOCKED),
            ),
        ])],
        // ^ The words say what to do and for which task; its title follows, muted.
        Item::Task { need, .. } => vec![Line::from(vec![
            Span::raw(marker),
            Span::styled(
                format!("{:<10}", "your turn"),
                Style::default().fg(theme::IDLE),
            ),
            Span::raw(truncate_to_width(&need.line, width.saturating_sub(12))),
        ])],
        Item::Approval { id, label } => vec![Line::from(vec![
            Span::raw(marker),
            Span::styled(format!("{id:<10}"), Style::default().fg(theme::TEXT_MUTED)),
            Span::styled(label.clone(), Style::default().fg(theme::BLOCKED)),
        ])],
        // ^ An open question: the word says it, the accent repeats the chat's asking bar.
        Item::Ask { quote, .. } => vec![Line::from(vec![
            Span::raw(marker),
            Span::styled(
                format!("{:<10}", "asks"),
                Style::default().fg(theme::ACCENT),
            ),
            Span::styled(
                truncate_to_width(quote, width.saturating_sub(12)),
                Style::default().fg(theme::TEXT),
            ),
        ])],
    };
    if on {
        light(&mut lines, width);
    }
    lines
}

/// The selected card's lines, lit across the width.
pub fn light(lines: &mut [Line<'static>], width: usize) {
    let style = theme::selected_row(false);
    for line in lines {
        let pad = width.saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
        *line = std::mem::take(line).patch_style(style);
    }
}

/// The bottom lines by focus, and the cursor's column and line when it takes typing: the message
/// or the find wrapped at the width, at most `most` lines (`chat.composer_lines`, and the room
/// there is), the cursor's among them (`text::soft_wrap`).
fn composer(
    chat: &ChatScreen,
    width: usize,
    room: usize,
    most: usize,
) -> (Vec<Line<'static>>, Option<(u16, u16)>) {
    // ^ Above the message line: a running deploy or release (the web's `DeployLine`), and what
    // the message carries on its own row.
    let mut above: Vec<Line<'static>> = chat
        .limit_line
        .iter()
        .map(|words| limit_line(words, width))
        .chain(chat.deploying.iter().map(|words| deploy_line(words, width)))
        .collect();
    if matches!(chat.focus, Focus::Chat | Focus::Compose) && !chat.files.is_empty() {
        let names: Vec<&str> = chat.files.iter().map(|file| file.label.as_str()).collect();
        above.push(muted(&truncate_to_width(
            &format!("+ {}  (⌫ drops the last)", names.join("  + ")),
            width,
        )));
    }
    let room = room.saturating_sub(above.len());
    let typing = match &chat.focus {
        Focus::Compose => Some(&chat.composer),
        Focus::Find => Some(&chat.find),
        _ => None,
    };
    let Some(state) = typing else {
        let line = composer_line(chat, width);
        return (above.into_iter().chain([line]).collect(), None);
    };
    let text = format!("{}{}", state.prompt, state.value());
    let at = state.prompt.len() + state.cursor;
    let (rows, cursor, starts) = text::soft_wrap(&text, at, width, most.min(room).max(1));
    // ^ A skill word of the message is in the accent, as typed, also where a row cuts it.
    let skills = match chat.focus {
        Focus::Compose => skill_ranges(&text, &chat.skill_names()),
        _ => Vec::new(),
    };
    let mut lines: Vec<Line<'static>> = rows
        .iter()
        .zip(starts)
        .map(|(row, from)| colored_row(row, from, &skills))
        .collect();
    // ^ The find's count after its text: `2/5`, from the oldest match (docs/tasks.md "TUI").
    if chat.focus == Focus::Find && !chat.find.value().is_empty() {
        if let Some(last) = lines.last_mut() {
            last.spans.push(Span::styled(
                find_count(chat),
                Style::default().fg(theme::TEXT_MUTED),
            ));
        }
    }
    let cursor = (cursor.0, cursor.1 + above.len() as u16);
    (above.into_iter().chain(lines).collect(), Some(cursor))
}

/// The lead's usage limit (the web's `LimitLine`): `◷ Claude is limited until 14:00 · a local stand-in
/// answers meanwhile`, the mark in the attention color and the words muted.
fn limit_line(words: &str, width: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled("\u{25f7} ", Style::default().fg(theme::IDLE)),
        Span::styled(
            truncate_to_width(words, width.saturating_sub(2)),
            Style::default().fg(theme::TEXT_MUTED),
        ),
    ])
}

/// A running deploy: `> deploying 175e59f3 · 7m`, the `>` in the accent and the words muted.
fn deploy_line(words: &str, width: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled("> ", Style::default().fg(theme::ACCENT)),
        Span::styled(
            truncate_to_width(words, width.saturating_sub(2)),
            Style::default().fg(theme::TEXT_MUTED),
        ),
    ])
}

/// The bytes of `text` that are skill words.
fn skill_ranges(text: &str, skills: &[String]) -> Vec<Range<usize>> {
    let mut end = 0;
    chat_markdown::mentions(text, skills)
        .into_iter()
        .filter_map(|(words, mark)| {
            end += words.len();
            matches!(mark, chat_markdown::Mark::Skill(_)).then_some(end - words.len()..end)
        })
        .collect()
}

/// The row that starts at byte `from` of the typed text, its parts in `ranges` in the accent.
fn colored_row(row: &str, from: usize, ranges: &[Range<usize>]) -> Line<'static> {
    let (mut spans, mut done) = (Vec::new(), 0);
    for range in ranges {
        let within = |at: usize| at.saturating_sub(from).min(row.len());
        let (start, end) = (within(range.start), within(range.end));
        if start < end {
            spans.push(Span::raw(row[done..start].to_string()));
            let accent = Style::default().fg(theme::ACCENT);
            spans.push(Span::styled(row[start..end].to_string(), accent));
            done = end;
        }
    }
    spans.push(Span::raw(row[done..].to_string()));
    Line::from(spans)
}

/// An entry of the message line's list: its name, a chat's agent after it, then its note.
fn offer_line(offer: &Offer, width: usize, chosen: bool) -> Line<'static> {
    let name = truncate_to_width(&offer.name, width.saturating_sub(2));
    let lead = match offer.lead.is_empty() {
        true => String::new(),
        false => truncate_to_width(
            &format!(" · {}", offer.lead),
            width.saturating_sub(2 + cells(&name)),
        ),
    };
    let room = width.saturating_sub(4 + cells(&name) + cells(&lead));
    let note = truncate_to_width(&offer.note, room);
    // ^ A chosen entry is all in the text color: the muted one is lost on the selection.
    let muted = if chosen {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let line = Line::from(vec![
        Span::raw("  "),
        Span::styled(name, Style::default().fg(theme::TEXT)),
        Span::styled(lead, Style::default().fg(muted)),
        Span::styled(format!("  {note}"), Style::default().fg(muted)),
    ]);
    match chosen {
        true => line.patch_style(theme::selected_row(false)),
        false => line,
    }
}

/// The find's position among its matches: ` 2/5`.
fn find_count(chat: &ChatScreen) -> String {
    let found = chat.matches().len();
    match found {
        0 => " 0/0".to_string(),
        _ => format!(" {}/{found}", chat.found.min(found - 1) + 1),
    }
}

/// The bottom line when nothing is typed: a hint, a find that stays on, a decision to confirm.
fn composer_line(chat: &ChatScreen, width: usize) -> Line<'static> {
    match &chat.focus {
        Focus::Compose | Focus::Find => Line::raw(""),
        Focus::Chat if !chat.find.value().is_empty() => Line::from(vec![
            Span::raw(truncate_to_width(
                &format!("/{}", chat.find.value()),
                width / 2,
            )),
            Span::styled(find_count(chat), Style::default().fg(theme::TEXT_MUTED)),
        ]),
        Focus::File | Focus::Media | Focus::Threads => Line::raw(""),
        Focus::ConfirmCopy { apply, .. } => {
            let words = match apply {
                true => "Apply these changes to the project, uncommitted",
                false => "Drop these changes and the chat's copy",
            };
            Line::styled(
                truncate_to_width(&format!("{words}? y/n"), width),
                Style::default().fg(theme::WARNING).bold(),
            )
        }
        Focus::Confirm { label, approve, .. } => {
            let words = if *approve {
                label.clone()
            } else {
                label.replacen("Approve", "Deny", 1)
            };
            Line::styled(
                truncate_to_width(&format!("{words}? y/n"), width),
                Style::default().fg(theme::WARNING).bold(),
            )
        }
        Focus::Chat if chat.composer.value().is_empty() => muted("> (w)rite a message"),
        // ^ A message of more lines waits on one, each new line a `↵`.
        Focus::Chat => muted(&truncate_to_width(
            &format!("> {}", chat.composer.value().replace('\n', " ↵ ")),
            width,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use wsx_core::task::thread::ThreadState;

    /// Each state of the Threads list has its own mark: a thread's four states and a task's five
    /// words give seven different glyph and colour pairs (only working and in progress share one:
    /// done is muted, live green), and the red one is the stopped task's alone.
    #[test]
    fn each_thread_state_and_task_word_has_its_own_mark() {
        use wsx_core::task::needs::Word;
        let row = |word: Option<Word>, state: Option<ThreadState>| {
            let mut row = ChatRow::line("t".into(), 1, String::new());
            row.word = word;
            row.thread_state = state;
            thread_mark(&row)
        };
        let marks: Vec<_> = [
            row(None, Some(ThreadState::YourTurn)),
            row(None, Some(ThreadState::LeadWorking)),
            row(None, Some(ThreadState::Held)),
            row(None, Some(ThreadState::Done)),
            row(Some(Word::YourTurn), Some(ThreadState::Done)),
            row(Some(Word::InProgress), Some(ThreadState::Done)),
            row(Some(Word::Stopped), Some(ThreadState::Done)),
            row(Some(Word::Live), Some(ThreadState::Done)),
            row(Some(Word::Closed), Some(ThreadState::Done)),
        ]
        .into_iter()
        .map(|mark| (mark.glyph, mark.color, mark.word))
        .collect();
        let mut looks: Vec<_> = marks
            .iter()
            .map(|(glyph, color, _)| (*glyph, *color))
            .collect();
        looks.sort_by_key(|(glyph, color)| format!("{glyph}{color:?}"));
        looks.dedup();
        assert_eq!(looks.len(), 7, "{marks:?}");
        let red: Vec<_> = marks
            .iter()
            .filter(|mark| mark.1 == theme::BLOCKED)
            .collect();
        assert_eq!(red.len(), 1);
        assert_eq!(red[0].2, "stopped");
        assert_eq!(marks[0], marks[4]);
    }

    /// The name's colour starts after "with ", also for a name that is a part of that word.
    #[test]
    fn a_short_chat_name_is_found_after_the_direction_word() {
        for (tag, name, at) in [
            ("with o", "o", 5),
            ("with with", "with", 5),
            ("with wsx", "wsx", 5),
            ("with h", "h", 5),
        ] {
            let shown = format!("{tag} · 2 messages");
            assert_eq!(name_in_head(tag, name, &shown), Some(at), "{tag}");
        }
        assert_eq!(name_in_head("with wsx", "wsx", "with w"), None);
    }

    /// The talk card opened: each message is `Name: text` with the name in its lead's color, this chat's own lead's
    /// included (a color of its own, not the owner's accent), and no `(lead)` line.
    #[test]
    fn an_opened_talk_reads_name_colon_text_in_each_leads_color() {
        use wsx_core::task::chat::{Said, Speaker};
        use wsx_core::task::chat_host::Party;
        let said = |name: &str, peer: Option<&str>, text: &str| Said {
            name: name.into(),
            peer: peer.map(String::from),
            unix_ms: 0,
            text: text.into(),
        };
        let mut row = ChatRow::line("talk-1".into(), 1, String::new());
        row.kind = RowKind::Talk;
        row.tag = Some("with other".into());
        row.name = Some("other".into());
        row.author = Some(Speaker::Peer(Party::from_key("chat:other")));
        row.said = vec![
            said("Beaver", Some("chat:other"), "one\nsecond paragraph"),
            said("Rowan", None, "two"),
            said("Fern", Some("chat:room"), "three"),
        ];
        let rows = vec![row];
        let opened = HashSet::from(["talk-1".to_string()]);
        // ^ `other` is run by project "elsewhere"; this chat's own lead is of "mine", and so is the room `room`.
        let mut leads = theme::Leads::new("mine");
        leads.place(HashMap::from([
            ("other".into(), "elsewhere".into()),
            ("room".into(), "mine".into()),
        ]));
        let layout = row_lines(
            &rows,
            0,
            40,
            None,
            None,
            &opened,
            &HashMap::new(),
            &[],
            &leads,
        );
        let text = |line: &Line| {
            line.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let named = |name: &str| {
            layout
                .lines
                .iter()
                .find(|line| text(line).trim_start().starts_with(name))
                .unwrap_or_else(|| panic!("no line for {name}"))
        };
        assert_eq!(text(named("Beaver")), "  Beaver: one");
        assert!(layout
            .lines
            .iter()
            .any(|line| text(line) == "          second paragraph"));
        assert!(!layout
            .lines
            .iter()
            .any(|line| text(line).contains("(lead)")));
        // ^ Each message's way under it: what that chat wrote is `from`, what the lead wrote is `to`.
        let ways: Vec<String> = layout
            .lines
            .iter()
            .map(text)
            .filter(|line| line.starts_with("  from ") || line.starts_with("  to "))
            .map(|line| line.split(" · ").next().unwrap().to_string())
            .collect();
        assert_eq!(ways, ["  from other", "  to other", "  from other"]);
        let color = |name: &str| named(name).spans[1].style.fg;
        assert_eq!(color("Beaver"), Some(theme::lead_color("elsewhere")));
        assert_eq!(color("Rowan"), Some(theme::lead_color("mine")));
        assert_ne!(color("Rowan"), Some(theme::ACCENT));
        // ^ A room's lead as a peer takes its project's color, the one this chat's own lead has.
        assert_eq!(color("Fern"), color("Rowan"));
        assert_ne!(theme::lead_color("elsewhere"), theme::ACCENT);
    }

    /// A bar's state word has the tone of its state (your turn the attention color, as the web's
    /// bar count) and the unread dot the accent.
    #[test]
    fn the_status_line_says_a_pause_until_its_time() {
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.loaded = true;
        let text = |chat: &ChatScreen| {
            let line = status(chat, 80, ' ');
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        };
        assert_eq!(text(&chat), "");
        chat.paused_until = Some("13:30".into());
        assert!(
            text(&chat).ends_with("limited until 13:30"),
            "{}",
            text(&chat)
        );
        chat.busy = true;
        assert!(text(&chat).contains("is working"), "{}", text(&chat));
        // ^ A running deploy is not a header word: its line stands over the message line.
        chat.deploying = Some("deploying 7f1d963c · 7m".into());
        assert!(!text(&chat).contains("deploying"), "{}", text(&chat));
        chat.busy = false;
        chat.notice = Some(("Sent".into(), false));
        assert_eq!(text(&chat), "Sent");
    }

    /// A running deploy or release stands in the line above the message line, and the cursor
    /// stays on the message line below it.
    #[test]
    fn a_running_deploy_stands_over_the_message_line() {
        let mut chat = ChatScreen::new("p".into(), std::path::PathBuf::from("/nonexistent"), None);
        chat.focus = Focus::Compose;
        let (idle, at) = composer(&chat, 40, 10, 5);
        assert_eq!(idle.len(), 1);
        chat.deploying = Some("deploying 7f1d963c · 7m".into());
        let (running, below) = composer(&chat, 40, 10, 5);
        assert_eq!(running.len(), 2);
        assert_eq!(running[0].spans[0].style.fg, Some(theme::ACCENT));
        assert_eq!(running[0].spans[1].style.fg, Some(theme::TEXT_MUTED));
        assert_eq!(below.map(|(_, row)| row), at.map(|(_, row)| row + 1));
    }

    /// A deploy's end is its mark in a color, then the words muted, each `#n` it put live and the
    /// time as links, and the links are where the hits say.
    #[test]
    fn a_deploys_end_has_a_colored_mark_muted_words_and_links() {
        let end = |ok: bool, selected: Option<usize>, width: usize| {
            let entry: wsx_core::task::chat_host::ChatEntry = serde_json::from_value(serde_json::json!(
                {"unix_ms": 1, "kind": "deploy_ended", "release": false, "ok": ok, "commit": "7f1d963c0000", "live": [640, 7]}
            ))
            .unwrap();
            let rows = wsx_core::task::chat::chat_rows(
                &[&entry],
                &[],
                &[],
                &[],
                &wsx_core::task::chat::Names { own: "p" },
            );
            deploy_end_line(&rows[0], width, selected)
        };
        let (done, hits) = end(true, Some(1), 80);
        assert_eq!(done.spans[0].content, "\u{2713}");
        assert_eq!(done.spans[0].style.fg, Some(theme::SUCCESS));
        assert_eq!(done.spans[1].style.fg, Some(theme::TEXT_MUTED));
        // ^ Two tasks, then the time: three links, in order, each over its own words.
        assert_eq!(
            hits.iter().map(|(_, nth)| *nth).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        let text: Vec<char> = done
            .spans
            .iter()
            .flat_map(|span| span.content.chars())
            .collect();
        let at = |range: &Range<usize>| text[range.clone()].iter().collect::<String>();
        assert_eq!(at(&hits[0].0), "#640");
        assert_eq!(at(&hits[1].0), "#7");
        assert!(at(&hits[2].0).ends_with('\u{203a}'));
        // ^ The selected link alone is reversed.
        let reversed: Vec<&str> = done
            .spans
            .iter()
            .filter(|span| span.style.add_modifier.contains(Modifier::REVERSED))
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(reversed, ["#7"]);
        let (failed, _) = end(false, None, 80);
        assert_eq!(failed.spans[0].content, "\u{2717}");
        assert_eq!(failed.spans[0].style.fg, Some(theme::ERROR));
        // ^ A narrow line cuts the words, never the time.
        let (narrow, hits) = end(true, None, 20);
        assert!(cells_of(&narrow) <= 20 && hits.last().is_some_and(|(_, nth)| *nth == 2));
    }

    fn cells_of(line: &Line) -> usize {
        line.spans.iter().map(|span| cells(&span.content)).sum()
    }

    #[test]
    fn a_bar_colors_its_state_word() {
        assert_eq!(state_color(Some(ThreadState::YourTurn)), theme::IDLE);
        assert_eq!(state_color(Some(ThreadState::LeadWorking)), theme::WORKING);
        assert_eq!(state_color(Some(ThreadState::Done)), theme::ACCENT);
        let cut = split_bar("↳ ● your turn · 2 replies · Lemur: x", "your turn").unwrap();
        assert_eq!(cut, ["↳ ", "● ", "your turn", " · 2 replies · Lemur: x"]);
        assert_eq!(split_bar("↳ done · 1 reply", "done").unwrap()[1], "");
        assert!(split_bar("↳ lead wor…", "your turn").is_none());
    }
    /// The message line colors a typed skill as typed, in each row it is cut into.
    #[test]
    fn the_message_line_colors_a_skill_word_across_its_rows() {
        let text = "> go /vet /vetx";
        let ranges = skill_ranges(text, &["vet".to_string()]);
        assert_eq!((ranges.len(), ranges[0].clone()), (1, 5..9));
        let accent = |line: Line| -> String {
            let spans = line.spans.iter();
            spans
                .filter(|span| span.style.fg == Some(theme::ACCENT))
                .map(|span| span.content.as_ref())
                .collect()
        };
        assert_eq!(accent(colored_row("> go /v", 0, &ranges)), "/v");
        assert_eq!(accent(colored_row("et /vet", 7, &ranges)), "et");
    }

    /// The lead's usage limit (wsx-core derives it, this draws it): a stand-in's reply names
    /// itself and is no lead, a held message says it waits, the answered stand-in reply is one
    /// line until its link opens it, and the limit is one line over the message line.
    #[test]
    fn a_stand_in_names_itself_and_a_held_message_says_it_waits() {
        use wsx_core::task::chat::{chat_rows, limit_line, Names};
        use wsx_core::task::chat_host::ChatEntry;
        let log: Vec<ChatEntry> = [
            serde_json::json!({ "unix_ms": 110, "kind": "limit", "until": "14:00", "agent": "claude", "stand_in": true }),
            serde_json::json!({ "unix_ms": 120, "kind": "message", "id": 1, "from": "owner", "text": "which model?" }),
            serde_json::json!({ "unix_ms": 130, "kind": "reply", "id": 2, "answers": [1], "text": "A small one.", "provisional": "Lfm", "usage": { "model": "lfm3-1.7b" } }),
            serde_json::json!({ "unix_ms": 140, "kind": "limit", "agent": "claude" }),
            serde_json::json!({ "unix_ms": 150, "kind": "reply", "id": 3, "answers": [1], "text": "Both.", "usage": {} }),
        ]
        .into_iter()
        .map(|line| serde_json::from_value(line).unwrap())
        .collect();
        let draw = |rows: &[ChatRow], index: usize, opened: &HashSet<String>| -> Vec<String> {
            let leads = theme::Leads::new("mine");
            row_lines(
                rows,
                index,
                60,
                None,
                None,
                opened,
                &HashMap::new(),
                &[],
                &leads,
            )
            .lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
        };
        let rows_of = |log: &[ChatEntry]| {
            let refs: Vec<&ChatEntry> = log.iter().collect();
            chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" })
        };
        // ^ Under the limit: the message waits, and the stand-in's reply is not the lead.
        let held = rows_of(&log[..3]);
        let message = draw(&held, 1, &HashSet::new());
        assert!(
            message[1].ends_with("\u{25f7} waits for the lead"),
            "{message:?}"
        );
        let reply = draw(&held, 2, &HashSet::new());
        assert!(
            reply[1].starts_with("Stand-in \u{b7} lfm3-1.7b"),
            "{reply:?}"
        );
        assert!(!reply[1].contains("(lead)"), "{reply:?}");
        // ^ The lead answered: the stand-in's reply is one line, a link that opens it.
        let answered = rows_of(&log);
        let index = answered
            .iter()
            .position(|row| row.key == "reply-2")
            .unwrap();
        let folded = draw(&answered, index, &HashSet::new());
        assert!(
            folded.last().unwrap().starts_with(
                "\u{25b8} Stand-in \u{b7} lfm3-1.7b \u{b7} answered by the lead \u{b7} "
            ),
            "{folded:?}"
        );
        assert_eq!(
            crate::task_chat::links(&answered, &HashMap::new(), &HashSet::new())
                .iter()
                .filter(|(ms, ..)| *ms == 130)
                .count(),
            1
        );
        let opened = draw(
            &answered,
            index,
            &HashSet::from([answered[index].key.clone()]),
        );
        assert!(
            opened.iter().any(|line| line.contains("A small one.")),
            "{opened:?}"
        );
        // ^ A limit's note is not cut: a cause longer than the row wraps, and its last word is there at a narrow width.
        let cause = "no stand-in answers: the local model does not answer at http://127.0.0.1:8090: /v1/models does not list model lfm3-coding";
        let long: Vec<ChatEntry> = vec![serde_json::from_value(serde_json::json!({
            "unix_ms": 110, "kind": "limit", "until": "10:30", "agent": "claude", "why": cause.strip_prefix("no stand-in answers: ")
        }))
        .unwrap()];
        let rows = rows_of(&long);
        let narrow = draw(&rows, 0, &HashSet::new());
        assert!(narrow.len() > 1, "{narrow:?}");
        assert!(
            narrow.iter().all(|line| line.chars().count() <= 60),
            "{narrow:?}"
        );
        assert!(
            narrow.last().unwrap().ends_with("lfm3-coding"),
            "{narrow:?}"
        );
        // ^ The limit is one line over the message line while it lasts.
        let mut chat = ChatScreen::new("p".into(), PathBuf::from("/nonexistent"), None);
        chat.limit_line = limit_line(&log[..3], "Atlas");
        let (lines, _) = composer(&chat, 80, 10, 3);
        let first: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            first,
            "\u{25f7} Claude is limited until 14:00 \u{b7} a local stand-in answers meanwhile"
        );
    }
}
