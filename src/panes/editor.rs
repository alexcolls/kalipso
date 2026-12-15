use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::SyncSender;
use std::time::SystemTime;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use syntect::highlighting::{
    FontStyle, HighlightIterator, HighlightState, Highlighter, Theme, ThemeSet,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::Event;
use crate::panes::{markdown, media};
use crate::project::lsp::Diagnostic;
use crate::repo::git::{Mark, line_marks};
use crate::ui::theme;
use crate::ui::widgets::{Clicks, TabHits, tab_line};

const TAB_WIDTH: usize = 4;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Parser state is cached this many lines apart.
const CHECKPOINT_EVERY: usize = 256;
/// Longer lines (minified bundles) render plain: syntect gets very slow on them.
const MAX_HIGHLIGHT_LINE: usize = 4096;
/// How far above the screen highlighting starts over when the parsed part is further up.
/// Parsing every line to the end of a 10 MB file took 26 s (release build), on the UI thread.
const SYNC_LINES: usize = 500;
/// The most lines of a suggestion drawn under its first.
const GHOST_ROWS: usize = 7;
/// Selected text swaps its colors, which reads well in any color scheme.
pub const SELECTED: Modifier = Modifier::REVERSED;

pub const PROPOSAL_HINTS: &str =
    "Proposed by Claude, editable.  Ctrl+S accept  Alt+W reject  Ctrl+Z/Y undo  Ctrl+F find";

pub const GHOST_HINTS: &str = "Claude suggests.  Tab accept  Esc dismiss";

pub const PREVIEW_HINTS: &str = "Preview.  Alt+V code  ↑↓ PgUp/PgDn scroll  Ctrl+K ask Claude";
pub const PDF_HINTS: &str = "PDF.  ←→ PgUp/PgDn Space page  Home/End first/last";
pub const VIDEO_HINTS: &str = "Video.  Space play/pause  ←→ 5 s  Home/End start/end";

/// The editor's top-right switcher, as GitHub labels it.
const SWITCH: [&str; 2] = [" Preview ", " Code "];

/// A position in a buffer. `col` is a byte offset, always on a char boundary.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditKind {
    Typing,
    Backspace,
    Other,
}

struct Edit {
    start: Pos,
    removed: String,
    inserted: String,
    before: Pos,
    after: Pos,
    kind: EditKind,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Outcome {
    Ignored,
    Moved,
    Edited,
    Copied(String),
}

/// Editable text with a cursor, selection and undo. Used by the editor and all text inputs.
// ponytail: Vec<String> is fine to about 1M lines; move to ropey if very large files matter.
pub struct Buffer {
    lines: Vec<String>,
    pub cursor: Pos,
    pub anchor: Option<Pos>,
    /// Display column that vertical moves try to keep.
    goal: Option<usize>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Undo depth that matches the file on disk. `None` when that state is unreachable.
    saved: Option<usize>,
    /// Stops the next edit merging into the previous undo step.
    sealed: bool,
    changed_from: Option<usize>,
    revision: u64,
}

fn end_of(start: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(i) => Pos {
            line: start.line + text.matches('\n').count(),
            col: text.len() - i - 1,
        },
        None => Pos {
            line: start.line,
            col: start.col + text.len(),
        },
    }
}

