use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ignore::WalkBuilder;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::git::Change;

pub const COMPARE_HINTS: &str =
    "Enter show  o open  p cherry-pick  g take file  P pull request  r review  R reload  Esc back";

const MAX_LISTED_FILES: usize = 100_000;

pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    /// Gitignored, or inside an ignored folder. Drawn dimmed.
    pub ignored: bool,
}

pub enum FilesCmd {
    None,
    Open(PathBuf),
    NewFile(PathBuf),
    NewDir(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
}

pub struct FileTree {
    pub root: PathBuf,
    pub rows: Vec<Row>,
    pub selected: usize,
    top: usize,
    /// Whether the next draw scrolls the selection into view. The wheel turns it off.
    follow: bool,
    pub show_hidden: bool,
    /// Nerd Font icons before each name.
    icons: bool,
    /// The file the editor shows, drawn on a gray background.
    active: Option<PathBuf>,
    expanded: BTreeSet<PathBuf>,
    /// Modification times of listed folders, to notice outside changes.
    seen: HashMap<PathBuf, Option<SystemTime>>,
    area: Rect,
    changes: HashMap<PathBuf, Change>,
    /// Folders with a changed file somewhere inside.
    changed_dirs: HashSet<PathBuf>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// One folder's children: folders first, then case-insensitive by name, each with whether git
/// ignores it. `.git` is always left out, and unless `show_hidden`, so are dotfiles and ignored files.
fn list_dir(dir: &Path, show_hidden: bool) -> Vec<(PathBuf, String, bool, bool)> {
    let walk = |all: bool| -> Vec<PathBuf> {
        let mut walk = WalkBuilder::new(dir);
        walk.max_depth(Some(1)).require_git(false).hidden(false);
        if all {
            walk.standard_filters(false);
        }
        let entries = walk.build().flatten().filter(|entry| entry.depth() == 1);
        entries.map(|entry| entry.into_path()).collect()
    };
    let kept: HashSet<PathBuf> = walk(false).into_iter().collect();
    let mut entries: Vec<_> = walk(true)
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            let ignored = !kept.contains(&path);
            let shown = show_hidden || !(ignored || name.starts_with('.'));
            // Follows symlinks, so a link to a folder can be opened like a folder.
            let is_dir = path.is_dir();
            (shown && name != ".git").then_some((path, name, is_dir, ignored))
        })
        .collect();
    entries.sort_by_cached_key(|(_, name, is_dir, _)| (!*is_dir, name.to_lowercase()));
    entries
}

/// Whether a Nerd Font is sure to be there: the Kalipso window bundles one, and WezTerm and
/// Ghostty have its symbols built in. Off in tests, so they draw the same everywhere.
fn nerd_font() -> bool {
    let term = std::env::var("TERM_PROGRAM").unwrap_or_default();
    !cfg!(test)
        && (std::env::var_os("KALIPSO_APP").is_some() || term == "WezTerm" || term == "ghostty")
}

