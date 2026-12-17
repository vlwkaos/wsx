//! The one markdown renderer of chat mode. Headings,
//! bold, italic, strikethrough, inline and fenced code, lists, quotes, rules, GFM tables (laid out
//! by `chat_table`) and links, as cells that carry their style and the link they belong to, so
//! wrapping, find and link stepping work on the text as drawn. A link shows its words, not its
//! address; what it opens is `Target` (`targets`), numbered in the order the text shows it.
//! ref: docs/web-client-chat.md "Markdown", docs/tasks.md "TUI"
use super::{
    chat_table::{self, Align},
    text::{hard_wrap, wrap_cells, Cell},
    theme,
};
use crate::task_chat::{mermaid_at, Target};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use wsx_core::task::chat;

/// A part of a message: markdown, or a fenced mermaid block that the chat draws as a diagram
/// (`diagram::draw`) with one link, its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Markdown(String),
    Mermaid(String),
    /// A look's picture: the path of its file, alone on its line (`pictures::save` writes it
    /// under `captures/`).
    Picture(String),
}

/// `text` as markdown and mermaid blocks, in order. A mermaid fence inside another fence is
/// code, not a diagram.
pub fn segments(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.lines().collect();
    let (mut out, mut markdown, mut at, mut fenced) = (Vec::new(), Vec::new(), 0, false);
    while at < lines.len() {
        if !fenced {
            if let Some(path) = picture_path(lines[at]) {
                // ^ The blank lines that part it from the words around it are its own.
                while markdown
                    .last()
                    .is_some_and(|line: &&str| line.trim().is_empty())
                {
                    markdown.pop();
                }
                if !markdown.is_empty() {
                    out.push(Segment::Markdown(markdown.join("\n")));
                    markdown.clear();
                }
                out.push(Segment::Picture(path));
                at += 1;
                while lines.get(at).is_some_and(|line| line.trim().is_empty()) {
                    at += 1;
                }
                continue;
            }
            if let Some((diagram, used)) = mermaid_at(&lines[at..]) {
                if !markdown.is_empty() {
                    out.push(Segment::Markdown(markdown.join("\n")));
                    markdown.clear();
                }
                out.push(Segment::Mermaid(diagram));
                at += used;
                continue;
            }
        }
        if lines[at].trim_start().starts_with("```") {
            fenced = !fenced;
        }
        markdown.push(lines[at]);
        at += 1;
    }
    if !markdown.is_empty() {
        out.push(Segment::Markdown(markdown.join("\n")));
    }
    out
}

