//! Popups: what they ask, what happens with the answer, and drawing them.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Block, BorderType, Chart, Clear, Dataset, GraphType, Paragraph, RenderDirection,
    Sparkline,
};
use unicode_width::UnicodeWidthStr;

use crate::footer::market::Quote;
use crate::footer::stats::Tile;
use crate::panes::editor::{Buffer, col_to_display, render_line};
use crate::panes::term::{Term, button_style};
use crate::repo::changes;
use crate::ui::commands::{Popover, split_row};
use crate::ui::theme;
use crate::ui::widgets::{TabHits, tab_line};

/// Rows the tallest popover shows before it scrolls.
const POPOVER_ROWS: usize = 18;
/// The Project popover's shell, borders included.
const SHELL_WIDTH: u16 = 92;
const SHELL_HEIGHT: u16 = 18;
/// The Markets popover's chart, borders included, and how narrow it can be.
const CHART_WIDTH: u16 = 56;
const CHART_HEIGHT: u16 = 12;
const CHART_MIN_WIDTH: u16 = 30;
/// The Stats popover's charts, borders included: square in a cell twice as tall as it's wide,
/// as many as fit up to three a row, and the room for two rows of them before they come.
const TILE_WIDTH: u16 = 20;
const TILE_HEIGHT: u16 = 8;
const TILE_COLUMNS: u16 = 3;
const TILES: usize = 6;

