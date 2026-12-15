//! Markdown drawn the way GitHub shows it, for the editor's preview.

use std::sync::OnceLock;

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::easy::HighlightLines;
use syntect::util::LinesWithEndings;
use unicode_width::UnicodeWidthStr;

use crate::panes::editor::{syntax, syntax_for_token, to_style};
use crate::ui::theme;

/// A picture from the project, for the preview to draw over its alt text's lines.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub lines: std::ops::Range<usize>,
    pub src: String,
    /// The width the page asks for, in pixels.
    pub width: Option<u32>,
}

/// `text` as lines `width` columns wide, and the pictures from the project it shows. Code blocks
/// and tables keep their lines whole.
pub fn render(text: &str, width: u16) -> (Vec<Line<'static>>, Vec<Image>) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_GFM;
    let mut out = Out {
        width: width.max(10) as usize,
        ..Out::default()
    };
    for event in Parser::new_ext(text, options) {
        out.event(event);
    }
    out.flush();
    out.trim();
    (out.lines, out.images)
}

/// Whether an image comes from the project rather than the web.
fn local(src: &str) -> bool {
    !src.is_empty() && !src.contains(':') && !src.starts_with(['#', '/'])
}

/// Whether a line is only the space between blocks, with any quote bars and indent.
fn is_gap(line: &Line) -> bool {
    (line.spans.iter()).all(|span| {
        span.content
            .trim_matches(|c: char| c == '▎' || c == ' ')
            .is_empty()
    })
}

#[derive(Default)]
struct Out {
    width: usize,
    lines: Vec<Line<'static>>,
    /// The paragraph, heading or list item being written.
    spans: Vec<Span<'static>>,
    styles: Vec<Style>,
    /// Each quote's bar color.
    quotes: Vec<Color>,
    lists: Vec<List>,
    /// The marker the next line starts with, for the first line of a list item.
    marker: Option<String>,
    code: Option<(String, String)>,
    table: Option<Table>,
    images: Vec<Image>,
    /// The picture being written, and the line it starts on.
    figure: Option<(String, usize)>,
}

struct List {
    next: Option<u64>,
    /// How far this list's items indent their text.
    indent: usize,
}

#[derive(Default)]
struct Table {
    aligns: Vec<Alignment>,
    rows: Vec<Vec<Vec<Span<'static>>>>,
    cell: Vec<Span<'static>>,
    head: bool,
}

fn muted() -> Style {
    Style::new().fg(theme::MUTED)
}

impl Out {
    fn style(&self) -> Style {
        self.styles.last().copied().unwrap_or_default()
    }

    fn push_style(&mut self, change: impl Fn(Style) -> Style) {
        self.styles.push(change(self.style()));
    }

    fn text(&mut self, text: &str, style: Style) {
        let span = Span::styled(text.to_owned(), style);
        match &mut self.table {
            Some(table) => table.cell.push(span),
            None => self.spans.push(span),
        }
    }

    /// A blank line between blocks, as GitHub spaces them.
    fn gap(&mut self) {
        if self.lines.last().is_some_and(|line| !is_gap(line)) {
            let prefix = self.prefix(false);
            self.lines.push(if prefix.is_empty() {
                Line::default()
            } else {
                Line::from(prefix)
            });
        }
    }

