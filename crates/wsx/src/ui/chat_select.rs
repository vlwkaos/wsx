//! A drag selection in the chat's messages, on the frame the press saw: the rows of that frame are
//! kept, so rows that come, or a wheel step, move nothing under the pointer. Each row knows its
//! own copy range, the cells that are words and not the indent or the bar in front of them, so a
//! copy holds no border or padding. ref: pygmalion's selection frame
use super::{text::cells, theme};
use ratatui::{
    style::Style,
    text::{Line, Span},
};
use std::ops::Range;

/// The cells of `line` as characters with the first cell each starts at.
fn chars_of(line: &Line<'_>) -> Vec<(char, usize)> {
    let mut at = 0;
    line.spans
        .iter()
        .flat_map(|span| span.content.chars())
        .map(|char| {
            let start = at;
            at += cells(char.encode_utf8(&mut [0; 4]));
            (char, start)
        })
        .collect()
}

/// The cells of `line` a copy takes: not the indent (up to two cells), the bar of a quote or a
/// note and the space after it, nor the spaces at its end.
pub fn copy_range(line: &Line<'_>) -> Range<usize> {
    let chars = chars_of(line);
    // ^ A picture's row is cells to look at, not words: nothing of it is copied.
    if chars.iter().any(|(char, _)| *char == '▀')
        && chars.iter().all(|(char, _)| matches!(char, '▀' | ' '))
    {
        return 0..0;
    }
    let mut from = 0;
    let mut skipped = 0;
    while skipped < 2 && chars.get(from).is_some_and(|(char, _)| *char == ' ') {
        from += 1;
        skipped += 1;
    }
    if chars
        .get(from)
        .is_some_and(|(char, _)| matches!(char, '▎' | '│' | '┃' | '▌'))
        && chars.get(from + 1).is_some_and(|(char, _)| *char == ' ')
    {
        from += 2;
    }
    let end = chars
        .iter()
        .rposition(|(char, _)| !char.is_whitespace())
        .map_or(0, |at| at + 1);
    match (chars.get(from), chars.get(end.saturating_sub(1))) {
        (Some((_, start)), Some((last, at))) if from < end => {
            *start..at + cells(last.encode_utf8(&mut [0; 4]))
        }
        _ => 0..0,
    }
}

/// The text of `line` in the cells `range`.
fn text_of(line: &Line<'_>, range: &Range<usize>) -> String {
    chars_of(line)
        .into_iter()
        .filter(|(_, start)| range.contains(start))
        .map(|(char, _)| char)
        .collect()
}