/// The path a line is of a kept picture (`.../captures/l<unix_ms>-<k>.<ext>`): the whole line.
fn picture_path(line: &str) -> Option<String> {
    let path = line.trim();
    let name = path.strip_prefix('/')?.rsplit_once("/captures/")?.1;
    let (stem, ext) = name.rsplit_once('.')?;
    let kept = stem.strip_prefix('l').is_some_and(|rest| {
        rest.split_once('-').is_some_and(|(ms, k)| {
            [ms, k]
                .iter()
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
    });
    (kept && ["png", "jpg", "webp", "mp4"].contains(&ext)).then(|| path.to_string())
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// `markdown` with its unindented tables parted from the text around them by blank lines. A
/// lead writes a table's header right under a list item's line, which CommonMark reads as the
/// item's own words, and GFM makes the next line a row even without a `|`; the web's rule is a
/// table there (docs/web-client-chat.md "Markdown"). Fenced code stays as written.
fn parted(markdown: &str) -> String {
    let delimiter = |line: &str| {
        let line = line.trim();
        line.contains('|') && line.contains('-') && line.chars().all(|c| "|-: ".contains(c))
    };
    let lines: Vec<&str> = markdown.lines().collect();
    // ^ `fence` is the run that opened the code block: only such a run, alone on its line, closes it.
    let (mut out, mut fence, mut table) = (Vec::new(), None::<&str>, false);
    for (at, line) in lines.iter().enumerate() {
        let starts = fence.is_none()
            && line.contains('|')
            && !line.starts_with([' ', '\t', '>'])
            && lines.get(at + 1).is_some_and(|next| delimiter(next));
        if (table && !line.contains('|')) || (!table && starts) {
            if out
                .last()
                .is_some_and(|last: &&str| !last.trim().is_empty())
            {
                out.push("");
            }
            table = starts;
        }
        let code = line.trim_start();
        let run = &code[..code.len() - code.trim_start_matches(['`', '~']).len()];
        match fence {
            None if run.starts_with("```") || run.starts_with("~~~") => fence = Some(run),
            Some(open) if run.starts_with(open) && code[run.len()..].trim().is_empty() => {
                fence = None
            }
            _ => {}
        }
        out.push(line);
    }
    out.join("\n")
}

/// What a link address opens: a session, a file of the main checkout (a sound opens in the
/// system's viewer, as a picture does), a web address. Anything else (`task/<n>/<path>`, a relative address) is no target: its words show, then the address.
fn target_of(href: &str) -> Option<Target> {
    if let Some(id) = href.strip_prefix("session/") {
        return id.parse().ok().map(Target::Session);
    }
    if let Some(path) = chat::file_href(href) {
        let sound =
            wsx_core::task::media::Kind::of(&path) == Some(wsx_core::task::media::Kind::Audio);
        return Some(if sound {
            Target::Image { task: None, path }
        } else {
            Target::File(path)
        });
    }
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| href.starts_with(scheme))
        .then(|| Target::Url(href.to_string()))
}

/// What an image's address opens: a file of the main checkout or of an open task's working copy.
fn image_of(href: &str) -> Option<Target> {
    if let Some(path) = chat::file_href(href) {
        return Some(Target::Image { task: None, path });
    }
    chat::task_file_href(href).map(|(task, path)| Target::Image {
        task: Some(task),
        path,
    })
}

/// What a run of words is: plain, a task `#N`, or one of the owner's skills, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark<'a> {
    Plain,
    Task(u64),
    Skill(&'a str),
}

/// `words` cut at its marks. A task is `#N` (1 to 6 digits) after the start or a character that
/// is not a letter, digit or `&`, and before one that is not a letter or digit. A skill is
/// `/<name>` (or the same with `owner:`, as a workflow step writes it) for a name in `skills`,
/// at the start or after a space, never a part of a path.
/// ^ The web's rule for a skill: wsx-web `web/task-words.js` `skillCuts`.
pub(crate) fn mentions<'a>(words: &'a str, skills: &[String]) -> Vec<(&'a str, Mark<'a>)> {
    let (mut out, mut plain) = (Vec::new(), 0);
    for (at, char) in words.char_indices() {
        if at < plain {
            continue;
        }
        let before = words[..at].chars().next_back();
        let found = match char {
            '#' => task_at(&words[at..], before),
            '/' | 'o' if before.is_none_or(char::is_whitespace) => skill_at(&words[at..], skills),
            _ => None,
        };
        let Some((length, mark)) = found else {
            continue;
        };
        if plain < at {
            out.push((&words[plain..at], Mark::Plain));
        }
        out.push((&words[at..at + length], mark));
        plain = at + length;
    }
    if plain < words.len() {
        out.push((&words[plain..], Mark::Plain));
    }
    out
}

/// The task mention that starts `words`, and its bytes.
fn task_at(words: &str, before: Option<char>) -> Option<(usize, Mark<'_>)> {
    let digits = words[1..].bytes().take_while(u8::is_ascii_digit).count();
    let end = 1 + digits;
    let fits = (1..=6).contains(&digits)
        && before.is_none_or(|c| !c.is_alphanumeric() && c != '&')
        && words[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
    let id = words[1..end].parse::<u64>().ok().filter(|id| *id > 0)?;
    fits.then_some((end, Mark::Task(id)))
}

/// The skill word that starts `words`, and its bytes.
fn skill_at<'a>(words: &'a str, skills: &[String]) -> Option<(usize, Mark<'a>)> {
    let rest = match words.strip_prefix('/') {
        Some(rest) => rest.strip_prefix("owner:").unwrap_or(rest),
        None => words.strip_prefix("owner:")?,
    };
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut length = 0;
    for (at, c) in rest.char_indices() {
        // ^ A `.` or `:` belongs to the name only before more of it: a sentence ends with one.
        let joins = matches!(c, '.' | ':') && length > 0 && rest[at + 1..].starts_with(part);
        if !part(c) && !joins {
            break;
        }
        length = at + 1;
    }
    let name = &rest[..length];
    let known = !rest[length..].starts_with('/') && skills.iter().any(|skill| skill == name);
    known.then_some((words.len() - rest.len() + length, Mark::Skill(name)))
}

/// The links of `markdown` in the order the text shows them, what `render` numbers.
pub fn targets(markdown: &str) -> Vec<Target> {
    let (mut out, mut plain, mut image) = (Vec::new(), String::new(), false);
    // ^ Plain words are read whole: the parser may cut one run of text into several events.
    let flush = |plain: &mut String, out: &mut Vec<Target>| {
        out.extend(
            mentions(plain, &[])
                .into_iter()
                .filter_map(|(_, mark)| match mark {
                    Mark::Task(id) => Some(Target::Task(id)),
                    _ => None,
                }),
        );
        plain.clear();
    };
    let mut links = 0;
    let mut code = false;
    for event in Parser::new_ext(&parted(markdown), options()) {
        match event {
            Event::Text(text) if !code && links == 0 && !image => plain.push_str(&text),
            Event::Start(Tag::Link { dest_url, .. }) => {
                flush(&mut plain, &mut out);
                links += 1;
                out.extend(target_of(&dest_url));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                flush(&mut plain, &mut out);
                let target = image_of(&dest_url);
                image = target.is_some();
                out.extend(target);
            }
            Event::End(TagEnd::Link) => links -= 1,
            Event::End(TagEnd::Image) => image = false,
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut plain, &mut out);
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Code(_) => flush(&mut plain, &mut out),
            Event::SoftBreak | Event::HardBreak => plain.push('\n'),
            Event::Start(_) | Event::End(_) | Event::Rule => flush(&mut plain, &mut out),
            _ => {}
        }
    }
    flush(&mut plain, &mut out);
    out
}