/// A Nerd Font icon and its color for a file or folder.
fn icon(name: &str, is_dir: bool, open: bool) -> (&'static str, Color) {
    if is_dir {
        return match (name, open) {
            (".github", _) => ("\u{e5fd}", Color::Blue),
            (_, true) => ("\u{e5fe}", Color::Blue),
            _ => ("\u{e5ff}", Color::Blue),
        };
    }
    let lower = name.to_lowercase();
    match lower.as_str() {
        "dockerfile" | "containerfile" => return ("\u{e650}", Color::Blue),
        "makefile" | "justfile" => return ("\u{e673}", Color::Gray),
        ".gitignore" | ".gitattributes" | ".gitmodules" => return ("\u{e702}", Color::Red),
        _ if lower.starts_with("license") || lower.starts_with("copying") => {
            return ("\u{e60a}", Color::Yellow);
        }
        _ if lower.starts_with(".env") => return ("\u{e615}", Color::Yellow),
        _ => {}
    }
    match lower.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "rs" => ("\u{e7a8}", Color::Red),
        "py" => ("\u{e606}", Color::Yellow),
        "js" | "mjs" | "cjs" => ("\u{e60c}", Color::Yellow),
        "ts" | "mts" | "cts" => ("\u{e628}", Color::Blue),
        "jsx" | "tsx" => ("\u{e625}", Color::Cyan),
        "vue" => ("\u{e6a0}", Color::Green),
        "svelte" => ("\u{e697}", Color::Red),
        "html" | "htm" => ("\u{e60e}", Color::Red),
        "css" | "scss" | "sass" | "less" => ("\u{e614}", Color::Blue),
        "json" | "jsonc" => ("\u{e60b}", Color::Yellow),
        "toml" => ("\u{e6b2}", Color::Gray),
        "yml" | "yaml" | "ini" | "conf" | "cfg" => ("\u{e615}", Color::Magenta),
        "md" | "mdx" | "markdown" => ("\u{e609}", Color::Blue),
        "lua" => ("\u{e620}", Color::Blue),
        "go" => ("\u{e627}", Color::Cyan),
        "c" | "h" => ("\u{e61e}", Color::Blue),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => ("\u{e61d}", Color::Blue),
        "java" => ("\u{e66d}", Color::Red),
        "kt" | "kts" => ("\u{e634}", Color::Magenta),
        "swift" => ("\u{e699}", Color::Red),
        "rb" => ("\u{e605}", Color::Red),
        "php" => ("\u{e608}", Color::Magenta),
        "hs" => ("\u{e61f}", Color::Magenta),
        "sh" | "bash" | "zsh" | "fish" | "ps1" => ("\u{e691}", Color::Green),
        "lock" => ("\u{e672}", Color::Gray),
        "svg" => ("\u{e698}", Color::Yellow),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" => ("\u{e60d}", Color::Magenta),
        "ttf" | "otf" | "woff" | "woff2" => ("\u{e659}", Color::Gray),
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" => ("\u{e6aa}", Color::Yellow),
        "pdf" => ("\u{e67d}", Color::Red),
        "txt" | "log" => ("\u{e64e}", Color::Gray),
        _ => ("\u{e612}", Color::Gray),
    }
}

/// Cuts `text` to `width` columns, ending in … if anything was cut.
fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + c.to_string().width() + 1 > width {
            break;
        }
        out.push(c);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// `left`, then `right` against the right edge of `width` columns. When they don't fit, the
/// first of `left`'s spans that overflows is cut and those after it dropped, so the earlier
/// spans are worth more. A width of 0 means no limit.
pub fn spread(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let right_width: usize = right.iter().map(Span::width).sum();
    let mut room = match width {
        0 => usize::MAX,
        _ => width.saturating_sub(right_width + 1),
    };
    let mut spans = Vec::new();
    for span in left {
        if span.width() > room {
            let cut = fit(&span.content, room);
            if !cut.is_empty() && cut != "…" {
                spans.push(Span::styled(cut, span.style));
            }
            break;
        }
        room -= span.width();
        spans.push(span);
    }
    let used: usize = spans.iter().map(Span::width).sum();
    let gap = match width {
        0 => 1,
        _ => width.saturating_sub(used + right_width).max(1),
    };
    spans.push(Span::raw(" ".repeat(gap)));
    spans.extend(right);
    Line::from(spans)
}

/// `+added -removed` in green and red, or nothing when there are no counts.
pub fn counts(counts: Option<(usize, usize)>) -> Vec<Span<'static>> {
    let Some((added, removed)) = counts else {
        return Vec::new();
    };
    let mut spans = Vec::new();
    if added > 0 {
        spans.push(Span::styled(
            format!("+{added}"),
            Style::new().fg(Color::Green),
        ));
    }
    if removed > 0 {
        if added > 0 {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            format!("-{removed}"),
            Style::new().fg(Color::Red),
        ));
    }
    spans
}