/// `line` with the cells `range` reversed.
fn lit(line: &Line<'static>, range: &Range<usize>) -> Line<'static> {
    let mut at = 0;
    let mut spans: Vec<Span<'static>> = Vec::new();
    for span in &line.spans {
        for char in span.content.chars() {
            let start = at;
            at += cells(char.encode_utf8(&mut [0; 4]));
            let style = match range.contains(&start) {
                true => span.style.patch(Style {
                    fg: Some(theme::TEXT),
                    bg: Some(theme::SELECTION),
                    ..Style::default()
                }),
                false => span.style,
            };
            match spans.last_mut() {
                Some(last) if last.style == style => last.content.to_mut().push(char),
                _ => spans.push(Span::styled(char.to_string(), style)),
            }
        }
    }
    Line {
        spans,
        ..line.clone()
    }
}

/// The frame a selection is made on and where it runs.
#[derive(Clone, Debug)]
pub struct Select {
    /// The chat's lines in view when the pointer went down, and the first one's number.
    lines: Vec<Line<'static>>,
    pub first: usize,
    /// The width the frame was laid out at: another width is another frame.
    pub width: usize,
    /// Where the pointer went down and where it is now, as (row of the frame, cell).
    from: (usize, usize),
    to: (usize, usize),
    /// A copy was made of what is selected.
    pub done: bool,
}

impl Select {
    /// A selection on `lines`, which start at line `first` of the chat, begun at line `line`, `col`.
    pub fn new(
        lines: Vec<Line<'static>>,
        first: usize,
        width: usize,
        line: usize,
        col: usize,
    ) -> Self {
        let at = (
            line.saturating_sub(first)
                .min(lines.len().saturating_sub(1)),
            col,
        );
        Self {
            lines,
            first,
            width,
            from: at,
            to: at,
            done: false,
        }
    }

    pub fn rows(&self) -> usize {
        self.lines.len()
    }

    /// The pointer is at line `line`, `col`: the part of the frame it is inside.
    pub fn drag(&mut self, line: usize, col: usize) {
        let row = line
            .saturating_sub(self.first)
            .min(self.lines.len().saturating_sub(1));
        self.to = (row, col);
    }

    /// Whether the pointer moved off the cell it went down on.
    pub fn moved(&self) -> bool {
        self.from != self.to
    }

    /// The cells selected on row `row` of the frame, inside its copy range.
    fn on_row(&self, row: usize) -> Range<usize> {
        let (first, last) = match self.from <= self.to {
            true => (self.from, self.to),
            false => (self.to, self.from),
        };
        if row < first.0 || row > last.0 {
            return 0..0;
        }
        let Some(line) = self.lines.get(row) else {
            return 0..0;
        };
        let own = copy_range(line);
        let start = if row == first.0 {
            first.1.max(own.start)
        } else {
            own.start
        };
        let end = if row == last.0 {
            (last.1 + 1).min(own.end)
        } else {
            own.end
        };
        start.min(end)..end
    }

    /// The frame's lines, the selected cells reversed.
    pub fn paint(&self) -> Vec<Line<'static>> {
        self.lines
            .iter()
            .enumerate()
            .map(|(row, line)| match self.on_row(row) {
                range if range.is_empty() => line.clone(),
                range => lit(line, &range),
            })
            .collect()
    }

    /// The words selected, a row to a line: what a copy holds.
    pub fn text(&self) -> String {
        let (first, last) = match self.from <= self.to {
            true => (self.from.0, self.to.0),
            false => (self.to.0, self.from.0),
        };
        let rows: Vec<String> = (first..=last)
            .filter_map(|row| Some(text_of(self.lines.get(row)?, &self.on_row(row))))
            .collect();
        rows.join("\n").trim_matches('\n').trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(rows: &[&str]) -> Vec<Line<'static>> {
        rows.iter().map(|row| Line::raw(row.to_string())).collect()
    }

    /// The indent, a quote's bar and the spaces at a row's end are painted and never copied.
    #[test]
    fn a_copy_range_leaves_out_the_indent_the_bar_and_the_trailing_spaces() {
        assert_eq!(copy_range(&Line::raw("  hello  ")), 2..7);
        assert_eq!(copy_range(&Line::raw("  ▎ quoted words")), 4..16);
        assert_eq!(
            copy_range(&Line::raw("    code")),
            2..8,
            "deeper indent is the code's own"
        );
        assert_eq!(copy_range(&Line::raw("   ")), 0..0);
        assert_eq!(
            copy_range(&Line::raw("  ▀▀▀▀▀")),
            0..0,
            "a picture's row is not words"
        );
        assert_eq!(
            copy_range(&Line::raw("  日本語 x")),
            2..10,
            "wide cells count two"
        );
    }

    /// A drag across rows copies the words between its two cells, a row to a line, whichever way
    /// it was made; the first row from the cell, the last up to it, and nothing of the padding.
    #[test]
    fn a_drag_copies_the_words_between_its_cells_and_no_padding() {
        let lines = frame(&["  alpha beta", "  ▎ gamma", "", "  delta  "]);
        let mut select = Select::new(lines.clone(), 10, 40, 10, 8);
        select.drag(13, 4);
        assert_eq!(select.text(), "beta\ngamma\n\ndel");
        let mut back = Select::new(lines, 10, 40, 13, 4);
        back.drag(10, 8);
        assert_eq!(
            back.text(),
            select.text(),
            "the other way round is the same copy"
        );
        assert_eq!(select.rows(), 4);
    }

    /// A drag outside the frame holds to its rows; a wide character is taken whole.
    #[test]
    fn a_drag_holds_to_the_frame_and_takes_wide_characters_whole() {
        let lines = frame(&["  日本語 x"]);
        let mut select = Select::new(lines, 0, 40, 0, 2);
        select.drag(99, 3);
        assert_eq!(select.text(), "日");
        select.drag(99, 99);
        assert_eq!(select.text(), "日本語 x");
        let painted = select.paint();
        assert!(painted[0]
            .spans
            .iter()
            .any(|span| span.style.bg == Some(theme::SELECTION)));
        assert_eq!(
            painted[0].to_string(),
            "  日本語 x",
            "painting keeps the words"
        );
    }
}
