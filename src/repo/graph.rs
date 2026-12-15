//! The History tab's branch graph: each commit in a lane, with lines to its parents.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::repo::git::{Commit, Ref};

/// Each lane's color, so a branch keeps one as long as it runs.
const COLORS: [Color; 6] = [
    Color::Blue,
    Color::Green,
    Color::Yellow,
    Color::Magenta,
    Color::Cyan,
    Color::Red,
];

fn color(lane: usize) -> Color {
    COLORS[lane % COLORS.len()]
}

/// The graph's cells on each commit's row, two columns per lane, at most `max` columns: a wider
/// row ends in `…`. `commits` must list children before their parents, as `git log --topo-order`
/// does.
pub fn rows(commits: &[Commit], max: usize) -> Vec<Vec<Span<'static>>> {
    // The commit each lane is waiting for. Lanes never move, so a branch keeps its column.
    let mut lanes: Vec<Option<&str>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());
    for commit in commits {
        let hash = Some(commit.hash.as_str());
        let col = match lanes.iter().position(|lane| *lane == hash) {
            Some(col) => col,
            None => free_lane(&mut lanes), // A branch's newest commit.
        };
        let above = lanes.clone();
        // Other lanes waiting for this commit end here, joining it.
        let mut linked: Vec<usize> = (0..lanes.len())
            .filter(|&i| i != col && lanes[i] == hash)
            .collect();
        for &i in &linked {
            lanes[i] = None;
        }
        lanes[col] = commit.parents.first().map(String::as_str);
        for parent in commit.parents.iter().skip(1) {
            let lane = match lanes.iter().position(|lane| *lane == Some(parent)) {
                Some(lane) => lane,
                None => {
                    let lane = free_lane(&mut lanes);
                    lanes[lane] = Some(parent);
                    lane
                }
            };
            linked.push(lane);
        }
        rows.push(draw_row(commit, col, &linked, &above, &lanes, max));
        while lanes.last() == Some(&None) {
            lanes.pop();
        }
    }
    rows
}

fn free_lane(lanes: &mut Vec<Option<&str>>) -> usize {
    lanes.iter().position(Option::is_none).unwrap_or_else(|| {
        lanes.push(None);
        lanes.len() - 1
    })
}

/// One row: the commit at `col`, a line from it to each `linked` lane, and the lanes passing by.
fn draw_row(
    commit: &Commit,
    col: usize,
    linked: &[usize],
    above: &[Option<&str>],
    below: &[Option<&str>],
    max: usize,
) -> Vec<Span<'static>> {
    let up = |i: usize| above.get(i).is_some_and(Option::is_some);
    let down = |i: usize| below.get(i).is_some_and(Option::is_some);
    let lo = linked.iter().copied().fold(col, usize::min);
    let hi = linked.iter().copied().fold(col, usize::max);
    let width = (0..above.len().max(below.len()))
        .rfind(|&i| up(i) || down(i))
        .map_or(0, |i| i + 1)
        .max(col + 1);
    // The line's color on either side of the commit: the farthest lane it reaches.
    let line_color = |i: usize| color(if i < col { lo } else { hi });
    let mut cells: Vec<(char, Style)> = Vec::with_capacity(width * 2);
    for i in 0..width {
        if i == col {
            let head = (commit.refs.iter()).any(|r| matches!(r, Ref::Head(_)));
            let dot = if head { '◉' } else { '●' };
            cells.push((dot, Style::new().fg(color(i)).add_modifier(Modifier::BOLD)));
        } else {
            let (left, right) = (lo < i && i <= hi, lo <= i && i < hi);
            let glyph = match (up(i), down(i), left, right) {
                (false, false, false, false) => ' ',
                (false, false, _, _) => '─',
                (true, true, false, false) => '│',
                (true, true, true, true) => '┼',
                (true, false, true, false) => '╯',
                (true, false, false, true) => '╰',
                (false, true, true, false) => '╮',
                (false, true, false, true) => '╭',
                (true, true, true, false) => '┤',
                (true, true, false, true) => '├',
                (true, false, true, true) => '┴',
                (false, true, true, true) => '┬',
                _ => '│',
            };
            let style = match glyph {
                '─' => line_color(i),
                _ => color(i),
            };
            cells.push((glyph, Style::new().fg(style)));
        }
        let spacer = if lo <= i && i < hi { '─' } else { ' ' };
        cells.push((spacer, Style::new().fg(line_color(i))));
    }
    if cells.len() > max {
        cells.truncate(max.saturating_sub(2));
        cells.push(('…', Style::new().fg(Color::DarkGray)));
        cells.push((' ', Style::new()));
    }
    // Neighbours of one style share a span.
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (glyph, style) in cells {
        match spans.last_mut() {
            Some(span) if span.style == style || glyph == ' ' => span.content.to_mut().push(glyph),
            _ => spans.push(Span::styled(glyph.to_string(), style)),
        }
    }
    spans
}

#[cfg(test)]
#[path = "../../tests/unit/graph.rs"]
mod tests;