/// A changed file in the Changes tab: whether it's chosen (if files can be chosen there), its
/// icon, name and folder, then its line counts and status letter at the right edge.
pub fn change_line(
    path: &str,
    letter: char,
    lines: Option<(usize, usize)>,
    chosen: Option<bool>,
    width: usize,
) -> Line<'static> {
    let dim = Style::new().fg(Color::DarkGray);
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut left = Vec::new();
    match chosen {
        Some(true) => left.push(Span::styled("● ", Style::new().fg(crate::theme::accent()))),
        Some(false) => left.push(Span::styled("○ ", dim)),
        None => {}
    }
    if nerd_font() {
        let (icon, color) = icon(name, false, false);
        left.push(Span::styled(format!("{icon} "), Style::new().fg(color)));
    }
    let color = letter_color(letter);
    let name_style = match letter {
        'D' => dim.add_modifier(Modifier::CROSSED_OUT),
        _ => Style::new(),
    };
    left.push(Span::styled(name.to_owned(), name_style));
    if !folder.is_empty() {
        left.push(Span::styled(format!(" {folder}"), dim));
    }
    let mut right = counts(lines);
    if !right.is_empty() {
        right.push(Span::raw(" "));
    }
    right.push(Span::styled(letter.to_string(), Style::new().fg(color)));
    spread(left, right, width)
}

/// The color of a status letter: new is green, gone is red, a conflict magenta.
pub fn letter_color(letter: char) -> Color {
    match letter {
        'A' | 'U' | 'C' => Color::Green,
        'D' => Color::Red,
        'R' => Color::Cyan,
        '!' => Color::Magenta,
        _ => Color::Yellow,
    }
}

/// A section's title and its count, then a rule to the right edge.
pub fn section_line(title: &str, count: usize, width: usize) -> Line<'static> {
    let dim = Style::new().fg(Color::DarkGray);
    let head = format!("{title} {count} ");
    let rule = "─".repeat(width.saturating_sub(head.width()));
    Line::from(vec![
        Span::styled(
            title.to_owned(),
            Style::new().fg(Color::Gray).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {count} "), dim),
        Span::styled(rule, dim),
    ])
}

/// git's relative date, such as "3 hours ago" or "1 year, 2 months ago", as "3h" or "1y".
pub fn short_age(age: &str) -> String {
    let mut words = age.split_whitespace();
    let (Some(number), Some(unit)) = (words.next(), words.next()) else {
        return age.to_owned();
    };
    let unit = match unit.trim_end_matches(',') {
        u if u.starts_with("second") => "s",
        u if u.starts_with("minute") => "m",
        u if u.starts_with("hour") => "h",
        u if u.starts_with("day") => "d",
        u if u.starts_with("week") => "w",
        u if u.starts_with("month") => "mo",
        u if u.starts_with("year") => "y",
        _ => return age.to_owned(),
    };
    format!("{number}{unit}")
}

/// A scrollbar thumb over the pane's right border, which is the column just right of `area`,
/// when `rows` don't fit.
fn scrollbar(frame: &mut Frame, area: Rect, rows: usize, top: usize, focused: bool) {
    let height = area.height as usize;
    if height == 0 || rows <= height {
        return;
    }
    let thumb = (height * height / rows).max(1);
    let start = top.min(rows - height) * (height - thumb) / (rows - height);
    let color = if focused {
        crate::theme::accent()
    } else {
        Color::Gray
    };
    for y in start..start + thumb {
        if let Some(cell) = frame
            .buffer_mut()
            .cell_mut((area.right(), area.y + y as u16))
        {
            cell.set_symbol("┃").set_fg(color);
        }
    }
}

/// Every file under `root` as a relative path, respecting .gitignore. Dotfiles are included,
/// since `.github/ci.yml` and the like are worth finding.
// ponytail: walks on each Ctrl+P. Cache and watch if a huge repo makes this feel slow.
pub fn all_files(root: &Path) -> Vec<String> {
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git");
    let mut files: Vec<String> = walk
        .build()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            entry
                .path()
                .strip_prefix(root)
                .ok()
                .map(|path| path.display().to_string())
        })
        .take(MAX_LISTED_FILES)
        .collect();
    files.sort();
    files
}

