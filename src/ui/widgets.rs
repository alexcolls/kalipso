//! Small widgets shared by the panes: tab rows and action rows, with where each tab or button
//! landed for mouse clicks.

use std::time::{Duration, Instant};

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

/// Tells a double click from two clicks: the same thing clicked again within half a second.
pub struct Clicks<T>(Option<(T, Instant)>);

impl<T> Default for Clicks<T> {
    fn default() -> Self {
        Clicks(None)
    }
}

impl<T: PartialEq> Clicks<T> {
    /// Notes a click on `target`. Returns whether it makes a double click, which a third click
    /// doesn't continue.
    pub fn double(&mut self, target: T) -> bool {
        let double = (self.0.as_ref())
            .is_some_and(|(last, at)| *last == target && at.elapsed() < Duration::from_millis(500));
        self.0 = (!double).then(|| (target, Instant::now()));
        double
    }
}

/// A row of tab titles, scrolled so the active one is always visible. A … stands for the tabs
/// cut off on either side, and a click on it goes to the nearest of them. A tab with a mark in
/// `marks` shows it after its title, in the mark's colors unless the tab is the active one, on
/// whose light ground only a mark with its own background keeps them.
pub fn tab_line(
    titles: &[String],
    marks: &[Span<'static>],
    active: usize,
    area: Rect,
) -> (Line<'static>, TabHits) {
    let mark = |index: usize| marks.get(index).filter(|mark| !mark.content.is_empty());
    let width_of =
        |index: usize| titles[index].width() + 2 + mark(index).map_or(0, |m| m.width() + 1);
    let room = area.width as usize;
    // The tabs shown from `first`: as many as fit, leaving a column for each … needed.
    let shown = |first: usize| {
        let mut used = usize::from(first > 0);
        let mut end = first;
        while end < titles.len() {
            let more = usize::from(end + 1 < titles.len());
            if used + width_of(end) + more > room {
                break;
            }
            used += width_of(end);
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
        let width = width_of(index) as u16;
        let style = if index == active {
            Style::new().fg(Color::Black).bg(Color::Gray)
        } else {
            Style::new().fg(Color::Gray)
        };
        spans.push(Span::styled(format!(" {title} "), style));
        if let Some(mark) = mark(index) {
            let colors = match index == active && mark.style.bg.is_none() {
                true => style,
                false => style.patch(mark.style),
            };
            spans.push(Span::styled(mark.content.clone(), colors));
            spans.push(Span::styled(" ", style));
        }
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

/// A pane's actions on one row of `area`, each its key in the accent color and then its name,
/// as many as fit. When some don't, a … ends the row and stands for them: its hit is
/// `titles.len()`, and the hits before it are the first actions, in order.
pub fn action_row(titles: &[&str], area: Rect) -> (Line<'static>, TabHits) {
    const GAP: u16 = 2;
    let key_style = Style::new()
        .fg(crate::ui::theme::accent())
        .add_modifier(Modifier::BOLD);
    let label_style = Style::new().fg(Color::Gray);
    let widths: Vec<u16> = titles.iter().map(|title| title.width() as u16).collect();
    let all = widths.iter().sum::<u16>() + GAP * (widths.len() as u16).saturating_sub(1);
    let room = if all <= area.width {
        area.width
    } else {
        area.width.saturating_sub(GAP + MORE.width() as u16)
    };
    let (mut line, mut hits, mut end) = (Line::default(), Vec::new(), 0);
    for (index, (title, width)) in titles.iter().zip(widths).enumerate() {
        let x = if index == 0 { 0 } else { end + GAP };
        if x + width > room {
            break;
        }
        if index > 0 {
            line.spans.push(Span::raw(" ".repeat(GAP as usize)));
        }
        hits.push((index, Rect::new(area.x + x, area.y, width, 1)));
        let (key, label) = title.split_once(' ').unwrap_or((title, ""));
        line.spans.push(Span::styled(key.to_owned(), key_style));
        line.spans
            .push(Span::styled(format!(" {label}"), label_style));
        end = x + width;
    }
    if hits.len() < titles.len() {
        let x = if hits.is_empty() { 0 } else { end + GAP };
        line.spans.push(Span::raw(" ".repeat((x - end) as usize)));
        line.spans.push(Span::styled(MORE, key_style));
        // The space before it takes clicks too, so it isn't a one-cell target.
        let left = x.saturating_sub(1).max(end);
        hits.push((
            titles.len(),
            Rect::new(area.x + left, area.y, x + 1 - left, 1),
        ));
    }
    (line, TabHits(hits))
}
