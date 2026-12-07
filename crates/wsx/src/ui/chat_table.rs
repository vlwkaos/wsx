//! The layout of a GFM table in a chat message or the overview: aligned columns. The markdown
//! renderer (`chat_markdown`) reads the table; this only draws its rows.
//! ref: docs/web-client-chat.md
use super::{
    text::{width_of, wrap_cells, Cell},
    theme,
};
use ratatui::style::{Modifier, Style};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

/// Between two columns.
const GAP: &str = " │ ";
/// A column shrinks to this many cells before the table stacks.
const MIN_COLUMN: usize = 6;

fn chars(text: &str, style: Style) -> Vec<Cell> {
    text.chars().map(|char| (char, None, style)).collect()
}

fn plain() -> Style {
    Style::default()
}

/// `rows` (the header first) as lines of `width` cells at most: columns
/// padded to their widest cell, shrunk and wrapped when that is too wide, and one record per row
/// (`header: value`) when even the shrunk columns do not fit.
pub(super) fn lines(rows: &[Vec<Vec<Cell>>], aligns: &[Align], width: usize) -> Vec<Vec<Cell>> {
    let columns = aligns.len();
    let gaps = GAP.chars().count() * (columns - 1);
    let natural: Vec<usize> = (0..columns)
        .map(|at| {
            rows.iter()
                .map(|row| width_of(&row[at]))
                .max()
                .unwrap_or(0)
                .max(1)
        })
        .collect();
    let mut widths = natural.clone();
    if widths.iter().sum::<usize>() + gaps > width {
        let floor: Vec<usize> = natural.iter().map(|wide| (*wide).min(MIN_COLUMN)).collect();
        if floor.iter().sum::<usize>() + gaps > width {
            return stacked(rows, width);
        }
        while widths.iter().sum::<usize>() + gaps > width {
            // ^ The widest column above its floor gives one cell: the sum is over `width`, which
            // the floors fit, so one is above.
            let widest = (0..columns)
                .filter(|&at| widths[at] > floor[at])
                .max_by_key(|&at| widths[at])
                .expect("a column above its floor");
            widths[widest] -= 1;
        }
    }
    let wrapped: Vec<Vec<Vec<Vec<Cell>>>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|(cell, wide)| wrap_cells(cell, *wide))
                .collect()
        })
        .collect();
    let tall = wrapped[1..]
        .iter()
        .any(|row| row.iter().any(|cell| cell.len() > 1));
    let rule = {
        let style = Style::default().fg(theme::TEXT_SUBTLE);
        let mut line = Vec::new();
        for (at, wide) in widths.iter().enumerate() {
            if at > 0 {
                line.extend(chars("─┼─", style));
            }
            line.extend(chars(&"─".repeat(*wide), style));
        }
        line
    };
    let mut out = Vec::new();
    for (index, row) in wrapped.iter().enumerate() {
        let height = row.iter().map(Vec::len).max().unwrap_or(1);
        for nth in 0..height {
            let mut line = Vec::new();
            for (at, cell) in row.iter().enumerate() {
                if at > 0 {
                    line.extend(chars(GAP, plain()));
                }
                let piece = cell.get(nth).map_or(&[][..], Vec::as_slice);
                let room = widths[at] - width_of(piece);
                let (before, after) = match aligns[at] {
                    Align::Left => (0, room),
                    Align::Right => (room, 0),
                    Align::Center => (room / 2, room - room / 2),
                };
                line.extend(chars(&" ".repeat(before), plain()));
                line.extend_from_slice(piece);
                // ^ The last column ends at its words, not at its width.
                if at + 1 < columns {
                    line.extend(chars(&" ".repeat(after), plain()));
                }
            }
            out.push(line);
        }
        // ^ A row that wraps is set off from the next, else two rows of lines blur.
        if index == 0 || (tall && index + 1 < wrapped.len()) {
            out.push(rule.clone());
        }
    }
    out
}

/// `cell` wrapped to `width`, in bold: the first cell of a record, a header's words.
fn bold_wrapped(cell: &[Cell], width: usize) -> impl Iterator<Item = Vec<Cell>> {
    wrap_cells(cell, width).into_iter().map(|line| {
        line.into_iter()
            .map(|(char, link, style)| (char, link, style.add_modifier(Modifier::BOLD)))
            .collect()
    })
}

/// Each row as a record: its first cell in bold, then a line `header: value` for each other cell.
fn stacked(rows: &[Vec<Vec<Cell>>], width: usize) -> Vec<Vec<Cell>> {
    let mut out = Vec::new();
    if rows.len() == 1 {
        for cell in &rows[0] {
            out.extend(bold_wrapped(cell, width));
        }
        return out;
    }
    for (index, row) in rows[1..].iter().enumerate() {
        if index > 0 {
            out.push(Vec::new());
        }
        for (at, cell) in row.iter().enumerate() {
            if at == 0 {
                out.extend(bold_wrapped(cell, width));
                continue;
            }
            let mut text = rows[0][at].clone();
            text.extend(chars(": ", plain()));
            text.extend_from_slice(cell);
            out.extend(wrap_cells(&text, width));
        }
    }
    out
}