/// Joins a typed relative path onto `base`, refusing anything that could leave it.
pub fn safe_join(base: &Path, input: &str) -> Result<PathBuf, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("name is empty".to_owned());
    }
    let relative = Path::new(input);
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("use a plain relative name, without .. or a leading /".to_owned());
    }
    Ok(base.join(relative))
}

/// Number of entries inside a folder, including hidden and ignored ones.
pub fn count_inside(dir: &Path) -> usize {
    WalkBuilder::new(dir)
        .standard_filters(false)
        .build()
        .flatten()
        .count()
        .saturating_sub(1)
}

/// Deletes a file or folder. A symlink is removed itself, never what it points to.
pub fn delete(path: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

impl FileTree {
    pub fn new(root: PathBuf) -> FileTree {
        let mut tree = FileTree {
            root,
            rows: Vec::new(),
            selected: 0,
            top: 0,
            follow: true,
            show_hidden: true,
            icons: nerd_font(),
            active: None,
            expanded: BTreeSet::new(),
            seen: HashMap::new(),
            area: Rect::default(),
            changes: HashMap::new(),
            changed_dirs: HashSet::new(),
        };
        tree.refresh();
        tree
    }

    /// Rebuilds the visible rows, keeping the selection on the same path if it still exists.
    pub fn refresh(&mut self) {
        let keep = self.rows.get(self.selected).map(|row| row.path.clone());
        self.rows.clear();
        self.seen.clear();
        let root = self.root.clone();
        self.add_children(&root, 0, false);
        self.selected = keep
            .and_then(|path| self.rows.iter().position(|row| row.path == path))
            .unwrap_or(self.selected)
            .min(self.rows.len().saturating_sub(1));
    }

    /// Lists `dir`'s children, and those of its open folders. Everything in an ignored folder
    /// counts as ignored: walking from inside it, git's rules don't say so.
    fn add_children(&mut self, dir: &Path, depth: usize, in_ignored: bool) {
        self.seen.insert(dir.to_path_buf(), modified(dir));
        for (path, name, is_dir, ignored) in list_dir(dir, self.show_hidden) {
            let open = is_dir && self.expanded.contains(&path);
            let ignored = ignored || in_ignored;
            self.rows.push(Row {
                path: path.clone(),
                name,
                depth,
                is_dir,
                ignored,
            });
            if open {
                self.add_children(&path, depth + 1, ignored);
            }
        }
    }

    /// Called once a second. Returns whether the tree changed.
    pub fn check_disk(&mut self) -> bool {
        let changed = self.seen.iter().any(|(dir, seen)| modified(dir) != *seen);
        if changed {
            self.refresh();
        }
        changed
    }

    /// Updates the git marks. Returns whether anything changed.
    pub fn set_changes(&mut self, changes: HashMap<PathBuf, Change>) -> bool {
        if changes == self.changes {
            return false;
        }
        self.changed_dirs = changes
            .keys()
            .flat_map(|path| {
                path.ancestors()
                    .skip(1)
                    .take_while(|dir| dir.starts_with(&self.root) && *dir != self.root)
                    .map(Path::to_path_buf)
            })
            .collect();
        self.changes = changes;
        true
    }

    /// Notes the file the editor shows, revealing it when it changes.
    pub fn set_active(&mut self, path: Option<&Path>) {
        if path == self.active.as_deref() {
            return;
        }
        self.active = path.map(Path::to_path_buf);
        if let Some(path) = path {
            self.reveal(path);
        }
    }

    /// Selects a path, expanding the folders above it.
    pub fn reveal(&mut self, path: &Path) {
        self.follow = true;
        for parent in path.ancestors().skip(1) {
            if parent == self.root || !parent.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(parent.to_path_buf());
        }
        self.refresh();
        if let Some(index) = self.rows.iter().position(|row| row.path == path) {
            self.selected = index;
        }
    }

    /// Folder that new files should go into: the selected one, or the selected file's parent.
    pub fn target_dir(&self) -> PathBuf {
        match self.rows.get(self.selected) {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => row
                .path
                .parent()
                .map_or_else(|| self.root.clone(), Path::to_path_buf),
            None => self.root.clone(),
        }
    }

    fn toggle(&mut self, index: usize) {
        let path = self.rows[index].path.clone();
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.refresh();
    }

    pub fn on_key(&mut self, key: KeyEvent) -> FilesCmd {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return FilesCmd::None;
        }
        self.follow = true;
        let last = self.rows.len().saturating_sub(1);
        let page = (self.area.height as usize).max(1);
        let code = match key.code {
            KeyCode::Char('k') => KeyCode::Up,
            KeyCode::Char('j') => KeyCode::Down,
            KeyCode::Char('h') => KeyCode::Left,
            KeyCode::Char('l') => KeyCode::Right,
            code => code,
        };
        match code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(page),
            KeyCode::PageDown => self.selected = (self.selected + page).min(last),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = last,
            KeyCode::Char('.') => {
                self.show_hidden = !self.show_hidden;
                self.refresh();
            }
            KeyCode::Char('R') => self.refresh(),
            KeyCode::Char('n') => return FilesCmd::NewFile(self.target_dir()),
            KeyCode::Char('N') => return FilesCmd::NewDir(self.target_dir()),
            _ => {}
        }
        let Some(row) = self.rows.get(self.selected) else {
            return FilesCmd::None;
        };
        let (path, is_dir, depth) = (row.path.clone(), row.is_dir, row.depth);
        match code {
            KeyCode::Enter if !is_dir => return FilesCmd::Open(path),
            KeyCode::Enter => self.toggle(self.selected),
            KeyCode::Right if is_dir && !self.expanded.contains(&path) => {
                self.toggle(self.selected)
            }
            KeyCode::Right if is_dir => self.selected = (self.selected + 1).min(last),
            KeyCode::Left if is_dir && self.expanded.contains(&path) => self.toggle(self.selected),
            KeyCode::Left if depth > 0 => {
                // Jump up to the parent folder.
                if let Some(parent) = (0..self.selected)
                    .rev()
                    .find(|&i| self.rows[i].depth < depth)
                {
                    self.selected = parent;
                }
            }
            KeyCode::Char('r') => return FilesCmd::Rename(path),
            KeyCode::Char('d') | KeyCode::Delete => return FilesCmd::Delete(path),
            _ => {}
        }
        FilesCmd::None
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) -> FilesCmd {
        let bottom = self.rows.len().saturating_sub(self.area.height as usize);
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.follow = false;
                self.top = self.top.saturating_sub(3);
            }
            MouseEventKind::ScrollDown => {
                self.follow = false;
                self.top = (self.top + 3).min(bottom);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.top + mouse.row.saturating_sub(self.area.y) as usize;
                if index < self.rows.len() && mouse.row >= self.area.y {
                    self.selected = index;
                    if self.rows[index].is_dir {
                        self.toggle(index);
                    } else {
                        return FilesCmd::Open(self.rows[index].path.clone());
                    }
                }
            }
            _ => {}
        }
        FilesCmd::None
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        self.area = area;
        if self.rows.is_empty() {
            let text = Paragraph::new("Empty folder.").style(Style::new().fg(Color::DarkGray));
            return frame.render_widget(text, area);
        }
        let height = area.height as usize;
        let width = area.width as usize;
        if self.follow {
            self.top = self.top.min(self.selected);
            self.top = self.top.max((self.selected + 1).saturating_sub(height));
        }
        self.top = self.top.min(self.rows.len().saturating_sub(height));
        let dim = Style::new().fg(Color::DarkGray);
        let lines: Vec<Line> = (self.rows.iter().enumerate())
            .skip(self.top)
            .take(height)
            .map(|(index, row)| {
                let open = row.is_dir && self.expanded.contains(&row.path);
                let active = self.active.as_ref() == Some(&row.path);
                // Dimmed text wouldn't show on the open file's gray background.
                let dimmed = row.ignored && !active;
                let chevron = match (row.is_dir, open) {
                    (true, true) => "▾ ",
                    (true, false) => "▸ ",
                    _ => "  ",
                };
                let mut spans = vec![
                    Span::styled("│ ".repeat(row.depth), dim),
                    Span::styled(chevron, Style::new().fg(Color::Gray)),
                ];
                if self.icons {
                    let (icon, color) = icon(&row.name, row.is_dir, open);
                    let color = if dimmed { Color::DarkGray } else { color };
                    spans.push(Span::styled(format!("{icon} "), Style::new().fg(color)));
                }
                let (mark, color) = match self.changes.get(&row.path) {
                    Some(Change::Modified) => ("M", Some(Color::Yellow)),
                    Some(Change::Added) => ("A", Some(Color::Green)),
                    None if self.changed_dirs.contains(&row.path) => ("•", Some(Color::Yellow)),
                    None => ("", None),
                };
                let color = match color {
                    Some(color) => color,
                    None if dimmed => Color::DarkGray,
                    None if row.is_dir => Color::Blue,
                    None => Color::Reset,
                };
                let used: usize = spans.iter().map(Span::width).sum();
                let room = width.saturating_sub(used + mark.width() + 1);
                let name = fit(&row.name, room);
                let gap = width.saturating_sub(used + name.width() + mark.width());
                spans.push(Span::styled(name, Style::new().fg(color)));
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(mark, Style::new().fg(color)));
                if index == self.selected {
                    let style = selected_style(focused);
                    spans = spans.into_iter().map(|span| span.style(style)).collect();
                } else if active {
                    let style = Style::new().bg(Color::DarkGray);
                    spans = spans
                        .into_iter()
                        .map(|span| span.patch_style(style))
                        .collect();
                }
                Line::from(spans)
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
        scrollbar(frame, area, self.rows.len(), self.top, focused);
    }
}

