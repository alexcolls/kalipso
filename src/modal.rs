//! Popups: what they ask, what happens with the answer, and drawing them.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, BorderType, Chart, Clear, Dataset, GraphType, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::changes;
use crate::commands::Popover;
use crate::editor::{Buffer, col_to_display, render_line};
use crate::market::Quote;
use crate::theme;
use crate::ui::{TabHits, tab_line};

/// Rows the tallest popover shows before it scrolls.
const POPOVER_ROWS: usize = 18;
/// The Markets popover's chart, borders included, and how narrow it can be.
const CHART_WIDTH: u16 = 56;
const CHART_HEIGHT: u16 = 12;
const CHART_MIN_WIDTH: u16 = 30;

/// What to do when a popup is answered.
pub enum Then {
    NewFile(PathBuf),
    NewDir(PathBuf),
    Rename(PathBuf),
    /// To the Trash, or for good.
    Delete {
        paths: Vec<PathBuf>,
        trash: bool,
    },
    /// Dragged onto the folder `dir`.
    Move {
        paths: Vec<PathBuf>,
        dir: PathBuf,
    },
    SaveAs,
    Overwrite,
    CloseDoc(usize),
    Find,
    GoToLine,
    Quit,
    /// Quit to the welcome, to open another folder.
    Welcome,
    OpenFile,
    SearchProject,
    OpenMatch(String),
    StartServer(usize),
    Update(String),
    /// The Changes tab's `b`: the branch whose changes to show, then the one to compare with.
    CompareHead,
    CompareBase(String),
    /// The branch a pull request from the current one goes into.
    PrBase,
    Commit(changes::Plan),
    OpenPr(changes::PrDraft),
    CherryPick(String),
    /// The History tab's `c`: the picked branch, or the commit on no branch.
    Checkout,
    /// A new branch, then a tag, at this commit.
    Branch(String),
    Tag(String),
    Revert {
        hash: String,
        merge: bool,
    },
    /// How to reset the current branch to this commit. Hard asks again, with `HardReset`.
    ResetMode(String),
    HardReset(String),
    FindCommit,
    TakeFile {
        branch: String,
        path: String,
        deleted: bool,
    },
    /// F1's list: run the picked command.
    Command,
    /// A footer popover: run the picked command, or change the picked setting and stay open.
    Popover(Popover),
}

pub enum Modal {
    Input {
        title: String,
        input: Buffer,
        then: Then,
    },
    Confirm {
        title: String,
        then: Then,
    },
    /// Says what's happening, and closes with Esc.
    Wait(String),
    Pick {
        title: String,
        items: Vec<String>,
        filter: String,
        /// Indexes into `items` that match the filter, best first.
        shown: Vec<usize>,
        selected: usize,
        then: Then,
        /// For a footer popover, the button it opens above. `None` centers it.
        anchor: Option<Rect>,
    },
}

impl Modal {
    /// A text prompt with `value` selected, so typing replaces it.
    pub fn input(title: impl Into<String>, value: &str, then: Then) -> Modal {
        let mut input = Buffer::from_text(value);
        input.edit_key(
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL),
            1,
            "",
        );
        Modal::Input {
            title: title.into(),
            input,
            then,
        }
    }

    pub fn pick(title: impl Into<String>, items: Vec<String>, then: Then) -> Modal {
        let shown = (0..items.len()).collect();
        Modal::Pick {
            title: title.into(),
            items,
            filter: String::new(),
            shown,
            selected: 0,
            then,
            anchor: None,
        }
    }

    pub fn popover(
        kind: Popover,
        title: String,
        items: Vec<String>,
        anchor: Option<Rect>,
    ) -> Modal {
        let mut modal = Modal::pick(title, items, Then::Popover(kind));
        if let Modal::Pick { anchor: at, .. } = &mut modal {
            *at = anchor;
        }
        modal
    }
}

/// How well `query` matches `item`, or `None` if its letters don't appear in order. Ignores
/// case, and favours runs of letters, word starts, the file name, and short items.
pub fn fuzzy_score(item: &str, query: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }
    let item = item.to_lowercase();
    let query = query.to_lowercase();
    let mut wanted = query.chars().peekable();
    let mut score = 0;
    let mut previous = None;
    let mut previous_matched = false;
    for c in item.chars() {
        let matched = wanted.peek() == Some(&c);
        if matched {
            wanted.next();
            score += 1;
            if previous_matched {
                score += 4;
            }
            if previous.is_none_or(|p: char| !p.is_alphanumeric()) {
                score += 6;
            }
        }
        previous_matched = matched;
        previous = Some(c);
    }
    if wanted.peek().is_some() {
        return None;
    }
    let name_start = item.rfind('/').map_or(0, |slash| slash + 1);
    if item[name_start..].contains(&query) {
        score += 40;
    } else if item.contains(&query) {
        score += 20;
    }
    Some(score * 16 - item.chars().count() as i64)
}