fn prev_boundary(line: &str, col: usize) -> usize {
    line[..col]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

fn next_boundary(line: &str, col: usize) -> usize {
    line[col..]
        .graphemes(true)
        .next()
        .map_or(col, |g| col + g.len())
}

fn grapheme_width(grapheme: &str, display: usize) -> usize {
    match grapheme {
        "\t" => TAB_WIDTH - display % TAB_WIDTH,
        g if g.chars().next().is_some_and(char::is_control) => 1,
        g => g.width(),
    }
}

/// Display column of byte offset `col`, with tabs expanded.
pub fn col_to_display(line: &str, col: usize) -> usize {
    line[..col]
        .graphemes(true)
        .fold(0, |display, g| display + grapheme_width(g, display))
}

/// Byte offset of the grapheme at display column `target`.
pub fn display_to_col(line: &str, target: usize) -> usize {
    let mut display = 0;
    for (i, g) in line.grapheme_indices(true) {
        let width = grapheme_width(g, display);
        if display + width > target {
            return i;
        }
        display += width;
    }
    line.len()
}

#[derive(PartialEq)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn class_of(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

impl Buffer {
    pub fn from_text(text: &str) -> Buffer {
        Buffer {
            lines: text.split('\n').map(str::to_owned).collect(),
            cursor: Pos::default(),
            anchor: None,
            goal: None,
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            sealed: true,
            changed_from: None,
            revision: 0,
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
        self.sealed = true;
    }

    /// Goes up with every change to the text.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Lowest line changed since the last call.
    fn take_changed(&mut self) -> Option<usize> {
        self.changed_from.take()
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor?;
        match anchor.cmp(&self.cursor) {
            std::cmp::Ordering::Less => Some((anchor, self.cursor)),
            std::cmp::Ordering::Greater => Some((self.cursor, anchor)),
            std::cmp::Ordering::Equal => None,
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|(start, end)| self.slice(start, end))
    }

    fn slice(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_owned();
        }
        let mut out = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[end.line][..end.col]);
        out
    }

    /// Replaces a range without touching undo history. Returns the end of the new text.
    fn splice(&mut self, start: Pos, end: Pos, text: &str) -> Pos {
        let head = self.lines[start.line][..start.col].to_owned();
        let tail = self.lines[end.line][end.col..].to_owned();
        let mut new: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let last = new.len() - 1;
        let col = new[last].len() + if last == 0 { head.len() } else { 0 };
        new[0].insert_str(0, &head);
        new[last].push_str(&tail);
        self.lines.splice(start.line..=end.line, new);
        self.changed_from = Some(self.changed_from.map_or(start.line, |c| c.min(start.line)));
        self.revision += 1;
        Pos {
            line: start.line + last,
            col,
        }
    }

    fn apply(&mut self, start: Pos, end: Pos, text: &str, kind: EditKind) {
        let removed = self.slice(start, end);
        let before = self.cursor;
        let after = self.splice(start, end, text);
        self.cursor = after;
        self.anchor = None;
        self.goal = None;
        if self.saved > Some(self.undo.len()) {
            self.saved = None; // Editing after undoing past the save point orphans it.
        }
        self.redo.clear();
        if !self.sealed
            && let Some(last) = self.undo.last_mut()
            && last.kind == kind
        {
            match kind {
                EditKind::Typing if last.after == start => {
                    last.inserted.push_str(text);
                    last.after = after;
                    return;
                }
                EditKind::Backspace if end == last.start => {
                    last.start = start;
                    last.removed.insert_str(0, &removed);
                    last.after = after;
                    return;
                }
                _ => {}
            }
        }
        self.sealed = false;
        self.undo.push(Edit {
            start,
            removed,
            inserted: text.to_owned(),
            before,
            after,
            kind,
        });
    }

    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        self.splice(
            edit.start,
            end_of(edit.start, &edit.inserted),
            &edit.removed,
        );
        self.cursor = edit.before;
        self.anchor = None;
        self.goal = None;
        self.sealed = true;
        self.redo.push(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        self.splice(
            edit.start,
            end_of(edit.start, &edit.removed),
            &edit.inserted,
        );
        self.cursor = edit.after;
        self.anchor = None;
        self.goal = None;
        self.sealed = true;
        self.undo.push(edit);
        true
    }

    /// Replaces the selection, or inserts at the cursor.
    pub fn insert(&mut self, text: &str) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        self.sealed = true;
        self.apply(start, end, text, EditKind::Other);
        self.sealed = true;
    }

    fn insert_typed(&mut self, c: char) {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        if start != end || c.is_whitespace() {
            self.sealed = true; // Selections and word gaps start a new undo step.
        }
        let mut utf8 = [0; 4];
        self.apply(start, end, c.encode_utf8(&mut utf8), EditKind::Typing);
    }

    /// Replaces the whole text as one undo step, keeping the cursor where it still fits.
    pub fn replace_all(&mut self, text: &str) {
        let cursor = self.cursor;
        let last = self.lines.len() - 1;
        let end = Pos {
            line: last,
            col: self.lines[last].len(),
        };
        self.sealed = true;
        self.apply(Pos::default(), end, text, EditKind::Other);
        self.sealed = true;
        self.cursor = self.clamp(cursor);
    }

    /// Replaces `start..end` as one undo step and selects the new text, so it shows.
    pub fn replace_range(&mut self, start: Pos, end: Pos, text: &str) {
        let (start, end) = (self.clamp(start), self.clamp(end));
        self.sealed = true;
        self.apply(start, end, text, EditKind::Other);
        self.sealed = true;
        self.anchor = Some(start);
    }

    fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = pos.col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        Pos { line, col }
    }

    pub fn set_cursor(&mut self, pos: Pos, extend: bool) {
        match (extend, self.anchor) {
            (true, None) => self.anchor = Some(self.cursor),
            (false, _) => self.anchor = None,
            _ => {}
        }
        self.cursor = self.clamp(pos);
        self.goal = None;
        self.sealed = true;
    }

    /// Selects the word, spaces or symbols at `pos`, as a double click does: the run of one
    /// class around the character there, or before it at the end of the line.
    pub fn select_word(&mut self, pos: Pos) {
        let pos = self.clamp(pos);
        let line = &self.lines[pos.line];
        let (before, after) = line.split_at(pos.col);
        let Some(class) = (after.chars().next())
            .or_else(|| before.chars().next_back())
            .map(class_of)
        else {
            return self.set_cursor(pos, false);
        };
        let start = (before.char_indices().rev())
            .take_while(|&(_, c)| class_of(c) == class)
            .last()
            .map_or(pos.col, |(i, _)| i);
        let end = (after.char_indices())
            .find(|&(_, c)| class_of(c) != class)
            .map_or(line.len(), |(i, _)| pos.col + i);
        self.set_cursor(Pos { col: start, ..pos }, false);
        self.set_cursor(Pos { col: end, ..pos }, true);
    }

    fn left(&self, pos: Pos) -> Pos {
        if pos.col > 0 {
            Pos {
                line: pos.line,
                col: prev_boundary(&self.lines[pos.line], pos.col),
            }
        } else if pos.line > 0 {
            Pos {
                line: pos.line - 1,
                col: self.lines[pos.line - 1].len(),
            }
        } else {
            pos
        }
    }

    fn right(&self, pos: Pos) -> Pos {
        let line = &self.lines[pos.line];
        if pos.col < line.len() {
            Pos {
                line: pos.line,
                col: next_boundary(line, pos.col),
            }
        } else if pos.line + 1 < self.lines.len() {
            Pos {
                line: pos.line + 1,
                col: 0,
            }
        } else {
            pos
        }
    }

    fn word_left(&self, pos: Pos) -> Pos {
        if pos.col == 0 {
            return self.left(pos);
        }
        let mut chars = self.lines[pos.line][..pos.col]
            .char_indices()
            .rev()
            .peekable();
        let mut col = pos.col;
        while let Some((i, _)) = chars.next_if(|(_, c)| c.is_whitespace()) {
            col = i;
        }
        if let Some(&(_, first)) = chars.peek() {
            let class = class_of(first);
            while let Some((i, _)) = chars.next_if(|(_, c)| class_of(*c) == class) {
                col = i;
            }
        }
        Pos {
            line: pos.line,
            col,
        }
    }

    fn word_right(&self, pos: Pos) -> Pos {
        let line = &self.lines[pos.line];
        if pos.col == line.len() {
            return self.right(pos);
        }
        let mut chars = line[pos.col..].char_indices().peekable();
        let mut col = line.len() - pos.col;
        if let Some(&(_, first)) = chars.peek() {
            let class = class_of(first);
            while chars.next_if(|(_, c)| class_of(*c) == class).is_some() {}
        }
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        if let Some(&(i, _)) = chars.peek() {
            col = i;
        }
        Pos {
            line: pos.line,
            col: pos.col + col,
        }
    }

    fn vertical(&mut self, delta: isize, extend: bool) {
        let display = col_to_display(&self.lines[self.cursor.line], self.cursor.col);
        let goal = self.goal.unwrap_or(display);
        let last = self.lines.len() as isize - 1;
        let target = self.cursor.line as isize + delta;
        let pos = if target < 0 {
            Pos::default()
        } else if target > last {
            Pos {
                line: last as usize,
                col: self.lines[last as usize].len(),
            }
        } else {
            let line = target as usize;
            Pos {
                line,
                col: display_to_col(&self.lines[line], goal),
            }
        };
        self.set_cursor(pos, extend);
        self.goal = Some(goal);
    }

    fn indent_unit(&self) -> &'static str {
        if self
            .lines
            .iter()
            .take(200)
            .any(|line| line.starts_with('\t'))
        {
            "\t"
        } else {
            "    "
        }
    }

    /// Selected whole lines, as a first..=last range.
    fn selected_lines(&self) -> (usize, usize) {
        match self.selection() {
            Some((start, end)) if end.col == 0 && end.line > start.line => {
                (start.line, end.line - 1)
            }
            Some((start, end)) => (start.line, end.line),
            None => (self.cursor.line, self.cursor.line),
        }
    }

    fn map_lines(&mut self, change: impl Fn(&str, &str) -> String) {
        let (first, last) = self.selected_lines();
        let unit = self.indent_unit();
        let old = &self.lines[first..=last];
        let new: Vec<String> = old.iter().map(|line| change(line, unit)).collect();
        if new == old {
            return;
        }
        let keep_selection = self.anchor.is_some();
        let end = Pos {
            line: last,
            col: self.lines[last].len(),
        };
        self.sealed = true;
        self.apply(
            Pos {
                line: first,
                col: 0,
            },
            end,
            &new.join("\n"),
            EditKind::Other,
        );
        self.sealed = true;
        if keep_selection {
            self.anchor = Some(Pos {
                line: first,
                col: 0,
            });
        }
    }

    fn delete_range_or(&mut self, kind: EditKind, range: impl Fn(&Buffer) -> (Pos, Pos)) {
        if let Some((start, end)) = self.selection() {
            self.sealed = true;
            self.apply(start, end, "", EditKind::Other);
        } else {
            let (start, end) = range(self);
            if start != end {
                self.apply(start, end, "", kind);
            }
        }
    }

    /// Text keys shared by the editor and text inputs.
    pub fn edit_key(&mut self, key: KeyEvent, page: usize, clipboard: &str) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Outcome::Ignored;
        }
        let cursor = self.cursor;
        let page = page.max(1) as isize;
        match key.code {
            KeyCode::Left if !shift && !ctrl && self.selection().is_some() => {
                let (start, _) = self.selection().unwrap();
                self.set_cursor(start, false);
            }
            KeyCode::Right if !shift && !ctrl && self.selection().is_some() => {
                let (_, end) = self.selection().unwrap();
                self.set_cursor(end, false);
            }
            KeyCode::Left if ctrl => self.set_cursor(self.word_left(cursor), shift),
            KeyCode::Right if ctrl => self.set_cursor(self.word_right(cursor), shift),
            KeyCode::Left => self.set_cursor(self.left(cursor), shift),
            KeyCode::Right => self.set_cursor(self.right(cursor), shift),
            KeyCode::Up => self.vertical(-1, shift),
            KeyCode::Down => self.vertical(1, shift),
            KeyCode::PageUp => self.vertical(-page, shift),
            KeyCode::PageDown => self.vertical(page, shift),
            KeyCode::Home if ctrl => self.set_cursor(Pos::default(), shift),
            KeyCode::End if ctrl => {
                let line = self.lines.len() - 1;
                self.set_cursor(
                    Pos {
                        line,
                        col: self.lines[line].len(),
                    },
                    shift,
                );
            }
            KeyCode::Home => {
                let text = &self.lines[cursor.line];
                let indent = text.len() - text.trim_start().len();
                let col = if cursor.col == indent { 0 } else { indent };
                self.set_cursor(
                    Pos {
                        line: cursor.line,
                        col,
                    },
                    shift,
                );
            }
            KeyCode::End => self.set_cursor(
                Pos {
                    line: cursor.line,
                    col: self.lines[cursor.line].len(),
                },
                shift,
            ),
            // Many terminals send Ctrl+Backspace as Ctrl+H.
            KeyCode::Backspace if ctrl => {
                self.delete_range_or(EditKind::Other, |b| (b.word_left(b.cursor), b.cursor));
                return Outcome::Edited;
            }
            KeyCode::Char('h') if ctrl => {
                self.delete_range_or(EditKind::Other, |b| (b.word_left(b.cursor), b.cursor));
                return Outcome::Edited;
            }
            KeyCode::Backspace => {
                self.delete_range_or(EditKind::Backspace, |b| (b.left(b.cursor), b.cursor));
                return Outcome::Edited;
            }
            KeyCode::Delete if ctrl => {
                self.delete_range_or(EditKind::Other, |b| (b.cursor, b.word_right(b.cursor)));
                return Outcome::Edited;
            }
            KeyCode::Delete => {
                self.delete_range_or(EditKind::Other, |b| (b.cursor, b.right(b.cursor)));
                return Outcome::Edited;
            }
            KeyCode::Enter => {
                let text = &self.lines[cursor.line];
                let indent = &text[..text.len() - text.trim_start().len()];
                let indent = &indent[..indent.len().min(cursor.col)];
                self.insert(&format!("\n{indent}"));
                return Outcome::Edited;
            }
            KeyCode::Tab if self.selection().is_some() => {
                self.map_lines(|line, unit| {
                    if line.is_empty() {
                        String::new()
                    } else {
                        format!("{unit}{line}")
                    }
                });
                return Outcome::Edited;
            }
            KeyCode::Tab => {
                let unit = self.indent_unit();
                if unit == "\t" {
                    self.insert("\t");
                } else {
                    let display = col_to_display(&self.lines[cursor.line], cursor.col);
                    self.insert(&" ".repeat(TAB_WIDTH - display % TAB_WIDTH));
                }
                return Outcome::Edited;
            }
            KeyCode::BackTab => {
                self.map_lines(|line, unit| {
                    line.strip_prefix(unit)
                        .or_else(|| line.strip_prefix('\t'))
                        .unwrap_or_else(|| line.trim_start_matches(' '))
                        .to_owned()
                });
                return Outcome::Edited;
            }
            KeyCode::Char('z') if ctrl && shift => {
                self.redo();
                return Outcome::Edited;
            }
            KeyCode::Char('z') if ctrl => {
                self.undo();
                return Outcome::Edited;
            }
            KeyCode::Char('y') if ctrl => {
                self.redo();
                return Outcome::Edited;
            }
            KeyCode::Char('a') if ctrl => {
                let line = self.lines.len() - 1;
                self.anchor = Some(Pos::default());
                self.cursor = Pos {
                    line,
                    col: self.lines[line].len(),
                };
            }
            KeyCode::Char('c') if ctrl => return Outcome::Copied(self.selected_or_line()),
            KeyCode::Char('x') if ctrl => {
                let text = self.selected_or_line();
                if self.selection().is_some() {
                    self.insert("");
                } else {
                    self.delete_line();
                }
                return Outcome::Copied(text);
            }
            KeyCode::Char('v') if ctrl => {
                if !clipboard.is_empty() {
                    self.insert(clipboard);
                }
                return Outcome::Edited;
            }
            KeyCode::Char(c) if !ctrl => {
                self.insert_typed(c);
                return Outcome::Edited;
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Moved
    }

    fn selected_or_line(&self) -> String {
        self.selected_text()
            .unwrap_or_else(|| format!("{}\n", self.lines[self.cursor.line]))
    }

    fn delete_line(&mut self) {
        let line = self.cursor.line;
        let (start, end) = if line + 1 < self.lines.len() {
            (
                Pos { line, col: 0 },
                Pos {
                    line: line + 1,
                    col: 0,
                },
            )
        } else if line > 0 {
            (
                Pos {
                    line: line - 1,
                    col: self.lines[line - 1].len(),
                },
                Pos {
                    line,
                    col: self.lines[line].len(),
                },
            )
        } else {
            (
                Pos::default(),
                Pos {
                    line: 0,
                    col: self.lines[0].len(),
                },
            )
        };
        self.sealed = true;
        self.apply(start, end, "", EditKind::Other);
        self.sealed = true;
    }

    /// Finds `query` after (or before) the cursor, wrapping once, and selects it.
    /// All-lowercase queries match case-insensitively.
    pub fn find(&mut self, query: &str, forward: bool) -> bool {
        let Some(re) = literal_regex(query) else {
            return false;
        };
        let from = self.selection().map_or(
            self.cursor,
            |(start, end)| if forward { end } else { start },
        );
        let total = self.lines.len();
        let found = if forward {
            (0..=total).find_map(|i| {
                let line = (from.line + i) % total;
                let min = if i == 0 { from.col } else { 0 };
                re.find_iter(&self.lines[line])
                    .find(|m| m.start() >= min)
                    .map(|m| (line, m.range()))
            })
        } else {
            (0..=total).find_map(|i| {
                let line = (from.line + total - i % total) % total;
                let max = if i == 0 { from.col } else { usize::MAX };
                re.find_iter(&self.lines[line])
                    .filter(|m| m.end() <= max)
                    .last()
                    .map(|m| (line, m.range()))
            })
        };
        let Some((line, range)) = found else {
            return false;
        };
        self.set_cursor(
            Pos {
                line,
                col: range.start,
            },
            false,
        );
        self.set_cursor(
            Pos {
                line,
                col: range.end,
            },
            true,
        );
        true
    }
}