fn selected_style(focused: bool) -> Style {
    if focused {
        Style::new().bg(crate::theme::accent()).fg(Color::Black)
    } else {
        Style::new().add_modifier(Modifier::REVERSED)
    }
}

/// A scrolling list for the Changes and History tabs. Each row has a key: a path, a commit,
/// or nothing for rows that can't be opened.
#[derive(Default)]
pub struct List {
    pub rows: Vec<(Line<'static>, String)>,
    pub selected: usize,
    top: usize,
    area: Rect,
}

impl List {
    /// Replaces the rows, keeping the selection on the same key if it is still there.
    pub fn set_rows(&mut self, rows: Vec<(Line<'static>, String)>) {
        let keep = self.selected_key().map(str::to_owned);
        self.rows = rows;
        self.selected = keep
            .and_then(|key| self.rows.iter().position(|(_, row)| *row == key))
            .unwrap_or(self.selected)
            .min(self.rows.len().saturating_sub(1));
        self.settle(true);
    }

    /// Moves the selection off a row that can't be opened, such as a section's title: to the
    /// nearest one that can, `forward` first.
    fn settle(&mut self, forward: bool) {
        if self.rows.is_empty() {
            return;
        }
        let can_open = |index: &usize| !self.rows[*index].1.is_empty();
        let ahead = (self.selected..self.rows.len()).find(can_open);
        let behind = (0..=self.selected).rev().find(can_open);
        let nearest = match forward {
            true => ahead.or(behind),
            false => behind.or(ahead),
        };
        self.selected = nearest.unwrap_or(self.selected);
    }

    pub fn selected_key(&self) -> Option<&str> {
        let (_, key) = self.rows.get(self.selected)?;
        (!key.is_empty()).then_some(key.as_str())
    }

    /// Moves the selection. Returns whether the key was a move.
    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        let last = self.rows.len().saturating_sub(1);
        let page = (self.area.height as usize).max(1);
        let (selected, forward) = match key.code {
            KeyCode::Up => (self.selected.saturating_sub(1), false),
            KeyCode::Down => ((self.selected + 1).min(last), true),
            KeyCode::PageUp => (self.selected.saturating_sub(page), false),
            KeyCode::PageDown => ((self.selected + page).min(last), true),
            KeyCode::Home => (0, true),
            KeyCode::End => (last, false),
            _ => return false,
        };
        self.selected = selected;
        self.settle(forward);
        true
    }

