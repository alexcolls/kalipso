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
}

/// A row of tab titles, scrolled so the active one is always visible.
pub fn tab_line(titles: &[String], active: usize, area: Rect) -> (Line<'static>, TabHits) {
    let width_of = |title: &String| title.width() + 2;
    let mut first = 0;
    while first < active
        && titles[first..=active].iter().map(width_of).sum::<usize>() > area.width as usize
    {
        first += 1;
    }
    let mut spans = Vec::new();
    let mut hits = Vec::new();
    let mut x = area.x;
    for (index, title) in titles.iter().enumerate().skip(first) {
        let width = width_of(title) as u16;
        if x + width > area.right() {
            break;
        }
        let style = if index == active {
            Style::new().fg(Color::Black).bg(Color::Gray)
        } else {
            Style::new().fg(Color::Gray)
        };
        spans.push(Span::styled(format!(" {title} "), style));
        hits.push((index, Rect::new(x, area.y, width, 1)));
        x += width;
    }
    (Line::from(spans), TabHits(hits))
}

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