    /// What starts each line here: the bars of the quotes it is in, and the indent of its lists.
    fn prefix(&mut self, first: bool) -> Vec<Span<'static>> {
        let mut spans: Vec<Span<'static>> = (self.quotes.iter())
            .map(|color| Span::styled("▎ ", Style::new().fg(*color)))
            .collect();
        let indent: usize = self.lists.iter().map(|list| list.indent).sum();
        let marker = if first { self.marker.take() } else { None };
        match marker {
            Some(marker) => {
                let before = indent.saturating_sub(marker.width());
                spans.push(Span::raw(" ".repeat(before)));
                spans.push(Span::styled(marker, Style::new().fg(theme::accent())));
            }
            None if indent > 0 => spans.push(Span::raw(" ".repeat(indent))),
            None => {}
        }
        spans
    }

    /// Writes the words gathered so far as lines that fit.
    fn flush(&mut self) {
        if self.spans.is_empty() && self.marker.is_none() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let mut first = true;
        let lead = self.prefix(false).iter().map(|s| s.width()).sum::<usize>();
        for row in wrap(&spans, self.width.saturating_sub(lead)) {
            let mut line = self.prefix(first);
            first = false;
            line.extend(row);
            self.lines.push(Line::from(line));
        }
    }

    /// Drops the space after the last block, which nothing follows.
    fn trim(&mut self) {
        while self.lines.last().is_some_and(is_gap) {
            self.lines.pop();
        }
    }

    /// Starts a picture from the project on lines of its own.
    fn start_figure(&mut self, src: &str) {
        self.flush();
        self.figure = Some((src.to_owned(), self.lines.len()));
    }

    fn end_figure(&mut self, width: Option<u32>) {
        if let Some((src, start)) = self.figure.take() {
            self.flush();
            let lines = start..self.lines.len();
            self.images.push(Image { lines, src, width });
        }
    }

    /// The text of some HTML. A picture from the project goes on lines of its own, and another
    /// image shows its alt text.
    fn html(&mut self, html: &str) -> String {
        static IMG: OnceLock<regex::Regex> = OnceLock::new();
        static ATTR: OnceLock<regex::Regex> = OnceLock::new();
        static TAG: OnceLock<regex::Regex> = OnceLock::new();
        let img = IMG.get_or_init(|| regex::Regex::new(r"(?i)<img\b[^>]*>").expect("regex"));
        let attr = ATTR.get_or_init(|| {
            regex::Regex::new(r#"(?i)\b(src|alt|width)\s*=\s*"([^"]*)""#).expect("regex")
        });
        let tag = TAG.get_or_init(|| regex::Regex::new(r"<[^>]*>").expect("regex"));
        let text = img.replace_all(html, |found: &regex::Captures| {
            let (mut src, mut alt, mut width) = ("", "", None);
            for pair in attr.captures_iter(&found[0]) {
                let value = pair.get(2).map_or("", |v| v.as_str());
                match pair[1].to_ascii_lowercase().as_str() {
                    "src" => src = value,
                    "alt" => alt = value,
                    _ => width = value.parse().ok(),
                }
            }
            if self.table.is_none() && local(src) {
                self.start_figure(src);
                self.text(&format!("▣ {alt}"), muted().add_modifier(Modifier::ITALIC));
                self.end_figure(width);
                String::new()
            } else {
                format!("▣ {alt}")
            }
        });
        tag.replace_all(&text, "").trim().to_owned()
    }

    fn rule(&mut self) {
        let line = Line::styled("─".repeat(self.width), muted());
        self.lines.push(line);
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some((_, code)) => code.push_str(&text),
                None => self.text(&text, self.style()),
            },
            Event::Code(text) => {
                let style = self.style().bg(Color::DarkGray);
                self.text(&format!(" {text} "), style);
            }
            Event::SoftBreak => self.text(" ", self.style()),
            Event::HardBreak => self.flush(),
            Event::Rule => {
                self.flush();
                self.gap();
                self.rule();
                self.gap();
            }
            Event::TaskListMarker(done) => {
                let mark = if done { "☑ " } else { "☐ " };
                self.marker = Some(mark.to_owned());
            }
            // A block's lines each on a line of their own.
            Event::Html(html) => {
                let text = self.html(&html);
                if !text.is_empty() {
                    self.text(&text, self.style());
                    self.flush();
                }
            }
            Event::InlineHtml(html) => {
                let text = self.html(&html);
                if !text.is_empty() {
                    self.text(&text, self.style());
                }
            }
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.gap();
                let accent = matches!(
                    level,
                    HeadingLevel::H1 | HeadingLevel::H2 | HeadingLevel::H3
                );
                self.push_style(|style| {
                    let style = style.add_modifier(Modifier::BOLD);
                    if accent {
                        style.fg(theme::accent())
                    } else {
                        style
                    }
                });
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.gap();
                let (color, label) = match kind {
                    None => (theme::MUTED, None),
                    Some(BlockQuoteKind::Note) => (Color::LightBlue, Some("ⓘ Note")),
                    Some(BlockQuoteKind::Tip) => (Color::LightGreen, Some("✓ Tip")),
                    Some(BlockQuoteKind::Important) => (Color::LightMagenta, Some("❢ Important")),
                    Some(BlockQuoteKind::Warning) => (Color::Yellow, Some("⚠ Warning")),
                    Some(BlockQuoteKind::Caution) => (Color::LightRed, Some("⚠ Caution")),
                };
                self.quotes.push(color);
                if let Some(label) = label {
                    self.text(label, Style::new().fg(color).add_modifier(Modifier::BOLD));
                    self.flush();
                }
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.gap();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(start) => {
                self.flush();
                if self.lists.is_empty() {
                    self.gap();
                }
                self.lists.push(List {
                    next: start,
                    indent: 0,
                });
            }
            Tag::Item => {
                self.flush();
                let Some(list) = self.lists.last_mut() else {
                    return;
                };
                let marker = match &mut list.next {
                    Some(n) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    None => "• ".to_owned(),
                };
                list.indent = marker.width();
                self.marker = Some(marker);
            }
            Tag::Table(aligns) => {
                self.flush();
                self.gap();
                self.table = Some(Table {
                    aligns,
                    ..Table::default()
                });
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.head = true;
                    table.rows.push(Vec::new());
                }
                self.push_style(|style| style.add_modifier(Modifier::BOLD));
            }
            Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(Vec::new());
                }
            }
            Tag::TableCell => {}
            Tag::Emphasis => self.push_style(|style| style.add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.push_style(|style| style.add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => {
                self.push_style(|style| style.add_modifier(Modifier::CROSSED_OUT))
            }
            Tag::Link { .. } => self.push_style(|style| {
                style
                    .fg(Color::LightBlue)
                    .add_modifier(Modifier::UNDERLINED)
            }),
            Tag::Image { dest_url, .. } => {
                if self.table.is_none() && local(&dest_url) {
                    self.start_figure(&dest_url);
                }
                self.text("▣ ", muted());
                self.push_style(|_| muted().add_modifier(Modifier::ITALIC));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => {
                self.flush();
                self.gap();
            }
            TagEnd::Heading(level) => {
                self.styles.pop();
                self.flush();
                if matches!(level, HeadingLevel::H1 | HeadingLevel::H2) {
                    self.rule();
                }
                self.gap();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.trim();
                self.quotes.pop();
                self.gap();
            }
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    self.code_block(&lang, &code);
                }
                self.gap();
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.gap();
                }
            }
            TagEnd::Item => self.flush(),
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.table(table);
                }
                self.gap();
            }
            TagEnd::TableHead => {
                self.styles.pop();
                if let Some(table) = &mut self.table {
                    table.head = false;
                }
            }
            TagEnd::TableCell => {
                if let Some(table) = &mut self.table {
                    let cell = std::mem::take(&mut table.cell);
                    if let Some(row) = table.rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.styles.pop();
            }
            TagEnd::Image => {
                self.styles.pop();
                self.end_figure(None);
            }
            _ => {}
        }
    }

    /// Highlighted like the editor, behind a bar, and never wrapped.
    fn code_block(&mut self, lang: &str, code: &str) {
        let set = &syntax().set;
        let mut highlight = HighlightLines::new(syntax_for_token(lang), &syntax().theme);
        for line in LinesWithEndings::from(code) {
            let mut spans = self.prefix(false);
            spans.push(Span::styled("│ ", muted()));
            match highlight.highlight_line(line, set) {
                Ok(runs) => spans.extend(runs.into_iter().map(|(style, text)| {
                    let text = text.trim_end_matches(['\n', '\r']).replace('\t', "    ");
                    Span::styled(text, to_style(style))
                })),
                Err(_) => spans.push(Span::raw(line.trim_end().to_owned())),
            }
            self.lines.push(Line::from(spans));
        }
    }

    // ponytail: columns as wide as their widest cell; a table wider than the pane is cut at its
    // edge. Wrap cells if wide tables turn up.
    fn table(&mut self, table: Table) {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        let text_width = |cell: &Vec<Span>| cell.iter().map(|s| s.width()).sum::<usize>();
        let widths: Vec<usize> = (0..columns)
            .map(|c| {
                (table.rows.iter())
                    .filter_map(|row| row.get(c).map(text_width))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for (index, row) in table.rows.iter().enumerate() {
            let mut spans = self.prefix(false);
            for (c, width) in widths.iter().enumerate() {
                if c > 0 {
                    spans.push(Span::styled("│", muted()));
                }
                let cell = row.get(c).cloned().unwrap_or_default();
                let room = width - text_width(&cell);
                let (before, after) = match table.aligns.get(c) {
                    Some(Alignment::Right) => (room, 0),
                    Some(Alignment::Center) => (room / 2, room - room / 2),
                    _ => (0, room),
                };
                spans.push(Span::raw(" ".repeat(before + 1)));
                spans.extend(cell);
                spans.push(Span::raw(" ".repeat(after + 1)));
            }
            self.lines.push(Line::from(spans));
            if index == 0 {
                let mut line = self.prefix(false);
                let cross: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
                line.push(Span::styled(cross.join("┼"), muted()));
                self.lines.push(Line::from(line));
            }
        }
    }
}

/// Words that fit in `room` columns a line, each keeping its style. A word longer than a line
/// is split.
fn wrap(spans: &[Span<'static>], room: usize) -> Vec<Vec<Span<'static>>> {
    let room = room.max(1);
    let mut lines = vec![Vec::new()];
    let mut used = 0;
    for span in spans {
        for word in span.content.split_inclusive(' ') {
            let mut word = word;
            if used + word.trim_end().width() > room && used > 0 {
                lines.push(Vec::new());
                used = 0;
            }
            if used == 0 {
                word = word.trim_start();
            }
            // Too long for any line: as much as fits, then the rest on the next.
            while word.trim_end().width() > room - used {
                let cut = word
                    .char_indices()
                    .scan(0, |w, (i, c)| {
                        *w += c.to_string().width();
                        Some((i + c.len_utf8(), *w))
                    })
                    .take_while(|(_, w)| *w <= room - used)
                    .last()
                    .map_or(
                        word.len()
                            .min(word.chars().next().map_or(0, char::len_utf8)),
                        |(i, _)| i,
                    );
                lines
                    .last_mut()
                    .expect("a line")
                    .push(Span::styled(word[..cut].to_owned(), span.style));
                lines.push(Vec::new());
                used = 0;
                word = &word[cut..];
            }
            if !word.is_empty() {
                used += word.width();
                lines
                    .last_mut()
                    .expect("a line")
                    .push(Span::styled(word.to_owned(), span.style));
            }
        }
    }
    lines
}

#[cfg(test)]
#[path = "../../tests/unit/markdown.rs"]
mod tests;