    /// The wheel moves the selection. Returns whether a row was clicked.
    pub fn on_mouse(&mut self, mouse: MouseEvent) -> bool {
        let last = self.rows.len().saturating_sub(1);
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.selected = self.selected.saturating_sub(3);
                self.settle(false);
            }
            MouseEventKind::ScrollDown => {
                self.selected = (self.selected + 3).min(last);
                self.settle(true);
            }
            MouseEventKind::Down(MouseButton::Left) if mouse.row >= self.area.y => {
                let index = self.top + (mouse.row - self.area.y) as usize;
                if index < self.rows.len() && !self.rows[index].1.is_empty() {
                    self.selected = index;
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    /// Draws the rows, or `empty` in grey if there are none.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool, empty: &str) {
        self.area = area;
        if self.rows.is_empty() {
            let text = Paragraph::new(empty).style(Style::new().fg(Color::DarkGray));
            frame.render_widget(text, area);
            return;
        }
        let height = area.height as usize;
        self.top = self
            .top
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(height));
        let lines: Vec<Line> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.top)
            .take(height)
            .map(|(index, (line, _))| {
                if index == self.selected {
                    let text: String = line
                        .spans
                        .iter()
                        .map(|span| span.content.as_ref())
                        .collect();
                    Line::styled(text, selected_style(focused))
                } else {
                    line.clone()
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
        scrollbar(frame, area, self.rows.len(), self.top, focused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kalipso-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(tree: &FileTree) -> Vec<&str> {
        tree.rows.iter().map(|row| row.name.as_str()).collect()
    }

    fn press(tree: &mut FileTree, code: KeyCode) -> FilesCmd {
        tree.on_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn tree_lists_folders_first_and_dims_ignored_files_until_hidden() {
        let dir = temp_dir("list");
        fs::create_dir(dir.join("src")).unwrap();
        fs::create_dir(dir.join("target")).unwrap();
        fs::write(dir.join("src/main.rs"), "").unwrap();
        fs::write(dir.join("zeta.txt"), "").unwrap();
        fs::write(dir.join(".gitignore"), "target\n").unwrap();
        fs::write(dir.join("Alpha.txt"), "").unwrap();

        fs::create_dir(dir.join(".git")).unwrap();
        fs::create_dir(dir.join("target/debug")).unwrap();

        let mut tree = FileTree::new(dir.clone());
        assert_eq!(
            names(&tree),
            ["src", "target", ".gitignore", "Alpha.txt", "zeta.txt"],
            ".git stays out"
        );
        let ignored: Vec<bool> = tree.rows.iter().map(|row| row.ignored).collect();
        assert_eq!(ignored, [false, true, false, false, false]);

        press(&mut tree, KeyCode::Down);
        press(&mut tree, KeyCode::Char('l'));
        assert_eq!(names(&tree)[2], "debug");
        assert!(tree.rows[2].ignored, "inside an ignored folder");
        press(&mut tree, KeyCode::Char('h'));
        press(&mut tree, KeyCode::Char('k'));

        press(&mut tree, KeyCode::Right);
        assert_eq!(names(&tree)[..3], ["src", "main.rs", "target"]);
        press(&mut tree, KeyCode::Char('j'));
        assert!(
            matches!(press(&mut tree, KeyCode::Enter), FilesCmd::Open(p) if p.ends_with("src/main.rs"))
        );
        press(&mut tree, KeyCode::Left);
        assert_eq!(tree.selected, 0, "Left jumps to the parent folder");
        press(&mut tree, KeyCode::Left);
        assert_eq!(names(&tree)[..2], ["src", "target"]);

        press(&mut tree, KeyCode::Char('.'));
        assert_eq!(names(&tree), ["src", "Alpha.txt", "zeta.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn check_disk_notices_new_files_in_expanded_folders_and_keeps_selection() {
        let dir = temp_dir("watch");
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("b.txt"), "").unwrap();
        let mut tree = FileTree::new(dir.clone());
        press(&mut tree, KeyCode::Down);
        assert_eq!(tree.rows[tree.selected].name, "b.txt");
        assert!(!tree.check_disk());

        // Directory mtimes can have coarse resolution, so age the recorded time first.
        tree.seen.insert(dir.clone(), Some(SystemTime::UNIX_EPOCH));
        fs::write(dir.join("a.txt"), "").unwrap();
        assert!(tree.check_disk());
        assert_eq!(names(&tree), ["sub", "a.txt", "b.txt"]);
        assert_eq!(
            tree.rows[tree.selected].name, "b.txt",
            "selection follows the path"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_wheel_scrolls_past_the_selection_and_keys_bring_it_back() {
        use ratatui::{Terminal, backend::TestBackend};
        let dir = temp_dir("wheel");
        for i in 0..20 {
            fs::write(dir.join(format!("file-with-a-long-name-{i:02}.txt")), "").unwrap();
        }
        let mut tree = FileTree::new(dir.clone());
        let mut terminal = Terminal::new(TestBackend::new(16, 6)).unwrap();
        let mut draw = |tree: &mut FileTree| {
            let area = Rect::new(0, 0, 15, 5);
            terminal.draw(|frame| tree.draw(frame, area, true)).unwrap();
            let buffer = terminal.backend().buffer();
            let row = |y| (0..16).map(|x| buffer[(x, y)].symbol()).collect::<String>();
            (row(0), row(4))
        };
        draw(&mut tree);
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        for _ in 0..10 {
            tree.on_mouse(wheel);
        }
        let (top, bottom) = draw(&mut tree);
        assert_eq!(top, "  file-with-a…  ", "names are cut to fit");
        assert_eq!(bottom, "  file-with-a… ┃", "the thumb reaches the bottom");
        assert_eq!(tree.top, 15, "stops at the end");
        press(&mut tree, KeyCode::Down);
        draw(&mut tree);
        assert_eq!(tree.top, 1, "a key scrolls back to the selection");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn all_files_finds_nested_and_dot_files_but_not_ignored_ones() {
        let dir = temp_dir("all");
        fs::create_dir_all(dir.join("src/deep")).unwrap();
        fs::create_dir_all(dir.join(".github")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::write(dir.join(".gitignore"), "target\n").unwrap();
        fs::write(dir.join("src/deep/a.rs"), "").unwrap();
        fs::write(dir.join(".github/ci.yml"), "").unwrap();
        fs::write(dir.join(".git/config"), "").unwrap();
        fs::write(dir.join("target/out"), "").unwrap();
        assert_eq!(
            all_files(&dir),
            [".github/ci.yml", ".gitignore", "src/deep/a.rs"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn safe_join_refuses_paths_that_leave_the_base() {
        let base = Path::new("/project");
        assert_eq!(
            safe_join(base, "a/b.txt").unwrap(),
            Path::new("/project/a/b.txt")
        );
        for bad in ["", "  ", "/etc/passwd", "../x", "a/../../x", "a/./b/.."] {
            assert!(safe_join(base, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn deleting_a_symlink_keeps_its_target() {
        let dir = temp_dir("delete");
        let target = dir.join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.txt"), "").unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        delete(&link).unwrap();
        assert!(!link.exists());
        assert!(target.join("keep.txt").exists());
        assert_eq!(count_inside(&target), 1);
        delete(&target).unwrap();
        assert!(!target.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