/// Indexes of the items matching `filter`, best first. Ties keep the original order.
pub fn rank(items: &[String], filter: &str) -> Vec<usize> {
    let mut scored: Vec<(i64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| fuzzy_score(item, filter).map(|score| (score, index)))
        .collect();
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    scored.into_iter().map(|(_, index)| index).collect()
}

/// A footer popover: a list right above its button, or in the middle when F1 opened it, under
/// its `tabs` if it has any, with the active one's index. Its settings have a ✓ when `is_set`,
/// given each row's index in `items` and its text. Returns where it is, where each row is and
/// where each tab is.
fn draw_popover(
    frame: &mut Frame,
    modal: &Modal,
    is_set: &dyn Fn(usize, &str) -> Option<bool>,
    tabs: Option<(&[String], usize)>,
) -> (Rect, TabHits, TabHits) {
    let Modal::Pick {
        title,
        items,
        filter,
        shown,
        selected,
        anchor,
        ..
    } = modal
    else {
        return (Rect::default(), TabHits::default(), TabHits::default());
    };
    let screen = frame.area();
    let rows = shown.len().clamp(1, POPOVER_ROWS) as u16 + u16::from(tabs.is_some());
    let widest = (shown.iter().take(200))
        .map(|&index| items[index].width())
        .max()
        .unwrap_or(0) as u16;
    // Borders, the ✓ and a space on the right.
    let width = (widest + 5)
        .max(title.width() as u16 + 6)
        .clamp(24, 76)
        .min(screen.width);
    let area = match anchor {
        Some(anchor) => beside(*anchor, width, rows + 2, screen),
        None => {
            let height = (rows + 2).min(screen.height);
            let x = screen.x + (screen.width - width) / 2;
            Rect::new(x, screen.y + (screen.height - height) / 3, width, height)
        }
    };
    let mut block = popup_block(title);
    if !filter.is_empty() {
        let typed = Line::styled(
            format!(" filter: {filter} "),
            Style::new().add_modifier(Modifier::DIM),
        );
        block = block.title_bottom(typed);
    }
    let mut inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let mut hits = Vec::new();
    let mut tab_hits = TabHits::default();
    if let Some((titles, active)) = tabs
        && !inner.is_empty()
    {
        let (line, at) = tab_line(titles, active, Rect { height: 1, ..inner });
        frame.render_widget(Paragraph::new(line), inner);
        tab_hits = at;
        inner.y += 1;
        inner.height -= 1;
    }
    if inner.is_empty() {
        return (area, TabHits(hits), tab_hits);
    }
    if shown.is_empty() {
        let none =
            Paragraph::new("  nothing matches").style(Style::new().add_modifier(Modifier::DIM));
        frame.render_widget(none, inner);
    }
    let visible = inner.height as usize;
    let top = (*selected + 1).saturating_sub(visible);
    for (row, &index) in shown.iter().enumerate().skip(top).take(visible) {
        let item = &items[index];
        let rect = Rect {
            y: inner.y + (row - top) as u16,
            height: 1,
            ..inner
        };
        let (style, mark) = if row == *selected {
            let on = Style::new().fg(Color::Black).bg(theme::accent());
            (on, on)
        } else {
            (Style::new(), Style::new().fg(theme::accent()))
        };
        let check = if is_set(index, item) == Some(true) {
            "✓ "
        } else {
            "  "
        };
        let mut line = vec![Span::styled(check, mark)];
        if row == *selected {
            line.push(Span::raw(item.clone()));
        } else {
            line.extend(item_spans(item));
        }
        frame.render_widget(Paragraph::new(Line::from(line)).style(style), rect);
        hits.push((row, rect));
    }
    (area, TabHits(hits), tab_hits)
}