/// `markdown` as lines of at most `width` cells; its links are numbered from `first`. Also how
/// many links it holds (`targets`). A word of one of `skills` reads `/<name>` in the accent.
pub fn render(
    markdown: &str,
    width: usize,
    first: usize,
    skills: &[String],
) -> (Vec<Vec<Cell>>, usize) {
    let mut walker = Walker {
        width: width.max(1),
        first,
        skills,
        ..Walker::default()
    };
    for event in Parser::new_ext(&parted(markdown), options()) {
        walker.event(event);
    }
    walker.flush();
    (walker.lines, walker.links)
}

/// `markdown` as one line of plain words: what a row of a list shows of a reply (`[the page](url)`
/// reads `the page`, `**bold**` reads `bold`), its lines joined by a space.
pub fn plain(markdown: &str) -> String {
    // ^ A row's reply is clipped (`chats::LAST_REPLY_CHARS`): a link cut in its address would
    // show as written, so only its words are kept.
    let mut markdown = std::borrow::Cow::from(markdown);
    if let Some((before, address)) = markdown.rsplit_once("](") {
        if let Some((words, link)) = before.rsplit_once('[').filter(|_| !address.contains(')')) {
            markdown = format!("{words}{link}…").into();
        }
    }
    let (lines, _) = render(&markdown, usize::MAX / 4, 0, &[]);
    let words: Vec<String> = lines
        .iter()
        .map(|line| line.iter().map(|(char, ..)| *char).collect::<String>())
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
        .collect();
    words.join(" ")
}

/// A container the walker is in: a quote's bar, or a list item with its marker.
enum Frame {
    Quote,
    List(Option<u64>),
    Item { marker: String, used: bool },
}

struct Table {
    aligns: Vec<Align>,
    rows: Vec<Vec<Vec<Cell>>>,
    row: Vec<Vec<Cell>>,
    head: bool,
}

