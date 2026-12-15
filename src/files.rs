use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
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
use crate::ui::Clicks;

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
    /// To the Trash, or for good.
    Delete {
        paths: Vec<PathBuf>,
        trash: bool,
    },
    Paste {
        sources: Vec<PathBuf>,
        cut: bool,
        dir: PathBuf,
    },
    Duplicate(Vec<PathBuf>),
    /// Dragged onto a folder.
    Move(Vec<PathBuf>, PathBuf),
    CopyPath {
        paths: Vec<PathBuf>,
        absolute: bool,
    },
    /// Open the folder in the system's file manager.
    Reveal(PathBuf),
    /// A terminal tab in the folder.
    Terminal(PathBuf),
    /// A right-click at this column and row.
    Menu(u16, u16),
    Message(String),
}

pub struct FileTree {
    pub root: PathBuf,
    pub rows: Vec<Row>,
    /// The cursor's row. `rows.len()` when nothing is selected, after a click below the rows,
    /// so new files and pastes go to the project root.
    pub selected: usize,
    /// Rows picked with Space, Shift or Ctrl+click, by path so they survive a refresh. When
    /// there are any, commands act on them instead of the cursor's row.
    picked: BTreeSet<PathBuf>,
    /// What Ctrl+C or Ctrl+X took, and whether it was cut. Cut rows are drawn faded.
    pub clip: Vec<PathBuf>,
    pub cut: bool,
    /// The row the left button went down on, which a release on it opens.
    pressed: Option<usize>,
    /// The files clicked, for a double click to rename one.
    clicks: Clicks<PathBuf>,
    /// While dragging, the folder a release would move the rows into.
    drop: Option<PathBuf>,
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

/// Moves paths to the system's Trash. Tests delete them instead, so the real Trash stays clean.
pub fn to_trash(paths: &[PathBuf]) -> Result<(), String> {
    if cfg!(test) {
        return (paths.iter().try_for_each(|path| delete(path))).map_err(|err| err.to_string());
    }
    let trash = ::trash::TrashContext::default();
    // On macOS the default asks Finder, which needs permission to be controlled, and fails over
    // SSH. This way needs none, but Finder can't "Put Back"; the files can be dragged back out.
    #[cfg(target_os = "macos")]
    let trash = {
        use ::trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut trash = trash;
        trash.set_delete_method(DeleteMethod::NsFileManager);
        trash
    };
    trash.delete_all(paths).map_err(|err| err.to_string())
}

/// Where a copy of `name` can go in `dir`: the name itself if it's free, else "a copy.txt",
/// "a copy 2.txt" and so on. A folder's name keeps its dots.
pub fn free_name(dir: &Path, name: &OsStr, is_dir: bool) -> PathBuf {
    let taken = |path: &Path| fs::symlink_metadata(path).is_ok();
    let path = dir.join(name);
    if !taken(&path) {
        return path;
    }
    let name = Path::new(name);
    let (stem, ext) = match (is_dir, name.file_stem(), name.extension()) {
        (false, Some(stem), Some(ext)) => (stem, format!(".{}", ext.to_string_lossy())),
        _ => (name.as_os_str(), String::new()),
    };
    let stem = stem.to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem} copy{ext}")),
            n => dir.join(format!("{stem} copy {n}{ext}")),
        })
        .find(|path| !taken(path))
        .expect("a free name")
}

/// Copies a file, or a folder with everything inside. A symlink is copied as a link.
pub fn copy_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(src)?.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(src)?, dst);
    }
    if !src.is_dir() {
        return fs::copy(src, dst).map(drop);
    }
    fs::create_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        copy_all(&entry.path(), &dst.join(entry.file_name()))?;
    }
    Ok(())
}