/// The Markets popover's chart: a line of `quote`'s prices over the `timeframe`, in a popup
/// beside the popover at `popover`, level with its row at `row`, on the side with the most room.
pub fn draw_chart(frame: &mut Frame, quote: &Quote, timeframe: &str, popover: Rect, row: Rect) {
    let [(start, _), .., (end, _)] = quote.chart[..] else {
        return; // Not a line.
    };
    let screen = frame.area();
    let right = screen.right().saturating_sub(popover.right());
    let left = popover.x.saturating_sub(screen.x);
    let width = right.max(left).min(CHART_WIDTH);
    let height = CHART_HEIGHT.min(screen.height);
    if width < CHART_MIN_WIDTH {
        return; // No room beside it.
    }
    let x = match right >= width {
        true => popover.right(),
        false => popover.x - width,
    };
    // No lower than the popover, which stays off the footer.
    let y = (row.y.saturating_sub(1))
        .min(popover.bottom().saturating_sub(height))
        .max(screen.y);
    let (low, high) = (quote.chart.iter())
        .fold((f64::MAX, f64::MIN), |(low, high), &(_, price)| {
            (low.min(price), high.max(price))
        });
    // A flat line in the middle, rather than none.
    let pad = if high > low {
        0.0
    } else {
        high.abs().max(1.0) / 100.0
    };
    let color = match quote.direction() {
        1 => theme::RISE,
        -1 => theme::FALL,
        _ => theme::MUTED,
    };
    let line = Dataset::default()
        .marker(Marker::Braille)
        .graph_type(GraphType::Line)
        .style(Style::new().fg(color))
        .data(&quote.chart);
    let muted = Style::new().fg(theme::MUTED);
    let title = format!("{} · {timeframe} {}", quote.name, quote.change_text());
    let chart = Chart::new(vec![line])
        .block(popup_block(&title))
        .x_axis(
            Axis::default()
                .bounds([start, end])
                .labels([format!("{} ago", ago(end - start)), "now".to_owned()])
                .style(muted),
        )
        .y_axis(
            Axis::default()
                .bounds([low - pad, high + pad])
                .labels([quote.format(low - pad), quote.format(high + pad)])
                .style(muted),
        );
    let area = Rect::new(x, y, width, height);
    frame.render_widget(Clear, area);
    frame.render_widget(chart, area);
}

/// How long `secs` seconds is, roughly: `45 min`, `4 h`, `30 d`, `10 y`.
fn ago(secs: f64) -> String {
    let secs = secs as u64;
    match secs / 3600 {
        0 => format!("{} min", secs / 60),
        hours @ 1..24 => format!("{hours} h"),
        hours if hours < 365 * 24 => format!("{} d", hours / 24),
        hours => format!("{} y", hours / (365 * 24)),
    }
}

/// Where a popup `width` by `height` opens by the button at `at`: lined up with its left edge,
/// above it when it's in the lower half of the screen, as the footer is, and below it otherwise.
pub(crate) fn beside(at: Rect, width: u16, height: u16, screen: Rect) -> Rect {
    let x = (at.x.min(screen.right().saturating_sub(width))).max(screen.x);
    if at.y > screen.y + screen.height / 2 {
        let bottom = at.y.clamp(screen.y, screen.bottom());
        let height = height.min(bottom - screen.y);
        Rect::new(x, bottom - height, width, height)
    } else {
        let top = at.bottom().clamp(screen.y, screen.bottom());
        Rect::new(x, top, width, height.min(screen.bottom() - top))
    }
}

/// A popover row's words, with those that start with ▲ or ▼ in green or red.
fn item_spans(item: &str) -> Vec<Span<'static>> {
    (item.split_inclusive(' '))
        .map(|word| match word.chars().next() {
            Some('▲') => Span::styled(word.to_owned(), Style::new().fg(theme::RISE)),
            Some('▼') => Span::styled(word.to_owned(), Style::new().fg(theme::FALL)),
            _ => Span::raw(word.to_owned()),
        })
        .collect()
}

/// The frame of every popup and popover: the accent border, a bold title and a solid
/// background, so it stands out from the panes behind it even in a see-through terminal.
pub(crate) fn popup_block(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::accent()))
        .style(Style::new().bg(Color::Black))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