/// Matches `query` as plain text. All-lowercase queries ignore case.
pub fn literal_regex(query: &str) -> Option<regex::Regex> {
    let insensitive = !query.chars().any(char::is_uppercase);
    regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(insensitive)
        .build()
        .ok()
}

/// Reads a file as text, refusing anything that couldn't be saved back unchanged.
pub fn load_text(path: &Path) -> Result<(String, bool), String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    // A pipe blocks forever and a device like /dev/zero never ends, yet both report size 0.
    // A project can contain either, or a symlink to one.
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    let size = meta.len();
    if size > MAX_FILE_BYTES {
        return Err(format!("too large to edit ({} MB)", size / (1024 * 1024)));
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("binary file".to_owned());
    }
    let text = String::from_utf8(bytes).map_err(|_| "not valid UTF-8".to_owned())?;
    // Only all-CRLF files use CRLF mode. In mixed files the stray \r stays as line content,
    // so saving still reproduces the original bytes.
    let newlines = text.matches('\n').count();
    if newlines > 0 && text.matches("\r\n").count() == newlines {
        return Ok((text.replace("\r\n", "\n"), true));
    }
    Ok((text, false))
}

/// Creates the temp file for a save. It holds what the real file holds, so it must never be
/// readable by anyone the real file isn't, not even for the moment before it's renamed.
fn open_temp(tmp: &Path, existing: Option<&fs::Metadata>) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if let Some(meta) = existing {
        options.mode(meta.permissions().mode() & 0o7777);
    }
    options.open(tmp)
}