/// Copies or moves `sources` into `dir`, adding each source and where it went to `done`. A
/// copy gets a free name, as VS Code does, but a move never replaces anything. Stops at the
/// first failure; what came before it stays done.
pub fn paste(
    sources: &[PathBuf],
    dir: &Path,
    cut: bool,
    done: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    for src in sources {
        let name = src.file_name().ok_or("Can't paste the project root")?;
        let shown = name.to_string_lossy();
        // Pasting a folder onto itself makes a copy beside it.
        let dir = match src.parent() {
            Some(parent) if dir == src => parent,
            _ => dir,
        };
        if dir.starts_with(src) {
            return Err(format!("Can't put {shown} inside itself"));
        }
        let failed = |err: std::io::Error| format!("{shown}: {err}");
        let dest = if cut {
            if src.parent() == Some(dir) {
                continue;
            }
            let dest = dir.join(name);
            if fs::symlink_metadata(&dest).is_ok() {
                return Err(format!("{shown} is already there"));
            }
            match fs::rename(src, &dest) {
                Err(err) if err.kind() == ErrorKind::CrossesDevices => {
                    copy_all(src, &dest).and_then(|()| delete(src))
                }
                moved => moved,
            }
            .map_err(failed)?;
            dest
        } else {
            let dest = free_name(dir, name, src.is_dir());
            copy_all(src, &dest).map_err(failed)?;
            dest
        };
        done.push((src.clone(), dest));
    }
    Ok(())
}

