//! A mermaid block as the chat and the overview show it: drawn as Pi's TUI draws it
//! (`wsx_mermaid`), coloured by part, only when all of it parsed and it fits the width.
//! ref: docs/tasks.md "TUI"
use super::{text::cells, theme};
use ratatui::{
    prelude::Stylize,
    style::Style,
    text::{Line, Span},
};
use wsx_mermaid::{Art, Role};

pub(super) struct Drawn {
    pub rows: Vec<Line<'static>>,
    /// A sideways flowchart drawn top to bottom to fit.
    pub turned: bool,
}

/// `source` drawn in at most `width` cells. Else why not, in a few words; none when the renderer
/// has no drawing for it at all.
pub(super) fn draw(source: &str, width: usize) -> Result<Drawn, Option<String>> {
    let art = wsx_mermaid::render(source).ok_or(None)?;
    // ^ Warnings come first, as in Pi: part of the source is missing from the drawing.
    if let Some(first) = art.warnings.first() {
        let more = match art.warnings.len() - 1 {
            0 => String::new(),
            more => format!(" (+{more} more)"),
        };
        return Err(Some(format!("{first}{more}")));
    }
    let rows = lines(art);
    let needs = rows.iter().map(width_of).max().ok_or(None)?;
    if needs <= width {
        return Ok(Drawn {
            rows,
            turned: false,
        });
    }
    upright(source)
        .and_then(|source| wsx_mermaid::render(&source))
        .filter(|art| art.warnings.is_empty())
        .map(lines)
        .filter(|rows| rows.iter().all(|row| width_of(row) <= width))
        .map(|rows| Drawn { rows, turned: true })
        .ok_or_else(|| Some(format!("needs {needs} columns, {width} available")))
}

fn width_of(row: &Line) -> usize {
    row.spans.iter().map(|span| cells(&span.content)).sum()
}

fn lines(art: Art) -> Vec<Line<'static>> {
    let style = |role| match role {
        Role::Border => Style::default().fg(theme::TEXT_MUTED),
        Role::Text | Role::EdgeLabel => Style::default().fg(theme::TEXT),
        Role::Edge => Style::default().fg(theme::ACCENT),
        Role::Title => Style::default().fg(theme::ACCENT).bold(),
        Role::Blank => Style::default(),
    };
    art.rows
        .into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|span| Span::styled(span.text, style(span.role)))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// A left-to-right or right-to-left flowchart's source with `TD` in its header, as the web
/// redraws one (`wsx-web/web/diagram.js`).
fn upright(source: &str) -> Option<String> {
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let rest = line.trim_start();
        let after = rest
            .strip_prefix("flowchart")
            .or_else(|| rest.strip_prefix("graph"));
        if let Some(after) = after.filter(|after| after.starts_with(char::is_whitespace)) {
            let from = after.trim_start();
            let tail = from
                .strip_prefix("LR")
                .or_else(|| from.strip_prefix("RL"))
                .filter(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'));
            if tail.is_some() {
                let at = start + line.len() - from.len();
                return Some(format!("{}TD{}", &source[..at], &source[at + 2..]));
            }
        }
        start += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(drawn: &Drawn) -> String {
        drawn.rows.iter().map(|row| format!("{row}\n")).collect()
    }

    #[test]
    fn every_collected_block_fits_or_is_not_drawn_also_cut_off_at_any_line() {
        let golden = include_str!("../../../wsx-mermaid/tests/golden.json");
        let blocks: Vec<serde_json::Value> = serde_json::from_str(golden).unwrap();
        for block in &blocks {
            let lines: Vec<&str> = block["source"].as_str().unwrap().lines().collect();
            for end in 1..=lines.len() {
                let source = lines[..end].join("\n");
                for width in [1, 80, 120] {
                    if let Ok(drawn) = draw(&source, width) {
                        let widest = drawn.rows.iter().map(width_of).max();
                        assert!(widest <= Some(width), "{width}: {source}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_wide_sideways_flowchart_is_drawn_top_to_bottom_else_it_says_the_columns() {
        let source = "%% plan\n graph  RL; a[the first step] --> b[the second step]";
        let wide = draw(source, 80).ok().unwrap();
        assert!(!wide.turned);
        let turned = draw(source, 30).ok().unwrap();
        assert!(
            turned.turned && text(&turned).contains('▼'),
            "{}",
            text(&turned)
        );
        let why = draw(source, 10).err().flatten().unwrap();
        assert!(why.starts_with("needs ") && why.ends_with(" columns, 10 available"));
        assert_eq!(upright("flowchart TD\n a --> LR"), None);
        assert_eq!(upright("graph LRx"), None);
    }

    #[test]
    fn a_block_with_warnings_or_no_drawing_is_not_drawn() {
        assert!(matches!(
            draw("flowchart TD\n  a[one; two] --> b", 80),
            Err(Some(_))
        ));
        assert!(matches!(draw("zenuml\n  title Demo", 80), Err(None)));
    }

    #[test]
    fn parts_have_their_colours() {
        let drawn = draw("flowchart TD\n  Plan --> Land", 80).ok().unwrap();
        let colour = |text: &str| {
            let spans = drawn.rows.iter().flat_map(|row| &row.spans);
            spans
                .into_iter()
                .find(|span| span.content.contains(text))
                .and_then(|span| span.style.fg)
        };
        assert_eq!(colour("┌"), Some(theme::TEXT_MUTED));
        assert_eq!(colour("Plan"), Some(theme::TEXT));
        assert_eq!(colour("▼"), Some(theme::ACCENT));
    }
}