/// Writes through a temp file and rename, so a crash can't leave a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("not a file path"))?;
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::other("no parent directory"))?;
    let tmp = dir.join(format!(
        ".{}.kalipso-{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    let existing = fs::metadata(&target).ok();
    let result = (|| {
        let mut file = open_temp(&tmp, existing.as_ref())?;
        file.write_all(bytes)?;
        // The umask may have narrowed what open_temp asked for.
        if let Some(meta) = &existing {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// What the file looked like when we last read or wrote it.
type Stamp = (SystemTime, u64);

fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conflict {
    Changed,
    Deleted,
}

pub struct Syntax {
    pub set: SyntaxSet,
    pub theme: Theme,
}

/// Loaded once. `main` starts this on a background thread so opening a file stays snappy.
pub fn syntax() -> &'static Syntax {
    static SYNTAX: OnceLock<Syntax> = OnceLock::new();
    SYNTAX.get_or_init(|| {
        let mut themes = ThemeSet::load_defaults();
        Syntax {
            // bat's grammars: about 180 languages and file formats, against syntect's 50.
            set: two_face::syntax::extra_newlines(),
            theme: themes
                .themes
                .remove("base16-ocean.dark")
                .expect("bundled theme"),
        }
    })
}

/// The theme's base16 colors as the terminal's own, so code follows its color scheme.
fn ansi(color: syntect::highlighting::Color) -> Color {
    match (color.r, color.g, color.b) {
        (0xc0, 0xc5, 0xce) => Color::Reset,
        (0x65, 0x73, 0x7e) | (0x4f, 0x5b, 0x66) => Color::DarkGray,
        (0xbf, 0x61, 0x6a) => Color::Red,
        (0xd0, 0x87, 0x70) | (0xab, 0x79, 0x67) => Color::LightRed,
        (0xeb, 0xcb, 0x8b) => Color::Yellow,
        (0xa3, 0xbe, 0x8c) => Color::Green,
        (0x96, 0xb5, 0xb4) => Color::Cyan,
        (0x8f, 0xa1, 0xb3) => Color::Blue,
        (0xb4, 0x8e, 0xad) => Color::Magenta,
        (0xef, 0xf1, 0xf5) => Color::White,
        (r, g, b) => Color::Rgb(r, g, b),
    }
}

/// The syntax for a language name or file extension, or plain text.
pub fn syntax_for_token(token: &str) -> &'static SyntaxReference {
    let set = &syntax().set;
    // Names Markdown code fences use that no grammar lists.
    let token = match token {
        "jsonc" | "json5" => "json",
        "shell" | "console" | "shellsession" => "bash",
        other => other,
    };
    set.find_syntax_by_token(token)
        .unwrap_or_else(|| set.find_syntax_plain_text())
}

fn syntax_for(path: Option<&Path>, first_line: &str) -> &'static SyntaxReference {
    let set = &syntax().set;
    // The whole name first, for files such as Dockerfile, Makefile, Cargo.lock and .gitignore.
    let found = |part: Option<&std::ffi::OsStr>| {
        let found = syntax_for_token(part?.to_str()?);
        (found.name != "Plain Text").then_some(found)
    };
    match path.and_then(|p| found(p.file_name()).or_else(|| found(p.extension()))) {
        Some(found) => found,
        None => set
            .find_syntax_by_first_line(first_line)
            .unwrap_or_else(|| set.find_syntax_plain_text()),
    }
}

pub fn to_style(style: syntect::highlighting::Style) -> Style {
    let mut out = Style::new().fg(ansi(style.foreground));
    if style.font_style.contains(FontStyle::BOLD) {
        out = out.add_modifier(Modifier::BOLD);
    }
    if style.font_style.contains(FontStyle::ITALIC) {
        out = out.add_modifier(Modifier::ITALIC);
    }
    if style.font_style.contains(FontStyle::UNDERLINE) {
        out = out.add_modifier(Modifier::UNDERLINED);
    }
    out
}

/// Colours for one line, as (end byte, style) runs.
type Runs = Vec<(usize, Style)>;

/// Incremental highlighting. Visible lines are parsed from the nearest cached parser
/// state, and an edit only invalidates from the edited line down.
struct Highlight {
    syntax: &'static SyntaxReference,
    checkpoints: Vec<(ParseState, HighlightState)>,
    cache: BTreeMap<usize, Runs>,
}

impl Highlight {
    fn new(syntax: &'static SyntaxReference) -> Highlight {
        Highlight {
            syntax,
            checkpoints: Vec::new(),
            cache: BTreeMap::new(),
        }
    }

    fn invalidate(&mut self, line: usize) {
        self.cache.split_off(&line);
        self.checkpoints.truncate(line / CHECKPOINT_EVERY + 1);
    }

    /// Makes sure `first..last` is in the cache.
    fn prepare(&mut self, lines: &[String], first: usize, last: usize) {
        let last = last.min(lines.len());
        let Some(missing) = (first..last).find(|line| !self.cache.contains_key(line)) else {
            return;
        };
        let Syntax { set, theme } = syntax();
        let highlighter = Highlighter::new(theme);
        if self.checkpoints.is_empty() {
            let state = HighlightState::new(&highlighter, ScopeStack::new());
            self.checkpoints.push((ParseState::new(self.syntax), state));
        }
        let mut start =
            (missing / CHECKPOINT_EVERY).min(self.checkpoints.len() - 1) * CHECKPOINT_EVERY;
        let (mut parse, mut high) = self.checkpoints[start / CHECKPOINT_EVERY].clone();
        // ponytail: like vim's syntax sync, a long jump starts fresh a little above the screen,
        // so a comment or string opened further up can be coloured wrong there. Parse on a
        // worker thread if that ever bothers anyone.
        let far = missing > start + SYNC_LINES;
        if far {
            start = missing - SYNC_LINES;
            parse = ParseState::new(self.syntax);
            high = HighlightState::new(&highlighter, ScopeStack::new());
        }
        for (index, line) in lines.iter().enumerate().take(last).skip(start) {
            if !far
                && index % CHECKPOINT_EVERY == 0
                && index / CHECKPOINT_EVERY == self.checkpoints.len()
            {
                self.checkpoints.push((parse.clone(), high.clone()));
            }
            let long = line.len() > MAX_HIGHLIGHT_LINE;
            let text = if long {
                "\n".to_owned()
            } else {
                format!("{line}\n")
            };
            let mut runs = Vec::new();
            if let Ok(ops) = parse.parse_line(&text, set) {
                let mut end = 0;
                for (style, piece) in HighlightIterator::new(&mut high, &ops, &text, &highlighter) {
                    end += piece.len();
                    runs.push((end.min(line.len()), to_style(style)));
                }
            }
            self.cache
                .insert(index, if long { Vec::new() } else { runs });
        }
    }
}

/// One line as styled spans, clipped to the viewport. Tabs and control characters are
/// drawn as spaces and dots, because they would otherwise corrupt the screen.
pub fn render_line(
    line: &str,
    runs: &[(usize, Style)],
    selected: Option<(usize, usize)>,
    x: usize,
    width: usize,
) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut push = |text: &str, style: Style| match spans.last_mut() {
        Some(last) if last.style == style => last.content.to_mut().push_str(text),
        _ => spans.push(Span::styled(text.to_owned(), style)),
    };
    let mut display = 0;
    let mut run = 0;
    for (i, g) in line.grapheme_indices(true) {
        let w = grapheme_width(g, display);
        if display >= x + width {
            break;
        }
        while run < runs.len() && runs[run].0 <= i {
            run += 1;
        }
        let mut style = runs.get(run).map_or(Style::new(), |r| r.1);
        if selected.is_some_and(|(start, end)| i >= start && i < end) {
            style = style.add_modifier(SELECTED);
        }
        let visible_from = display.max(x);
        let visible_to = (display + w).min(x + width);
        if visible_to > visible_from {
            let is_control = g.chars().next().is_some_and(char::is_control);
            if g == "\t" || visible_to - visible_from < w {
                push(&" ".repeat(visible_to - visible_from), style);
            } else if is_control {
                push("·", style.fg(Color::DarkGray));
            } else {
                push(g, style);
            }
        }
        display += w;
    }
    // Show that a selection continues past the end of this line.
    if let Some((_, end)) = selected
        && end > line.len()
        && display >= x
        && display < x + width
    {
        push(" ", Style::new().add_modifier(SELECTED));
    }
    Line::from(spans)
}

pub struct Doc {
    pub path: Option<PathBuf>,
    pub buf: Buffer,
    crlf: bool,
    top: usize,
    left: usize,
    follow_cursor: bool,
    disk: Option<Stamp>,
    pub conflict: Option<Conflict>,
    highlight: Highlight,
    /// This file's lines at git HEAD, if it has any, and the HEAD they came from.
    base: Option<Vec<String>>,
    base_head: Option<String>,
    marks: Vec<Mark>,
    marks_stale: bool,
    /// Set when this read-only tab shows text such as a diff: its title.
    view: Option<String>,
    /// How many times this has been saved, so language servers can be told.
    pub saves: u32,
    /// Set when this tab shows a change Claude proposes, for Ctrl+S to accept.
    pub proposal: Option<Proposal>,
    /// Set for a file that can be shown as something other than its text.
    kind: Option<Kind>,
    /// Whether a Markdown or SVG file shows its preview or its text.
    pub look: Look,
    preview: Option<Preview>,
    /// What shows a PDF or a video.
    viewer: Option<media::Viewer>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Markdown,
    Svg,
    /// A picture with no text: it is never saved. So are a PDF and a video.
    Image,
    Pdf,
    Video,
}

impl Kind {
    fn textless(self) -> bool {
        matches!(self, Kind::Image | Kind::Pdf | Kind::Video)
    }
}

fn kind_of(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "md" | "markdown" | "mdown" | "mkd" => Some(Kind::Markdown),
        "svg" => Some(Kind::Svg),
        "pdf" => Some(Kind::Pdf),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "ogv" | "mpg" | "mpeg" | "wmv" | "flv" => {
            Some(Kind::Video)
        }
        _ if media::is_image(path) => Some(Kind::Image),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Preview,
    Code,
}

/// What a preview drew, kept until what it was drawn for changes: the text's revision, the room
/// for it, and for a picture the size of a cell in pixels.
struct Preview {
    key: (u64, u16, u16, (u16, u16)),
    drawn: Drawn,
    top: usize,
}

enum Drawn {
    Lines(Vec<Line<'static>>, Vec<Figure>),
    Picture(Box<media::Shown>),
    Failed(String),
}

/// A picture in a Markdown preview, over the blank lines kept for it.
struct Figure {
    line: usize,
    size: ratatui::layout::Size,
    shown: media::Shown,
}

/// The Markdown's lines with each picture from the project in place of its alt text, on as many
/// blank lines as it is tall. One that can't be shown keeps its alt text.
// ponytail: decodes the pictures again whenever the page is drawn anew (an edit, a resize); keep
// them decoded if big screenshots make dragging a border stutter.
fn figures(
    lines: Vec<Line<'static>>,
    images: Vec<markdown::Image>,
    dir: &Path,
    room: u16,
) -> Drawn {
    let mut out = Vec::with_capacity(lines.len());
    let mut figures = Vec::new();
    let mut next = 0;
    for image in images {
        out.extend_from_slice(&lines[next..image.lines.start]);
        let src = image.src.split(['?', '#']).next().unwrap_or_default();
        match media::figure(&dir.join(src), image.width, room, MAX_FILE_BYTES) {
            Ok((shown, size)) => {
                figures.push(Figure {
                    line: out.len(),
                    size,
                    shown,
                });
                out.resize(out.len() + usize::from(size.height), Line::default());
            }
            Err(_) => out.extend_from_slice(&lines[image.lines.clone()]),
        }
        next = image.lines.end;
    }
    out.extend_from_slice(&lines[next..]);
    Drawn::Lines(out, figures)
}

/// A change Claude asked to show with openDiff, and the call waiting for the answer.
pub struct Proposal {
    pub client: u64,
    pub tab: String,
    pub call: serde_json::Value,
}

impl Doc {
    fn new(path: Option<PathBuf>, text: &str, crlf: bool) -> Doc {
        let first_line = text.lines().next().unwrap_or("");
        let disk = path.as_deref().and_then(stamp_of);
        Doc {
            highlight: Highlight::new(syntax_for(path.as_deref(), first_line)),
            path,
            buf: Buffer::from_text(text),
            crlf,
            top: 0,
            left: 0,
            follow_cursor: true,
            disk,
            conflict: None,
            base: None,
            base_head: None,
            marks: Vec::new(),
            marks_stale: false,
            view: None,
            saves: 0,
            proposal: None,
            kind: None,
            look: Look::Code,
            preview: None,
            viewer: None,
        }
    }

    /// The tab of an image, a PDF or a video, which has no text.
    fn media(path: &Path, kind: Kind) -> Result<Doc, String> {
        let mut doc = Doc::new(Some(path.to_path_buf()), "", false);
        doc.kind = Some(kind);
        match kind {
            Kind::Pdf => doc.viewer = Some(media::Viewer::Pdf(media::Pdf::open(path)?)),
            Kind::Video => doc.viewer = Some(media::Viewer::Video(media::Video::open(path)?)),
            _ => {
                doc.preview = Some(Preview {
                    key: (0, 0, 0, media::cell_size()),
                    drawn: Drawn::Picture(Box::new(media::load(path, MAX_FILE_BYTES)?)),
                    top: 0,
                })
            }
        }
        Ok(doc)
    }

    /// Whether this shows a preview or a picture rather than its text.
    pub fn previewing(&self) -> bool {
        match self.kind {
            Some(kind) if kind.textless() => true,
            Some(_) => self.look == Look::Preview,
            None => false,
        }
    }

    /// Whether the top-right switcher shows, for a file with both a preview and text.
    pub fn switches(&self) -> bool {
        matches!(self.kind, Some(Kind::Markdown | Kind::Svg))
    }

    /// Whether this is an image, a PDF or a video, which have no text.
    pub fn textless(&self) -> bool {
        self.kind.is_some_and(Kind::textless)
    }

    /// Draws the preview, again only when the text or the room for it has changed.
    fn draw_preview(&mut self, frame: &mut Frame, area: Rect) {
        if let Some(viewer) = &mut self.viewer {
            return viewer.draw(frame, area);
        }
        // A column of margin on each side, as a page has.
        let page = area.inner(ratatui::layout::Margin::new(1, 0));
        let key = match self.kind {
            Some(Kind::Markdown) => (self.buf.revision(), page.width, 0, media::cell_size()),
            // ponytail: drawn again on every resize (~0.1–0.2 s in release), so dragging a border
            // over an SVG stutters; keep the raster and only scale it down if that matters.
            Some(Kind::Svg) => (
                self.buf.revision(),
                area.width,
                area.height,
                media::cell_size(),
            ),
            _ => (0, 0, 0, media::cell_size()),
        };
        if self.preview.as_ref().is_none_or(|p| p.key != key) {
            let picture = |shown| Drawn::Picture(Box::new(shown));
            let drawn = match (self.kind, &self.path) {
                (Some(Kind::Markdown), path) => {
                    let (lines, images) = markdown::render(&self.buf.text(), page.width);
                    let dir = path.as_deref().and_then(Path::parent);
                    figures(lines, images, dir.unwrap_or(Path::new("")), page.width)
                }
                (Some(Kind::Image), Some(path)) => {
                    media::load(path, MAX_FILE_BYTES).map_or_else(Drawn::Failed, picture)
                }
                _ => (media::svg(&self.buf.text(), area.as_size()))
                    .map_or_else(Drawn::Failed, picture),
            };
            let top = self.preview.as_ref().map_or(0, |p| p.top);
            self.preview = Some(Preview { key, drawn, top });
        }
        let Some(preview) = &mut self.preview else {
            return;
        };
        match &mut preview.drawn {
            Drawn::Lines(lines, figures) => {
                let height = area.height as usize;
                let top = preview.top.min(lines.len().saturating_sub(height));
                preview.top = top;
                let end = (top + height).min(lines.len());
                frame.render_widget(Paragraph::new(lines[top..end].to_vec()), page);
                for figure in figures {
                    let first = figure.line.max(top);
                    let last = (figure.line + usize::from(figure.size.height)).min(end);
                    if first < last {
                        let y = page.y + (first - top) as u16;
                        let width = figure.size.width.min(page.width);
                        let at = Rect::new(page.x, y, width, (last - first) as u16);
                        media::draw_rows(frame, at, &mut figure.shown, figure.line < top);
                    }
                }
            }
            Drawn::Picture(shown) => media::draw(frame, area, shown),
            Drawn::Failed(err) => media::failed(frame, area, err),
        }
    }

    fn scroll_preview(&mut self, delta: isize) {
        if let Some(preview) = &mut self.preview {
            // Past the end is pulled back when it's drawn.
            preview.top = preview.top.saturating_add_signed(delta);
        }
    }

    /// The name of the language it's highlighted as, such as `Rust`.
    pub fn language(&self) -> &'static str {
        &self.highlight.syntax.name
    }

    pub fn is_proposal(&self) -> bool {
        self.proposal.is_some()
    }

    /// Whether this read-only tab shows text that isn't a file's, such as a diff.
    pub fn is_view(&self) -> bool {
        self.view.is_some()
    }

    /// What saving writes: the text with this file's line endings.
    pub fn contents(&self) -> String {
        let text = self.buf.text();
        if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        }
    }

    /// Sets the text the gutter compares against.
    fn set_base(&mut self, text: Option<&str>, head: Option<String>) {
        self.base = text.map(|text| {
            let text = if self.crlf {
                text.replace("\r\n", "\n")
            } else {
                text.to_owned()
            };
            text.split('\n').map(str::to_owned).collect()
        });
        self.base_head = head;
        self.marks_stale = true;
    }

    pub fn title(&self) -> String {
        if let Some(title) = &self.view {
            return title.clone();
        }
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map_or("untitled".into(), |n| n.to_string_lossy());
        if self.proposal.is_some() {
            format!("{name} (proposed)")
        } else if self.buf.is_dirty() {
            format!("{name} ●")
        } else {
            name.into_owned()
        }
    }

    pub fn save_to(&mut self, path: &Path) -> io::Result<()> {
        // Its buffer is empty: saving would wipe the picture.
        if self.textless() {
            return Err(io::Error::other("this file isn't saved from the editor"));
        }
        write_atomic(path, self.contents().as_bytes())?;
        if self.path.as_deref() != Some(path) {
            self.kind = kind_of(path).filter(|kind| !kind.textless());
            self.highlight = Highlight::new(syntax_for(
                Some(path),
                self.buf.lines().first().map_or("", String::as_str),
            ));
            self.path = Some(path.to_path_buf());
        }
        self.disk = stamp_of(path);
        self.conflict = None;
        self.buf.mark_saved();
        self.saves += 1;
        Ok(())
    }

    /// Replaces the buffer with the file on disk. The reload itself can be undone.
    pub fn reload(&mut self) -> Result<(), String> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if let Some(kind) = self.kind.filter(|kind| kind.textless()) {
            *self = Doc::media(&path, kind)?;
            return Ok(());
        }
        let (text, crlf) = load_text(&path)?;
        if text != self.buf.text() {
            self.buf.replace_all(&text);
        }
        self.crlf = crlf;
        self.disk = stamp_of(&path);
        self.conflict = None;
        self.buf.mark_saved();
        Ok(())
    }

    /// Reacts to changes made outside this buffer. Returns whether anything changed.
    fn check_disk(&mut self) -> bool {
        // A proposal differs from the file on purpose.
        let Some(path) = self.path.clone().filter(|_| self.proposal.is_none()) else {
            return false;
        };
        let now = stamp_of(&path);
        if now == self.disk {
            return false;
        }
        match now {
            None => {
                self.disk = None;
                self.conflict = Some(Conflict::Deleted);
            }
            Some(_) if !self.buf.is_dirty() && self.conflict != Some(Conflict::Deleted) => {
                if self.reload().is_err() {
                    self.disk = now;
                    self.conflict = Some(Conflict::Changed);
                }
            }
            Some(_) => {
                self.disk = now;
                self.conflict = Some(Conflict::Changed);
            }
        }
        true
    }
}