#[derive(Default)]
struct Walker<'a> {
    width: usize,
    /// The owner's skills, by name.
    skills: &'a [String],
    /// The number the first link of the text has, and how many links the walker has numbered.
    first: usize,
    links: usize,
    lines: Vec<Vec<Cell>>,
    stack: Vec<Frame>,
    /// The words of the block being read, `\n` a break inside it.
    inline: Vec<Cell>,
    /// Plain words not yet cut into mentions.
    plain: String,
    bold: usize,
    italic: usize,
    strike: usize,
    heading: bool,
    /// The link being read, its address when it opens nothing (shown after its words), and
    /// whether an image's alt words are skipped.
    link: Option<usize>,
    unopened: Option<String>,
    skip: bool,
    code: Option<(String, String)>,
    table: Option<Table>,
}

fn cell(char: char, style: Style) -> Cell {
    (char, None, style)
}

fn subtle() -> Style {
    Style::default().fg(theme::TEXT_SUBTLE)
}

impl Walker<'_> {
    fn event(&mut self, event: Event) {
        match event {
            Event::Text(text) => self.text(&text),
            Event::Code(text) => {
                self.cut();
                let style = self.style().fg(theme::WARNING);
                self.put(&text, style);
            }
            Event::SoftBreak | Event::HardBreak => {
                self.cut();
                self.inline.push(cell('\n', Style::default()));
            }
            Event::Html(html) | Event::InlineHtml(html) => self.text(&html),
            Event::Rule => {
                self.flush();
                self.gap();
                let room = self.room();
                self.emit_lines(vec![vec![cell('─', subtle()); room]]);
            }
            Event::TaskListMarker(done) => {
                let mark = if done { "☑ " } else { "☐ " };
                self.put(mark, Style::default().fg(theme::TEXT_MUTED));
            }
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        self.cut();
        match tag {
            Tag::Paragraph => {
                self.flush();
                self.gap();
            }
            Tag::Heading { .. } => {
                self.flush();
                self.gap();
                self.heading = true;
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.gap();
                self.stack.push(Frame::Quote);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.gap();
                let lang = match kind {
                    CodeBlockKind::Fenced(lang) => {
                        lang.split_whitespace().next().unwrap_or("").into()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                if !self.in_list() {
                    self.gap();
                }
                self.stack.push(Frame::List(first));
            }
            Tag::Item => {
                self.flush();
                let marker = match self.stack.iter_mut().rev().find_map(|frame| match frame {
                    Frame::List(next) => Some(next),
                    _ => None,
                }) {
                    Some(Some(next)) => {
                        *next += 1;
                        format!("{}. ", *next - 1)
                    }
                    _ => "• ".into(),
                };
                self.stack.push(Frame::Item {
                    marker,
                    used: false,
                });
            }
            Tag::Table(aligns) => {
                self.flush();
                self.gap();
                self.table = Some(Table {
                    aligns: aligns
                        .iter()
                        .map(|align| match align {
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::Right,
                            _ => Align::Left,
                        })
                        .collect(),
                    rows: Vec::new(),
                    row: Vec::new(),
                    head: false,
                });
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.head = true;
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link {
                dest_url,
                link_type,
                ..
            } => {
                let target = target_of(&dest_url);
                self.link = target.map(|_| {
                    self.links += 1;
                    self.first + self.links - 1
                });
                // ^ An address that opens nothing stays readable after its words (not an
                // autolink, whose words are the address).
                self.unopened = (self.link.is_none()
                    && !matches!(link_type, LinkType::Autolink | LinkType::Email))
                .then(|| dest_url.to_string());
            }
            Tag::Image { dest_url, .. } => {
                // ^ The TUI shows no picture: an image of a file is a link whose words are its
                // address; any other keeps its alt words.
                if let Some(Target::Image { path, .. }) = image_of(&dest_url) {
                    self.links += 1;
                    self.link = Some(self.first + self.links - 1);
                    let style = self.style();
                    self.put(&path, style);
                    self.skip = true;
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        self.cut();
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = false;
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) => {
                self.flush();
                self.stack.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.stack.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((lang, text)) = self.code.take() {
                    self.code_block(&lang, &text);
                }
            }
            TagEnd::TableCell => {
                let mut cells = std::mem::take(&mut self.inline);
                // ^ A cell is one paragraph: a break in it is a space.
                for cell in &mut cells {
                    if cell.0 == '\n' {
                        cell.0 = ' ';
                    }
                }
                if let Some(table) = &mut self.table {
                    table.row.push(cells);
                }
            }
            TagEnd::TableRow | TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.head = false;
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.table_block(table);
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some(address) = self.unopened.take() {
                    self.put(&format!(" ({address})"), subtle());
                }
                self.link = None;
            }
            TagEnd::Image => {
                self.skip = false;
                self.link = None;
            }
            _ => {}
        }
    }

    /// The style of the words now: the link's, the emphasis' and the heading's.
    fn style(&self) -> Style {
        let mut style = Style::default();
        if self.heading {
            style = style.add_modifier(Modifier::BOLD).fg(theme::ACCENT);
        }
        if self.bold > 0 || self.table.as_ref().is_some_and(|table| table.head) {
            style = style.add_modifier(Modifier::BOLD);
        }
        if self.italic > 0 {
            style = style.add_modifier(Modifier::ITALIC);
        }
        if self.strike > 0 {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        if self.stack.iter().any(|frame| matches!(frame, Frame::Quote)) {
            style = style.fg(theme::TEXT_MUTED).add_modifier(Modifier::ITALIC);
        }
        if self.link.is_some() {
            style = style.fg(theme::ACCENT).add_modifier(Modifier::UNDERLINED);
        }
        style
    }

    fn text(&mut self, text: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(text);
        } else if !self.skip {
            self.plain.push_str(text);
        }
    }

    /// Put the plain words read so far into the block: a `#N` in them is a task link, a skill
    /// word reads `/<name>` in the accent.
    fn cut(&mut self) {
        if self.plain.is_empty() {
            return;
        }
        let plain = std::mem::take(&mut self.plain);
        if self.link.is_some() {
            let style = self.style();
            self.put(&plain, style);
            return;
        }
        for (words, mark) in mentions(&plain, self.skills) {
            match mark {
                Mark::Plain => self.put(words, self.style()),
                Mark::Task(_) => {
                    self.links += 1;
                    self.link = Some(self.first + self.links - 1);
                    self.put(words, self.style());
                    self.link = None;
                }
                Mark::Skill(name) => self.put(&format!("/{name}"), self.style().fg(theme::ACCENT)),
            }
        }
    }

    /// `text` as cells of `style`, in the link being read.
    fn put(&mut self, text: &str, style: Style) {
        let link = self.link;
        self.inline
            .extend(text.chars().map(|char| (char, link, style)));
    }

    /// The width a line has after the prefix of the containers.
    fn room(&self) -> usize {
        let (first, _) = self.prefixes();
        self.width.saturating_sub(first.len()).max(1)
    }

    fn in_list(&self) -> bool {
        self.stack
            .iter()
            .any(|frame| matches!(frame, Frame::Item { .. }))
    }

    /// The bars and markers before the first line of a block, and before the ones after it.
    fn prefixes(&self) -> (Vec<Cell>, Vec<Cell>) {
        let (mut first, mut rest) = (Vec::new(), Vec::new());
        for frame in &self.stack {
            match frame {
                Frame::Quote => {
                    for out in [&mut first, &mut rest] {
                        out.extend("│ ".chars().map(|char| cell(char, subtle())));
                    }
                }
                Frame::Item { marker, used } => {
                    let blank = " ".repeat(marker.chars().count());
                    let shown = if *used { &blank } else { marker };
                    first.extend(shown.chars().map(|char| cell(char, subtle())));
                    rest.extend(blank.chars().map(|char| cell(char, Style::default())));
                }
                Frame::List(_) => {}
            }
        }
        (first, rest)
    }

    /// A blank line before a block that follows another one, outside a list.
    fn gap(&mut self) {
        // ^ A line of bars and spaces is blank.
        let blank = self
            .lines
            .last()
            .is_none_or(|line| line.iter().all(|(char, ..)| matches!(char, ' ' | '│')));
        if blank || self.in_list() {
            return;
        }
        let (_, rest) = self.prefixes();
        self.lines.push(rest);
    }

    /// The block read so far, as lines.
    fn flush(&mut self) {
        self.cut();
        if self.inline.is_empty() {
            return;
        }
        let cells = std::mem::take(&mut self.inline);
        let room = self.room();
        let mut lines = Vec::new();
        for part in cells.split(|(char, ..)| *char == '\n') {
            lines.extend(wrap_cells(part, room));
        }
        self.emit_lines(lines);
    }

    /// `lines` after the prefix of the containers: the first line with the item's marker.
    fn emit_lines(&mut self, lines: Vec<Vec<Cell>>) {
        let (first, rest) = self.prefixes();
        for (at, line) in lines.into_iter().enumerate() {
            let mut out = if at == 0 { first.clone() } else { rest.clone() };
            out.extend(line);
            self.lines.push(out);
        }
        for frame in &mut self.stack {
            if let Frame::Item { used, .. } = frame {
                *used = true;
            }
        }
    }

    fn code_block(&mut self, lang: &str, text: &str) {
        let room = self.room();
        let style = Style::default().fg(theme::DONE);
        let mut lines = Vec::new();
        if !lang.is_empty() {
            lines.push(lang.chars().map(|char| cell(char, subtle())).collect());
        }
        for line in text.strip_suffix('\n').unwrap_or(text).split('\n') {
            lines.extend(
                hard_wrap(line, room)
                    .into_iter()
                    .map(|piece| piece.chars().map(|char| cell(char, style)).collect()),
            );
        }
        self.emit_lines(lines);
    }

    fn table_block(&mut self, mut table: Table) {
        let columns = table.aligns.len().max(1);
        for row in &mut table.rows {
            row.resize(columns, Vec::new());
        }
        if table.rows.is_empty() {
            return;
        }
        let room = self.room();
        let lines = chat_table::lines(&table.rows, &table.aligns, room);
        self.emit_lines(lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Vec<Cell>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|(char, ..)| *char).collect())
            .collect()
    }

    /// The runs of one style in a line: their words and the link each belongs to.
    fn runs(line: &[Cell]) -> Vec<(String, Option<usize>, Style)> {
        let mut out: Vec<(String, Option<usize>, Style)> = Vec::new();
        for (char, link, style) in line {
            match out.last_mut() {
                Some((words, last, was)) if last == link && was == style => words.push(*char),
                _ => out.push((char.to_string(), *link, *style)),
            }
        }
        out
    }

    /// A link to a sound opens in the system's viewer, as a picture does; any other file shows in the chat.
    #[test]
    fn a_link_to_a_sound_opens_in_the_viewer() {
        assert_eq!(
            targets("[take](files/a/take.wav) and [log](files/a.log)"),
            [
                Target::Image {
                    task: None,
                    path: "a/take.wav".into()
                },
                Target::File("a.log".into()),
            ]
        );
    }

    /// A link shows its words, not its address; the address stays as what Enter and a click open.
    #[test]
    fn a_link_shows_its_words_and_keeps_its_target() {
        let md = "see [the page](https://example.com/a) and [notes](files/docs/n.md) and #12 and [s](session/4)";
        let (lines, count) = render(md, 80, 0, &[]);
        assert_eq!(
            text(&lines),
            ["see the page and notes and #12 and s"],
            "no address is drawn"
        );
        assert_eq!(count, 4);
        assert_eq!(
            targets(md),
            [
                Target::Url("https://example.com/a".into()),
                Target::File("docs/n.md".into()),
                Target::Task(12),
                Target::Session(4),
            ]
        );
        let links: Vec<_> = runs(&lines[0])
            .into_iter()
            .filter_map(|(words, link, style)| link.map(|link| (words, link, style)))
            .collect();
        let words: Vec<_> = links.iter().map(|(words, ..)| words.as_str()).collect();
        assert_eq!(words, ["the page", "notes", "#12", "s"]);
        let numbers: Vec<_> = links.iter().map(|(_, link, _)| *link).collect();
        assert_eq!(numbers, [0, 1, 2, 3]);
        assert!(links[0].2.add_modifier.contains(Modifier::UNDERLINED));
        // ^ A message with a quote above it numbers its links from 1.
        let (lines, _) = render("[a](session/1)", 80, 1, &[]);
        assert_eq!(lines[0][0].1, Some(1));
    }

    /// An address that opens nothing stays readable after its words.
    /// A row of a list shows a reply as plain words: no link syntax, no marks.
    /// A skill word is in the accent and reads `/<name>`; an unknown word, a path and code stay as
    /// written (the web's `skills.test.mjs`).
    #[test]
    fn a_skill_word_is_colored_and_a_path_or_code_is_not() {
        let skills = ["vet".to_string(), "commit".to_string()];
        let colored = |markdown: &str| {
            let (lines, _) = render(markdown, 200, 0, &skills);
            let runs: Vec<String> = runs(&lines[0])
                .into_iter()
                .filter(|(_, _, style)| style.fg == Some(theme::ACCENT))
                .map(|(words, ..)| words.trim().to_string())
                .collect();
            (text(&lines).join(""), runs)
        };
        assert_eq!(
            colored("/vet it, then /owner:commit. Run owner:vet"),
            (
                "/vet it, then /commit. Run /vet".to_string(),
                vec!["/vet".into(), "/commit".into(), "/vet".into()]
            )
        );
        for plain in [
            "/tmp and /owner:gone",
            "docs/vet/notes.md /vet/x /vet.md /vet.md/x a/vet",
        ] {
            assert_eq!(colored(plain), (plain.to_string(), vec![]));
        }
        assert_eq!(colored("`/owner:vet`"), ("/owner:vet".to_string(), vec![]));
        // ^ A link's words are in the accent as a link: a skill word there stays as written.
        assert_eq!(colored("[/owner:vet](session/1)").0, "/owner:vet");
    }

    #[test]
    fn plain_words_of_a_reply_for_a_list_row() {
        assert_eq!(
            plain("Done. See [the page](files/docs/a.md) and **the** `notes`.\n\n- next"),
            "Done. See the page and the notes. • next"
        );
        assert_eq!(plain(""), "");
        // ^ Clipped inside a link's address: the words, not the syntax.
        assert_eq!(plain("see [the notes](https://exa…"), "see the notes…");
    }

    #[test]
    fn an_address_that_opens_nothing_follows_its_words() {
        let (lines, count) = render("[the file](task/3/src/a.rs)", 80, 0, &[]);
        assert_eq!(text(&lines), ["the file (task/3/src/a.rs)"]);
        assert_eq!(count, 0);
        assert!(targets("[the file](task/3/src/a.rs)").is_empty());
    }

    #[test]
    fn emphasis_code_and_headings_are_styled_and_unmarked() {
        let (lines, _) = render(
            "## What changed\n\n**bold** and *italic* and `code` and ~~gone~~",
            80,
            0,
            &[],
        );
        assert_eq!(
            text(&lines),
            ["What changed", "", "bold and italic and code and gone"]
        );
        assert!(lines[0][0].2.add_modifier.contains(Modifier::BOLD));
        let styles = runs(&lines[2]);
        assert!(styles[0].2.add_modifier.contains(Modifier::BOLD));
        assert!(styles[2].2.add_modifier.contains(Modifier::ITALIC));
        assert_eq!(styles[4].2.fg, Some(theme::WARNING));
        assert!(styles[6].2.add_modifier.contains(Modifier::CROSSED_OUT));
    }

    #[test]
    fn lists_quotes_rules_and_fenced_code() {
        let md = "- one\n- two with a long tail of words that wraps\n  - nested\n\n1. first\n2. second\n\n> quoted\n\n---\n\n```rust\nlet a = 1;\n```";
        let (lines, _) = render(md, 24, 0, &[]);
        assert_eq!(
            text(&lines),
            [
                "• one",
                "• two with a long tail",
                "  of words that wraps",
                "  • nested",
                "",
                "1. first",
                "2. second",
                "",
                "│ quoted",
                "",
                "────────────────────────",
                "",
                "rust",
                "let a = 1;",
            ]
        );
    }

    /// A table a lead writes right under a list item's line, not indented to it, is a table
    /// after that item, a line without `|` ends it and the next item keeps its number; the
    /// same lines in a fenced block stay as written.
    #[test]
    fn a_table_right_under_a_list_item_is_a_table() {
        let md = "1. today\n| Key | Value |\n|---|---|\n| one | 1 |\nThat is all.\n\n2. next\n\n~~~\n```\n| b |\n|---|\nc\n~~~py\n| d |\n|---|\n~~~";
        let (lines, _) = render(md, 40, 0, &[]);
        assert_eq!(
            text(&lines),
            [
                "1. today",
                "",
                "Key │ Value",
                "────┼──────",
                "one │ 1",
                "",
                "That is all.",
                "",
                "2. next",
                "",
                "```",
                "| b |",
                "|---|",
                "c",
                "~~~py",
                "| d |",
                "|---|",
            ]
        );
        // ^ A lead's real reply: every table is drawn as one, and the items keep their numbers.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/fixtures/list-tables.md"
        );
        let reply = std::fs::read_to_string(path).unwrap();
        let drawn = text(&render(&reply, 120, 0, &[]).0);
        let raw = |line: &String| line.contains("|--") || line.contains("| wsx today |");
        assert!(!drawn.iter().any(raw), "{drawn:#?}");
        for item in ["1. What wsx does today", "4. Missing vs habit"] {
            assert!(drawn.iter().any(|line| line == item), "{drawn:#?}");
        }
    }

    /// A table is laid out as columns, its header bold; its cells keep their links.
    #[test]
    fn a_table_is_aligned_columns_with_links_in_its_cells() {
        let md = "| Key | Default |\n|:--|--:|\n| [limit](https://x.dev) | 10 |\n| minFree | 5 |";
        let (lines, count) = render(md, 40, 0, &[]);
        assert_eq!(
            text(&lines),
            [
                "Key     │ Default",
                "────────┼────────",
                "limit   │      10",
                "minFree │       5"
            ]
            .map(|line| line.to_string())
        );
        assert_eq!(count, 1);
        assert!(lines[0][0].2.add_modifier.contains(Modifier::BOLD));
        assert!(lines[2][0].1.is_some(), "the cell's link");
        // ^ Too narrow for columns even shrunk: one record a row.
        let (records, _) = render(md, 9, 0, &[]);
        assert_eq!(text(&records)[..3], ["limit", "Default:", "10"]);
    }

    /// The links `targets` finds are the ones `render` numbers, in the same order.
    #[test]
    fn targets_follow_the_order_render_numbers_them() {
        let md = "#3 first\n\n- [a](https://a.dev) then #4\n- ![img](files/x.png)\n\n| h |\n|--|\n| [b](session/9) |\n\n`#5` is code, so is\n\n```\n#6\n```";
        let (_, count) = render(md, 60, 0, &[]);
        let found = targets(md);
        assert_eq!(count, found.len());
        assert_eq!(
            found,
            [
                Target::Task(3),
                Target::Url("https://a.dev".into()),
                Target::Task(4),
                Target::Image {
                    task: None,
                    path: "x.png".into(),
                },
                Target::Session(9),
            ]
        );
    }

    /// A look's picture is the path of its kept file alone on its line, after its paragraph: it
    /// is a segment of its own, the blank lines around it its own too; the same path in a code
    /// fence or in a sentence is words.
    #[test]
    fn a_kept_pictures_path_alone_on_its_line_is_a_segment() {
        let md = "one\n/s/t/7/captures/l170-0.png\n\ntwo\n```\n/s/t/7/captures/l170-1.png\n```\nsee /s/t/7/captures/l170-2.png now";
        let found = segments(md);
        assert_eq!(found[0], Segment::Markdown("one".into()));
        assert_eq!(
            found[1],
            Segment::Picture("/s/t/7/captures/l170-0.png".into())
        );
        assert!(matches!(&found[2], Segment::Markdown(rest) if rest.starts_with("two\n```")));
        assert_eq!(found.len(), 3, "the fenced and the inline path stay words");
        assert_eq!(picture_path("/etc/passwd"), None);
        assert_eq!(picture_path("/s/captures/lx-0.png"), None);
    }

    #[test]
    fn mermaid_blocks_are_segments_unless_inside_another_fence() {
        let md = "before\n```mermaid\ngraph TD\nA-->B\n```\nafter\n````\n```mermaid\nnot a diagram\n```\n````";
        let found = segments(md);
        assert_eq!(found[0], Segment::Markdown("before".into()));
        assert_eq!(found[1], Segment::Mermaid("graph TD\nA-->B".into()));
        assert!(matches!(&found[2], Segment::Markdown(rest) if rest.starts_with("after")));
        assert_eq!(found.len(), 3);
    }
}