/// What to do when a popup is answered.
pub enum Then {
    NewFile(PathBuf),
    NewDir(PathBuf),
    Rename(PathBuf),
    /// The Terminal pane's tab with this number, by name.
    RenameTab(u64),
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
    /// In the Kalipso window with other tabs: quit this one, or all of them.
    QuitTabs,
    /// Close the Kalipso window and its tabs, to reopen them next time.
    QuitAll,
    /// Reopen Kalipso in another folder, or on the welcome with `None`.
    Switch(Option<PathBuf>),
    /// The Project popover's: a folder to make and open, a repository to clone and open, and a
    /// task to run in a new terminal tab.
    NewProject,
    Clone,
    RunTask,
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
    /// The Project popover's shell, and the folder it is in, which Ctrl+O opens as the project.
    Shell {
        term: Box<Term>,
        cwd: PathBuf,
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
/// its `tabs` if it has any, with the active one's index, or else small charts, `tiles`. Its
/// settings have a ✓ when `is_set`, given each row's index in `items` and its text. Returns
/// where it is, where each row is and where each tab is.
fn draw_popover(
    frame: &mut Frame,
    modal: &Modal,
    is_set: &dyn Fn(usize, &str) -> Option<bool>,
    tabs: Option<(&[String], usize)>,
    tiles: Option<&[Tile]>,
) -> (Rect, TabHits, TabHits) {
    let Modal::Pick {
        title,
        items,
        filter,
        shown,
        selected,
        anchor,
        then,
    } = modal
    else {
        return (Rect::default(), TabHits::default(), TabHits::default());
    };
    let keys = matches!(then, Then::Popover(kind) if kind.shows_keys());
    let screen = frame.area();
    let (rows, width) = match tiles {
        Some(tiles) => {
            let columns = (screen.width.saturating_sub(2) / TILE_WIDTH).clamp(1, TILE_COLUMNS);
            let count = tiles.len().max(TILES) as u16;
            (
                count.div_ceil(columns) * TILE_HEIGHT,
                (columns * TILE_WIDTH + 2).max(title.width() as u16 + 6),
            )
        }
        None => {
            let widest = (shown.iter().take(200))
                .map(|&index| row_width(&items[index], keys))
                .max()
                .unwrap_or(0) as u16;
            // Borders, the ✓ and a space on the right.
            let width = (widest + 5).max(title.width() as u16 + 6).clamp(24, 76);
            (shown.len().clamp(1, POPOVER_ROWS) as u16, width)
        }
    };
    let rows = rows + u16::from(tabs.is_some());
    let width = width.min(screen.width);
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
        let (line, at) = tab_line(titles, &[], active, Rect { height: 1, ..inner });
        frame.render_widget(Paragraph::new(line), inner);
        tab_hits = at;
        inner.y += 1;
        inner.height -= 1;
    }
    if inner.is_empty() {
        return (area, TabHits(hits), tab_hits);
    }
    if let Some(tiles) = tiles {
        draw_tiles(frame, tiles, inner);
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
        let (label, keycap) = match split_row(item).filter(|_| keys) {
            Some((label, keys)) => (label, Some(keys)),
            None => (item.as_str(), None),
        };
        if row == *selected {
            line.push(Span::raw(label.to_owned()));
        } else {
            line.extend(item_spans(label));
        }
        if let Some(keys) = keycap {
            let used = check.width() + label.width();
            line.extend(keycap_spans(keys, used, rect.width as usize));
        }
        frame.render_widget(Paragraph::new(Line::from(line)).style(style), rect);
        hits.push((row, rect));
    }
    (area, TabHits(hits), tab_hits)
}

/// The Stats popover's small square charts, as many a row as fit in `area`.
fn draw_tiles(frame: &mut Frame, tiles: &[Tile], area: Rect) {
    if tiles.is_empty() {
        let wait = Paragraph::new(" Measuring...").style(Style::new().fg(theme::MUTED));
        frame.render_widget(wait, area);
    }
    let columns = (area.width / TILE_WIDTH).max(1);
    for (index, tile) in tiles.iter().enumerate() {
        let (column, row) = (index as u16 % columns, index as u16 / columns);
        let x = area.x + column * TILE_WIDTH;
        let y = area.y + row * TILE_HEIGHT;
        let rect = Rect::new(x, y, TILE_WIDTH, TILE_HEIGHT).intersection(area);
        if !rect.is_empty() {
            draw_tile(frame, tile, rect);
        }
    }
}

/// A small chart: its title on the border, the value now and its detail, then the values
/// before as bars, newest on the right, or its lines of text.
fn draw_tile(frame: &mut Frame, tile: &Tile, area: Rect) {
    let muted = Style::new().fg(theme::MUTED);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(muted)
        .title(Span::styled(
            format!(" {} ", tile.title),
            Style::new().add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let gap = usize::from(inner.width).saturating_sub(tile.value.width() + tile.detail.width());
    let head = Line::from(vec![
        Span::styled(
            tile.value.clone(),
            Style::new()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(gap.max(1))),
        Span::styled(tile.detail.clone(), muted),
    ]);
    frame.render_widget(Paragraph::new(head), Rect { height: 1, ..inner });
    let body = Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    };
    if !tile.lines.is_empty() {
        let lines: Vec<Line> = tile
            .lines
            .iter()
            .map(|line| Line::raw(line.clone()))
            .collect();
        frame.render_widget(Paragraph::new(lines), body);
        return;
    }
    let newest: Vec<u64> = (tile.history.iter().rev())
        .take(usize::from(body.width))
        .copied()
        .collect();
    // Room above the highest, so a steady value doesn't look like a full one.
    let max = match tile.max {
        0 => (newest.iter().copied().max().unwrap_or(0) * 5).div_ceil(4),
        max => max,
    };
    let bars = Sparkline::default()
        .data(&newest)
        .max(max.max(1))
        .direction(RenderDirection::RightToLeft)
        .style(Style::new().fg(theme::accent()));
    frame.render_widget(bars, body);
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

/// How wide a list's row is drawn: with its keys as a keycap when `keys`, and a space after.
fn row_width(item: &str, keys: bool) -> usize {
    match split_row(item).filter(|_| keys) {
        Some((label, keys)) => label.width() + 2 + keys.width() + 3,
        None => item.width(),
    }
}

/// A row's keys, as a keycap at the right end of a row `width` wide, after `used` columns.
fn keycap_spans(keys: &str, used: usize, width: usize) -> [Span<'static>; 3] {
    let cap = format!(" {keys} ");
    let gap = width.saturating_sub(used + cap.width() + 1).max(2);
    let style = Style::new().fg(Color::White).bg(Color::DarkGray);
    [
        Span::raw(" ".repeat(gap)),
        Span::styled(cap, style),
        Span::raw(" "),
    ]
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

/// The Project popover's shell, by the button at `anchor`, with the folder it is in, `cwd`, on a
/// button on its bottom border, as `shown`. Returns where it is and where that button is.
pub fn draw_shell(
    frame: &mut Frame,
    term: &mut Term,
    shown: &str,
    anchor: Option<Rect>,
) -> (Rect, TabHits) {
    let screen = frame.area();
    let (width, height) = (
        SHELL_WIDTH.min(screen.width),
        SHELL_HEIGHT.min(screen.height),
    );
    let area = match anchor {
        Some(anchor) => beside(anchor, width, height, screen),
        None => Rect::new(
            screen.x + (screen.width - width) / 2,
            screen.y + (screen.height - height) / 3,
            width,
            height,
        ),
    };
    let block = popup_block("Shell: cd anywhere, then Ctrl+O opens it as the project · Esc closes");
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return (area, TabHits::default());
    }
    term.draw(frame, inner, true, false);
    // A folder too long for the border keeps its end, the part `cd` changed.
    let room = usize::from(area.width).saturating_sub(4 + " Open  ^O ".width());
    let mut shown = shown.to_owned();
    if shown.width() > room {
        while !shown.is_empty() && shown.width() + 1 > room {
            shown.remove(0);
        }
        shown.insert(0, '…');
    }
    let label = format!(" Open {shown} ^O ");
    let width = (label.width() as u16).min(area.width.saturating_sub(4));
    let button = Rect::new(area.x + 2, area.bottom() - 1, width, 1);
    frame.render_widget(Paragraph::new(label).style(button_style()), button);
    (area, TabHits(vec![(0, button)]))
}

/// Draws the popup, by the button at `anchor` that opened it, or else in the middle of the
/// screen, with a popover's `tabs` or `tiles`. Returns where it is and, for a list, where each row is, and
/// where each tab is.
pub fn draw_modal(
    frame: &mut Frame,
    modal: &Modal,
    anchor: Option<Rect>,
    is_set: &dyn Fn(usize, &str) -> Option<bool>,
    tabs: Option<(&[String], usize)>,
    tiles: Option<&[Tile]>,
) -> (Rect, TabHits, TabHits) {
    match modal {
        Modal::Pick {
            then: Then::Popover(_),
            ..
        } => return draw_popover(frame, modal, is_set, tabs, tiles),
        // Drawn by `draw_shell`, which changes its size.
        Modal::Shell { .. } => return (Rect::default(), TabHits::default(), TabHits::default()),
        _ => {}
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
        Modal::Shell { .. } => unreachable!("returned above"),
    };
    // F1's list draws its commands' keys as keycaps.
    let keycaps = matches!(
        modal,
        Modal::Pick {
            then: Then::Command,
            ..
        }
    );
    // Only rows that can be visible, because a file picker may hold thousands of items.
    let wanted = match modal {
        Modal::Pick { items, shown, .. } => shown
            .iter()
            .take(100)
            .map(|&index| row_width(&items[index], keycaps).min(200) as u16 + 4)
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
        Modal::Shell { .. } => {}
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
                let item = &items[index];
                let line = match split_row(item).filter(|_| keycaps) {
                    Some((label, keys)) => {
                        let mut spans = vec![Span::raw(label.to_owned())];
                        spans.extend(keycap_spans(keys, label.width(), inner.width as usize));
                        Line::from(spans)
                    }
                    None => Line::raw(item.clone()),
                };
                lines.push(line.style(style));
            }
            frame.render_widget(Paragraph::new(lines), inner);
            frame.set_cursor_position((inner.x + 8 + filter.width() as u16, inner.y));
        }
    }
    (area, TabHits(hits), TabHits::default())
}