pub enum EditorCmd {
    None,
    /// Ctrl+S in a proposal's tab.
    Accept,
    SaveAs,
    ConfirmOverwrite,
    Find,
    GoToLine,
    Copied(String),
    Message(String),
    Definition,
    NextProblem,
    /// Ctrl+K: ask Claude about the file or the selection.
    Ask,
}

#[derive(Default)]
pub struct Editor {
    pub docs: Vec<Doc>,
    pub active: usize,
    pub find_query: String,
    view: Rect,
    gutter: u16,
    tabs: TabHits,
    selecting: bool,
    pub diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
    /// Where go-to-definition came from, for going back.
    jumps: Vec<(PathBuf, Pos)>,
    /// Where the cursor was on screen in the last draw, for Ctrl+K's popover to open by.
    pub cursor_at: Option<Rect>,
    /// Claude's suggestion at the cursor, drawn dim after it until Tab takes it.
    pub ghost: Option<Ghost>,
    /// The line the last draw showed a suggestion's extra rows under, and how many.
    ghost_rows: Option<(usize, usize)>,
    /// Where the last draw put the Preview and Code buttons.
    switch: Option<[Rect; 2]>,
    /// The tab the left button went down on, which a release on another tab moves there.
    dragging: Option<usize>,
    /// The tabs clicked, for a double click to rename a file.
    clicks: Clicks<usize>,
    /// The places clicked in the text, by tab, for a double click to select a word.
    text_clicks: Clicks<(usize, Pos)>,
    /// The files whose tabs closed, each at its cursor, the last last: for Alt+Shift+T.
    closed: Vec<(PathBuf, Pos)>,
    /// For a playing video to wake the app at each frame.
    pub tx: Option<SyncSender<Event>>,
}

/// A completion Claude suggested. It only shows while its tab, text and cursor are as they
/// were when it was asked for.
pub struct Ghost {
    pub doc: usize,
    pub revision: u64,
    pub at: Pos,
    pub text: String,
}

impl Editor {
    pub fn doc(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    pub fn has_unsaved(&self) -> bool {
        self.docs.iter().any(|doc| doc.buf.is_dirty())
    }

    /// Opens a file, or switches to it if it is already open.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        if let Some(i) = self
            .docs
            .iter()
            .position(|doc| doc.proposal.is_none() && doc.path.as_deref() == Some(path))
        {
            self.active = i;
            return Ok(());
        }
        let doc = match kind_of(path) {
            Some(kind) if kind.textless() => Doc::media(path, kind)?,
            kind => {
                let (text, crlf) = load_text(path)?;
                let mut doc = Doc::new(Some(path.to_path_buf()), &text, crlf);
                doc.kind = kind;
                doc.look = Look::Preview;
                doc
            }
        };
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        Ok(())
    }

