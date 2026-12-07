//! Text cut to terminal cells: shared by every view. Widths are display cells, not chars.
use ratatui::{
    style::Style,
    text::{Line, Span},
};

/// A char with the link of the chat it belongs to and its style.
pub(super) type Cell = (char, Option<usize>, Style);

/// Display cells `text` takes.
pub(super) fn cells(text: &str) -> usize {
    Line::from(text).width()
}

/// The characters of `parts` that start in the display cells `columns`.
pub(super) fn text_in<'a>(
    parts: impl Iterator<Item = &'a str>,
    columns: &std::ops::Range<usize>,
) -> String {
    let mut at = 0;
    parts
        .flat_map(str::chars)
        .filter(|char| {
            let start = at;
            at += size_of(*char);
            columns.contains(&start)
        })
        .collect()
}

pub(super) fn truncate_to_width(value: &str, max_width: usize) -> String {
    if cells(value) <= max_width {
        return value.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    let span = Span::raw(value);
    let mut truncated = String::new();
    let mut used = 0;
    for grapheme in span.styled_graphemes(Style::default()) {
        let width = cells(grapheme.symbol);
        if used + width > max_width - 1 {
            break;
        }
        truncated.push_str(grapheme.symbol);
        used += width;
    }
    truncated.push('…');
    truncated
}

/// `text` cut to `width` cells with an ellipsis, then padded with spaces to it.
pub(super) fn fit(text: &str, width: usize) -> String {
    let cut = truncate_to_width(text, width);
    let pad = width.saturating_sub(cells(&cut));
    cut + &" ".repeat(pad)
}

fn size_of(char: char) -> usize {
    cells(char.encode_utf8(&mut [0; 4]))
}

/// Display cells of `cells`.
pub(super) fn width_of(cells: &[Cell]) -> usize {
    cells.iter().map(|(char, ..)| size_of(*char)).sum()
}

/// Appends `word` to `line`, starting a new line in `lines` whenever the next char would
/// pass `width`. `used` is the cells in `line`.
fn split_cells(
    lines: &mut Vec<Vec<Cell>>,
    line: &mut Vec<Cell>,
    used: &mut usize,
    word: &[Cell],
    width: usize,
) {
    for cell in word {
        let size = size_of(cell.0);
        if *used > 0 && *used + size > width {
            lines.push(std::mem::take(line));
            *used = 0;
        }
        line.push(*cell);
        *used += size;
    }
}

/// `cells` broken at spaces into lines of at most `width` cells; a longer word is split.
pub(super) fn wrap_cells(cells: &[Cell], width: usize) -> Vec<Vec<Cell>> {
    let (mut lines, mut line, mut used) = (Vec::new(), Vec::new(), 0);
    for word in cells.split(|(char, ..)| *char == ' ') {
        let size: usize = word.iter().map(|(char, ..)| size_of(*char)).sum();
        if used + usize::from(used > 0) + size <= width {
            if used > 0 {
                // ^ The space inside a link belongs to it, so its underline runs on.
                let space = match (line.last(), word.first()) {
                    (Some((_, before, style)), Some((_, after, _))) if before == after => {
                        (' ', *after, *style)
                    }
                    _ => (' ', None, Style::default()),
                };
                line.push(space);
                used += 1;
            }
            line.extend_from_slice(word);
            used += size;
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        split_cells(&mut lines, &mut line, &mut used, word, width);
    }
    lines.push(line);
    lines
}

/// What a typed field shows: `text` broken into rows of at most `width` cells at its own line
/// breaks and wherever a row fills, at most `most` rows (the cursor's row stays in view), and
/// where byte `at` is, as `(column, row)` among the rows shown, and the byte of `text` each shown
/// row starts at. A cursor at the end of a full row is on the row after it. Wrapping, not cutting: what is typed stays readable.
pub(super) fn soft_wrap(
    text: &str,
    at: usize,
    width: usize,
    most: usize,
) -> (Vec<String>, (u16, u16), Vec<usize>) {
    let width = width.max(1);
    let (mut rows, mut row, mut used, mut cursor) = (Vec::new(), String::new(), 0, (0, 0));
    for (index, char) in text.char_indices() {
        let size = size_of(char);
        if char != '\n' && used > 0 && used + size > width {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        if index == at {
            cursor = (rows.len(), used);
        }
        if char == '\n' {
            rows.push(std::mem::take(&mut row));
            used = 0;
        } else {
            row.push(char);
            used += size;
        }
    }
    if at >= text.len() {
        if used >= width {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        cursor = (rows.len(), used);
    }
    rows.push(row);
    let most = most.max(1);
    let first = (cursor.0 + 1).saturating_sub(most);
    // ^ A row starts where the one above it ends, past the line break that ended it.
    let mut next = 0;
    let starts = rows.iter().map(|row: &String| {
        let from = next;
        next += row.len();
        next += usize::from(text[next..].starts_with('\n'));
        from
    });
    let starts = starts.skip(first).take(most).collect();
    let shown: Vec<String> = rows.into_iter().skip(first).take(most).collect();
    (shown, (cursor.1 as u16, (cursor.0 - first) as u16), starts)
}

/// `text` cut into pieces of at most `width` cells, spaces kept.
pub(super) fn hard_wrap(text: &str, width: usize) -> Vec<String> {
    let cells: Vec<Cell> = text
        .chars()
        .map(|char| (char, None, Style::default()))
        .collect();
    let (mut lines, mut line, mut used) = (Vec::new(), Vec::new(), 0);
    split_cells(&mut lines, &mut line, &mut used, &cells, width);
    lines.push(line);
    lines
        .into_iter()
        .map(|line| line.into_iter().map(|(char, ..)| char).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long message wraps at the width and the cursor lands on the wrapped row it is on, in the
    /// middle of the text, at its end and at the end of a full row; a field shows `most` rows,
    /// the cursor's among them.
    #[test]
    fn a_long_line_wraps_and_the_cursor_lands_on_its_wrapped_row() {
        let text = "> abcdefghij klmno";
        let (rows, cursor, _) = soft_wrap(text, text.len(), 8, 5);
        assert_eq!(rows, ["> abcdef", "ghij klm", "no"]);
        assert_eq!(cursor, (2, 2), "the end is on the third row, after `no`");
        let (_, cursor, _) = soft_wrap(text, 10, 8, 5);
        assert_eq!(
            cursor,
            (2, 1),
            "byte 10 is `i`, the third char of the second row"
        );
        let (rows, cursor, _) = soft_wrap("> abcdef", 8, 8, 5);
        assert_eq!(
            (rows, cursor),
            (vec!["> abcdef".into(), String::new()], (0, 1))
        );
        let (rows, cursor, starts) = soft_wrap("one\ntwo\nthree\nfour", 19, 20, 2);
        assert_eq!(starts, [8, 14], "after the two rows left out");
        assert_eq!(
            rows,
            ["three", "four"],
            "the last rows, the cursor's among them"
        );
        assert_eq!(cursor, (4, 1));
        let (rows, cursor, _) = soft_wrap("中文中文中", 15, 4, 5);
        assert_eq!(
            (rows.len(), cursor),
            (3, (2, 2)),
            "a wide char takes two cells"
        );
    }

    #[test]
    fn truncation_keeps_complete_graphemes_with_linear_prefix_selection() {
        assert_eq!(truncate_to_width("👩‍💻abcd", 3), "👩‍💻…");
        assert_eq!(truncate_to_width("e\u{301}abcd", 2), "e\u{301}…");
        assert_eq!(truncate_to_width("中文abcd", 3), "中…");
        for width in 0..32 {
            let text = truncate_to_width(&"👩‍💻e\u{301}中文".repeat(100), width);
            assert!(Line::from(text.as_str()).width() <= width);
            assert!(!text.ends_with("\u{200d}…"));
        }
    }
}
