//! Small widgets shared by the panes: tab rows and button rows, with where each tab or button
//! landed for mouse clicks.

use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

/// Clickable tab positions from the last draw.
#[derive(Default)]
pub struct TabHits(pub Vec<(usize, Rect)>);

impl TabHits {
    pub fn at(&self, column: u16, row: u16) -> Option<usize> {
        let pos = Position::new(column, row);
        self.0
            .iter()
            .find(|(_, rect)| rect.contains(pos))
            .map(|(index, _)| *index)
    }

    /// Where the `index`th tab or button is.
    pub fn rect(&self, index: usize) -> Option<Rect> {
        self.0
            .iter()
            .find(|(i, _)| *i == index)
            .map(|&(_, rect)| rect)
    }
}

/// A row of tab titles, scrolled so the active one is always visible. A … stands for the tabs
/// cut off on either side, and a click on it goes to the nearest of them.
pub fn tab_line(titles: &[String], active: usize, area: Rect) -> (Line<'static>, TabHits) {
    let width_of = |title: &String| title.width() + 2;
    let room = area.width as usize;
    // The tabs shown from `first`: as many as fit, leaving a column for each … needed.
    let shown = |first: usize| {
        let mut used = usize::from(first > 0);
        let mut end = first;
        while end < titles.len() {
            let more = usize::from(end + 1 < titles.len());
            if used + width_of(&titles[end]) + more > room {
                break;
            }
            used += width_of(&titles[end]);
            end += 1;
        }
        end
    };
    let mut first = 0;
    while first < active && shown(first) <= active {
        first += 1;
    }
    let end = shown(first).max(first);
    let more = Style::new().fg(Color::Gray);
    let mut spans = Vec::new();
    let mut hits = Vec::new();
    let mut x = area.x;
    if first > 0 && room > 0 {
        spans.push(Span::styled(MORE, more));
        hits.push((first - 1, Rect::new(x, area.y, 1, 1)));
        x += 1;
    }
    for (index, title) in titles.iter().enumerate().take(end).skip(first) {
        let width = width_of(title) as u16;
        let style = if index == active {
            Style::new().fg(Color::Black).bg(Color::Gray)
        } else {
            Style::new().fg(Color::Gray)
        };
        spans.push(Span::styled(format!(" {title} "), style));
        hits.push((index, Rect::new(x, area.y, width, 1)));
        x += width;
    }
    if end < titles.len() && x < area.right() {
        spans.push(Span::styled(MORE, more));
        hits.push((end, Rect::new(x, area.y, 1, 1)));
    }
    (Line::from(spans), TabHits(hits))
}

const MORE: &str = "…";

/// Buttons laid out from the top of `area`, wrapping onto as many rows as they need, and
/// where each one is.
pub fn button_rows<'a>(
    titles: impl Iterator<Item = &'a str>,
    area: Rect,
) -> (Vec<Line<'static>>, TabHits) {
    let key_style = Style::new()
        .fg(Color::Black)
        .bg(Color::Gray)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::new().fg(Color::Gray);
    let (mut rows, mut hits) = (vec![Line::default()], Vec::new());
    let mut x = 0;
    for (index, title) in titles.enumerate() {
        let width = title.width() as u16 + 2;
        if x > 0 && x + width > area.width {
            rows.push(Line::default());
            x = 0;
        }
        let row = rows.len() as u16 - 1;
        hits.push((index, Rect::new(area.x + x, area.y + row, width, 1)));
        let line = rows.last_mut().expect("a row");
        let (key, label) = title.split_once(' ').unwrap_or((title, ""));
        line.spans.push(Span::styled(format!(" {key} "), key_style));
        line.spans
            .push(Span::styled(format!(" {label} "), label_style));
        x += width + 1;
    }
    (rows, TabHits(hits))
}