    /// Shows the change Claude proposes for `path` in a new tab, marked against what it holds now.
    pub fn open_proposal(
        &mut self,
        proposal: Proposal,
        path: &Path,
        current: &str,
        proposed: &str,
    ) {
        let crlf = proposed.contains("\r\n");
        let mut doc = Doc::new(
            Some(path.to_path_buf()),
            &proposed.replace("\r\n", "\n"),
            crlf,
        );
        doc.set_base(Some(current), None);
        doc.proposal = Some(proposal);
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
    }

    /// Closes the tabs of the proposals `which` picks, and returns them.
    pub fn take_proposals(&mut self, which: impl Fn(&Proposal) -> bool) -> Vec<Doc> {
        let (taken, kept) = std::mem::take(&mut self.docs)
            .into_iter()
            .partition(|doc| doc.proposal.as_ref().is_some_and(&which));
        self.docs = kept;
        self.active = self.active.min(self.docs.len().saturating_sub(1));
        taken
    }

    /// The keys of a Claude proposal, for the footer while one is open.
    pub fn hints(&self) -> Option<&'static str> {
        if self.ghost_here().is_some() {
            return Some(GHOST_HINTS);
        }
        let doc = self.docs.get(self.active);
        if doc.is_some_and(|doc| doc.previewing() && doc.switches()) {
            return Some(PREVIEW_HINTS);
        }
        match doc.and_then(|doc| doc.kind) {
            Some(Kind::Pdf) => return Some(PDF_HINTS),
            Some(Kind::Video) => return Some(VIDEO_HINTS),
            _ => {}
        }
        (self.docs.get(self.active))
            .is_some_and(Doc::is_proposal)
            .then_some(PROPOSAL_HINTS)
    }

    /// The suggestion's text, if it still fits where the cursor is.
    pub fn ghost_here(&self) -> Option<&str> {
        let ghost = self.ghost.as_ref()?;
        let doc = self.docs.get(self.active)?;
        let fits = ghost.doc == self.active
            && ghost.revision == doc.buf.revision()
            && ghost.at == doc.buf.cursor
            && doc.buf.selection().is_none();
        fits.then_some(ghost.text.as_str())
    }

    /// Whether the active tab is a view or a picture, which can be looked at but not changed.
    pub fn read_only(&self) -> bool {
        self.docs
            .get(self.active)
            .is_some_and(|doc| doc.view.is_some() || doc.textless())
    }

    /// Whether the active tab shows an image file, an SVG's preview, a PDF or a video.
    pub fn shows_picture(&self) -> bool {
        (self.docs.get(self.active))
            .is_some_and(|doc| doc.previewing() && doc.kind != Some(Kind::Markdown))
    }

    /// Alt+V: a Markdown or SVG file's preview, or its text.
    pub fn toggle_look(&mut self) {
        if let Some(doc) = self.doc().filter(|doc| doc.switches()) {
            doc.look = match doc.look {
                Look::Preview => Look::Code,
                Look::Code => Look::Preview,
            };
        }
    }

    /// Shows text such as a diff in a read-only tab. There is one: it replaces what it showed.
    pub fn open_view(&mut self, title: String, text: &str) {
        let mut doc = Doc::new(None, text, false);
        doc.highlight = Highlight::new(syntax_for_token("diff"));
        doc.view = Some(title);
        match self.docs.iter().position(|doc| doc.view.is_some()) {
            Some(index) => {
                self.docs[index] = doc;
                self.active = index;
            }
            None => {
                self.docs.push(doc);
                self.active = self.docs.len() - 1;
            }
        }
    }

    pub fn new_untitled(&mut self) {
        self.docs.push(Doc::new(None, "", false));
        self.active = self.docs.len() - 1;
    }

    pub fn close(&mut self, index: usize) {
        if index < self.docs.len() {
            let doc = self.docs.remove(index);
            if let (Some(path), None, None) = (doc.path, doc.view, doc.proposal) {
                self.closed.retain(|(closed, _)| *closed != path);
                self.closed.push((path, doc.buf.cursor));
            }
            self.active = self.active.min(self.docs.len().saturating_sub(1));
        }
    }

    /// Opens the file whose tab closed last, at its cursor, skipping those gone or open again.
    /// Returns whether there was one.
    pub fn reopen(&mut self) -> bool {
        while let Some((path, cursor)) = self.closed.pop() {
            let open = (self.docs.iter()).any(|doc| doc.path.as_ref() == Some(&path));
            if !open && self.open(&path).is_ok() {
                self.go_to(cursor.line, |_| cursor.col);
                return true;
            }
        }
        false
    }

    /// A new tab with what the active one shows. A file's is a copy of it beside it, named as
    /// the Files tab's duplicate names it, with its unsaved changes. Anything else's, a diff or an
    /// untitled file, is an untitled file with its text. Returns the copy's path.
    pub fn duplicate(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(doc) = self.docs.get(self.active) else {
            return Ok(None);
        };
        let file = (doc.path.as_ref()).filter(|_| doc.view.is_none() && doc.proposal.is_none());
        let Some(path) = file else {
            let mut copy = Doc::new(None, &doc.buf.text(), doc.crlf);
            copy.buf.set_cursor(doc.buf.cursor, false);
            self.docs.push(copy);
            self.active = self.docs.len() - 1;
            return Ok(None);
        };
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(None);
        };
        let copy = crate::panes::files::free_name(dir, name, false);
        // Unchanged, as a picture always is, its bytes are copied as they are.
        let written = match doc.buf.is_dirty() {
            false => std::fs::copy(path, &copy).map(drop),
            true => write_atomic(&copy, doc.contents().as_bytes()),
        };
        written.map_err(|err| format!("Can't duplicate {}: {err}", name.to_string_lossy()))?;
        let cursor = doc.buf.cursor;
        self.open(&copy)?;
        self.go_to(cursor.line, |_| cursor.col);
        Ok(Some(copy))
    }

    /// The tab at `column`, `row` in the last draw.
    pub fn tab_at(&self, column: u16, row: u16) -> Option<usize> {
        (self.tabs.at(column, row)).filter(|&tab| tab < self.docs.len())
    }

    /// Moves tab `from` to `to`, and shows it.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let doc = self.docs.remove(from);
        self.docs.insert(to, doc);
        self.active = to;
        self.ghost = None; // It knows its tab by place.
        self.clicks = Clicks::default(); // So does a click.
    }

    pub fn cycle(&mut self, delta: isize) {
        if !self.docs.is_empty() {
            let count = self.docs.len() as isize;
            self.active = (self.active as isize + delta).rem_euclid(count) as usize;
        }
    }

    /// Stops the videos playing in tabs not shown.
    pub fn pause_hidden(&mut self) {
        for (index, doc) in self.docs.iter_mut().enumerate() {
            if let Some(viewer) = doc.viewer.as_mut().filter(|_| index != self.active) {
                viewer.pause();
            }
        }
    }

    pub fn check_disk(&mut self) -> bool {
        let mut changed = false;
        for doc in &mut self.docs {
            changed |= doc.check_disk(); // Every doc must be checked, so no short-circuiting.
        }
        changed
    }

    /// Each open file with the HEAD its gutter is based on.
    pub fn known_bases(&self) -> Vec<(PathBuf, Option<String>)> {
        self.docs
            .iter()
            .filter(|doc| doc.proposal.is_none())
            .filter_map(|doc| Some((doc.path.clone()?, doc.base_head.clone())))
            .collect()
    }

    pub fn apply_bases(&mut self, head: &Option<String>, bases: &[(PathBuf, Option<String>)]) {
        for (path, text) in bases {
            for doc in self
                .docs
                .iter_mut()
                .filter(|doc| doc.proposal.is_none() && doc.path.as_ref() == Some(path))
            {
                doc.set_base(text.as_deref(), head.clone());
            }
        }
    }

    /// Keeps open buffers pointing at the right file after a rename in the file tree.
    pub fn path_renamed(&mut self, old: &Path, new: &Path) {
        for doc in &mut self.docs {
            if let Some(rest) = doc.path.as_deref().and_then(|p| p.strip_prefix(old).ok()) {
                let moved = new.join(rest);
                doc.disk = stamp_of(&moved);
                doc.path = Some(moved);
            }
        }
    }

    pub fn save(&mut self) -> EditorCmd {
        let Some(doc) = self.doc() else {
            return EditorCmd::None;
        };
        if doc.proposal.is_some() {
            return EditorCmd::Accept;
        }
        let Some(path) = doc.path.clone() else {
            return EditorCmd::SaveAs;
        };
        // Re-check now rather than trusting the last tick, so the file can't be clobbered.
        doc.check_disk();
        if doc.conflict == Some(Conflict::Changed) {
            return EditorCmd::ConfirmOverwrite;
        }
        match doc.save_to(&path) {
            Ok(()) => EditorCmd::None,
            Err(err) => EditorCmd::Message(format!("Save failed: {err}")),
        }
    }

    pub fn find_next(&mut self, forward: bool) -> EditorCmd {
        let query = self.find_query.clone();
        let Some(doc) = self.doc() else {
            return EditorCmd::None;
        };
        doc.follow_cursor = true;
        if query.is_empty() {
            return EditorCmd::Find;
        }
        if doc.buf.find(&query, forward) {
            EditorCmd::None
        } else {
            EditorCmd::Message(format!("Not found: {query}"))
        }
    }

    pub fn go_to_line(&mut self, line: usize) {
        if let Some(doc) = self.doc() {
            doc.buf.set_cursor(
                Pos {
                    line: line.saturating_sub(1),
                    col: 0,
                },
                false,
            );
            doc.follow_cursor = true;
        }
    }

    /// Moves the cursor after a jump. `column` is whatever the closure makes of this line.
    pub fn go_to(&mut self, line: usize, column: impl Fn(&str) -> usize) {
        if let Some(doc) = self.doc() {
            let line = line.min(doc.buf.lines().len() - 1);
            let col = column(&doc.buf.lines()[line]);
            doc.buf.set_cursor(Pos { line, col }, false);
            doc.follow_cursor = true;
        }
    }

    /// The files open in tabs, with each cursor, and which of them is active.
    pub fn saved(&self) -> (Vec<(PathBuf, Pos)>, usize) {
        let mut active = 0;
        let mut files = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            if let (Some(path), None, None) = (&doc.path, &doc.view, &doc.proposal) {
                if index == self.active {
                    active = files.len();
                }
                files.push((path.clone(), doc.buf.cursor));
            }
        }
        (files, active)
    }

    /// Reopens files as `saved` gave them, each at its cursor, leaving out those that are gone.
    pub fn restore(&mut self, files: &[(PathBuf, Pos)], active: usize) {
        let mut chosen = None;
        for (index, (path, cursor)) in files.iter().enumerate() {
            if self.open(path).is_ok() {
                self.go_to(cursor.line, |_| cursor.col);
                if index == active {
                    chosen = Some(self.active);
                }
            }
        }
        self.active = chosen.unwrap_or(self.active);
    }

    /// Opens a file at a position, remembering where this came from so Shift+F12 can go back.
    /// If the file can't be opened, nothing moves.
    pub fn jump_to(
        &mut self,
        path: &Path,
        line: usize,
        column: impl Fn(&str) -> usize,
    ) -> Result<(), String> {
        let from = self
            .docs
            .get(self.active)
            .and_then(|doc| Some((doc.path.clone()?, doc.buf.cursor)));
        self.open(path)?;
        self.jumps.extend(from);
        self.go_to(line, column);
        Ok(())
    }

    fn jump_back(&mut self) -> EditorCmd {
        let Some((path, position)) = self.jumps.pop() else {
            return EditorCmd::Message("Nowhere to go back to.".to_owned());
        };
        if let Err(err) = self.open(&path) {
            return EditorCmd::Message(format!("Can't go back: {err}"));
        }
        if let Some(doc) = self.doc() {
            doc.buf.set_cursor(position, false);
            doc.follow_cursor = true;
        }
        EditorCmd::None
    }

    /// Moves to the next problem in this file, wrapping around, and describes it.
    pub fn next_problem(&mut self) -> String {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return "No file open.".to_owned();
        };
        let problems = doc
            .path
            .as_ref()
            .and_then(|path| self.diagnostics.get(path))
            .map_or(&[][..], Vec::as_slice);
        let Some(first) = problems.first() else {
            return "No problems reported in this file.".to_owned();
        };
        let cursor = doc.buf.cursor.line;
        let target = problems
            .iter()
            .find(|problem| problem.line > cursor)
            .unwrap_or(first);
        let count = problems.len();
        let text = format!(
            "{count} problem{}: {}",
            if count == 1 { "" } else { "s" },
            target.message
        );
        doc.buf.set_cursor(
            Pos {
                line: target.line,
                col: 0,
            },
            false,
        );
        doc.follow_cursor = true;
        text
    }

    /// Replaces `start..end` in tab `index` as one undo step, and shows the new text selected.
    pub fn apply_edit(&mut self, index: usize, start: Pos, end: Pos, text: &str) {
        if let Some(doc) = self.docs.get_mut(index) {
            doc.buf.replace_range(start, end, text);
            doc.follow_cursor = true;
            self.active = index;
        }
    }

    pub fn paste(&mut self, text: &str) {
        if self.read_only() {
            return;
        }
        if let Some(doc) = self.doc() {
            doc.buf
                .insert(&text.replace("\r\n", "\n").replace('\r', "\n"));
            doc.follow_cursor = true;
        }
    }

    pub fn on_key(&mut self, key: KeyEvent, clipboard: &str) -> EditorCmd {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = self.view.height as usize;
        // Any key puts a suggestion away. Tab takes it first, and Esc only puts it away.
        let ghost = self.ghost_here().map(str::to_owned);
        self.ghost = None;
        if let Some(text) = ghost {
            match key.code {
                KeyCode::Tab if key.modifiers.is_empty() => {
                    self.paste(&text);
                    return EditorCmd::None;
                }
                KeyCode::Esc => return EditorCmd::None,
                _ => {}
            }
        }
        if key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Char('v') {
            self.toggle_look();
            return EditorCmd::None;
        }
        if ctrl && key.code == KeyCode::Char('k') {
            if self.docs.get(self.active).is_some_and(Doc::textless) {
                return EditorCmd::None; // No text to ask about.
            }
            return EditorCmd::Ask; // In views too: a diff is worth asking about.
        }
        if let Some(viewer) = self
            .docs
            .get_mut(self.active)
            .and_then(|d| d.viewer.as_mut())
            && viewer.key(key.code, self.tx.as_ref())
        {
            return EditorCmd::None;
        }
        if let Some(doc) = self
            .docs
            .get_mut(self.active)
            .filter(|doc| doc.previewing())
        {
            let delta = match key.code {
                KeyCode::Up => -1,
                KeyCode::Down => 1,
                KeyCode::PageUp => -(page as isize),
                KeyCode::PageDown => page as isize,
                KeyCode::Home => isize::MIN,
                KeyCode::End => isize::MAX,
                // Edits made in Code can still be saved, and the file reloaded, below.
                KeyCode::Char('s' | 'r') if ctrl => 0,
                _ => return EditorCmd::None,
            };
            if delta != 0 {
                doc.scroll_preview(delta);
                return EditorCmd::None;
            }
        }
        if self.read_only() {
            let moves = matches!(
                key.code,
                KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::PageUp
                    | KeyCode::PageDown
                    | KeyCode::Home
                    | KeyCode::End
            );
            let copies = ctrl && matches!(key.code, KeyCode::Char('c' | 'a'));
            let finds = (ctrl && key.code == KeyCode::Char('f')) || key.code == KeyCode::F(3);
            if !moves && !copies && !finds {
                return EditorCmd::None;
            }
        }
        match key.code {
            KeyCode::Char('s') if ctrl => return self.save(),
            KeyCode::Char('f') if ctrl => return EditorCmd::Find,
            KeyCode::Char('g') if ctrl => return EditorCmd::GoToLine,
            KeyCode::F(3) => return self.find_next(!key.modifiers.contains(KeyModifiers::SHIFT)),
            KeyCode::F(12) if key.modifiers.contains(KeyModifiers::SHIFT) => {
                return self.jump_back();
            }
            KeyCode::F(12) => return EditorCmd::Definition,
            KeyCode::F(8) => return EditorCmd::NextProblem,
            KeyCode::Char('r') if ctrl => {
                let Some(doc) = self.doc() else {
                    return EditorCmd::None;
                };
                return match doc.reload() {
                    Ok(()) => EditorCmd::None,
                    Err(err) => EditorCmd::Message(format!("Reload failed: {err}")),
                };
            }
            _ => {}
        }
        let Some(doc) = self.doc() else {
            return EditorCmd::None;
        };
        doc.follow_cursor = true;
        match doc.buf.edit_key(key, page, clipboard) {
            Outcome::Copied(text) => EditorCmd::Copied(text),
            _ => EditorCmd::None,
        }
    }

    /// Returns a file to rename, on a double click on its tab.
    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Option<PathBuf> {
        // Not a tab closed since the last draw.
        let tab = (self.tabs.at(mouse.column, mouse.row)).filter(|&tab| tab < self.docs.len());
        if let MouseEventKind::Down(_) = mouse.kind {
            self.dragging = None;
        }
        if let (MouseEventKind::Down(MouseButton::Left), Some(index)) = (mouse.kind, tab) {
            self.active = index;
            self.dragging = Some(index);
            return (self.clicks.double(index))
                .then(|| self.docs[index].path.clone())
                .flatten();
        }
        if let Some(from) = self.dragging {
            match mouse.kind {
                MouseEventKind::Drag(_) => return None,
                MouseEventKind::Up(_) => {
                    self.dragging = None;
                    if let Some(to) = tab.filter(|&to| to != from && from < self.docs.len()) {
                        self.move_tab(from, to);
                    }
                    return None;
                }
                _ => {}
            }
        }
        self.on_file_mouse(mouse);
        None
    }

    /// The mouse in the open file, or on its Preview and Code buttons.
    fn on_file_mouse(&mut self, mouse: MouseEvent) {
        let hit = |rect: &Rect| rect.contains((mouse.column, mouse.row).into());
        if let MouseEventKind::Down(MouseButton::Left) = mouse.kind
            && let Some(at) = self.switch.and_then(|rects| rects.iter().position(hit))
            && let Some(doc) = self.doc()
        {
            doc.look = [Look::Preview, Look::Code][at];
            return;
        }
        if let Some(viewer) = self
            .docs
            .get_mut(self.active)
            .and_then(|d| d.viewer.as_mut())
        {
            return viewer.mouse(mouse.kind, self.tx.as_ref());
        }
        if let Some(doc) = self
            .docs
            .get_mut(self.active)
            .filter(|doc| doc.previewing())
        {
            match mouse.kind {
                MouseEventKind::ScrollUp => doc.scroll_preview(-3),
                MouseEventKind::ScrollDown => doc.scroll_preview(3),
                _ => {}
            }
            return;
        }
        let (view, gutter, extra) = (self.view, self.gutter, self.ghost_rows);
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let last = doc.buf.lines().len().saturating_sub(1);
        let position = |doc: &Doc| {
            let mut line = doc.top + mouse.row.saturating_sub(view.y) as usize;
            // Rows under a suggestion's first line belong to it, not to the file.
            if let Some((after, rows)) = extra
                && line > after
            {
                line = (line.saturating_sub(rows)).max(after);
            }
            let line = line.min(last);
            let display = doc.left + mouse.column.saturating_sub(view.x + gutter) as usize;
            Pos {
                line,
                col: display_to_col(&doc.buf.lines()[line], display),
            }
        };
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                doc.top = doc.top.saturating_sub(3);
                doc.follow_cursor = false;
            }
            MouseEventKind::ScrollDown => {
                doc.top = (doc.top + 3).min(last);
                doc.follow_cursor = false;
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let pos = position(doc);
                if self.text_clicks.double((self.active, pos)) {
                    doc.buf.select_word(pos);
                } else {
                    doc.buf.set_cursor(pos, false);
                }
                doc.follow_cursor = true;
                self.selecting = true;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.selecting => {
                let pos = position(doc);
                doc.buf.set_cursor(pos, true);
                doc.follow_cursor = true;
            }
            MouseEventKind::Up(MouseButton::Left) => self.selecting = false,
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        self.cursor_at = None;
        self.ghost_rows = None;
        if self.docs.is_empty() {
            let hint = Paragraph::new("Ctrl+P finds a file by name. Alt+T starts a new one.")
                .style(Style::new().fg(crate::ui::theme::MUTED));
            frame.render_widget(hint, area);
            return;
        }
        let titles: Vec<String> = self.docs.iter().map(Doc::title).collect();
        let row = Rect { height: 1, ..area };
        let wide: u16 = SWITCH.iter().map(|label| label.width() as u16).sum();
        self.switch = None;
        let switches = self.docs[self.active].switches() && area.width >= wide * 3;
        let tabs_room = if switches {
            Rect {
                width: area.width - wide - 1,
                ..row
            }
        } else {
            row
        };
        let (tabs, hits) = tab_line(&titles, &[], self.active, tabs_room);
        self.tabs = hits;
        frame.render_widget(Paragraph::new(tabs), tabs_room);
        if switches {
            let look = self.docs[self.active].look;
            let mut x = area.right() - wide;
            let mut rects = [Rect::default(); 2];
            for (index, (label, which)) in
                SWITCH.iter().zip([Look::Preview, Look::Code]).enumerate()
            {
                let style = if look == which {
                    Style::new().fg(Color::Black).bg(theme::accent())
                } else {
                    Style::new().fg(Color::Gray)
                };
                rects[index] = Rect::new(x, area.y, label.width() as u16, 1);
                frame.render_widget(Paragraph::new(Span::styled(*label, style)), rects[index]);
                x += label.width() as u16;
            }
            self.switch = Some(rects);
        }
        let mut body = Rect {
            y: area.y + 1,
            height: area.height.saturating_sub(1),
            ..area
        };

        // Tabs as spaces, as `render_line` draws them.
        let ghost = (self.ghost_here()).map(|text| text.replace('\t', &" ".repeat(TAB_WIDTH)));
        let doc = &mut self.docs[self.active];
        if let Some(conflict) = doc.conflict {
            let text = match conflict {
                Conflict::Changed => {
                    " Changed on disk. Ctrl+R reload  Ctrl+S overwrite (asks first)"
                }
                Conflict::Deleted => " Deleted on disk. Ctrl+S saves it again.",
            };
            let banner =
                Paragraph::new(text).style(Style::new().fg(Color::Black).bg(Color::Yellow));
            frame.render_widget(
                banner,
                Rect {
                    height: 1.min(body.height),
                    ..body
                },
            );
            body.y += 1;
            body.height = body.height.saturating_sub(1);
        }
        if body.is_empty() {
            return;
        }
        if doc.previewing() {
            self.view = body;
            self.gutter = 0;
            doc.draw_preview(frame, body);
            return;
        }
        let count = doc.buf.lines().len();
        let gutter = count.to_string().len() as u16 + 2;
        self.view = body;
        self.gutter = gutter;
        let width = body.width.saturating_sub(gutter) as usize;
        let height = body.height as usize;

        let cursor = doc.buf.cursor;
        let cursor_display = col_to_display(&doc.buf.lines()[cursor.line], cursor.col);
        if doc.follow_cursor {
            doc.top = doc
                .top
                .min(cursor.line)
                .max((cursor.line + 1).saturating_sub(height));
            doc.left = doc
                .left
                .min(cursor_display)
                .max((cursor_display + 1).saturating_sub(width));
        }
        doc.top = doc.top.min(count - 1);

        if let Some(line) = doc.buf.take_changed() {
            doc.highlight.invalidate(line);
            doc.marks_stale = true;
        }
        if std::mem::take(&mut doc.marks_stale) {
            doc.marks = doc
                .base
                .as_ref()
                .map_or_else(Vec::new, |base| line_marks(base, doc.buf.lines()));
        }
        let last = (doc.top + height).min(count);
        doc.highlight.prepare(doc.buf.lines(), doc.top, last);

        let selection = doc.buf.selection();
        let mut rows = Vec::with_capacity(height);
        for index in doc.top..last {
            let text = &doc.buf.lines()[index];
            let selected = selection.and_then(|(start, end)| {
                if index < start.line || index > end.line {
                    return None;
                }
                let from = if index == start.line { start.col } else { 0 };
                let to = if index == end.line {
                    end.col
                } else {
                    usize::MAX
                };
                Some((from, to))
            });
            let runs = doc
                .highlight
                .cache
                .get(&index)
                .map_or(&[][..], Vec::as_slice);
            let mut row = render_line(text, runs, selected, doc.left, width);
            let ghost_lines: Vec<&str> = match &ghost {
                Some(ghost) if index == cursor.line => ghost.split('\n').collect(),
                _ => Vec::new(),
            };
            let ghost_style = Style::new().fg(theme::MUTED).add_modifier(Modifier::ITALIC);
            if let Some(first) = ghost_lines.first() {
                row.spans.push(Span::styled(first.to_string(), ghost_style));
            }
            let problem = doc
                .path
                .as_ref()
                .and_then(|path| self.diagnostics.get(path))
                .and_then(|list| list.iter().find(|problem| problem.line == index));
            let problem_color = problem.map(|problem| match problem.severity {
                1 => Color::Red,
                2 => Color::Yellow,
                _ => Color::Blue,
            });
            if let (Some(problem), Some(color)) = (problem, problem_color) {
                row.spans.push(Span::styled(
                    format!("   {}", problem.message),
                    Style::new().fg(color).add_modifier(Modifier::ITALIC),
                ));
            }
            let number_style = match problem_color {
                Some(color) => Style::new().fg(color),
                None if index == cursor.line => Style::new().fg(Color::Gray),
                None => Style::new().fg(Color::DarkGray),
            };
            let (sign, sign_color) = match doc.marks.get(index).copied().unwrap_or_default() {
                Mark::None => (" ", Color::Reset),
                Mark::Added => ("▎", Color::Green),
                Mark::Changed => ("▎", Color::Yellow),
                Mark::Deleted => ("▁", Color::Red),
            };
            row.spans
                .insert(0, Span::styled(sign, Style::new().fg(sign_color)));
            row.spans.insert(
                0,
                Span::styled(
                    format!("{:>w$}", index + 1, w = gutter as usize - 1),
                    number_style,
                ),
            );
            rows.push(row);
            // The suggestion's other lines, as rows of their own under it.
            let blank = " ".repeat(gutter as usize);
            let more: Vec<&str> = ghost_lines
                .iter()
                .skip(1)
                .take(GHOST_ROWS)
                .copied()
                .collect();
            if !more.is_empty() {
                self.ghost_rows = Some((index, more.len()));
            }
            for line in more {
                let shown: String = line.chars().skip(doc.left).collect();
                rows.push(Line::from(vec![
                    Span::raw(blank.clone()),
                    Span::styled(shown, ghost_style),
                ]));
            }
        }
        frame.render_widget(Paragraph::new(rows), body);

        if focused
            && cursor.line >= doc.top
            && cursor.line < last
            && cursor_display >= doc.left
            && cursor_display < doc.left + width
        {
            frame.set_cursor_position((
                body.x + gutter + (cursor_display - doc.left) as u16,
                body.y + (cursor.line - doc.top) as u16,
            ));
        }
        if cursor.line >= doc.top && cursor.line < last {
            let x = (body.x + gutter + cursor_display.saturating_sub(doc.left) as u16)
                .min(body.right().saturating_sub(1));
            self.cursor_at = Some(Rect::new(x, body.y + (cursor.line - doc.top) as u16, 1, 1));
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/editor.rs"]
mod tests;