/// Draws the popup, by the button at `anchor` that opened it, or else in the middle of the
/// screen, with a popover's `tabs`. Returns where it is and, for a list, where each row is, and
/// where each tab is.
pub fn draw_modal(
    frame: &mut Frame,
    modal: &Modal,
    anchor: Option<Rect>,
    is_set: &dyn Fn(usize, &str) -> Option<bool>,
    tabs: Option<(&[String], usize)>,
) -> (Rect, TabHits, TabHits) {
    if let Modal::Pick {
        then: Then::Popover(_),
        ..
    } = modal
    {
        return draw_popover(frame, modal, is_set, tabs);
    }
    let screen = frame.area();
    // Fade what's behind, so the eye goes to the popup. Popovers stay by their button and don't.
    if anchor.is_none() {
        frame
            .buffer_mut()
            .set_style(screen, Style::new().add_modifier(Modifier::DIM));
    }
    let (title, list_rows) = match modal {
        Modal::Input { title, .. } | Modal::Confirm { title, .. } | Modal::Wait(title) => {
            (title, 0)
        }
        Modal::Pick { title, shown, .. } => (title, shown.len().clamp(1, 14) as u16 + 1),
    };
    // Only rows that can be visible, because a file picker may hold thousands of items.
    let wanted = match modal {
        Modal::Pick { items, shown, .. } => shown
            .iter()
            .take(100)
            .map(|&index| items[index].width().min(200) as u16 + 4)
            .max()
            .unwrap_or(0),
        _ => 0,
    };
    let width = (title.width() as u16 + 6)
        .max(wanted)
        .clamp(44, 96)
        .min(screen.width);
    let height = (3 + list_rows).min(screen.height);
    let area = match anchor {
        Some(anchor) => beside(anchor, width, height, screen),
        None => Rect {
            x: screen.x + (screen.width - width) / 2,
            y: screen.y + (screen.height - height) / 3,
            width,
            height,
        },
    };
    // The keys it takes, on the bottom border. A question and a wait say theirs inside.
    let keys: &[(&str, &str)] = match modal {
        Modal::Input { .. } => &[("Enter", "ok"), ("Esc", "cancel")],
        Modal::Pick { .. } => &[("↑↓", "move"), ("Enter", "choose"), ("Esc", "close")],
        _ => &[],
    };
    let mut hints = vec![Span::raw(" ")];
    for (key, what) in keys {
        let style = Style::new()
            .fg(theme::accent())
            .add_modifier(Modifier::BOLD);
        hints.push(Span::styled(*key, style));
        hints.push(Span::raw(format!(" {what}  ")));
    }
    let block = popup_block(title).title_bottom(Line::from(hints).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let mut hits = Vec::new();
    if inner.is_empty() {
        return (area, TabHits(hits), TabHits::default()); // Too small to show anything inside the border.
    }
    match modal {
        Modal::Confirm { .. } => {
            frame.render_widget(Paragraph::new("y yes    n no"), inner);
        }
        Modal::Wait(_) => {
            frame.render_widget(
                Paragraph::new("Esc to keep working while it carries on."),
                inner,
            );
        }
        Modal::Input { input, .. } => {
            let line = &input.lines()[0];
            let display = col_to_display(line, input.cursor.col);
            let left = (display + 1).saturating_sub(inner.width as usize);
            let selected = input.selection().map(|(start, end)| (start.col, end.col));
            frame.render_widget(
                Paragraph::new(render_line(line, &[], selected, left, inner.width as usize)),
                inner,
            );
            frame.set_cursor_position((inner.x + (display - left) as u16, inner.y));
        }
        Modal::Pick {
            items,
            filter,
            shown,
            selected,
            ..
        } => {
            let rows = inner.height.saturating_sub(1) as usize;
            let top = (*selected + 1).saturating_sub(rows);
            let mut lines = vec![Line::from(vec![
                Span::styled("filter: ", Style::new().add_modifier(Modifier::DIM)),
                Span::raw(filter.clone()),
            ])];
            if shown.is_empty() {
                lines.push(Line::from(Span::styled(
                    "(no matches)",
                    Style::new().add_modifier(Modifier::DIM),
                )));
            }
            for (row, &index) in shown.iter().enumerate().skip(top).take(rows) {
                let style = if row == *selected {
                    Style::new().fg(Color::Black).bg(theme::accent())
                } else {
                    Style::new()
                };
                let y = inner.y + (row - top) as u16 + 1;
                hits.push((
                    row,
                    Rect {
                        y,
                        height: 1,
                        ..inner
                    },
                ));
                lines.push(Line::from(Span::styled(items[index].clone(), style)));
            }
            frame.render_widget(Paragraph::new(lines), inner);
            frame.set_cursor_position((inner.x + 8 + filter.width() as u16, inner.y));
        }
    }
    (area, TabHits(hits), TabHits::default())
}
