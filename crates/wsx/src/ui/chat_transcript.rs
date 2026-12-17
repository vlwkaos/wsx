//! The chat's laid-out lines, kept as the parts they were made in: each row's own layout
//! (`task_chat::RowLayout`, made once for a row and width and shared), then the lines that belong
//! to no row. A new frame's list is the same parts again, so a link step or a row more copies
//! pointers, not lines; only the lines in view are copied out (`slice`).
use std::{ops::Index, sync::Arc};

use ratatui::text::Line;

use super::task_chat::{Hit, RowLayout};

#[derive(Default)]
pub struct Lines {
    parts: Vec<Arc<RowLayout>>,
    /// The line each part starts at.
    starts: Vec<usize>,
    len: usize,
}

impl Lines {
    pub fn push(&mut self, part: Arc<RowLayout>) {
        self.starts.push(self.len);
        self.len += part.lines.len();
        self.parts.push(part);
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Line<'static>> {
        self.parts.iter().flat_map(|part| part.lines.iter())
    }

    #[cfg(test)]
    pub fn last(&self) -> Option<&Line<'static>> {
        self.iter().next_back()
    }

    /// The part `line` is in and its place in it.
    pub fn part_at(&self, line: usize) -> Option<(usize, usize)> {
        if line >= self.len {
            return None;
        }
        let part = self.starts.partition_point(|start| *start <= line) - 1;
        Some((part, line - self.starts[part]))
    }

    pub fn start_of(&self, part: usize) -> Option<usize> {
        self.starts.get(part).copied()
    }

    pub fn part_len(&self, part: usize) -> usize {
        self.parts.get(part).map_or(0, |part| part.lines.len())
    }

    /// How many blank lines a part starts with: a row has one above it only when another row is
    /// (`row_lines`), so the place in a part is counted from its first words.
    pub fn lead(&self, part: usize) -> usize {
        self.parts.get(part).map_or(0, |part| {
            part.lines
                .iter()
                .take_while(|line| line.spans.iter().all(|span| span.content.trim().is_empty()))
                .count()
        })
    }

    /// The links drawn on `line`: their columns and the link (`ChatScreen::link`).
    pub fn hits_at(&self, line: usize) -> Option<&[Hit]> {
        let (part, at) = self.part_at(line)?;
        self.parts[part].hits.get(&at).map(Vec::as_slice)
    }

    /// A copy of lines `from..to`, the ones a frame draws.
    pub fn slice(&self, from: usize, to: usize) -> Vec<Line<'static>> {
        self.iter()
            .skip(from)
            .take(to.saturating_sub(from))
            .cloned()
            .collect()
    }
}

impl Index<usize> for Lines {
    type Output = Line<'static>;

    fn index(&self, line: usize) -> &Self::Output {
        let (part, at) = self.part_at(line).expect("a line of the chat");
        &self.parts[part].lines[at]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(words: &[&str]) -> Arc<RowLayout> {
        Arc::new(RowLayout {
            lines: words
                .iter()
                .map(|word| Line::raw(word.to_string()))
                .collect(),
            ..RowLayout::default()
        })
    }

    /// The parts read as one list of lines: a line is found by its number, and a slice copies
    /// only what it names.
    #[test]
    fn parts_read_as_one_list_of_lines() {
        let mut lines = Lines::default();
        lines.push(part(&["a", "b"]));
        lines.push(part(&[]));
        lines.push(part(&["c"]));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines.part_at(1), Some((0, 1)));
        assert_eq!(lines.part_at(2), Some((2, 0)));
        assert_eq!(lines.part_at(3), None);
        assert_eq!(lines[2].to_string(), "c");
        let text = |lines: Vec<Line>| -> Vec<String> {
            lines.iter().map(|line| line.to_string()).collect()
        };
        assert_eq!(text(lines.slice(1, 3)), ["b", "c"]);
        assert_eq!(lines.last().unwrap().to_string(), "c");
        assert_eq!(lines.start_of(2), Some(2));
    }
}