impl FileTree {
    pub fn new(root: PathBuf) -> FileTree {
        let mut tree = FileTree {
            root,
            rows: Vec::new(),
            selected: 0,
            picked: BTreeSet::new(),
            clip: Vec::new(),
            cut: false,
            pressed: None,
            clicks: Clicks::default(),
            drop: None,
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
        let nothing = !self.rows.is_empty() && self.selected >= self.rows.len();
        let keep = self.rows.get(self.selected).map(|row| row.path.clone());
        self.rows.clear();
        self.seen.clear();
        let root = self.root.clone();
        self.add_children(&root, 0, false);
        self.selected = match nothing {
            true => self.rows.len(),
            false => keep
                .and_then(|path| self.rows.iter().position(|row| row.path == path))
                .unwrap_or(self.selected)
                .min(self.rows.len().saturating_sub(1)),
        };
        let shown: HashSet<&PathBuf> = self.rows.iter().map(|row| &row.path).collect();
        self.picked.retain(|path| shown.contains(path));
    }

    /// What commands act on: the picked rows, or else the cursor's.
    pub fn targets(&self) -> Vec<PathBuf> {
        if !self.picked.is_empty() {
            return self.picked.iter().cloned().collect();
        }
        let row = self.rows.get(self.selected);
        row.map(|row| row.path.clone()).into_iter().collect()
    }

    /// Where the cursor's row is on the screen, if it shows, for a prompt to open beside it.
    pub fn selected_rect(&self) -> Option<Rect> {
        let row = self.selected.checked_sub(self.top)?;
        (self.selected < self.rows.len() && row < self.area.height as usize)
            .then(|| Rect::new(self.area.x, self.area.y + row as u16, self.area.width, 1))
    }

    /// Ctrl+C or Ctrl+X: remembers the targets for Ctrl+V.
    fn take(&mut self, cut: bool) -> FilesCmd {
        let paths = self.targets();
        if paths.is_empty() {
            return FilesCmd::None;
        }
        let what = match (cut, paths.len()) {
            (true, 1) => "Cut 1 item".to_owned(),
            (true, n) => format!("Cut {n} items"),
            (false, 1) => "Copied 1 item".to_owned(),
            (false, n) => format!("Copied {n} items"),
        };
        self.clip = paths;
        self.cut = cut;
        FilesCmd::Message(format!("{what}. Ctrl+V pastes into the selected folder."))
    }

    /// Ctrl+V: what was copied or cut, into the selected folder or the selected file's.
    pub fn paste_here(&self) -> FilesCmd {
        if self.clip.is_empty() {
            return FilesCmd::Message("Nothing to paste: copy or cut files first.".to_owned());
        }
        FilesCmd::Paste {
            sources: self.clip.clone(),
            cut: self.cut,
            dir: self.target_dir(),
        }
    }

    /// Folds every folder, keeping the cursor on the top-level row it was under.
    fn collapse_all(&mut self) {
        let top = (self.rows.get(self.selected)).and_then(|row| {
            (row.path.ancestors()).find(|path| path.parent() == Some(self.root.as_path()))
        });
        let top = top.map(Path::to_path_buf);
        self.expanded.clear();
        self.refresh();
        if let Some(index) = top.and_then(|top| self.rows.iter().position(|row| row.path == top)) {
            self.selected = index;
        }
    }

    /// The row at screen row `y`, if there's one, and whether `y` is in the pane below them all.
    fn row_at(&self, y: u16) -> (Option<usize>, bool) {
        let inside = y >= self.area.y && y < self.area.bottom();
        let index = inside.then(|| self.top + (y - self.area.y) as usize);
        let row = index.filter(|&index| index < self.rows.len());
        (row, index.is_some() && row.is_none())
    }

    /// The folder a drag would drop into over `row`: the row if it's a folder, else its
    /// folder, or the project root below the rows.
    fn drop_dir(&self, row: Option<usize>) -> PathBuf {
        match row.map(|index| &self.rows[index]) {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => (row.path.parent()).map_or_else(|| self.root.clone(), Path::to_path_buf),
            None => self.root.clone(),
        }
    }

    /// The folder a drop at screen row `y` goes into, as for a drag inside the tree.
    pub fn drop_dir_at(&self, y: u16) -> PathBuf {
        self.drop_dir(self.row_at(y).0)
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
        if key.modifiers.contains(KeyModifiers::ALT) {
            return FilesCmd::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => return self.take(false),
                KeyCode::Char('x') => return self.take(true),
                KeyCode::Char('v') => return self.paste_here(),
                KeyCode::Char('a') => {
                    self.picked = self.rows.iter().map(|row| row.path.clone()).collect();
                }
                _ => {}
            }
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
        let before = self.selected;
        match code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1).min(last),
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
            KeyCode::Char('C') => self.collapse_all(),
            KeyCode::Esc => {
                self.picked.clear();
                if self.cut {
                    self.clip.clear();
                }
            }
            KeyCode::Char('n') => return FilesCmd::NewFile(self.target_dir()),
            KeyCode::Char('N') => return FilesCmd::NewDir(self.target_dir()),
            KeyCode::Char('p') => return self.paste_here(),
            KeyCode::Char('O') => return FilesCmd::Reveal(self.target_dir()),
            KeyCode::Char('t') => return FilesCmd::Terminal(self.target_dir()),
            _ => {}
        }
        // Shift picks the rows it moves over.
        if self.selected != before
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(code, KeyCode::Up | KeyCode::Down)
        {
            let (from, to) = (before.min(self.selected), before.max(self.selected));
            self.picked.extend(
                self.rows[from..=to.min(last)]
                    .iter()
                    .map(|row| row.path.clone()),
            );
        }
        let targets = self.targets();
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
            KeyCode::Char(' ') => {
                if !self.picked.remove(&path) {
                    self.picked.insert(path);
                }
                self.selected = (self.selected + 1).min(last);
            }
            KeyCode::Char('r') | KeyCode::F(2) => return FilesCmd::Rename(path),
            KeyCode::Char('d') | KeyCode::Delete => {
                let trash = !key.modifiers.contains(KeyModifiers::SHIFT);
                return FilesCmd::Delete {
                    paths: targets,
                    trash,
                };
            }
            KeyCode::Char('c') => return self.take(false),
            KeyCode::Char('x') => return self.take(true),
            KeyCode::Char('D') => return FilesCmd::Duplicate(targets),
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                let absolute = code == KeyCode::Char('Y');
                return FilesCmd::CopyPath {
                    paths: targets,
                    absolute,
                };
            }
            _ => {}
        }
        FilesCmd::None
    }

    /// The wheel scrolls. A click selects a row, Ctrl+click picks it too, and Shift+click picks
    /// every row from the cursor. Releasing where the button went down opens the row; releasing
    /// on another one moves the selection into its folder. A right-click asks for the menu.
    pub fn on_mouse(&mut self, mouse: MouseEvent) -> FilesCmd {
        let bottom = self.rows.len().saturating_sub(self.area.height as usize);
        let (row, below) = self.row_at(mouse.row);
        let ctrl = mouse.modifiers.contains(KeyModifiers::CONTROL);
        let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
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
                self.drop = None;
                self.pressed = None;
                let Some(index) = row else {
                    if below {
                        self.picked.clear();
                        self.selected = self.rows.len();
                    }
                    return FilesCmd::None;
                };
                let path = self.rows[index].path.clone();
                if ctrl {
                    if self.picked.is_empty() {
                        self.picked
                            .extend(self.rows.get(self.selected).map(|r| r.path.clone()));
                    }
                    if !self.picked.remove(&path) {
                        self.picked.insert(path);
                    }
                } else if shift && self.selected < self.rows.len() {
                    let (from, to) = (self.selected.min(index), self.selected.max(index));
                    self.picked = self.rows[from..=to]
                        .iter()
                        .map(|r| r.path.clone())
                        .collect();
                } else {
                    // Picked rows stay picked until the release, so they can be dragged.
                    if !self.picked.contains(&path) {
                        self.picked.clear();
                    }
                    self.pressed = Some(index);
                }
                self.selected = index;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some(pressed) = self.pressed else {
                    return FilesCmd::None;
                };
                // On the top or bottom row, or past it, each move scrolls a row.
                // ponytail: no timer, so a resting mouse doesn't scroll; the wheel does.
                if mouse.row <= self.area.y {
                    self.top = self.top.saturating_sub(1);
                    self.follow = false;
                } else if mouse.row + 1 >= self.area.bottom() {
                    self.top = (self.top + 1).min(bottom);
                    self.follow = false;
                }
                let (row, below) = self.row_at(mouse.row);
                if (row != Some(pressed) || self.drop.is_some()) && (row.is_some() || below) {
                    self.drop = Some(self.drop_dir(row));
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(pressed) = self.pressed.take() else {
                    return FilesCmd::None;
                };
                if let Some(dir) = self.drop.take() {
                    // Not where it already is, and not into itself.
                    let paths: Vec<PathBuf> = (self.targets().into_iter())
                        .filter(|path| path.parent() != Some(dir.as_path()))
                        .filter(|path| !dir.starts_with(path))
                        .collect();
                    return match paths.is_empty() {
                        true => FilesCmd::None,
                        false => FilesCmd::Move(paths, dir),
                    };
                }
                if row == Some(pressed) {
                    self.picked.clear();
                    let path = self.rows[pressed].path.clone();
                    if self.rows[pressed].is_dir {
                        self.toggle(pressed);
                    } else if self.clicks.double(path.clone()) {
                        return FilesCmd::Rename(path);
                    } else {
                        return FilesCmd::Open(path);
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if let Some(index) = row {
                    if !self.picked.contains(&self.rows[index].path) {
                        self.picked.clear();
                    }
                    self.selected = index;
                } else if below {
                    self.picked.clear();
                    self.selected = self.rows.len();
                }
                return FilesCmd::Menu(mouse.column, mouse.row);
            }
            _ => {}
        }
        FilesCmd::None
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        self.area = area;
        if self.rows.is_empty() {
            let text = Paragraph::new("Empty folder.").style(Style::new().fg(crate::theme::MUTED));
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
                let mut name_style = Style::new().fg(color);
                if self.cut && self.clip.contains(&row.path) {
                    name_style = Style::new()
                        .fg(crate::theme::MUTED)
                        .add_modifier(Modifier::ITALIC);
                }
                if self.drop.as_ref() == Some(&row.path) {
                    name_style = Style::new()
                        .fg(crate::theme::accent())
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
                }
                let used: usize = spans.iter().map(Span::width).sum();
                let room = width.saturating_sub(used + mark.width() + 1);
                let name = fit(&row.name, room);
                let gap = width.saturating_sub(used + name.width() + mark.width());
                spans.push(Span::styled(name, name_style));
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(mark, Style::new().fg(color)));
                if index == self.selected {
                    let style = selected_style(focused);
                    spans = spans.into_iter().map(|span| span.style(style)).collect();
                } else if self.picked.contains(&row.path) {
                    let style = Style::new().fg(Color::Black).bg(Color::Gray);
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
            let text = Paragraph::new(empty).style(Style::new().fg(crate::theme::MUTED));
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
#[path = "../tests/unit/files.rs"]
mod tests;
