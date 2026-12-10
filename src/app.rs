use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::Frame;
use ratatui::buffer::Buffer as ScreenBuffer;
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::changes;
use crate::claude;
use crate::commands::{self, Action, Command, Place, Popover};
use crate::editor::{
    self, Buffer, Doc, Editor, EditorCmd, Proposal, SELECTED, col_to_display, render_line,
};
use crate::files::{self, FileTree, FilesCmd, safe_join};
use crate::git::{self, Ref};
use crate::graph;
use crate::ide::{self, Ide};
use crate::lsp::{self, LspEvent, SERVERS, Servers};
use crate::market;
use crate::search;
use crate::stats;
use crate::term::{self, Kind, Terminals};
use crate::theme;
use crate::update;

const MAX_SEARCH_HITS: usize = 1000;
/// Seconds between checks of git's state.
const GIT_CHECK_EVERY: u32 = 2;
/// The tabs of the Files pane, and the indexes of the git ones.
const LEFT_TABS: [&str; 3] = ["Files", "Changes", "History"];
pub const CHANGES: usize = 1;
pub const HISTORY: usize = 2;
/// Commits the History tab reads at a time.
const HISTORY_PAGE: usize = 1000;
/// The first choice of the Changes tab's `b`, back to what isn't committed yet.
const UNCOMMITTED: &str = "Uncommitted changes";
/// Seconds without input before an update is offered, so a popup doesn't catch keys meant for a pane.
const OFFER_UPDATE_WHEN_IDLE: u32 = 10;
/// Columns a pane keeps when the border beside it is dragged.
const MIN_PANE_WIDTH: u16 = 10;

// The popovers' settings, as their rows read. A row's text says what choosing it does.
const THEME: &str = "Theme: ";
const ACCENT: &str = "Accent: ";
const MODEL: &str = "Model: ";
const EFFORT: &str = "Effort: ";
const SHOW_HIDDEN: &str = "Show dotfiles and ignored files";
const AUTO_UPDATE: &str = "Check for updates every hour";
const RESET_PANES: &str = "Reset the pane sizes";
const SHOW_QUOTES: &str = "Show market quotes in the footer";
/// Followed by a release's tag.
const UPDATE_TO: &str = "Update and reopen: ";
/// Rows the tallest popover shows before it scrolls.
const POPOVER_ROWS: usize = 18;
/// Seconds before the footer's quotes move on by one, when they don't all fit.
const QUOTE_TURN: u32 = 3;
/// The most of the branch's name the footer shows.
const BRANCH_CHARS: usize = 24;
/// How old quotes are when the footer grays them out, as the requests keep failing.
const QUOTES_STALE: Duration = Duration::from_secs(3 * 60);

/// Everything the main thread reacts to. Worker threads only ever send these.
pub enum Event {
    Input(TermEvent),
    Tick,
    PtyOutput {
        id: u64,
        bytes: Vec<u8>,
    },
    PtyExit {
        id: u64,
    },
    Git(Option<git::Snapshot>),
    /// The checked-out branch, for the footer, and how many commits it is ahead of its
    /// upstream and behind it.
    Branch(Option<String>, Option<(usize, usize)>),
    History(Option<Vec<git::Commit>>),
    Lsp {
        server: usize,
        message: serde_json::Value,
    },
    LspExit {
        server: usize,
        reason: String,
    },
    SearchDone {
        query: String,
        hits: Vec<search::SearchHit>,
        more: bool,
    },
    /// A tool call from a Claude connected to the editor, for `App::on_ide` to answer.
    Ide {
        client: u64,
        call: Value,
        tool: String,
        input: Value,
    },
    IdeGone(u64),
    /// A newer release's tag.
    Update(String),
    /// The installer finished, or why it failed.
    Installed(Result<(), String>),
    /// The commits Claude wrote for the chosen changes.
    CommitPlan(Result<changes::Plan, String>),
    /// The pull request Claude wrote.
    PrDraft(Result<changes::PrDraft, String>),
    /// The Stats popover's rows from `stats::collect`.
    Stats(Vec<String>),
    /// A git action from the Changes or History tab finished, with what to tell the user.
    GitDone(Result<String, String>),
    /// `git::compare` of `head` with `base`, or `None` when it failed.
    Compared {
        base: String,
        head: String,
        comparison: Option<git::Comparison>,
    },
    /// The footer's market quotes from `market::watch`, or `None` when the request failed.
    Quotes(Option<Vec<market::Quote>>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Files,
    Editor,
    Claude,
}

impl Focus {
    const ALL: [Focus; 3] = [Focus::Files, Focus::Editor, Focus::Claude];

    fn title(self) -> &'static str {
        match self {
            Focus::Files => " 1 Files ",
            Focus::Editor => " 2 Editor ",
            Focus::Claude => " 3 Terminal ",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Where a directional move lands. The panes sit in one row.
pub fn neighbor(from: Focus, dir: Dir) -> Focus {
    match (from, dir) {
        (Focus::Files, Dir::Right) | (Focus::Claude, Dir::Left) => Focus::Editor,
        (Focus::Editor, Dir::Left) => Focus::Files,
        (Focus::Editor, Dir::Right) => Focus::Claude,
        (same, _) => same,
    }
}

/// Screen regions. A pane is an empty `Rect` when another pane is zoomed.
#[derive(Clone, Copy, Default, Debug)]
pub struct Areas {
    pub files: Rect,
    pub editor: Rect,
    pub claude: Rect,
    pub status: Rect,
}

impl Areas {
    /// `files` and `claude` are those panes' shares of the width, from 0 to 1.
    pub fn compute(area: Rect, zoomed: Option<Focus>, files: f32, claude: f32) -> Areas {
        let [main, status] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
        let mut areas = Areas {
            status,
            ..Areas::default()
        };
        if let Some(pane) = zoomed {
            *areas.get_mut(pane) = main;
            return areas;
        }
        let share = |share: f32| Constraint::Length((main.width as f32 * share).round() as u16);
        let [files, editor, claude] =
            Layout::horizontal([share(files), Constraint::Min(0), share(claude)]).areas(main);
        Areas {
            files,
            editor,
            claude,
            status,
        }
    }

    pub fn get(&self, pane: Focus) -> Rect {
        match pane {
            Focus::Files => self.files,
            Focus::Editor => self.editor,
            Focus::Claude => self.claude,
        }
    }

    fn get_mut(&mut self, pane: Focus) -> &mut Rect {
        match pane {
            Focus::Files => &mut self.files,
            Focus::Editor => &mut self.editor,
            Focus::Claude => &mut self.claude,
        }
    }

    /// Where the pane right of a border starts, if the panes on both sides are shown. A border
    /// is named by the pane whose width it changes: Files or Claude.
    fn edge(&self, border: Focus) -> Option<u16> {
        let (left, right) = match border {
            Focus::Files => (self.files, self.editor),
            _ => (self.editor, self.claude),
        };
        (!left.is_empty() && !right.is_empty()).then_some(right.x)
    }

    /// The border a press is on, and how far left of its edge, so the border doesn't jump when
    /// grabbed.
    pub fn border_at(&self, column: u16, row: u16) -> Option<(Focus, u16)> {
        [Focus::Files, Focus::Claude]
            .into_iter()
            .find_map(|border| {
                let edge = self.edge(border)?;
                let on = (edge - 1..=edge).contains(&column)
                    && (self.editor.y..self.editor.bottom()).contains(&row);
                on.then(|| (border, edge - column))
            })
    }

    pub fn pane_at(&self, column: u16, row: u16) -> Option<Focus> {
        let pos = Position::new(column, row);
        Focus::ALL
            .into_iter()
            .find(|&pane| self.get(pane).contains(pos))
    }
}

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
fn button_rows<'a>(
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

/// What to do when a popup is answered.
pub enum Then {
    NewFile(PathBuf),
    NewDir(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
    SaveAs,
    Overwrite,
    CloseDoc(usize),
    Find,
    GoToLine,
    Quit,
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
        /// For a popover, the footer button it opens above. `None` centers it.
        anchor: Option<Rect>,
    },
}

impl Modal {
    /// A text prompt with `value` selected, so typing replaces it.
    fn input(title: impl Into<String>, value: &str, then: Then) -> Modal {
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

    fn pick(title: impl Into<String>, items: Vec<String>, then: Then) -> Modal {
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

    fn popover(kind: Popover, title: String, items: Vec<String>, anchor: Option<Rect>) -> Modal {
        let mut modal = Modal::pick(title, items, Then::Popover(kind));
        if let Modal::Pick { anchor: at, .. } = &mut modal {
            *at = anchor;
        }
        modal
    }
}

/// How well `query` matches `item`, or `None` if its letters don't appear in order. Ignores
/// case, and favours runs of letters, word starts, the file name, and short items.
fn fuzzy_score(item: &str, query: &str) -> Option<i64> {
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

/// How Claude Code refers to a file, and to lines in it when some are selected.
fn mention(path: &str, selection: Option<(editor::Pos, editor::Pos)>) -> String {
    let Some((start, end)) = selection else {
        return format!("@{path}");
    };
    // A selection ending at the start of a line doesn't take that line.
    let last = if end.col == 0 { end.line - 1 } else { end.line };
    if last == start.line {
        format!("@{path}#L{}", start.line + 1)
    } else {
        format!("@{path}#L{}-{}", start.line + 1, last + 1)
    }
}

/// The checked-out branch, or `None` when HEAD is detached or this isn't a repository.
fn branch(root: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["symbolic-ref", "--short", "-q", "HEAD"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// A tool result holding `value` as JSON text, as Claude expects.
fn json_text(value: Value) -> Value {
    ide::texts(&[&value.to_string()])
}

/// `path` as a file:// URI.
fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

/// Indexes of the items matching `filter`, best first. Ties keep the original order.
fn rank(items: &[String], filter: &str) -> Vec<usize> {
    let mut scored: Vec<(i64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| fuzzy_score(item, filter).map(|score| (score, index)))
        .collect();
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    scored.into_iter().map(|(_, index)| index).collect()
}

/// What to do once a language server the user just okayed is running.
#[derive(Clone, Copy)]
enum Retry {
    Definition,
    Problems,
}

/// A mouse selection over what's on screen in the Claude pane.
struct TextSelection {
    pane: Focus,
    start: (u16, u16),
    end: (u16, u16),
    /// Set when the mouse is released. The next draw reads the text and copies it.
    copy: bool,
}

/// Highlights the text between two screen positions and returns it. It runs like text:
/// to the end of the first row, whole rows, then up to the end position.
fn read_selection(buffer: &mut ScreenBuffer, rect: Rect, a: (u16, u16), b: (u16, u16)) -> String {
    let row_col = |(x, y): (u16, u16)| {
        (
            y.clamp(rect.y, rect.bottom() - 1),
            x.clamp(rect.x, rect.right() - 1),
        )
    };
    let (a, b) = (row_col(a), row_col(b));
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let mut text = String::new();
    for row in start.0..=end.0 {
        let from = if row == start.0 { start.1 } else { rect.x };
        let to = if row == end.0 {
            end.1
        } else {
            rect.right() - 1
        };
        let mut line = String::new();
        let mut skip = 0;
        for col in from..=to {
            let cell = &mut buffer[(col, row)];
            cell.modifier.insert(SELECTED);
            if skip > 0 {
                skip -= 1; // The second half of a wide character.
                continue;
            }
            line.push_str(cell.symbol());
            skip = cell.symbol().width().saturating_sub(1);
        }
        text.push_str(line.trim_end());
        if row != end.0 {
            text.push('\n');
        }
    }
    text
}

pub struct App {
    pub root: PathBuf,
    tx: SyncSender<Event>,
    pub focus: Focus,
    pub zoom: bool,
    pub hide_files: bool,
    /// The Files and Claude panes' shares of the width. The editor gets the rest.
    files_width: f32,
    claude_width: f32,
    /// The border being dragged, and the grab's offset from it.
    resizing: Option<(Focus, u16)>,
    /// Whether the widths changed since they were saved.
    resized: bool,
    pub areas: Areas,
    pub needs_draw: bool,
    pub should_quit: bool,
    /// Once an update is installed, to open it after quitting: whether Claude had a
    /// conversation to continue.
    pub reopen: Option<bool>,
    pub files: FileTree,
    /// Which of [`LEFT_TABS`] the Files pane shows.
    pub left: usize,
    left_tabs: TabHits,
    pub changes: files::List,
    /// What the Changes tab compares, or `None` for the uncommitted changes.
    compare: Option<git::Comparison>,
    /// The comparison being read on a worker thread, as (base, head). Others that arrive are stale.
    compare_pending: Option<(String, String)>,
    /// Files chosen with Space in the Changes tab, relative to the root.
    picked: BTreeSet<String>,
    /// The last `git status`, to redraw the Changes tab without asking git again.
    status: Vec<(String, PathBuf)>,
    /// Lines added and removed in each changed file, from the same check.
    counts: HashMap<PathBuf, (usize, usize)>,
    /// The width the Changes tab's rows were laid out for.
    changes_width: usize,
    /// The Changes or History tab's buttons from the last draw.
    actions: TabHits,
    pub history: files::List,
    /// The commits the History tab shows, in its order.
    history_commits: Vec<git::Commit>,
    /// Whether the History tab shows every branch, or only the checked-out one.
    history_all: bool,
    /// How many commits the History tab reads. Reaching the last one reads more.
    history_limit: usize,
    /// What `/` in the History tab last looked for, for `n`.
    history_find: String,
    /// Whether to read the history again when the read under way ends.
    history_again: bool,
    /// The columns the History tab's graph was cut to, a third of the tab, when its rows were
    /// made.
    history_graph: usize,
    pub editor: Editor,
    pub claude: Terminals,
    pub servers: Servers,
    pub modal: Option<Modal>,
    /// Shown in the status line until the next key press.
    pub message: Option<String>,
    pub clipboard: String,
    selection: Option<TextSelection>,
    last_search: String,
    ticks: u32,
    git_running: bool,
    /// Whether the last check found a repository, and its HEAD.
    repo: bool,
    head: Option<String>,
    /// `git::Snapshot::refs` from the last check.
    refs: String,
    history_running: bool,
    pending_retry: Option<Retry>,
    /// Where the user was when they asked for a definition.
    definition_asked: Option<(usize, u64, editor::Pos)>,
    ide: Option<Ide>,
    branch: Option<String>,
    /// What Claude was last told is selected.
    told_selection: Option<(PathBuf, editor::Pos, editor::Pos)>,
    /// A newer release's tag, until it's offered.
    update: Option<String>,
    /// Seconds since the last input.
    idle: u32,
    /// Escape sequences for the terminal itself, such as a theme's colors, to write before the
    /// next frame.
    pub to_terminal: String,
    /// Whether a theme changed the terminal's colors, which then go back on quitting.
    pub themed: bool,
    /// Commits ahead of the upstream branch and behind it.
    upstream: Option<(usize, usize)>,
    /// What the footer's buttons and project info run when clicked, from the last draw.
    footer: Vec<(&'static Command, Rect)>,
    /// Where the open popup is and its rows (positions in `shown`), from the last draw.
    modal_area: Rect,
    modal_hits: TabHits,
    /// The footer item just clicked, for the popover it opens to sit above.
    anchor: Option<Rect>,
    /// Whether a theme or accent is showing on trial, to put the saved one back.
    previewing: bool,
    /// The Stats popover's last rows from `stats::collect`.
    stats: Vec<String>,
    /// Whether to look for updates.
    auto_update: bool,
    /// The footer's market quotes, the last ones `market::watch` got, and when.
    quotes: Vec<market::Quote>,
    quotes_at: Option<Instant>,
    /// Whether the last request for quotes failed.
    quotes_failed: bool,
    /// Whether the footer shows the quotes, and they are fetched.
    show_quotes: bool,
    /// Where the mouse is over a footer item, to light it up.
    hover: Option<(u16, u16)>,
}

impl App {
    pub fn new(root: PathBuf, tx: SyncSender<Event>) -> App {
        let servers = Servers::new(root.clone(), tx.clone());
        let (files_width, claude_width) = saved_widths(&servers.config);
        App {
            files: FileTree::new(root.clone()),
            left: 0,
            left_tabs: TabHits::default(),
            changes: files::List::default(),
            compare: None,
            compare_pending: None,
            picked: BTreeSet::new(),
            status: Vec::new(),
            counts: HashMap::new(),
            changes_width: 0,
            actions: TabHits::default(),
            history: files::List::default(),
            history_commits: Vec::new(),
            history_all: true,
            history_limit: HISTORY_PAGE,
            history_find: String::new(),
            history_again: false,
            history_graph: 0,
            editor: Editor::default(),
            claude: Terminals::new(root.clone(), tx.clone()),
            servers,
            root,
            tx,
            focus: Focus::Files,
            zoom: false,
            hide_files: false,
            files_width,
            claude_width,
            resizing: None,
            resized: false,
            areas: Areas::default(),
            needs_draw: true,
            should_quit: false,
            reopen: None,
            modal: None,
            message: None,
            clipboard: String::new(),
            selection: None,
            last_search: String::new(),
            ticks: 0,
            git_running: false,
            repo: false,
            head: None,
            refs: String::new(),
            history_running: false,
            pending_retry: None,
            definition_asked: None,
            ide: None,
            branch: None,
            told_selection: None,
            update: None,
            idle: 0,
            to_terminal: String::new(),
            themed: false,
            upstream: None,
            footer: Vec::new(),
            modal_area: Rect::default(),
            modal_hits: TabHits::default(),
            anchor: None,
            previewing: false,
            stats: Vec::new(),
            auto_update: true,
            quotes: Vec::new(),
            quotes_at: None,
            quotes_failed: false,
            show_quotes: true,
            hover: None,
        }
        .with_saved_settings()
    }

    /// Applies the settings chosen in an earlier session.
    fn with_saved_settings(mut self) -> App {
        let config = &self.servers.config;
        if let Some(accent) = config["accent"].as_str() {
            theme::set_accent(accent);
        }
        if let Some(model) = config["claude_model"].as_str() {
            self.claude.model = model.to_owned();
        }
        if let Some(effort) = config["claude_effort"].as_str() {
            self.claude.effort = effort.to_owned();
        }
        if let Some(show) = config["show_hidden"].as_bool()
            && show != self.files.show_hidden
        {
            self.files.show_hidden = show;
            self.files.refresh();
        }
        let auto_update = config["auto_update"].as_bool().unwrap_or(true);
        let show_quotes = config["market_quotes"].as_bool().unwrap_or(true);
        let theme = config["theme"].as_str().map(str::to_owned);
        self.set_auto_update(auto_update);
        self.set_show_quotes(show_quotes);
        if let Some(name) = theme {
            self.set_theme(&name);
        }
        self
    }

    fn set_theme(&mut self, name: &str) {
        if let Some(sequence) = theme::sequence(name) {
            self.to_terminal += &sequence;
            self.themed = name != theme::OWN;
        }
    }

    fn set_show_quotes(&mut self, on: bool) {
        self.show_quotes = on;
        market::ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    fn set_auto_update(&mut self, on: bool) {
        self.auto_update = on;
        update::ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
        if !on {
            self.update = None;
        }
    }

    /// Saves a setting, saying so in the status line if it can't.
    fn save_setting(&mut self, key: &str, value: Value) {
        self.servers.config[key] = value;
        if let Err(err) = self.servers.save_config() {
            self.message = Some(format!("Can't save the setting: {err}"));
        }
    }

    /// Opens `kind`'s popover above the footer item just clicked, or else above its button.
    fn open_popover(&mut self, kind: Popover) {
        let anchor = self.anchor.take().or_else(|| {
            (self.footer.iter())
                .find(|(command, _)| matches!(command.action, Action::Popover(k) if k == kind))
                .map(|&(_, rect)| rect)
        });
        let commands_where = |wanted: &dyn Fn(&Command) -> bool| -> Vec<String> {
            (commands::COMMANDS.iter())
                .filter(|command| wanted(command))
                .map(Command::item)
                .collect()
        };
        let (title, items) = match kind {
            Popover::Keys => {
                let (focus, left) = (self.focus, self.left);
                let items = commands_where(&|command| match command.place {
                    Place::Here => !command.keys.is_empty(),
                    Place::Pane(pane) => pane == focus,
                    Place::Left(tab) => focus == Focus::Files && tab == left,
                });
                (format!("Keys in {}", focus.title().trim()), items)
            }
            Popover::Git => {
                let items = commands_where(
                    &|command| matches!(command.place, Place::Left(tab) if tab != 0),
                );
                (self.git_summary(), items)
            }
            Popover::Claude => {
                let mut items =
                    commands_where(&|command| matches!(command.place, Place::Pane(Focus::Claude)));
                items.extend(claude::MODELS.map(|model| format!("{MODEL}{model}")));
                items.extend(claude::EFFORTS.map(|effort| format!("{EFFORT}{effort}")));
                (
                    "Claude pane: model and effort are for new tabs".to_owned(),
                    items,
                )
            }
            Popover::Layout => {
                let panes = [
                    "Go to the Files pane",
                    "Go to the editor",
                    "Go to the Claude pane",
                    "Zoom the focused pane",
                    "Hide or show the Files pane",
                ];
                let mut items: Vec<String> = (panes.into_iter())
                    .filter_map(commands::named)
                    .map(Command::item)
                    .collect();
                items.extend([RESET_PANES, SHOW_HIDDEN, SHOW_QUOTES].map(str::to_owned));
                ("Layout".to_owned(), items)
            }
            Popover::Theme => {
                let themes = (theme::THEMES.iter().map(|theme| theme.0)).chain([theme::OWN]);
                let mut items: Vec<String> = themes.map(|name| format!("{THEME}{name}")).collect();
                items.extend((theme::ACCENTS.iter()).map(|(name, _)| format!("{ACCENT}{name}")));
                ("Theme and accent color".to_owned(), items)
            }
            Popover::Stats => {
                self.count_stats();
                (format!("Stats: {}", self.project_name()), self.stats_rows())
            }
            Popover::Markets => (self.markets_title(), self.markets_rows()),
            Popover::Kalipso => {
                let mut items = vec![AUTO_UPDATE.to_owned()];
                items.extend(self.update.iter().map(|tag| format!("{UPDATE_TO}{tag}")));
                (format!("Kalipso v{}", env!("CARGO_PKG_VERSION")), items)
            }
        };
        let mut modal = Modal::popover(kind, title, items, anchor);
        if kind == Popover::Theme
            && let Modal::Pick {
                items, selected, ..
            } = &mut modal
        {
            // Starts on the saved theme.
            *selected = (items.iter())
                .position(|item| self.is_set(item) == Some(true))
                .unwrap_or(0);
        }
        self.modal = Some(modal);
    }

    /// The branch and its state, for the Git popover's title.
    fn git_summary(&self) -> String {
        if !self.repo {
            return "Not a git repository".to_owned();
        }
        let mut summary = format!("⎇ {}", self.branch.as_deref().unwrap_or("detached HEAD"));
        if let Some((ahead, behind)) = self.upstream
            && (ahead, behind) != (0, 0)
        {
            summary += &format!(" ↑{ahead} ↓{behind}");
        }
        summary + &format!(" · {} changed", self.status.len())
    }

    /// Counts the project's code and reads its history in the background, for the Stats popover.
    fn count_stats(&self) {
        let (tx, root) = (self.tx.clone(), self.root.clone());
        thread::spawn(move || {
            let _ = tx.send(Event::Stats(stats::collect(&root)));
        });
    }

    /// The Stats popover's rows: what's known now, then the last count.
    fn stats_rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        if self.repo {
            rows.push(stats::row(
                "Changed",
                format!("{} files", self.status.len()),
            ));
        }
        let problems = self.editor.diagnostics.values().flatten();
        let errors = problems
            .clone()
            .filter(|problem| problem.severity == 1)
            .count();
        let warnings = problems.filter(|problem| problem.severity == 2).count();
        rows.push(stats::row(
            "Problems",
            format!("{errors} errors, {warnings} warnings in open files"),
        ));
        if self.stats.is_empty() {
            rows.push("Counting...".to_owned());
        }
        rows.extend(self.stats.iter().cloned());
        rows
    }

    /// Whether a popover row's setting is on or chosen, or `None` if the row isn't a setting.
    fn is_set(&self, item: &str) -> Option<bool> {
        let saved = |key: &str| self.servers.config[key].as_str();
        if let Some(name) = item.strip_prefix(THEME) {
            Some(name == saved("theme").unwrap_or(theme::OWN))
        } else if let Some(name) = item.strip_prefix(ACCENT) {
            Some(name == saved("accent").unwrap_or(theme::ACCENTS[0].0))
        } else if let Some(model) = item.strip_prefix(MODEL) {
            Some(model == self.claude.model)
        } else if let Some(effort) = item.strip_prefix(EFFORT) {
            Some(effort == self.claude.effort)
        } else if item == SHOW_HIDDEN {
            Some(self.files.show_hidden)
        } else if item == AUTO_UPDATE {
            Some(self.auto_update)
        } else if item == SHOW_QUOTES {
            Some(self.show_quotes)
        } else {
            None
        }
    }

    /// Changes the setting a popover row names, and saves it. Other rows do nothing.
    fn apply_setting(&mut self, item: &str) {
        let (key, value) = if let Some(name) = item.strip_prefix(THEME) {
            self.set_theme(name);
            ("theme", json!(name))
        } else if let Some(name) = item.strip_prefix(ACCENT) {
            theme::set_accent(name);
            ("accent", json!(name))
        } else if let Some(model) = item.strip_prefix(MODEL) {
            self.claude.model = model.to_owned();
            ("claude_model", json!(model))
        } else if let Some(effort) = item.strip_prefix(EFFORT) {
            self.claude.effort = effort.to_owned();
            ("claude_effort", json!(effort))
        } else if item == SHOW_HIDDEN {
            self.files.show_hidden = !self.files.show_hidden;
            self.files.refresh();
            ("show_hidden", json!(self.files.show_hidden))
        } else if item == AUTO_UPDATE {
            self.set_auto_update(!self.auto_update);
            ("auto_update", json!(self.auto_update))
        } else if item == SHOW_QUOTES {
            self.set_show_quotes(!self.show_quotes);
            ("market_quotes", json!(self.show_quotes))
        } else if let Some(quote) = self.quote_in(item) {
            let url = quote.url();
            self.modal = None;
            return self.open_url(url);
        } else if item == RESET_PANES {
            (self.files_width, self.claude_width) = saved_widths(&Value::Null);
            self.resized = true; // Saved on the next tick.
            return;
        } else if let Some(tag) = item.strip_prefix(UPDATE_TO) {
            self.update = None;
            return self.confirm_update(tag.to_owned());
        } else {
            return;
        };
        self.save_setting(key, value);
    }

    /// Shows the theme or accent under the Theme popover's selection, until one is chosen.
    fn preview(&mut self) {
        let Some(Modal::Pick {
            items,
            shown,
            selected,
            then: Then::Popover(Popover::Theme),
            ..
        }) = &self.modal
        else {
            return;
        };
        let Some(item) = shown.get(*selected).map(|&index| items[index].clone()) else {
            return;
        };
        if let Some(name) = item.strip_prefix(THEME) {
            self.set_theme(name);
        } else if let Some(name) = item.strip_prefix(ACCENT) {
            theme::set_accent(name);
        }
        self.previewing = true;
    }

    /// Closes the popup, putting back the saved colors if others were on trial.
    fn close_modal(&mut self) {
        self.modal = None;
        if std::mem::take(&mut self.previewing) {
            let config = &self.servers.config;
            theme::set_accent(config["accent"].as_str().unwrap_or(theme::ACCENTS[0].0));
            let name = config["theme"].as_str().unwrap_or(theme::OWN).to_owned();
            self.set_theme(&name);
        }
    }

    fn command_menu(&mut self) {
        let items = commands::COMMANDS
            .iter()
            .map(|command| command.item())
            .collect();
        let title = "Every command: type to filter, Enter runs it";
        self.modal = Some(Modal::pick(title, items, Then::Command));
    }

    /// Presses `command`'s keys where they belong.
    fn run_command(&mut self, command: &commands::Command) {
        match command.place {
            Place::Here => {}
            Place::Pane(pane) => self.set_focus(pane),
            Place::Left(tab) => {
                self.set_focus(Focus::Files);
                self.set_left(tab);
            }
        }
        match command.action {
            Action::Keys(keys) => {
                for &(code, modifiers) in keys {
                    self.on_key(KeyEvent::new(code, modifiers));
                }
            }
            Action::Popover(kind) => self.open_popover(kind),
        }
        self.anchor = None; // Only a popover sits above what was clicked.
    }

    /// Offers an update once the user pauses, with nothing unsaved for a restart to lose.
    fn offer_update(&mut self) {
        if self.idle < OFFER_UPDATE_WHEN_IDLE || self.modal.is_some() || self.editor.has_unsaved() {
            return;
        }
        let Some(tag) = self.update.take() else {
            return;
        };
        self.confirm_update(tag);
        self.needs_draw = true;
    }

    fn confirm_update(&mut self, tag: String) {
        let stop = if self.claude.tabs.is_empty() {
            ""
        } else {
            " Claude will be stopped."
        };
        self.modal = Some(Modal::Confirm {
            title: format!("Kalipso {tag} is out.{stop} Update and reopen?"),
            then: Then::Update(tag),
        });
    }

    fn on_installed(&mut self, result: Result<(), String>) {
        // Esc closes the popup to keep working, so then there's no reopening.
        let waiting = matches!(self.modal, Some(Modal::Wait(_)));
        if waiting {
            self.modal = None;
        }
        match result {
            Ok(()) if waiting => {
                self.reopen = Some(!self.claude.tabs.is_empty());
                self.should_quit = true;
            }
            Ok(()) => {
                self.message = Some("Kalipso is updated. Reopen it to use the new version.".into())
            }
            Err(err) => self.message = Some(format!("Couldn't update Kalipso: {err}")),
        }
        self.needs_draw = true;
    }

    /// Lets the Claude tabs see and change what's in the editor.
    pub fn start_ide(&mut self) {
        match Ide::start(&self.root, &ide::lock_dir(), self.tx.clone()) {
            Ok(ide) => {
                self.claude.env = ide.env();
                self.ide = Some(ide);
            }
            // Claude still works, just without seeing the editor.
            Err(err) => self.message = Some(format!("Claude can't connect to the editor: {err}")),
        }
    }

    /// Answers a tool call from Claude.
    fn on_ide(&mut self, client: u64, call: Value, tool: &str, input: Value) {
        self.needs_draw = true;
        let file = self.root.join(input["filePath"].as_str().unwrap_or(""));
        let open = self
            .editor
            .docs
            .iter()
            .position(|doc| !doc.is_proposal() && doc.path.as_deref() == Some(&file));
        let not_open =
            json!({"success": false, "message": format!("Document not open: {}", file.display())});
        let result = match tool {
            "openFile" => match self.editor.open(&file) {
                Ok(()) => ide::texts(&[&format!("Opened file: {}", file.display())]),
                Err(err) => ide::texts(&[&format!("Can't open {}: {err}", file.display())]),
            },
            "openDiff" => return self.open_diff(client, call, &input),
            "getCurrentSelection" | "getLatestSelection" => json_text(
                self.selection()
                    .map(|mut selection| {
                        selection["success"] = true.into();
                        selection
                    })
                    .unwrap_or(json!({"success": false, "message": "No active editor found"})),
            ),
            "getOpenEditors" => {
                let tabs: Vec<Value> = (self.editor.docs.iter().enumerate())
                    .filter(|(_, doc)| !doc.is_proposal())
                    .filter_map(|(index, doc)| {
                        Some(json!({
                            "uri": uri(doc.path.as_ref()?),
                            "isActive": index == self.editor.active,
                            "label": doc.title(),
                            "isDirty": doc.buf.is_dirty(),
                        }))
                    })
                    .collect();
                json_text(json!({ "tabs": tabs }))
            }
            "getWorkspaceFolders" => {
                let name = self.root.file_name().unwrap_or_default().to_string_lossy();
                let folder = json!({"name": name, "uri": uri(&self.root), "path": self.root});
                json_text(json!({"success": true, "folders": [folder], "rootPath": self.root}))
            }
            "getDiagnostics" => {
                let wanted = input["uri"].as_str();
                let files: Vec<Value> = (self.editor.diagnostics.iter())
                    .filter(|(path, _)| wanted.is_none_or(|wanted| wanted == uri(path)))
                    .map(|(path, problems)| {
                        let problems: Vec<Value> = problems
                            .iter()
                            .map(|problem| {
                                let at = json!({"line": problem.line, "character": 0});
                                let severity = ["Error", "Warning", "Information", "Hint"]
                                    [(problem.severity.clamp(1, 4) - 1) as usize];
                                json!({
                                    "message": problem.message,
                                    "severity": severity,
                                    "range": {"start": at, "end": at},
                                    "source": "kalipso",
                                })
                            })
                            .collect();
                        json!({"uri": uri(path), "diagnostics": problems})
                    })
                    .collect();
                json_text(Value::Array(files))
            }
            "checkDocumentDirty" => json_text(match open {
                Some(index) => json!({
                    "success": true,
                    "filePath": file,
                    "isDirty": self.editor.docs[index].buf.is_dirty(),
                    "isUntitled": false,
                }),
                None => not_open,
            }),
            "saveDocument" => json_text(match open {
                Some(index) => {
                    let active = std::mem::replace(&mut self.editor.active, index);
                    // Not over changes made on disk since it was opened: those may be Claude's.
                    let saved = matches!(self.editor.save(), EditorCmd::None);
                    self.editor.active = active;
                    let message = if saved {
                        "Saved"
                    } else {
                        "Not saved: the file changed on disk, or can't be written"
                    };
                    json!({"success": saved, "filePath": file, "saved": saved, "message": message})
                }
                None => not_open,
            }),
            // Claude closes a proposal it got its answer for elsewhere, so the call needs no reply.
            "close_tab" => {
                let tab = input["tab_name"].as_str().unwrap_or("");
                self.editor
                    .take_proposals(|p| p.client == client && p.tab == tab);
                ide::texts(&["TAB_CLOSED"])
            }
            "closeAllDiffTabs" => {
                let closed = self.editor.take_proposals(|p| p.client == client).len();
                ide::texts(&[&format!("CLOSED_{closed}_DIFF_TABS")])
            }
            _ => {
                if let Some(ide) = &self.ide {
                    ide.reply_error(client, call, -32601, &format!("Tool not found: {tool}"));
                }
                return;
            }
        };
        if let Some(ide) = &self.ide {
            ide.reply(client, call, result);
        }
    }

    /// Shows a change Claude proposes. The call is answered when the user accepts or rejects it.
    fn open_diff(&mut self, client: u64, call: Value, input: &Value) {
        let text = |key: &str| input[key].as_str().unwrap_or("");
        let tab = text("tab_name").to_owned();
        let replaced = self
            .editor
            .take_proposals(|p| p.client == client && p.tab == tab);
        self.answer(replaced, false);
        let path = self.root.join(text("new_file_path"));
        // Claude names the file, so it may be a pipe or a device: one that blocks or never ends.
        let current = editor::load_text(&self.root.join(text("old_file_path")))
            .map(|(text, _)| text)
            .unwrap_or_default();
        let proposal = Proposal { client, tab, call };
        self.editor
            .open_proposal(proposal, &path, &current, text("new_file_contents"));
        self.message = Some(format!(
            "Claude proposes a change to {}: Ctrl+S in the editor accepts it, Alt+W rejects it.",
            self.display_path(&path)
        ));
    }

    /// Closes the proposal in the editor's active tab, and tells Claude the answer.
    fn resolve_proposal(&mut self, accepted: bool) {
        let Some(open) = self.editor.docs.get(self.editor.active) else {
            return;
        };
        let Some(Proposal { client, tab, .. }) = &open.proposal else {
            return;
        };
        let (client, tab) = (*client, tab.clone());
        let docs = self
            .editor
            .take_proposals(|p| p.client == client && p.tab == tab);
        self.answer(docs, accepted);
    }

    /// Answers the openDiff calls of closed proposals. Claude writes an accepted file itself.
    fn answer(&self, docs: Vec<Doc>, accepted: bool) {
        let Some(ide) = &self.ide else {
            return;
        };
        for doc in docs {
            let contents = doc.contents();
            let Some(proposal) = doc.proposal else {
                continue;
            };
            let result = if accepted {
                ide::texts(&["FILE_SAVED", &contents])
            } else {
                ide::texts(&["DIFF_REJECTED", &proposal.tab])
            };
            ide.reply(proposal.client, proposal.call, result);
        }
    }

    /// The active file's selection, or its cursor, as Claude's IDE protocol describes them.
    fn selection(&self) -> Option<Value> {
        let doc = self.editor.docs.get(self.editor.active)?;
        let path = doc.path.as_ref()?;
        let cursor = doc.buf.cursor;
        let (start, end) = doc.buf.selection().unwrap_or((cursor, cursor));
        let at = |pos: editor::Pos| json!({"line": pos.line, "character": pos.col});
        Some(json!({
            "text": doc.buf.selected_text().unwrap_or_default(),
            "filePath": path,
            "fileUrl": uri(path),
            "selection": {"start": at(start), "end": at(end), "isEmpty": start == end},
        }))
    }

    /// Tells Claude when the cursor or selection moves.
    fn tell_selection(&mut self) {
        let Some(ide) = &self.ide else {
            return;
        };
        let Some(doc) = self.editor.docs.get(self.editor.active) else {
            return;
        };
        let Some(path) = doc.path.clone() else {
            return;
        };
        let cursor = doc.buf.cursor;
        let (start, end) = doc.buf.selection().unwrap_or((cursor, cursor));
        let now = Some((path, start, end));
        if now != self.told_selection
            && let Some(params) = self.selection()
        {
            ide.notify("selection_changed", params);
            self.told_selection = now;
        }
    }

    /// Types an @-mention of the active file, with its selected lines, into Claude's prompt.
    fn mention_in_claude(&mut self) {
        let Some(doc) = self.editor.docs.get(self.editor.active) else {
            return;
        };
        let Some(path) = &doc.path else {
            self.message = Some("Save this file first, so Claude can read it.".to_owned());
            return;
        };
        let mention = mention(&self.display_path(path), doc.buf.selection());
        self.set_focus(Focus::Claude);
        if self.claude.tabs.is_empty()
            && let Err(err) = self.claude.new_tab(Kind::Claude, None)
        {
            self.message = Some(format!("Can't start Claude Code: {err}"));
        }
        self.claude.paste(&format!("{mention} "));
    }

    /// The running server for the active file. If there isn't one, this explains why or asks
    /// to start one, since language servers run code from the project they open.
    fn server_for_active_doc(&mut self, retry: Retry) -> Option<usize> {
        let path = self.editor.docs.get(self.editor.active)?.path.clone()?;
        let Some(index) = self.servers.index_for(&path) else {
            let names = lsp::server_names_for(&path);
            self.message = Some(if names.is_empty() {
                "No language server is known for this kind of file.".to_owned()
            } else {
                format!(
                    "No language server found. Install {} to use this.",
                    names.join(" or ")
                )
            });
            return None;
        };
        if self.servers.is_running(index) {
            return Some(index);
        }
        self.pending_retry = Some(retry);
        let title = format!(
            "Start {}? It can run code from this project.",
            SERVERS[index].name
        );
        self.modal = Some(Modal::Confirm {
            title,
            then: Then::StartServer(index),
        });
        None
    }

    fn go_to_definition(&mut self) {
        if let Some(index) = self.server_for_active_doc(Retry::Definition) {
            self.servers.sync(&self.editor.docs);
            let doc = &self.editor.docs[self.editor.active];
            self.servers.definition(index, doc);
            self.message = Some("Looking for the definition...".to_owned());
            self.definition_asked = self.editor_position();
        }
    }

    /// Where the user is in the editor, or `None` if they're not there.
    fn editor_position(&self) -> Option<(usize, u64, editor::Pos)> {
        if self.focus != Focus::Editor || self.modal.is_some() {
            return None;
        }
        let doc = self.editor.docs.get(self.editor.active)?;
        Some((self.editor.active, doc.buf.revision(), doc.buf.cursor))
    }

    fn next_problem(&mut self) {
        if self.server_for_active_doc(Retry::Problems).is_some() {
            self.message = Some(self.editor.next_problem());
        }
    }

    fn start_server(&mut self, index: usize) {
        let name = SERVERS[index].name;
        if let Err(err) = self.servers.start(index) {
            self.message = Some(format!("Can't start {name}: {err}"));
        }
    }

    /// Starts servers this project has okayed, and keeps all of them up to date.
    fn tend_servers(&mut self) {
        for path in self
            .editor
            .docs
            .iter()
            .filter_map(|doc| doc.path.clone())
            .collect::<Vec<_>>()
        {
            if let Some(index) = self.servers.index_for(&path)
                && !self.servers.is_running(index)
                && !self.servers.has_failed(index)
                && self.servers.trusts(SERVERS[index].name)
            {
                self.start_server(index);
            }
        }
        self.servers.sync(&self.editor.docs);
    }

    fn on_lsp(&mut self, server: usize, message: serde_json::Value) {
        match self.servers.on_message(server, message) {
            LspEvent::None => {}
            LspEvent::Diagnostics { path, diagnostics } => {
                self.editor.diagnostics.insert(path, diagnostics);
                self.needs_draw = true;
            }
            LspEvent::NoDefinition(working_on) => {
                self.message = Some(match working_on {
                    Some(work) => format!(
                        "Nothing found yet, but {} is still working ({work}). Try again soon.",
                        SERVERS[server].name
                    ),
                    None => "No definition found.".to_owned(),
                });
                self.needs_draw = true;
            }
            LspEvent::Problem(problem) => {
                self.message = Some(format!("{}: {problem}", SERVERS[server].name));
                self.needs_draw = true;
            }
            LspEvent::Definition {
                path,
                line,
                character,
                utf8,
            } => {
                self.needs_draw = true;
                self.message = None;
                // A slow server can answer long after the question. If the user has moved on,
                // jumping would take the cursor, or even their keystrokes, somewhere unexpected.
                if self.definition_asked.take() != self.editor_position() {
                    return;
                }
                let column = |text: &str| lsp::to_byte_column(text, character, utf8);
                if let Err(err) = self.editor.jump_to(&path, line, column) {
                    self.message = Some(format!("Can't open {}: {err}", self.display_path(&path)));
                }
            }
        }
    }

    /// Checks git's state on a worker thread, one check at a time.
    fn check_git(&mut self) {
        if self.git_running {
            return;
        }
        self.git_running = true;
        let (tx, root, known) = (
            self.tx.clone(),
            self.root.clone(),
            self.editor.known_bases(),
        );
        thread::spawn(move || {
            let _ = tx.send(Event::Branch(branch(&root), git::upstream(&root)));
            let _ = tx.send(Event::Git(git::snapshot(&root, &known)));
        });
    }

    fn on_git(&mut self, snapshot: Option<git::Snapshot>) {
        self.git_running = false;
        self.repo = snapshot.is_some();
        let Some(snapshot) = snapshot else {
            self.needs_draw |= self.files.set_changes(Default::default());
            self.status.clear();
            self.counts.clear();
            self.stop_compare();
            return;
        };
        self.needs_draw |= !snapshot.bases.is_empty();
        self.editor.apply_bases(&snapshot.head, &snapshot.bases);
        self.needs_draw |= self.files.set_changes(snapshot.changes);
        self.status = snapshot.status;
        self.counts = snapshot.counts;
        // Commits, branches and tags show up as they're made, by anyone.
        let moved = self.head != snapshot.head || self.refs != snapshot.refs;
        if self.compare.is_some() && moved {
            self.recompare();
        } else {
            self.refresh_changes();
        }
        self.needs_draw |= self.left == CHANGES;
        self.head = snapshot.head;
        self.refs = snapshot.refs;
        if self.left == HISTORY && moved {
            self.load_history();
        }
    }

    /// Reads the commit history on a worker thread, one read at a time. Asked during a read, it
    /// reads again after it.
    fn load_history(&mut self) {
        if self.history_running {
            self.history_again = true;
            return;
        }
        self.history_running = true;
        let (tx, root) = (self.tx.clone(), self.root.clone());
        let (all, limit) = (self.history_all, self.history_limit);
        thread::spawn(move || {
            let _ = tx.send(Event::History(git::history(&root, all, limit)));
        });
    }

    fn on_history(&mut self, commits: Option<Vec<git::Commit>>) {
        self.history_running = false;
        self.needs_draw = true;
        self.history_commits = commits.unwrap_or_default();
        let rows = history_rows(&self.history_commits, self.history_graph);
        self.history.set_rows(rows);
        if std::mem::take(&mut self.history_again) {
            self.load_history();
        }
    }

    /// Reads older commits once the selection reaches the last one read, if there may be more.
    fn history_more(&mut self) {
        let read = self.history_commits.len();
        if read == self.history_limit && self.history.selected + 1 >= read {
            self.history_limit += HISTORY_PAGE;
            self.load_history();
        }
    }

    fn selected_commit(&self) -> Option<&git::Commit> {
        self.history_commits.get(self.history.selected)
    }

    fn set_left(&mut self, tab: usize) {
        self.left = tab;
        if tab == HISTORY {
            self.load_history();
        }
    }

    // ponytail: git runs on the UI thread for these two. Move it to a worker like `start_search`
    // if huge diffs or commits stall the screen.
    /// Shows the selected change as a diff, or opens the file when there's no diff to show,
    /// as for a new file.
    fn open_change(&mut self, diff: bool) {
        let Some(key) = self.changes.selected_key().map(str::to_owned) else {
            return;
        };
        if let Some(comparison) = &self.compare {
            let (base, head) = (comparison.base.clone(), comparison.head.clone());
            if let Some(hash) = key.strip_prefix("c:") {
                self.show_commit(hash);
            } else if let Some(path) = key.strip_prefix("f:") {
                if !diff {
                    return self.open_file(&self.root.join(path));
                }
                match git::range_diff(&self.root, &base, &head, &[path]) {
                    Some(text) if !text.is_empty() => {
                        self.editor
                            .open_view(format!("{path} {base}...{head}"), &text);
                        self.set_focus(Focus::Editor);
                    }
                    _ => self.message = Some(format!("Can't show how {path} changed.")),
                }
            }
            return;
        }
        let path = self.root.join(key);
        match diff.then(|| git::diff(&self.root, &path)).flatten() {
            Some(text) if !text.is_empty() => {
                let name = path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                self.editor.open_view(format!("{name} diff"), &text);
                self.set_focus(Focus::Editor);
            }
            _ => self.open_file(&path),
        }
    }

    fn open_commit(&mut self) {
        if let Some(hash) = self.history.selected_key().map(str::to_owned) {
            self.show_commit(&hash);
        }
    }

    fn show_commit(&mut self, hash: &str) {
        match git::show(&self.root, hash) {
            Some(text) => {
                self.editor.open_view(hash.to_owned(), &text);
                self.set_focus(Focus::Editor);
            }
            None => self.message = Some(format!("Can't show commit {hash}.")),
        }
    }

    fn on_left_key(&mut self, key: KeyEvent) {
        match (key.modifiers, key.code) {
            (KeyModifiers::SHIFT, KeyCode::Right) | (_, KeyCode::Tab) => return self.cycle_tab(1),
            (KeyModifiers::SHIFT, KeyCode::Left) | (_, KeyCode::BackTab) => {
                return self.cycle_tab(-1);
            }
            _ => {}
        }
        if self.left == 0 {
            let hidden = self.files.show_hidden;
            let cmd = self.files.on_key(key);
            if self.files.show_hidden != hidden {
                self.save_setting("show_hidden", json!(self.files.show_hidden));
            }
            return self.run_files_cmd(cmd);
        }
        let list = if self.left == CHANGES {
            &mut self.changes
        } else {
            &mut self.history
        };
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        if list.on_key(key) {
            if self.left == HISTORY {
                self.history_more();
            }
            return;
        }
        let comparing = self.compare.is_some();
        match (self.left, key.code) {
            (CHANGES, KeyCode::Enter) => self.open_change(true),
            (CHANGES, KeyCode::Char('o')) => self.open_change(false),
            (CHANGES, KeyCode::Char(' ')) if !comparing => {
                if let Some(file) = self.changes.selected_key().map(str::to_owned)
                    && !self.picked.remove(&file)
                {
                    self.picked.insert(file);
                }
                self.changes
                    .on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
                self.refresh_changes();
            }
            (CHANGES, KeyCode::Char('a')) if !comparing => {
                if self.picked.is_empty() {
                    self.picked = self.changed_files().into_iter().collect();
                } else {
                    self.picked.clear();
                }
                self.refresh_changes();
            }
            (CHANGES, KeyCode::Char('b')) => self.compare_prompt(),
            (CHANGES, KeyCode::Esc) if comparing => self.stop_compare(),
            (CHANGES, KeyCode::Char('R')) if comparing => self.recompare(),
            (CHANGES, KeyCode::Char('R')) => self.check_git(),
            (CHANGES, KeyCode::Char('c')) => self.commit_prompt(),
            (CHANGES, KeyCode::Char('P')) => self.pr_prompt(),
            (CHANGES, KeyCode::Char('r')) => self.review(),
            (CHANGES, KeyCode::Char('p')) => {
                let key = self.changes.selected_key().unwrap_or_default();
                match key.strip_prefix("c:") {
                    Some(hash) => self.cherry_pick_prompt(hash.to_owned()),
                    None => self.message = Some("Choose a commit to cherry-pick.".into()),
                }
            }
            (CHANGES, KeyCode::Char('g')) => self.take_file_prompt(),
            (HISTORY, KeyCode::Enter) => self.open_commit(),
            (HISTORY, KeyCode::Char('R')) => self.load_history(),
            (HISTORY, KeyCode::Char('a')) => {
                self.history_all = !self.history_all;
                self.load_history();
            }
            (HISTORY, KeyCode::Char('/')) => {
                let query = &self.history_find;
                self.modal = Some(Modal::input("Find a commit", query, Then::FindCommit));
            }
            (HISTORY, KeyCode::Char('n')) => self.find_commit(),
            (HISTORY, code) => self.history_action(code),
            _ => {}
        }
    }

    /// The History tab's actions on the selected commit.
    fn history_action(&mut self, code: KeyCode) {
        let Some(commit) = self.selected_commit().cloned() else {
            return;
        };
        let short = commit.short.clone();
        let onto = self.branch.clone().unwrap_or_else(|| "HEAD".into());
        self.modal = Some(match code {
            KeyCode::Char('p') => return self.cherry_pick_prompt(short),
            KeyCode::Char('r') => {
                let prompt = changes::review_prompt(&[], Some((&format!("{short}^"), &short)));
                return self.ask_claude(&prompt);
            }
            KeyCode::Char('y') => {
                self.message = Some(format!("Copied {}.", commit.hash));
                return self.copy(commit.hash);
            }
            KeyCode::Char('c') => {
                let mut items: Vec<String> = (commit.refs.iter())
                    .filter_map(|name| match name {
                        Ref::Head(Some(branch)) | Ref::Branch(branch) => Some(branch.clone()),
                        _ => None,
                    })
                    .collect();
                items.extend(commit.refs.iter().filter_map(|name| match name {
                    Ref::Remote(remote) => Some(format!("{remote} (track)")),
                    _ => None,
                }));
                items.push(format!("{short} (detached)"));
                Modal::pick(format!("Check out {short}"), items, Then::Checkout)
            }
            KeyCode::Char('b') => {
                Modal::input(format!("New branch at {short}"), "", Then::Branch(short))
            }
            KeyCode::Char('t') => Modal::input(format!("Tag {short} as"), "", Then::Tag(short)),
            KeyCode::Char('v') => Modal::Confirm {
                title: format!("Revert {short} on {onto}? A new commit undoes it."),
                then: Then::Revert {
                    hash: short,
                    merge: commit.parents.len() > 1,
                },
            },
            KeyCode::Char('x') => Modal::pick(
                format!("Reset {onto} to {short}"),
                RESETS.map(str::to_owned).to_vec(),
                Then::ResetMode(short),
            ),
            _ => return,
        });
    }

    /// Selects the next commit, after the selected one and around, whose hash, refs, subject,
    /// message or author has what `/` looked for, ignoring case.
    fn find_commit(&mut self) {
        let query = self.history_find.to_lowercase();
        if query.is_empty() {
            return;
        }
        let count = self.history_commits.len();
        let start = self.history.selected;
        let found = (1..=count).map(|step| (start + step) % count).find(|&i| {
            let commit = &self.history_commits[i];
            let refs = commit.refs.iter().map(Ref::label);
            [&commit.hash, &commit.subject, &commit.body, &commit.author]
                .into_iter()
                .cloned()
                .chain(refs)
                .any(|text| text.to_lowercase().contains(&query))
        });
        match found {
            Some(index) => self.history.selected = index,
            None => self.message = Some(format!("No commit has {}.", self.history_find)),
        }
    }

    /// Rebuilds the Changes tab's rows from the last status or comparison.
    fn refresh_changes(&mut self) {
        let width = self.changes_width;
        let rows = match &self.compare {
            Some(comparison) => compare_rows(comparison, width),
            None => change_rows(&self.root, &self.status, &self.counts, &self.picked, width),
        };
        if self.compare.is_none() {
            self.picked
                .retain(|file| rows.iter().any(|(_, key)| key == file));
        }
        self.changes.set_rows(rows);
        self.needs_draw = true;
    }

    /// Every uncommitted file, relative to the root.
    fn changed_files(&self) -> Vec<String> {
        (self.status.iter())
            .filter_map(|(_, path)| Some(path.strip_prefix(&self.root).ok()?.display().to_string()))
            .collect()
    }

    /// The branches `head` can be compared with, the usual bases first.
    fn base_choices(&self, head: &str) -> Vec<String> {
        let (local, remote) = git::branches(&self.root);
        let mut items: Vec<String> = local
            .into_iter()
            .chain(remote)
            .filter(|b| b != head)
            .collect();
        let rank = |name: &String| {
            let short = name.rsplit('/').next().unwrap_or(name);
            let usual = ["dev", "develop", "main", "master"].contains(&short);
            (!usual, name.contains('/'))
        };
        items.sort_by_key(rank);
        items
    }

    fn compare_prompt(&mut self) {
        if !self.repo {
            return;
        }
        let (local, remote) = git::branches(&self.root);
        let current = self.branch.clone();
        let mut items = vec![UNCOMMITTED.to_owned()];
        items.extend(current.clone());
        items.extend((local.into_iter().chain(remote)).filter(|b| Some(b) != current.as_ref()));
        self.modal = Some(Modal::pick(
            "Show the changes on which branch?",
            items,
            Then::CompareHead,
        ));
    }

    /// Reads the comparison on a worker thread: three git commands, slow in a big repository.
    fn start_compare(&mut self, base: &str, head: &str) {
        let (base, head) = (base.to_owned(), head.to_owned());
        self.compare_pending = Some((base.clone(), head.clone()));
        let (tx, root) = (self.tx.clone(), self.root.clone());
        thread::spawn(move || {
            let comparison = git::compare(&root, &base, &head);
            let _ = tx.send(Event::Compared {
                base,
                head,
                comparison,
            });
        });
    }

    fn on_compared(&mut self, base: String, head: String, comparison: Option<git::Comparison>) {
        if self.compare_pending.as_ref() != Some(&(base.clone(), head.clone())) {
            return; // Left or replaced while it was being read.
        }
        self.compare_pending = None;
        match comparison {
            Some(comparison) => self.compare = Some(comparison),
            None => self.message = Some(format!("Can't compare {head} with {base}.")),
        }
        self.refresh_changes();
        self.needs_draw = true;
    }

    /// Reads the comparison again, as after a commit or a cherry-pick. The old one shows until
    /// then.
    fn recompare(&mut self) {
        if let Some(old) = &self.compare {
            let (base, head) = (old.base.clone(), old.head.clone());
            self.start_compare(&base, &head);
        }
    }

    /// Back to the uncommitted changes, dropping any comparison still being read.
    fn stop_compare(&mut self) {
        self.compare = None;
        self.compare_pending = None;
        self.refresh_changes();
    }

    /// Runs a git action on a worker thread, saying `what` until it's done.
    fn in_background(
        &mut self,
        what: &str,
        action: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
    ) {
        self.modal = Some(Modal::Wait(what.to_owned()));
        let (tx, root) = (self.tx.clone(), self.root.clone());
        thread::spawn(move || {
            let _ = tx.send(Event::GitDone(action(&root)));
        });
    }

    fn on_git_done(&mut self, result: Result<String, String>) {
        self.stop_waiting();
        self.message = Some(result.unwrap_or_else(|err| err));
        self.recompare();
        // A checkout to a branch at the same commit moves neither HEAD nor a ref.
        if self.left == HISTORY {
            self.load_history();
        }
        self.check_git();
        self.needs_draw = true;
    }

    /// Closes the popup saying something is under way. Returns whether no other popup is open,
    /// so the result may open its own.
    fn stop_waiting(&mut self) -> bool {
        match self.modal {
            Some(Modal::Wait(_)) | None => {
                self.modal = None;
                true
            }
            Some(_) => false,
        }
    }

    fn commit_prompt(&mut self) {
        if self.compare.is_some() {
            self.message =
                Some("Commits are made from uncommitted changes. Esc goes back to them.".into());
            return;
        }
        let files = match self.picked.is_empty() {
            true => self.changed_files(),
            false => self.picked.iter().cloned().collect(),
        };
        if files.is_empty() {
            self.message = Some("Nothing to commit.".into());
            return;
        }
        self.modal = Some(Modal::Wait("Claude is writing the commits...".into()));
        let (tx, root) = (self.tx.clone(), self.root.clone());
        thread::spawn(move || {
            let _ = tx.send(Event::CommitPlan(changes::plan_commits(&root, &files)));
        });
    }

    fn on_commit_plan(&mut self, plan: Result<changes::Plan, String>) {
        self.needs_draw = true;
        match plan {
            Err(err) => {
                self.stop_waiting();
                self.message = Some(err);
            }
            Ok(plan) if self.stop_waiting() => {
                self.editor
                    .open_view("commits to make".into(), &plan.preview());
                self.set_focus(Focus::Editor);
                let title = match plan.commits.len() {
                    1 => "Make this commit?".to_owned(),
                    count => format!("Make these {count} commits?"),
                };
                self.modal = Some(Modal::Confirm {
                    title,
                    then: Then::Commit(plan),
                });
            }
            Ok(_) => {
                self.message =
                    Some("Claude's commits came while a popup was open. Press c again.".into())
            }
        }
    }

    fn pr_prompt(&mut self) {
        if let Some(comparison) = &self.compare {
            let (base, head) = (comparison.base.clone(), comparison.head.clone());
            return self.draft_pr(base, head);
        }
        let Some(head) = self.branch.clone() else {
            self.message = Some("Check out a branch first.".into());
            return;
        };
        let items = self.base_choices(&head);
        if items.is_empty() {
            self.message = Some("There's no other branch to open a pull request into.".into());
            return;
        }
        let title = format!("Pull request from {head} into which branch?");
        self.modal = Some(Modal::pick(title, items, Then::PrBase));
    }

    fn draft_pr(&mut self, base: String, head: String) {
        self.modal = Some(Modal::Wait(format!(
            "Claude is writing the pull request from {head} into {base}..."
        )));
        let (tx, root) = (self.tx.clone(), self.root.clone());
        thread::spawn(move || {
            let _ = tx.send(Event::PrDraft(changes::draft_pr(&root, &base, &head)));
        });
    }

    fn on_pr_draft(&mut self, draft: Result<changes::PrDraft, String>) {
        self.needs_draw = true;
        match draft {
            Err(err) => {
                self.stop_waiting();
                self.message = Some(err);
            }
            Ok(draft) if self.stop_waiting() => {
                self.editor
                    .open_view("pull request".into(), &draft.preview());
                self.set_focus(Focus::Editor);
                self.modal = Some(Modal::Confirm {
                    title: format!(
                        "Push {} and open this pull request into {}?",
                        draft.head, draft.base
                    ),
                    then: Then::OpenPr(draft),
                });
            }
            Ok(_) => {
                self.message =
                    Some("The pull request came while a popup was open. Press P again.".into())
            }
        }
    }

    fn cherry_pick_prompt(&mut self, hash: String) {
        let onto = self.branch.clone().unwrap_or_else(|| "HEAD".into());
        self.modal = Some(Modal::Confirm {
            title: format!("Cherry-pick {hash} onto {onto}?"),
            then: Then::CherryPick(hash),
        });
    }

    fn take_file_prompt(&mut self) {
        let key = self.changes.selected_key().unwrap_or_default();
        let (Some(comparison), Some(path)) = (&self.compare, key.strip_prefix("f:")) else {
            self.message = Some("Compare branches with b, then choose a file to take.".into());
            return;
        };
        let deleted =
            (comparison.files.iter()).any(|(code, file)| file == path && code.starts_with('D'));
        let branch = comparison.head.clone();
        let title = match deleted {
            true => format!("Delete {path}, as on {branch}?"),
            false => format!("Make {path} as on {branch}? Uncommitted edits to it are lost."),
        };
        self.modal = Some(Modal::Confirm {
            title,
            then: Then::TakeFile {
                branch,
                path: path.to_owned(),
                deleted,
            },
        });
    }

    /// Opens a Claude tab that reviews the chosen changes, or the compared branches.
    fn review(&mut self) {
        if !self.repo {
            return;
        }
        let picked: Vec<String> = self.picked.iter().cloned().collect();
        let prompt = match &self.compare {
            Some(c) => changes::review_prompt(&[], Some((&c.base, &c.head))),
            None => changes::review_prompt(&picked, None),
        };
        self.ask_claude(&prompt);
    }

    /// Opens a Claude tab that starts on `prompt`.
    fn ask_claude(&mut self, prompt: &str) {
        match self.claude.new_tab(Kind::Claude, Some(prompt)) {
            Ok(()) => self.set_focus(Focus::Claude),
            Err(err) => self.message = Some(format!("Can't start Claude Code: {err}")),
        }
    }

    /// The Changes tab's first row: what's changed, or the compared branches, and how many
    /// lines `c` or `P` would take.
    fn changes_summary(&self, width: usize) -> Line<'static> {
        let dim = Style::new().fg(Color::DarkGray);
        let (left, counts) = match &self.compare {
            Some(c) => (
                vec![
                    Span::styled(
                        c.head.clone(),
                        Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" → ", dim),
                    Span::styled(c.base.clone(), Style::new().fg(Color::Gray)),
                ],
                c.counts.values().copied().collect::<Vec<_>>(),
            ),
            None => {
                let relative = |path: &PathBuf| {
                    let path = path.strip_prefix(&self.root).ok()?;
                    Some(path.display().to_string())
                };
                let taken = (self.status.iter())
                    .filter(|(_, path)| {
                        self.picked.is_empty()
                            || relative(path).is_some_and(|file| self.picked.contains(&file))
                    })
                    .filter_map(|(_, path)| self.counts.get(path).copied())
                    .collect();
                let (text, style) = match (self.status.len(), self.picked.len()) {
                    (0, _) => (
                        "✓ Working tree clean".to_owned(),
                        Style::new().fg(Color::Green),
                    ),
                    (all, 0) => (format!("{all} changed"), Style::new().fg(Color::Gray)),
                    (all, chosen) => (
                        format!("{chosen} of {all} chosen"),
                        Style::new().fg(theme::accent()),
                    ),
                };
                (
                    vec![Span::styled(text, style.add_modifier(Modifier::BOLD))],
                    taken,
                )
            }
        };
        let total = counts
            .iter()
            .fold((0, 0), |(a, d), (added, removed)| (a + added, d + removed));
        let total = (total != (0, 0)).then_some(total);
        files::spread(left, files::counts(total), width)
    }

    /// The Changes or History tab's buttons, each with the key it presses.
    fn left_actions(&self) -> &'static [(&'static str, KeyCode)] {
        use KeyCode::Char;
        if self.left == HISTORY {
            &[
                ("c Checkout", Char('c')),
                ("b Branch", Char('b')),
                ("t Tag", Char('t')),
                ("p Pick", Char('p')),
                ("v Revert", Char('v')),
                ("x Reset", Char('x')),
                ("r Review", Char('r')),
                ("/ Find", Char('/')),
                ("a All", Char('a')),
            ]
        } else if self.compare.is_some() {
            &[
                ("p Cherry-pick", Char('p')),
                ("g Take file", Char('g')),
                ("P PR", Char('P')),
                ("r Review", Char('r')),
                ("b Compare", Char('b')),
                ("Esc Back", KeyCode::Esc),
            ]
        } else {
            &[
                ("c Commit", Char('c')),
                ("P PR", Char('P')),
                ("r Review", Char('r')),
                ("b Compare", Char('b')),
            ]
        }
    }

    fn on_left_mouse(&mut self, mouse: MouseEvent) {
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(tab) = self.left_tabs.at(mouse.column, mouse.row)
        {
            return self.set_left(tab);
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && matches!(self.left, CHANGES | HISTORY)
            && let Some(index) = self.actions.at(mouse.column, mouse.row)
        {
            let code = self.left_actions()[index].1;
            return self.on_left_key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        match self.left {
            CHANGES if self.changes.on_mouse(mouse) => self.open_change(true),
            HISTORY => {
                if self.history.on_mouse(mouse) {
                    self.open_commit();
                }
                self.history_more();
            }
            CHANGES => {}
            _ => {
                let cmd = self.files.on_mouse(mouse);
                self.run_files_cmd(cmd);
            }
        }
    }

    fn draw_left(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        let (tabs, hits) = tab_line(&LEFT_TABS.map(str::to_owned), self.left, area);
        self.left_tabs = hits;
        let tab_row = Rect {
            height: area.height.min(1),
            ..area
        };
        frame.render_widget(Paragraph::new(tabs), tab_row);
        let mut body = Rect {
            y: area.y + 1,
            height: area.height.saturating_sub(1),
            ..area
        };
        self.actions = TabHits::default();
        if matches!(self.left, CHANGES | HISTORY) && self.repo {
            let mut rows = Vec::new();
            if self.left == CHANGES {
                rows.push(self.changes_summary(body.width as usize));
            }
            let titles = self.left_actions().iter().map(|(title, _)| *title);
            let below = Rect {
                y: body.y + rows.len() as u16,
                ..body
            };
            let (buttons, hits) = button_rows(titles, below);
            self.actions = hits;
            rows.extend(buttons);
            if self.left == HISTORY && !self.history_all {
                let branch = self.branch.as_deref().unwrap_or("HEAD");
                let style = Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD);
                rows.push(Line::styled(
                    format!(" Only {branch}  (a shows all)"),
                    style,
                ));
            }
            for line in rows {
                if body.height == 0 {
                    break;
                }
                frame.render_widget(Paragraph::new(line), Rect { height: 1, ..body });
                body.y += 1;
                body.height -= 1;
            }
            if self.left == CHANGES && body.width as usize != self.changes_width {
                self.changes_width = body.width as usize;
                self.refresh_changes();
            }
        }
        let empty = match (self.repo, self.left) {
            (false, _) => "Not a git repository.",
            (true, CHANGES) => "b compares branches.",
            (true, _) if self.history_running => "Reading history...",
            (true, _) => "No commits yet.",
        };
        match self.left {
            CHANGES => self.changes.draw(frame, body, focused, empty),
            HISTORY => {
                let graph = (body.width as usize / 3).max(6);
                if graph != self.history_graph {
                    self.history_graph = graph;
                    let rows = history_rows(&self.history_commits, graph);
                    self.history.set_rows(rows);
                }
                // The selected commit's details under the list, when there's room.
                if body.height >= 18
                    && let Some(commit) = self.selected_commit()
                {
                    let height = (body.height / 3).min(12);
                    let [list, panel] =
                        Layout::vertical([Constraint::Min(0), Constraint::Length(height)])
                            .areas(body);
                    frame.render_widget(commit_details(commit), panel);
                    body = list;
                }
                self.history.draw(frame, body, focused, empty)
            }
            _ => self.files.draw(frame, body, focused),
        }
    }

    fn search_prompt(&mut self) {
        let selected = self
            .editor
            .doc()
            .and_then(|doc| doc.buf.selected_text())
            .filter(|text| !text.contains('\n'));
        let query = selected.unwrap_or_else(|| self.last_search.clone());
        self.modal = Some(Modal::input("Search project", &query, Then::SearchProject));
    }

    fn start_search(&mut self, query: &str) {
        self.last_search = query.to_owned();
        let Some(pattern) = editor::literal_regex(query) else {
            return;
        };
        self.message = Some(format!("Searching for {query}..."));
        let (tx, root, query) = (self.tx.clone(), self.root.clone(), query.to_owned());
        thread::spawn(move || {
            let (hits, more) = search::search_files(&root, &root, &pattern, MAX_SEARCH_HITS);
            let _ = tx.send(Event::SearchDone { query, hits, more });
        });
    }

    fn on_search_done(&mut self, query: String, hits: Vec<search::SearchHit>, more: bool) {
        self.needs_draw = true;
        self.message = None;
        if hits.is_empty() {
            self.message = Some(format!("No matches for {query}."));
        } else if self.modal.is_none() {
            let title = if more {
                format!("First {} matches for {query}", hits.len())
            } else {
                format!(
                    "{} match{} for {query}",
                    hits.len(),
                    if hits.len() == 1 { "" } else { "es" }
                )
            };
            let items = hits
                .iter()
                .map(|hit| {
                    format!(
                        "{}:{}: {}",
                        hit.path,
                        hit.line,
                        hit.text.trim().replace('\t', " ")
                    )
                })
                .collect();
            self.modal = Some(Modal::pick(title, items, Then::OpenMatch(query)));
        }
    }

    pub fn handle(&mut self, event: Event) {
        let input = matches!(event, Event::Input(_));
        match event {
            Event::Input(TermEvent::Key(key)) if key.kind != KeyEventKind::Release => {
                self.on_key(key)
            }
            Event::Input(TermEvent::Mouse(mouse)) => self.on_mouse(mouse),
            Event::Input(TermEvent::Paste(text)) => self.on_paste(&text),
            Event::Input(TermEvent::Resize(..)) => self.needs_draw = true,
            Event::Input(_) => {}
            Event::Tick => {
                let tree = self.files.check_disk();
                let docs = self.editor.check_disk();
                self.needs_draw |= tree || docs;
                self.tend_servers();
                if self.ticks.is_multiple_of(GIT_CHECK_EVERY) {
                    self.check_git();
                }
                self.ticks = self.ticks.wrapping_add(1);
                if std::mem::take(&mut self.resized) {
                    self.save_widths();
                }
                self.idle = self.idle.saturating_add(1);
                self.offer_update();
                // The quotes that don't fit take turns.
                self.needs_draw |= !self.quotes.is_empty() && self.ticks.is_multiple_of(QUOTE_TURN);
            }
            Event::Quotes(quotes) => {
                self.quotes_failed = quotes.is_none();
                if let Some(quotes) = quotes {
                    self.quotes = quotes;
                    self.quotes_at = Some(Instant::now());
                }
                let (title, rows) = (self.markets_title(), self.markets_rows());
                if let Some(Modal::Pick {
                    then: Then::Popover(Popover::Markets),
                    title: open_title,
                    items,
                    filter,
                    shown,
                    selected,
                    ..
                }) = &mut self.modal
                {
                    *open_title = title;
                    *shown = rank(&rows, filter);
                    *items = rows;
                    *selected = (*selected).min(shown.len().saturating_sub(1));
                }
                self.needs_draw = true;
            }
            Event::Git(snapshot) => self.on_git(snapshot),
            Event::Branch(branch, upstream) => {
                self.needs_draw |= branch != self.branch || upstream != self.upstream;
                self.branch = branch;
                self.upstream = upstream;
            }
            Event::History(log) => self.on_history(log),
            Event::Lsp { server, message } => self.on_lsp(server, message),
            Event::LspExit { server, reason } => {
                if self.servers.on_exit(server) {
                    let why = if reason.is_empty() {
                        String::new()
                    } else {
                        format!(": {reason}")
                    };
                    self.message = Some(format!("{} stopped{why}", SERVERS[server].name));
                    self.needs_draw = true;
                }
            }
            Event::SearchDone { query, hits, more } => self.on_search_done(query, hits, more),
            Event::PtyOutput { id, bytes } => {
                self.claude.on_output(id, &bytes);
                self.needs_draw = true;
            }
            Event::PtyExit { id } => {
                self.claude.on_exit(id);
                self.needs_draw = true;
            }
            Event::Ide {
                client,
                call,
                tool,
                input,
            } => self.on_ide(client, call, &tool, input),
            Event::IdeGone(client) => {
                self.editor.take_proposals(|p| p.client == client);
                self.needs_draw = true;
            }
            Event::Update(tag) => {
                if self.auto_update {
                    self.update = Some(tag)
                }
            }
            Event::Stats(rows) => {
                self.stats = rows;
                let rows = self.stats_rows();
                if let Some(Modal::Pick {
                    then: Then::Popover(Popover::Stats),
                    items,
                    filter,
                    shown,
                    selected,
                    ..
                }) = &mut self.modal
                {
                    *shown = rank(&rows, filter);
                    *items = rows;
                    *selected = (*selected).min(shown.len().saturating_sub(1));
                    self.needs_draw = true;
                }
            }
            Event::Installed(result) => self.on_installed(result),
            Event::CommitPlan(plan) => self.on_commit_plan(plan),
            Event::PrDraft(draft) => self.on_pr_draft(draft),
            Event::GitDone(result) => self.on_git_done(result),
            Event::Compared {
                base,
                head,
                comparison,
            } => self.on_compared(base, head, comparison),
        }
        if input {
            self.idle = 0;
            self.tell_selection();
        }
    }

    fn set_focus(&mut self, pane: Focus) {
        self.focus = pane;
        // Going to the files brings them back.
        self.hide_files &= pane != Focus::Files;
    }

    fn on_key(&mut self, key: KeyEvent) {
        self.needs_draw = true;
        self.message = None;
        self.selection = None;
        if self.modal.is_some() {
            self.on_modal_key(key);
        } else if !self.on_global_key(key) {
            match self.focus {
                Focus::Files => self.on_left_key(key),
                Focus::Editor => {
                    let cmd = self.editor.on_key(key, &self.clipboard);
                    self.run_editor_cmd(cmd);
                }
                Focus::Claude => {
                    if let Err(err) = self.claude.on_key(key) {
                        self.message = Some(err);
                    }
                }
            }
        }
    }

    fn find_file(&mut self) {
        let items = files::all_files(&self.root);
        if items.is_empty() {
            self.message = Some("No files found in this project.".to_owned());
        } else {
            self.modal = Some(Modal::pick("Open file", items, Then::OpenFile));
        }
    }

    /// Keys handled before the focused pane sees them, including the Claude pane.
    fn on_global_key(&mut self, key: KeyEvent) -> bool {
        if key.code == KeyCode::F(1) && key.modifiers.is_empty() {
            self.command_menu();
            return true;
        }
        // Not in the Claude pane, where Ctrl+P belongs to Claude Code.
        if key.modifiers == KeyModifiers::CONTROL
            && key.code == KeyCode::Char('p')
            && self.focus != Focus::Claude
        {
            self.find_file();
            return true;
        }
        // Not in the Claude pane either, where Ctrl+B runs a command in the background.
        if key.modifiers == KeyModifiers::CONTROL
            && key.code == KeyCode::Char('b')
            && self.focus != Focus::Claude
        {
            self.hide_files = !self.hide_files;
            if self.hide_files && self.focus == Focus::Files {
                self.focus = Focus::Editor;
            }
            return true;
        }
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('q') {
            // Kalipso can't tell whether Claude is mid-task, so an open session always asks.
            let worry = match (self.editor.has_unsaved(), !self.claude.tabs.is_empty()) {
                (true, true) => Some("Unsaved changes will be lost and Claude stopped. Quit?"),
                (true, false) => Some("Unsaved changes will be lost. Quit?"),
                (false, true) => Some("Claude will be stopped. Quit?"),
                (false, false) => None,
            };
            match worry {
                Some(title) => {
                    self.modal = Some(Modal::Confirm {
                        title: title.into(),
                        then: Then::Quit,
                    })
                }
                None => self.should_quit = true,
            }
            return true;
        }
        // Alt+Shift+←/→ moves the focused pane's border, or the editor's on that side.
        if key.modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT {
            let step = match key.code {
                KeyCode::Left => -2,
                KeyCode::Right => 2,
                _ => return false,
            };
            let border = match (self.focus, step < 0) {
                (Focus::Editor, true) => Focus::Files,
                (Focus::Editor, false) => Focus::Claude,
                (pane, _) => pane,
            };
            if let Some(edge) = self.areas.edge(border) {
                self.resize(border, edge.saturating_add_signed(step));
            }
            return true;
        }
        if key.modifiers != KeyModifiers::ALT {
            return false;
        }
        let dir = match key.code {
            KeyCode::Left => Some(Dir::Left),
            KeyCode::Right => Some(Dir::Right),
            KeyCode::Up => Some(Dir::Up),
            KeyCode::Down => Some(Dir::Down),
            _ => None,
        };
        if let Some(dir) = dir {
            self.set_focus(neighbor(self.focus, dir));
            return true;
        }
        match key.code {
            KeyCode::Char('1') => self.set_focus(Focus::Files),
            KeyCode::Char('2') => self.set_focus(Focus::Editor),
            KeyCode::Char('3') => self.set_focus(Focus::Claude),
            KeyCode::Char('z') => self.zoom = !self.zoom,
            // Not in the Claude pane, where Alt+F moves a word forward.
            KeyCode::Char('f') if self.focus != Focus::Claude => self.search_prompt(),
            KeyCode::Char('t') => self.new_tab(),
            KeyCode::Char('w') => self.close_tab(),
            KeyCode::Char('k') if self.focus == Focus::Editor => self.mention_in_claude(),
            KeyCode::PageUp => self.cycle_tab(-1),
            KeyCode::PageDown => self.cycle_tab(1),
            _ => return false,
        }
        true
    }

    fn new_tab(&mut self) {
        match self.focus {
            Focus::Editor => self.editor.new_untitled(),
            Focus::Claude => self.claude.new_menu(),
            Focus::Files => {}
        }
    }

    fn close_tab(&mut self) {
        match self.focus {
            Focus::Editor if self.editor.doc().is_some_and(|doc| doc.is_proposal()) => {
                self.resolve_proposal(false)
            }
            Focus::Editor => {
                let index = self.editor.active;
                if self.editor.doc().is_some_and(|doc| doc.buf.is_dirty()) {
                    self.modal = Some(Modal::Confirm {
                        title: "Discard unsaved changes in this tab?".into(),
                        then: Then::CloseDoc(index),
                    });
                } else {
                    self.editor.close(index);
                }
            }
            Focus::Claude => self.claude.close_tab(),
            Focus::Files => {}
        }
    }

    fn cycle_tab(&mut self, delta: isize) {
        match self.focus {
            Focus::Editor => self.editor.cycle(delta),
            Focus::Claude => self.claude.cycle(delta),
            Focus::Files => {
                let count = LEFT_TABS.len() as isize;
                self.set_left((self.left as isize + delta).rem_euclid(count) as usize);
            }
        }
    }

    fn open_file(&mut self, path: &std::path::Path) {
        match self.editor.open(path) {
            Ok(()) => self.set_focus(Focus::Editor),
            Err(err) => {
                self.message = Some(format!("Can't open {}: {err}", self.display_path(path)))
            }
        }
    }

    fn display_path(&self, path: &std::path::Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn run_files_cmd(&mut self, cmd: FilesCmd) {
        let modal = match cmd {
            FilesCmd::None => return,
            FilesCmd::Open(path) => return self.open_file(&path),
            FilesCmd::NewFile(dir) => Modal::input(
                format!("New file in {}/", self.display_path(&dir)),
                "",
                Then::NewFile(dir),
            ),
            FilesCmd::NewDir(dir) => Modal::input(
                format!("New folder in {}/", self.display_path(&dir)),
                "",
                Then::NewDir(dir),
            ),
            FilesCmd::Rename(path) => {
                let name = path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                Modal::input(format!("Rename {name} to"), &name, Then::Rename(path))
            }
            FilesCmd::Delete(path) => {
                let name = self.display_path(&path);
                let is_dir = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
                let title = if is_dir {
                    format!(
                        "Delete folder {name} and the {} items inside?",
                        files::count_inside(&path)
                    )
                } else {
                    format!("Delete {name}?")
                };
                Modal::Confirm {
                    title,
                    then: Then::Delete(path),
                }
            }
        };
        self.modal = Some(modal);
    }

    fn run_editor_cmd(&mut self, cmd: EditorCmd) {
        match cmd {
            EditorCmd::None => {}
            EditorCmd::Accept => self.resolve_proposal(true),
            EditorCmd::Message(text) => self.message = Some(text),
            EditorCmd::Definition => self.go_to_definition(),
            EditorCmd::NextProblem => self.next_problem(),
            EditorCmd::Copied(text) => self.copy(text),
            EditorCmd::SaveAs => {
                self.modal = Some(Modal::input(
                    "Save as (relative to project)",
                    "",
                    Then::SaveAs,
                ))
            }
            EditorCmd::ConfirmOverwrite => {
                self.modal = Some(Modal::Confirm {
                    title: "File changed on disk. Overwrite it with your version?".into(),
                    then: Then::Overwrite,
                });
            }
            EditorCmd::GoToLine => {
                self.modal = Some(Modal::input("Go to line", "", Then::GoToLine))
            }
            EditorCmd::Find => {
                let selected = self
                    .editor
                    .doc()
                    .and_then(|doc| doc.buf.selected_text())
                    .filter(|text| !text.contains('\n'));
                let query = selected.unwrap_or_else(|| self.editor.find_query.clone());
                self.modal = Some(Modal::input("Find", &query, Then::Find));
            }
        }
    }

    /// Copies to the internal clipboard and, through the terminal, the system one.
    fn copy(&mut self, text: String) {
        #[cfg(not(test))] // Running the tests shouldn't overwrite the clipboard.
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::clipboard::CopyToClipboard::to_clipboard_from(&text)
        );
        self.clipboard = text;
    }

    fn on_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        match modal {
            Modal::Confirm { .. } => match key.code {
                KeyCode::Char('y' | 'Y') => {
                    if let Some(Modal::Confirm { then, .. }) = self.modal.take() {
                        self.finish(then, String::new());
                    }
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => self.modal = None,
                _ => {}
            },
            Modal::Wait(_) => {
                if key.code == KeyCode::Esc {
                    self.modal = None;
                }
            }
            Modal::Input { input, .. } => match key.code {
                KeyCode::Esc => self.modal = None,
                KeyCode::Enter => {
                    if let Some(Modal::Input { input, then, .. }) = self.modal.take() {
                        self.finish(then, input.text());
                    }
                }
                _ => {
                    input.edit_key(key, 1, &self.clipboard.replace('\n', " "));
                }
            },
            Modal::Pick {
                items,
                filter,
                shown,
                selected,
                ..
            } => {
                let last = shown.len().saturating_sub(1);
                match key.code {
                    KeyCode::Esc => return self.close_modal(),
                    KeyCode::Enter => return self.choose(),
                    KeyCode::Up => *selected = selected.saturating_sub(1),
                    KeyCode::Down => *selected = (*selected + 1).min(last),
                    KeyCode::PageUp => *selected = selected.saturating_sub(10),
                    KeyCode::PageDown => *selected = (*selected + 10).min(last),
                    KeyCode::Backspace => {
                        filter.pop();
                        *shown = rank(items, filter);
                        *selected = 0;
                    }
                    KeyCode::Char(c)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        filter.push(c);
                        *shown = rank(items, filter);
                        *selected = 0;
                    }
                    _ => {}
                }
                self.preview();
            }
        }
    }

    /// Enter, or a click, on a list's row: runs it, or changes a popover's setting and stays.
    fn choose(&mut self) {
        let Some(Modal::Pick {
            items,
            shown,
            selected,
            then,
            ..
        }) = &self.modal
        else {
            return;
        };
        let Some(choice) = shown.get(*selected).map(|&index| items[index].clone()) else {
            return;
        };
        if matches!(then, Then::Popover(_))
            && !(commands::COMMANDS.iter()).any(|command| command.item() == choice)
        {
            return self.apply_setting(&choice);
        }
        if let Some(Modal::Pick { then, .. }) = self.modal.take() {
            self.finish(then, choice);
        }
    }

    /// The mouse over a popup. A list follows it and takes clicks. A click outside a popover
    /// closes it, and if that was on the footer, runs what was clicked, unless it was the same
    /// popover's button.
    fn on_modal_mouse(&mut self, mouse: MouseEvent) {
        let row = self.modal_hits.at(mouse.column, mouse.row);
        let inside = (self.modal_area).contains(Position::new(mouse.column, mouse.row));
        let Some(Modal::Pick {
            shown,
            selected,
            then,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        let open = match then {
            Then::Popover(kind) => Some(*kind),
            _ => None,
        };
        let (before, last) = (*selected, shown.len().saturating_sub(1));
        match mouse.kind {
            MouseEventKind::Moved => {
                if let Some(row) = row {
                    *selected = row;
                }
            }
            MouseEventKind::ScrollUp if inside => *selected = selected.saturating_sub(1),
            MouseEventKind::ScrollDown if inside => *selected = (*selected + 1).min(last),
            MouseEventKind::Down(MouseButton::Left) => {
                self.needs_draw = true;
                if let Some(row) = row {
                    *selected = row;
                    return self.choose();
                }
                // A list in the middle of the screen keeps what was typed into it.
                let Some(open) = open.filter(|_| !inside) else {
                    return;
                };
                self.close_modal();
                if let Some((command, rect)) = self.footer_at(mouse.column, mouse.row)
                    && !matches!(command.action, Action::Popover(kind) if kind == open)
                {
                    self.anchor = Some(rect);
                    self.run_command(command);
                }
                return;
            }
            _ => return,
        }
        if *selected != before {
            self.needs_draw = true;
            self.preview();
        }
    }

    /// Lights up the footer item under the mouse, and redraws when that's another one.
    fn hover_footer(&mut self, column: u16, row: u16) {
        let item = |at: Option<(u16, u16)>| {
            at.and_then(|(x, y)| self.footer_at(x, y))
                .map(|(_, rect)| rect)
        };
        let hover = self
            .footer_at(column, row)
            .is_some()
            .then_some((column, row));
        self.needs_draw |= item(hover) != item(self.hover);
        self.hover = hover;
    }

    /// What the footer runs where it was clicked, and where that is.
    fn footer_at(&self, column: u16, row: u16) -> Option<(&'static Command, Rect)> {
        let pos = Position::new(column, row);
        self.footer
            .iter()
            .copied()
            .find(|(_, rect)| rect.contains(pos))
    }

    /// Runs an answered popup. Failures keep the user's data and report in the status line.
    fn finish(&mut self, then: Then, value: String) {
        if let Err(err) = self.try_finish(then, &value) {
            self.message = Some(err);
        }
    }

    fn try_finish(&mut self, then: Then, value: &str) -> Result<(), String> {
        let text = |err: std::io::Error| err.to_string();
        match then {
            Then::Quit => self.should_quit = true,
            Then::Update(tag) => {
                let title = format!("Updating Kalipso to {tag}. It reopens when done.");
                self.modal = Some(Modal::Wait(title));
                update::install(self.tx.clone());
            }
            Then::Command | Then::Popover(_) => {
                let command = (commands::COMMANDS.iter())
                    .find(|command| command.item() == value)
                    .ok_or("No such command")?;
                self.run_command(command);
            }
            Then::CompareHead if value == UNCOMMITTED => self.stop_compare(),
            Then::CompareHead => {
                let items = self.base_choices(value);
                let title = format!("Compare {value} with which branch?");
                self.modal = Some(Modal::pick(
                    title,
                    items,
                    Then::CompareBase(value.to_owned()),
                ));
            }
            Then::CompareBase(head) => self.start_compare(value, &head),
            Then::PrBase => {
                let head = self.branch.clone().ok_or("Check out a branch first")?;
                self.draft_pr(value.to_owned(), head);
            }
            Then::Commit(plan) => {
                self.in_background("Committing...", move |root| changes::commit(root, &plan))
            }
            Then::OpenPr(draft) => self.in_background("Opening the pull request...", move |root| {
                changes::open_pr(root, &draft)
            }),
            Then::CherryPick(hash) => self.in_background("Cherry-picking...", move |root| {
                changes::cherry_pick(root, &hash)
            }),
            Then::Checkout => {
                let target = value.to_owned();
                self.in_background("Checking out...", move |root| {
                    changes::switch(root, &target)
                })
            }
            Then::Branch(hash) => {
                let name = value.trim().to_owned();
                self.in_background("Making the branch...", move |root| {
                    changes::branch_at(root, &name, &hash)
                })
            }
            Then::Tag(hash) => {
                let name = value.trim().to_owned();
                self.in_background("Tagging...", move |root| changes::tag(root, &name, &hash))
            }
            Then::Revert { hash, merge } => self.in_background("Reverting...", move |root| {
                changes::revert(root, &hash, merge)
            }),
            Then::ResetMode(hash) => {
                let mode = value.split(':').next().unwrap_or_default().to_lowercase();
                if mode == "hard" {
                    let onto = self.branch.clone().unwrap_or_else(|| "HEAD".into());
                    self.modal = Some(Modal::Confirm {
                        title: format!(
                            "Discard every uncommitted change and reset {onto} to {hash}?"
                        ),
                        then: Then::HardReset(hash),
                    });
                } else {
                    self.in_background("Resetting...", move |root| {
                        changes::reset(root, &hash, &mode)
                    });
                }
            }
            Then::HardReset(hash) => self.in_background("Resetting...", move |root| {
                changes::reset(root, &hash, "hard")
            }),
            Then::FindCommit => {
                self.history_find = value.to_owned();
                self.find_commit();
            }
            Then::TakeFile {
                branch,
                path,
                deleted,
            } => self.in_background("Taking the file...", move |root| {
                changes::take_file(root, &branch, &path, deleted)
            }),
            Then::StartServer(index) => {
                self.servers
                    .trust(SERVERS[index].name)
                    .map_err(|err| format!("Couldn't save that choice: {err}"))?;
                self.start_server(index);
                match self.pending_retry.take() {
                    Some(Retry::Definition) => self.go_to_definition(),
                    Some(Retry::Problems) => {
                        self.message = Some(format!(
                            "{} is starting. F8 will list problems once it has found them.",
                            SERVERS[index].name
                        ))
                    }
                    None => {}
                }
            }
            Then::OpenFile => {
                let path = self.root.join(value);
                self.files.reveal(&path);
                self.open_file(&path);
            }
            Then::SearchProject => {
                if !value.trim().is_empty() {
                    self.start_search(value);
                }
            }
            Then::OpenMatch(query) => {
                let pattern =
                    regex::Regex::new(r"^(.*?):(\d+): ").map_err(|err| err.to_string())?;
                let found = pattern
                    .captures(value)
                    .ok_or("That match can't be opened")?;
                let line = found[2].parse().map_err(|_| "Bad line number")?;
                let path = self.root.join(&found[1]);
                self.files.reveal(&path);
                self.open_file(&path);
                self.editor.find_query = query;
                self.editor.go_to_line(line);
                let cmd = self.editor.find_next(true);
                self.run_editor_cmd(cmd);
            }
            Then::CloseDoc(index) => self.editor.close(index),
            Then::GoToLine => {
                let line = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("Not a line number: {value}"))?;
                self.editor.go_to_line(line);
            }
            Then::Find => {
                self.editor.find_query = value.to_owned();
                let cmd = self.editor.find_next(true);
                self.run_editor_cmd(cmd);
            }
            Then::Overwrite => {
                let doc = self.editor.doc().ok_or("No file open")?;
                let path = doc.path.clone().ok_or("No file path")?;
                doc.save_to(&path).map_err(text)?;
            }
            Then::SaveAs => {
                let path = safe_join(&self.root, value)?;
                if path.exists() {
                    return Err(format!("{value} already exists"));
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(text)?;
                }
                self.editor
                    .doc()
                    .ok_or("No file open")?
                    .save_to(&path)
                    .map_err(text)?;
                self.files.reveal(&path);
            }
            Then::NewFile(dir) => {
                let path = safe_join(&dir, value)?;
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(text)?;
                }
                fs::File::create_new(&path).map_err(|err| format!("{value}: {err}"))?;
                self.files.reveal(&path);
                self.open_file(&path);
            }
            Then::NewDir(dir) => {
                let path = safe_join(&dir, value)?;
                if path.exists() {
                    return Err(format!("{value} already exists"));
                }
                fs::create_dir_all(&path).map_err(text)?;
                self.files.reveal(&path);
            }
            Then::Rename(old) => {
                let parent = old.parent().ok_or("Can't rename the project root")?;
                let new = safe_join(parent, value)?;
                if new == old {
                    return Ok(());
                }
                if new.exists() {
                    return Err(format!("{value} already exists"));
                }
                if let Some(folder) = new.parent() {
                    fs::create_dir_all(folder).map_err(text)?;
                }
                fs::rename(&old, &new).map_err(text)?;
                self.editor.path_renamed(&old, &new);
                self.files.reveal(&new);
            }
            Then::Delete(path) => {
                files::delete(&path).map_err(text)?;
                self.files.refresh();
                self.editor.check_disk();
            }
        }
        Ok(())
    }

    fn on_paste(&mut self, text: &str) {
        self.needs_draw = true;
        match &mut self.modal {
            Some(Modal::Input { input, .. }) => input.insert(&text.replace(['\r', '\n'], " ")),
            Some(Modal::Pick {
                items,
                filter,
                shown,
                selected,
                ..
            }) => {
                filter.push_str(&text.replace(['\r', '\n'], " "));
                *shown = rank(items, filter);
                *selected = 0;
            }
            Some(Modal::Confirm { .. } | Modal::Wait(_)) => {}
            None if self.focus == Focus::Editor => self.editor.paste(text),
            None if self.focus == Focus::Claude => self.claude.paste(text),
            None => {}
        }
    }

    fn on_mouse(&mut self, mouse: MouseEvent) {
        if mouse.kind == MouseEventKind::Moved {
            self.hover_footer(mouse.column, mouse.row);
        }
        if self.modal.is_some() {
            return self.on_modal_mouse(mouse);
        }
        if mouse.kind == MouseEventKind::Moved {
            return;
        }
        self.needs_draw = true;
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((command, rect)) = self.footer_at(mouse.column, mouse.row)
        {
            self.anchor = Some(rect);
            return self.run_command(command);
        }
        if self.drag_border(mouse) {
            return;
        }
        let under = self.areas.pane_at(mouse.column, mouse.row);
        self.track_selection(mouse, under);
        let target = match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(pane) = under {
                    self.set_focus(pane);
                }
                under
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => under,
            _ => Some(self.focus),
        };
        match target {
            Some(Focus::Files) => self.on_left_mouse(mouse),
            Some(Focus::Editor) => self.editor.on_mouse(mouse),
            Some(Focus::Claude) => {
                if let Err(err) = self.claude.on_mouse(mouse) {
                    self.message = Some(err);
                }
            }
            None => {}
        }
    }

    /// Dragging the border between two panes resizes them. Returns whether it used the mouse.
    fn drag_border(&mut self, mouse: MouseEvent) -> bool {
        match (mouse.kind, self.resizing) {
            (MouseEventKind::Down(MouseButton::Left), _) => {
                self.resizing = self.areas.border_at(mouse.column, mouse.row);
                if self.resizing.is_none() {
                    return false;
                }
                self.selection = None;
            }
            (MouseEventKind::Drag(MouseButton::Left), Some((pane, offset))) => {
                self.resize(pane, mouse.column + offset)
            }
            (MouseEventKind::Up(MouseButton::Left), Some(_)) => self.resizing = None,
            _ => return false,
        }
        true
    }

    /// Moves the left edge of the pane right of `border` to `edge`, leaving every pane at least
    /// [`MIN_PANE_WIDTH`] wide when there's room.
    fn resize(&mut self, border: Focus, edge: u16) {
        let Areas {
            files,
            editor,
            claude,
            ..
        } = self.areas;
        let total = files.width + editor.width + claude.width;
        let room = |other: u16| total.saturating_sub(other + MIN_PANE_WIDTH);
        let share = |width: u16, other: u16| {
            width.min(room(other)).max(MIN_PANE_WIDTH) as f32 / total as f32
        };
        match border {
            Focus::Files => self.files_width = share(edge.saturating_sub(files.x), claude.width),
            Focus::Claude => {
                self.claude_width = share(claude.right().saturating_sub(edge), files.width)
            }
            Focus::Editor => return,
        }
        self.resized = true;
    }

    fn save_widths(&mut self) {
        self.servers.config["panes"] = json!({
            "files": self.files_width,
            "claude": self.claude_width,
        });
        if let Err(err) = self.servers.save_config() {
            self.message = Some(format!("Can't save the pane sizes: {err}"));
            self.needs_draw = true;
        }
    }

    /// Dragging in the Claude pane selects text. The editor has its own selection.
    fn track_selection(&mut self, mouse: MouseEvent, under: Option<Focus>) {
        let position = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let pane = under.filter(|&pane| pane == Focus::Claude);
                self.selection = pane.map(|pane| TextSelection {
                    pane,
                    start: position,
                    end: position,
                    copy: false,
                });
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(selection) = &mut self.selection {
                    selection.end = position;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => match &mut self.selection {
                Some(selection) if selection.start != selection.end => selection.copy = true,
                Some(_) => {
                    self.selection = None;
                    self.open_url_at(position);
                }
                None => {}
            },
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => self.selection = None,
            _ => {}
        }
    }

    /// A click on a URL in the Claude pane opens it, as the window can't see the click.
    fn open_url_at(&mut self, (column, row): (u16, u16)) {
        if let Some(url) = self.claude.url_at(column, row) {
            self.open_url(url);
        }
    }

    fn open_url(&mut self, url: String) {
        self.message = Some(match term::open_url(&url) {
            Ok(()) => format!("Opening {url}"),
            Err(err) => format!("Can't open {url}: {err}"),
        });
    }

    fn draw_selection(&mut self, frame: &mut Frame) {
        let Some(selection) = &mut self.selection else {
            return;
        };
        let rect = self.areas.get(selection.pane).inner(Margin::new(1, 1));
        if rect.is_empty() {
            return;
        }
        let text = read_selection(frame.buffer_mut(), rect, selection.start, selection.end);
        if std::mem::take(&mut selection.copy) && !text.trim().is_empty() {
            self.message = Some(format!("Copied {} characters.", text.chars().count()));
            self.copy(text);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let active = (self.editor.docs.get(self.editor.active)).and_then(|doc| doc.path.as_deref());
        self.files.set_active(active);
        let files = if self.hide_files {
            0.0
        } else {
            self.files_width
        };
        self.areas = Areas::compute(
            frame.area(),
            self.zoom.then_some(self.focus),
            files,
            self.claude_width,
        );
        for pane in Focus::ALL {
            let area = self.areas.get(pane);
            if area.is_empty() {
                continue;
            }
            let focused = self.focus == pane && self.modal.is_none();
            let mut block = pane_block(pane, self.focus == pane);
            // The project's name, on the middle pane or the one zoomed in.
            if pane == (if self.zoom { self.focus } else { Focus::Editor }) {
                block = with_name(block, pane, area.width, &self.project_name());
            }
            let inner = block.inner(area);
            frame.render_widget(block, area);
            match pane {
                Focus::Files => self.draw_left(frame, inner, focused),
                Focus::Editor => self.editor.draw(frame, inner, focused),
                Focus::Claude => {
                    if let Some(err) = self.claude.draw(frame, inner, focused) {
                        self.message = Some(err);
                    }
                }
            }
        }
        self.draw_selection(frame);
        self.draw_footer(frame, self.areas.status);
        if let Some(modal) = &self.modal {
            (self.modal_area, self.modal_hits) =
                draw_modal(frame, modal, &|item| self.is_set(item));
        }
    }

    /// The bottom row: the focused pane, the buttons, market quotes (or instead a message, or
    /// a mode's keys), then the branch and its state, and the version. A ▴ marks the buttons
    /// that open a popover; the quotes, the branch and the version open one too.
    fn draw_footer(&mut self, frame: &mut Frame, area: Rect) {
        self.footer.clear();
        if area.is_empty() {
            return;
        }
        let open = match &self.modal {
            Some(Modal::Pick {
                then: Then::Popover(kind),
                ..
            }) => Some(*kind),
            _ => None,
        };
        let hovered =
            |rect: Rect| (self.hover).is_some_and(|(x, y)| rect.contains(Position::new(x, y)));
        let info = self.project_info();
        let info_width = info.iter().map(|(span, _)| span.width()).sum::<usize>() as u16;
        let [left, info_area] = Layout::horizontal([
            Constraint::Min(0),
            Constraint::Length(info_width.min(area.width)),
        ])
        .areas(area);
        let chip = Style::new().fg(Color::Black).bg(theme::accent());
        // Not bold: terminals brighten bold black, which then fades into the accent.
        let title = Span::styled(self.focus.title(), chip);
        let mut x = left.x + title.width() as u16;
        let mut spans = vec![title];
        // A message or a mode's keys hide the buttons it needs the room of, until it goes.
        let notice = self.notice();
        let room = notice
            .as_ref()
            .map_or(0, |notice| notice.width() as u16 + 1);
        for (label, name) in commands::FOOTER {
            let command = commands::named(name).expect("a footer button's command");
            let kind = match command.action {
                Action::Popover(kind) => Some(kind),
                Action::Keys(_) => None,
            };
            let mark = if kind.is_some() { " ▴ " } else { " " };
            let width = (label.width() + 1 + mark.width()) as u16;
            if x + width + room > left.right() {
                break; // Only the buttons that fit.
            }
            let rect = Rect::new(x, area.y, width, 1);
            let accent = Style::new().fg(theme::accent());
            let (style, mark_style) = if kind.is_some() && kind == open {
                (chip, chip)
            } else if hovered(rect) {
                (accent.add_modifier(Modifier::BOLD), accent)
            } else {
                (Style::new(), Style::new().fg(theme::MUTED))
            };
            spans.push(Span::styled(format!(" {label}"), style));
            spans.push(Span::styled(mark, mark_style));
            self.footer.push((command, rect));
            x += width;
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), left);
        let middle = Rect::new(x, area.y, left.right().saturating_sub(x), 1);
        let line = match notice {
            Some(mut notice) => {
                notice.spans.insert(0, Span::raw(" ")); // Keeps the line's color.
                notice
            }
            None => {
                let line = self.quotes_line(middle.width as usize);
                let rect = Rect::new(x, area.y, line.width() as u16, 1);
                if !rect.is_empty() {
                    let markets = commands::popover_command(Popover::Markets);
                    self.footer.push((markets, rect));
                }
                if hovered(rect) {
                    line.patch_style(Modifier::UNDERLINED)
                } else {
                    line
                }
            }
        };
        frame.render_widget(Paragraph::new(line), middle);
        let mut x = info_area.x;
        let mut line = Vec::new();
        for (mut span, kind) in info {
            let width = (span.width() as u16).min(info_area.right().saturating_sub(x));
            let rect = Rect::new(x, area.y, width, 1);
            if width > 0 {
                self.footer.push((commands::popover_command(kind), rect));
            }
            if hovered(rect) {
                span = span.patch_style(Modifier::UNDERLINED);
            }
            x += width;
            line.push(span);
        }
        frame.render_widget(Paragraph::new(Line::from(line)), info_area);
    }

    fn project_name(&self) -> String {
        (self.root.file_name()).map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into(),
        )
    }

    /// The branch and its state, which open the Git popover, then the version, or the update
    /// waiting, which opens Kalipso's.
    fn project_info(&self) -> Vec<(Span<'static>, Popover)> {
        let mut spans = Vec::new();
        let branch = Style::new().fg(theme::BRANCH);
        if let Some(name) = &self.branch {
            // Long names leave room for the rest. The Git popover has it whole.
            let name = match name.chars().nth(BRANCH_CHARS) {
                Some(_) => name.chars().take(BRANCH_CHARS - 1).collect::<String>() + "…",
                None => name.clone(),
            };
            spans.push(Span::styled(format!(" ⎇ {name}"), branch));
            if let Some((ahead, behind)) = self.upstream
                && (ahead, behind) != (0, 0)
            {
                spans.push(Span::styled(format!(" ↑{ahead} ↓{behind}"), branch));
            }
        }
        if self.repo {
            spans.push(match self.status.len() {
                0 => Span::styled("  ✓ clean", Style::new().fg(theme::RISE)),
                count => Span::styled(format!("  ● {count} changed"), Style::new().fg(theme::NOTE)),
            });
        }
        let mut spans: Vec<_> = (spans.into_iter())
            .map(|span| (span, Popover::Git))
            .collect();
        let version = match &self.update {
            Some(tag) => Span::styled(
                format!("  update {tag} ▴ "),
                Style::new().fg(theme::NOTE).add_modifier(Modifier::BOLD),
            ),
            None => Span::styled(
                format!("  v{} ▴ ", env!("CARGO_PKG_VERSION")),
                Style::new().fg(theme::MUTED),
            ),
        };
        spans.push((version, Popover::Kalipso));
        spans
    }

    /// A message, or the keys of a mode the focused pane is in, for the footer to show
    /// instead of the quotes. A pane's usual keys are in the Keys popover.
    fn notice(&self) -> Option<Line<'static>> {
        if let Some(message) = &self.message {
            return Some(Line::styled(message.clone(), Style::new().fg(theme::NOTE)));
        }
        let hints = match self.focus {
            Focus::Files if self.left == CHANGES && self.compare.is_some() => files::COMPARE_HINTS,
            Focus::Files => return None,
            Focus::Editor => self.editor.hints(),
            Focus::Claude => self.claude.hints(),
        };
        let modes = [
            files::COMPARE_HINTS,
            editor::PROPOSAL_HINTS,
            term::MENU_HINTS,
            term::SCROLL_HINTS,
        ];
        (modes.contains(&hints)).then(|| Line::styled(hints, Style::new().fg(theme::MUTED)))
    }

    /// The market quotes that fit in `width`: a gray label, the price, and today's change in
    /// green or red. Closed markets' prices are gray, and so is everything when the quotes are
    /// old. Quotes that don't all fit take turns, moving on by one every [`QUOTE_TURN`]
    /// seconds.
    fn quotes_line(&self, width: usize) -> Line<'static> {
        let muted = Style::new().fg(theme::MUTED);
        if !self.show_quotes {
            return Line::default();
        }
        if self.quotes.is_empty() {
            return match self.quotes_failed {
                true if width >= 16 => Line::styled(" markets offline", muted),
                _ => Line::default(),
            };
        }
        let stale = (self.quotes_at).is_some_and(|at| at.elapsed() > QUOTES_STALE);
        let quotes: Vec<[Span<'static>; 3]> = (self.quotes.iter())
            .map(|quote| {
                let price = if stale || !quote.open {
                    muted
                } else {
                    Style::new()
                };
                let change = match quote.direction() {
                    _ if stale => muted,
                    1 => Style::new().fg(theme::RISE),
                    -1 => Style::new().fg(theme::FALL),
                    _ => muted,
                };
                [
                    Span::styled(format!(" {} ", quote.label), muted),
                    Span::styled(quote.price_text(), price),
                    Span::styled(format!(" {} ", quote.change_text()), change),
                ]
            })
            .collect();
        let total: usize = quotes.iter().flatten().map(Span::width).sum();
        let first = if total <= width {
            0
        } else {
            (self.ticks / QUOTE_TURN) as usize % quotes.len()
        };
        let mut used = 0;
        let mut line = Vec::new();
        let count = quotes.len();
        for quote in quotes.into_iter().cycle().skip(first).take(count) {
            used += quote.iter().map(Span::width).sum::<usize>();
            if used > width {
                break;
            }
            line.extend(quote);
        }
        Line::from(line)
    }

    /// The Markets popover's title: how old the quotes are.
    fn markets_title(&self) -> String {
        let age = |at: Instant| match at.elapsed().as_secs() {
            secs @ 0..60 => format!("{secs} s"),
            secs @ 60..3600 => format!("{} min", secs / 60),
            secs => format!("{} h", secs / 3600),
        };
        match (self.quotes_at, self.quotes_failed) {
            (Some(at), false) => format!("Markets · updated {} ago", age(at)),
            (Some(at), true) => format!("Markets · offline, from {} ago", age(at)),
            (None, true) => "Markets · offline".to_owned(),
            (None, false) => "Markets".to_owned(),
        }
    }

    /// A row per quote, which opens its page on Yahoo Finance, then the setting.
    fn markets_rows(&self) -> Vec<String> {
        let price_width = (self.quotes.iter())
            .map(|quote| quote.price_text().len())
            .max()
            .unwrap_or(0);
        let mut rows: Vec<String> = (self.quotes.iter())
            .map(|quote| {
                format!(
                    "{:<7}{:>price_width$}  {:<7} {}{}",
                    quote.label,
                    quote.price_text(),
                    quote.change_text(),
                    quote.name,
                    if quote.open { "" } else { " · closed" },
                )
            })
            .collect();
        if rows.is_empty() {
            rows.push(match (self.show_quotes, self.quotes_failed) {
                (false, _) => "Quotes are off".to_owned(),
                (true, true) => "Can't reach Yahoo Finance".to_owned(),
                (true, false) => "Loading quotes...".to_owned(),
            });
        }
        rows.push(SHOW_QUOTES.to_owned());
        rows
    }

    /// The quote a Markets popover row is for.
    fn quote_in(&self, row: &str) -> Option<&market::Quote> {
        let label = row.split(' ').next()?;
        self.quotes.iter().find(|quote| quote.label == label)
    }
}

/// The Files and Claude panes' shares of the width from the settings, or the defaults.
fn saved_widths(config: &Value) -> (f32, f32) {
    let share = |key: &str, default: f32| {
        (config["panes"][key].as_f64())
            .map(|share| share as f32)
            .filter(|share| (0.0..0.9).contains(share))
            .unwrap_or(default)
    };
    (share("files", 0.18), share("claude", 0.4))
}

/// Where a file's `git status --short` letters put it in the Changes tab, as VS Code does:
/// 0 for a merge conflict, 1 for staged, 2 for changed in the working tree. With its letter.
fn change_kind(code: &str) -> (usize, char) {
    let mut letters = code.chars();
    let (staged, unstaged) = (letters.next().unwrap_or(' '), letters.next().unwrap_or(' '));
    match (staged, unstaged) {
        ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => (0, '!'),
        ('?', _) => (2, 'U'),
        (staged, ' ') => (1, staged),
        (_, unstaged) => (2, unstaged),
    }
}

/// The Changes tab: the changed files in sections (conflicts, staged, changed), each keyed by
/// its path relative to `root`, laid out for `width` columns. Files chosen with Space have a
/// filled dot.
fn change_rows(
    root: &Path,
    status: &[(String, PathBuf)],
    counts: &HashMap<PathBuf, (usize, usize)>,
    picked: &BTreeSet<String>,
    width: usize,
) -> Vec<(Line<'static>, String)> {
    let mut sections: [Vec<(Line<'static>, String)>; 3] = Default::default();
    for (code, path) in status {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.display().to_string();
        let (section, letter) = change_kind(code);
        let chosen = Some(picked.contains(&relative));
        let line = files::change_line(&relative, letter, counts.get(path).copied(), chosen, width);
        sections[section].push((line, relative));
    }
    let titles = ["Merge conflicts", "Staged", "Changes"];
    let mut rows = Vec::new();
    for (title, section) in titles.into_iter().zip(sections) {
        if !section.is_empty() {
            rows.push((
                files::section_line(title, section.len(), width),
                String::new(),
            ));
            rows.extend(section);
        }
    }
    rows
}

/// The Changes tab while comparing branches: the commits, keyed `c:<hash>`, then the files,
/// keyed `f:<path>`, laid out for `width` columns.
fn compare_rows(comparison: &git::Comparison, width: usize) -> Vec<(Line<'static>, String)> {
    let dim = Style::new().fg(Color::DarkGray);
    let count = comparison.commits.len();
    let mut rows = vec![(files::section_line("Commits", count, width), String::new())];
    for commit in &comparison.commits {
        let left = vec![
            Span::styled(format!("{} ", commit.hash), Style::new().fg(Color::Yellow)),
            Span::raw(commit.subject.clone()),
        ];
        let right = vec![Span::styled(files::short_age(&commit.date), dim)];
        let line = files::spread(left, right, width);
        rows.push((line, format!("c:{}", commit.hash)));
    }
    let count = comparison.files.len();
    rows.push((files::section_line("Files", count, width), String::new()));
    for (code, path) in &comparison.files {
        let letter = code.chars().next().unwrap_or('M');
        let counts = comparison.counts.get(path).copied();
        let line = files::change_line(path, letter, counts, None, width);
        rows.push((line, format!("f:{path}")));
    }
    rows
}

/// The History tab's reset modes. The word before the colon is git's.
const RESETS: [&str; 3] = [
    "Soft: keep the changes since in the index",
    "Mixed: keep the changes since in the files",
    "Hard: discard them and every uncommitted change",
];

/// The History tab: the branch graph, at most `graph` columns of it, then each commit's hash,
/// refs, subject, author and age, keyed by its short hash.
fn history_rows(commits: &[git::Commit], graph: usize) -> Vec<(Line<'static>, String)> {
    let graphs = graph::rows(commits, graph);
    (commits.iter().zip(graphs))
        .map(|(commit, mut spans)| {
            spans.push(Span::styled(
                format!("{} ", commit.short),
                Style::new().fg(Color::Yellow),
            ));
            spans.extend(ref_spans(&commit.refs));
            spans.push(Span::raw(commit.subject.clone()));
            spans.push(Span::styled(
                format!("  {}, {}", commit.author, commit.age),
                Style::new().fg(Color::DarkGray),
            ));
            (Line::from(spans), commit.short.clone())
        })
        .collect()
}

/// A commit's names as git shows them, each coloured by kind: `(HEAD -> main, origin/main) `.
fn ref_spans(refs: &[Ref]) -> Vec<Span<'static>> {
    if refs.is_empty() {
        return Vec::new();
    }
    let gray = Style::new().fg(Color::DarkGray);
    let mut spans = vec![Span::styled("(", gray)];
    for (index, name) in refs.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(", ", gray));
        }
        let color = match name {
            Ref::Head(_) => theme::accent(),
            Ref::Branch(_) => Color::Green,
            Ref::Remote(_) => Color::Red,
            Ref::Tag(_) => Color::Yellow,
        };
        let style = Style::new().fg(color).add_modifier(Modifier::BOLD);
        spans.push(Span::styled(name.label(), style));
    }
    spans.push(Span::styled(") ", gray));
    spans
}

/// The History tab's panel about the selected commit: who made it and when, its parents and
/// names, and its whole message.
fn commit_details(commit: &git::Commit) -> Paragraph<'static> {
    let gray = Style::new().fg(Color::DarkGray);
    let mut lines = vec![
        Line::styled(commit.hash.clone(), Style::new().fg(Color::Yellow)),
        Line::from(vec![
            Span::raw(commit.author.clone()),
            Span::styled(format!(" <{}>", commit.email), gray),
        ]),
        Line::styled(format!("{} ({})", commit.date, commit.age), gray),
    ];
    if !commit.parents.is_empty() {
        let short = commit.short.len();
        let parents: Vec<&str> = (commit.parents.iter())
            .map(|parent| &parent[..short.min(parent.len())])
            .collect();
        let label = if parents.len() > 1 {
            "Merges"
        } else {
            "Parent"
        };
        lines.push(Line::styled(
            format!("{label} {}", parents.join(", ")),
            gray,
        ));
    }
    if !commit.refs.is_empty() {
        lines.push(Line::from(ref_spans(&commit.refs)));
    }
    lines.push(Line::styled(
        commit.subject.clone(),
        Style::new().add_modifier(Modifier::BOLD),
    ));
    lines.extend(commit.body.lines().map(|line| Line::raw(line.to_owned())));
    let block = Block::new().borders(Borders::TOP).border_style(gray);
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block)
}

/// The bordered frame around a pane, highlighted when focused.
pub fn pane_block(pane: Focus, focused: bool) -> Block<'static> {
    let (border, title) = if focused {
        (
            Style::new().fg(theme::accent()),
            Style::new()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        )
    } else {
        (
            Style::new().fg(Color::DarkGray),
            Style::new().fg(Color::Gray),
        )
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Span::styled(pane.title(), title))
}

/// `block` with the project's name in the middle of its top border, if it fits beside the pane's
/// own title, `width` columns wide.
fn with_name(block: Block<'static>, pane: Focus, width: u16, name: &str) -> Block<'static> {
    let name = format!(" {name} ");
    let room = width.saturating_sub(name.width() as u16 + 2) / 2;
    if room < pane.title().width() as u16 + 2 {
        return block;
    }
    block.title(Line::styled(name, Style::new().fg(Color::DarkGray)).centered())
}

/// A footer popover: a list right above its button, or in the middle when F1 opened it. Its
/// settings have a ✓ when `is_set`. Returns where it is and where each row is.
fn draw_popover(
    frame: &mut Frame,
    modal: &Modal,
    is_set: &dyn Fn(&str) -> Option<bool>,
) -> (Rect, TabHits) {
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
        return (Rect::default(), TabHits::default());
    };
    let screen = frame.area();
    let rows = shown.len().clamp(1, POPOVER_ROWS) as u16;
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
        Some(anchor) => {
            let bottom = anchor.y.clamp(screen.y, screen.bottom());
            let height = (rows + 2).min(bottom - screen.y);
            let x = (anchor.x.min(screen.right().saturating_sub(width))).max(screen.x);
            Rect::new(x, bottom - height, width, height)
        }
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
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    let mut hits = Vec::new();
    if inner.is_empty() {
        return (area, TabHits(hits));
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
        let check = if is_set(item) == Some(true) {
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
    (area, TabHits(hits))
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
fn popup_block(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::accent()))
        .style(Style::new().bg(Color::Black))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

/// Draws the popup. Returns where it is and, for a list, where each row is.
fn draw_modal(
    frame: &mut Frame,
    modal: &Modal,
    is_set: &dyn Fn(&str) -> Option<bool>,
) -> (Rect, TabHits) {
    if let Modal::Pick {
        then: Then::Popover(_),
        ..
    } = modal
    {
        return draw_popover(frame, modal, is_set);
    }
    let screen = frame.area();
    // Fade what's behind, so the eye goes to the popup. Popovers are small menus and don't.
    frame
        .buffer_mut()
        .set_style(screen, Style::new().add_modifier(Modifier::DIM));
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
    let area = Rect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 3,
        width,
        height,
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
        return (area, TabHits(hits)); // Too small to show anything inside the border.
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
    (area, TabHits(hits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::sync::mpsc;

    #[test]
    fn mentions_name_the_selected_lines() {
        let pos = |line, col| editor::Pos { line, col };
        assert_eq!(mention("src/a.rs", None), "@src/a.rs");
        assert_eq!(mention("a.rs", Some((pos(4, 2), pos(4, 7)))), "@a.rs#L5");
        assert_eq!(mention("a.rs", Some((pos(4, 0), pos(9, 3)))), "@a.rs#L5-10");
        assert_eq!(
            mention("a.rs", Some((pos(4, 0), pos(6, 0)))),
            "@a.rs#L5-6",
            "whole lines selected with Shift+Down end at the start of the next"
        );
    }

    #[test]
    fn claude_proposes_a_change_and_the_user_accepts_or_rejects_it() {
        use std::time::Duration;
        let (mut app, dir) = app_in("proposal");
        let file = dir.join("a.txt");
        fs::write(&file, "old\n").unwrap();
        let (tx, rx) = mpsc::sync_channel(64);
        app.ide = Some(Ide::start(&dir, &dir.join("locks"), tx).unwrap());
        let mut claude = ide::tests::client(&dir.join("locks"));
        let propose = |app: &mut App, claude: &mut std::net::TcpStream, id: u64| {
            let input = json!({
                "old_file_path": file,
                "new_file_path": file,
                "new_file_contents": "new\n",
                "tab_name": "edit a.txt",
            });
            let params = json!({"name": "openDiff", "arguments": input});
            let call =
                json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
            ide::tests::send(claude, call);
            app.handle(rx.recv_timeout(Duration::from_secs(5)).unwrap());
            assert_eq!(app.editor.doc().unwrap().title(), "a.txt (proposed)");
        };
        app.focus = Focus::Editor;

        propose(&mut app, &mut claude, 1);
        press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
        let reply = ide::tests::receive(&mut claude);
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["content"][0]["text"], "FILE_SAVED");
        assert_eq!(reply["result"]["content"][1]["text"], "new\n");
        assert!(app.editor.docs.is_empty(), "the proposal's tab closes");
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "old\n",
            "Claude writes it"
        );

        propose(&mut app, &mut claude, 2);
        app.handle(alt(KeyCode::Char('w')));
        let reply = ide::tests::receive(&mut claude);
        assert_eq!(reply["id"], 2);
        assert_eq!(reply["result"]["content"][0]["text"], "DIFF_REJECTED");
        assert!(app.editor.docs.is_empty());

        // Claude names the file, and reading a pipe would block forever.
        let pipe = dir.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let input =
            json!({"old_file_path": pipe, "new_file_path": pipe, "new_file_contents": "x\n"});
        app.open_diff(1, json!({}), &input);
        assert_eq!(app.editor.doc().unwrap().title(), "pipe (proposed)");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn navigation_is_spatial() {
        use Dir::*;
        use Focus::*;
        assert_eq!(neighbor(Files, Right), Editor);
        assert_eq!(neighbor(Editor, Right), Claude);
        assert_eq!(neighbor(Claude, Left), Editor);
        assert_eq!(neighbor(Editor, Left), Files);
        // Moves with nothing in that direction stay put.
        assert_eq!(neighbor(Files, Left), Files);
        assert_eq!(neighbor(Claude, Right), Claude);
        assert_eq!(neighbor(Editor, Up), Editor);
        assert_eq!(neighbor(Claude, Down), Claude);
    }

    fn test_app() -> App {
        let (tx, _rx) = mpsc::sync_channel(8);
        App::new(PathBuf::from("."), tx)
    }

    fn app_in(name: &str) -> (App, PathBuf) {
        let dir = std::env::temp_dir().join(format!("kalipso-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (tx, _rx) = mpsc::sync_channel(8);
        (App::new(dir.clone(), tx), dir)
    }

    fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
        app.handle(Event::Input(TermEvent::Key(KeyEvent::new(code, modifiers))));
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c), KeyModifiers::NONE);
        }
    }

    #[test]
    fn new_file_prompt_creates_and_opens_it_then_save_writes_to_disk() {
        let (mut app, dir) = app_in("newfile");
        type_text(&mut app, "n");
        type_text(&mut app, "sub/hello.txt");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Editor);
        assert!(dir.join("sub/hello.txt").is_file());
        type_text(&mut app, "hi");
        press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(fs::read_to_string(dir.join("sub/hello.txt")).unwrap(), "hi");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_file_and_rename_refuse_to_overwrite_or_escape() {
        let (mut app, dir) = app_in("refuse");
        fs::write(dir.join("a.txt"), "A").unwrap();
        fs::write(dir.join("b.txt"), "B").unwrap();
        app.files.refresh();

        type_text(&mut app, "n");
        type_text(&mut app, "a.txt");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.message.is_some());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "A");

        type_text(&mut app, "r");
        type_text(&mut app, "b.txt");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.message.as_deref().unwrap().contains("already exists"));
        assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "B");

        type_text(&mut app, "n");
        type_text(&mut app, "../escaped.txt");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!dir.parent().unwrap().join("escaped.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_moves_the_open_buffer_and_delete_needs_confirmation() {
        let (mut app, dir) = app_in("rename");
        fs::write(dir.join("old.txt"), "text").unwrap();
        app.files.refresh();
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);

        type_text(&mut app, "r");
        type_text(&mut app, "new.txt");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(dir.join("new.txt").is_file() && !dir.join("old.txt").exists());
        assert_eq!(
            app.editor.docs[0].path.as_deref(),
            Some(dir.join("new.txt").as_path())
        );

        type_text(&mut app, "d");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(
            dir.join("new.txt").is_file(),
            "Enter and Esc must not confirm a delete"
        );
        type_text(&mut app, "dy");
        assert!(!dir.join("new.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn quit_and_close_ask_only_when_there_are_unsaved_changes() {
        let (mut app, dir) = app_in("quit");
        press(&mut app, KeyCode::Char('2'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('w'), KeyModifiers::ALT);
        assert!(
            app.modal.is_none() && app.editor.docs.is_empty(),
            "clean tab closes straight away"
        );

        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        type_text(&mut app, "x");
        press(&mut app, KeyCode::Char('w'), KeyModifiers::ALT);
        assert!(app.modal.is_some());
        type_text(&mut app, "n");
        assert_eq!(app.editor.docs.len(), 1, "n keeps the tab");

        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(!app.should_quit && app.modal.is_some());
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.should_quit);
        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        type_text(&mut app, "y");
        assert!(app.should_quit);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn updates_are_offered_when_idle_with_nothing_unsaved_and_reopen_once_installed() {
        let (mut app, dir) = app_in("update");
        let idle =
            |app: &mut App| (0..OFFER_UPDATE_WHEN_IDLE).for_each(|_| app.handle(Event::Tick));
        app.handle(Event::Update("v9.0.0".into()));
        press(&mut app, KeyCode::Char('2'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        type_text(&mut app, "x");
        idle(&mut app);
        assert!(app.modal.is_none(), "a restart would lose the unsaved tab");

        app.editor.docs.clear();
        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        app.handle(Event::Tick);
        assert!(app.modal.is_none(), "typing just now restarted the wait");
        idle(&mut app);
        let Some(Modal::Confirm { title, .. }) = &app.modal else {
            panic!("no offer");
        };
        assert!(title.contains("v9.0.0"));
        type_text(&mut app, "n");
        idle(&mut app);
        assert!(
            app.modal.is_none(),
            "asked again on the next hourly check, not before"
        );

        app.modal = Some(Modal::Wait("Updating".into()));
        app.handle(Event::Installed(Err("no network".into())));
        assert!(app.modal.is_none() && !app.should_quit);
        assert!(app.message.as_deref().unwrap().contains("no network"));

        app.modal = Some(Modal::Wait("Updating".into()));
        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(!app.should_quit, "keys wait for the installer");
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        app.handle(Event::Installed(Ok(())));
        assert!(!app.should_quit, "Esc chose to keep working");

        app.modal = Some(Modal::Wait("Updating".into()));
        app.handle(Event::Installed(Ok(())));
        assert!(
            app.should_quit && app.reopen == Some(false),
            "no Claude to continue"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ctrl_q_asks_while_claude_is_open_and_alt_w_closes_it() {
        let mut app = test_app();
        app.claude.new_tab(Kind::Claude, None).unwrap();
        app.set_focus(Focus::Claude);
        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(
            !app.should_quit && app.modal.is_some(),
            "Claude may be mid-task"
        );
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(!app.should_quit && app.modal.is_none());

        app.handle(alt(KeyCode::Char('w')));
        assert!(app.claude.tabs.is_empty());
        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(app.should_quit, "nothing is left to stop");
    }

    /// Where `text` starts on a 140×40 screen, as `screen_text` draws it.
    fn find_on_screen(app: &mut App, text: &str) -> (u16, u16) {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        for row in 0..40 {
            let line: String = (0..140).map(|col| buffer[(col, row)].symbol()).collect();
            if let Some(col) = line.find(text) {
                return (line[..col].chars().count() as u16, row);
            }
        }
        let all: Vec<String> = (0..40)
            .map(|row| (0..140).map(|col| buffer[(col, row)].symbol()).collect())
            .collect();
        panic!("{text} isn't on the screen:\n{}", all.join("\n"));
    }

    fn click(app: &mut App, (column, row): (u16, u16)) {
        app.handle(Event::Input(TermEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })));
    }

    #[test]
    fn alt_t_opens_a_tab_that_asks_what_to_run_in_it_and_shift_arrows_switch_tabs() {
        use crate::term::Tab;
        let mut app = test_app();
        screen_text(&mut app);
        assert_eq!(app.claude.tabs.len(), 1, "the pane starts with Claude");
        press(&mut app, KeyCode::Char('3'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        assert!(app.modal.is_none(), "the new tab asks, not a popup");
        assert_eq!((app.claude.tabs.len(), app.claude.active), (2, 1));
        let screen = screen_text(&mut app);
        for text in [
            "2 new",
            "What should this tab run?",
            "1 Terminal",
            "3 Codex",
        ] {
            assert!(screen.contains(text), "{text}");
        }
        assert!(app.notice().unwrap().to_string().contains("Enter or 1-3"));
        press(&mut app, KeyCode::Char('1'), KeyModifiers::NONE);
        assert!(
            matches!(app.claude.tabs[1], Tab::Run(_)),
            "a digit starts it in that tab"
        );
        assert_eq!((app.claude.tabs.len(), app.claude.active), (2, 1));

        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((app.claude.tabs.len(), app.claude.active), (3, 2));
        let screen = screen_text(&mut app);
        for title in ["1 claude", "2 terminal", "3 codex"] {
            assert!(screen.contains(title), "{title}");
        }

        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        let terminal = find_on_screen(&mut app, "1 Terminal");
        click(&mut app, terminal);
        assert!(matches!(app.claude.tabs[3], Tab::Run(_)), "a click picks");
        assert!(screen_text(&mut app).contains("4 terminal"));
        press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.claude.tabs.len(), 4, "Esc closes the menu's tab");

        press(&mut app, KeyCode::Left, KeyModifiers::SHIFT);
        assert_eq!(app.claude.active, 2);
        press(&mut app, KeyCode::Right, KeyModifiers::SHIFT);
        press(&mut app, KeyCode::Right, KeyModifiers::SHIFT);
        assert_eq!(app.claude.active, 0, "wraps around");
    }

    #[test]
    fn f1_lists_every_command_and_runs_the_one_picked() {
        let mut app = test_app();
        app.set_focus(Focus::Claude);
        press(&mut app, KeyCode::F(1), KeyModifiers::NONE);
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("expected the commands")
        };
        assert_eq!(items.len(), commands::COMMANDS.len());
        assert!(
            items
                .iter()
                .any(|item| item.contains("Close the focused tab") && item.ends_with("Alt+W"))
        );
        type_text(&mut app, "go to the editor");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.modal.is_none());
        assert_eq!(app.focus, Focus::Editor, "the command ran");

        press(&mut app, KeyCode::F(1), KeyModifiers::NONE);
        type_text(&mut app, "changes: compare");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            (app.focus, app.left),
            (Focus::Files, CHANGES),
            "it went where its key works"
        );
    }

    fn render(app: &mut App, width: u16, height: u16) -> ScreenBuffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn row_text(buffer: &ScreenBuffer, row: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, row)].symbol())
            .collect()
    }

    /// The footer's text, and the style of the cell where `text` starts in it.
    fn footer_cell(app: &mut App, width: u16, text: &str) -> (String, Style) {
        let buffer = render(app, width, 30);
        let footer = row_text(&buffer, 29);
        let column = footer[..footer
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {footer}"))]
            .chars()
            .count() as u16;
        (footer, buffer[(column, 29)].style())
    }

    fn some_quotes() -> Vec<market::Quote> {
        let mut eur = market::quote("EUR", 1.085, 0.1);
        eur.decimals = 4;
        let mut sp500 = market::quote("SP500", 7258.07, 0.001);
        sp500.open = false;
        vec![market::quote("BTC", 48111.61, -2.986), eur, sp500]
    }

    #[test]
    fn footer_quotes_point_their_way_and_gray_out_when_closed_or_old() {
        let mut app = test_app();
        app.handle(Event::Quotes(Some(some_quotes())));
        let (footer, fall) = footer_cell(&mut app, 220, "▼2.99%");
        assert!(
            footer.contains(" BTC 48,111.61 ▼2.99%  EUR 1.0850 ▲0.10%  SP500 7,258.07 0.00% "),
            "{footer}"
        );
        assert_eq!(fall.fg, Some(theme::FALL));
        assert_eq!(footer_cell(&mut app, 220, "▲0.10%").1.fg, Some(theme::RISE));
        assert_eq!(
            footer_cell(&mut app, 220, "0.00%").1.fg,
            Some(theme::MUTED),
            "flat"
        );
        assert_eq!(
            footer_cell(&mut app, 220, "BTC").1.fg,
            Some(theme::MUTED),
            "labels"
        );
        assert_eq!(
            footer_cell(&mut app, 220, "48,111").1.fg,
            Some(Color::Reset)
        );
        assert_eq!(
            footer_cell(&mut app, 220, "7,258").1.fg,
            Some(theme::MUTED),
            "SP500's market is closed"
        );

        app.handle(Event::Quotes(None));
        assert_eq!(
            footer_cell(&mut app, 220, "▼2.99%").1.fg,
            Some(theme::FALL),
            "one failed request keeps the quotes as they are"
        );
        app.quotes_at = Instant::now().checked_sub(QUOTES_STALE * 2);
        assert_eq!(
            footer_cell(&mut app, 220, "▼2.99%").1.fg,
            Some(theme::MUTED),
            "old"
        );

        app.message = Some("Saved.".into());
        let (footer, message) = footer_cell(&mut app, 220, "Saved.");
        assert!(!footer.contains("BTC"), "a message takes their place");
        assert_eq!(message.fg, Some(theme::NOTE));
        app.focus = Focus::Claude;
        app.claude.scroll_mode = true;
        app.message = None;
        let (_, keys) = footer_cell(&mut app, 220, "SCROLL MODE");
        assert_eq!(keys.fg, Some(theme::MUTED), "a mode's keys");
        app.claude.scroll_mode = false;
        app.focus = Focus::Files;
        app.message = None;

        app.quotes.clear();
        assert!(
            footer_cell(&mut app, 220, "markets offline")
                .0
                .contains("Keys ▴")
        );
        app.quotes_failed = false;
        app.handle(Event::Quotes(Some(some_quotes())));
        app.set_show_quotes(false);
        let footer = row_text(&render(&mut app, 220, 30), 29);
        assert!(!footer.contains("BTC"), "{footer}");
        app.set_show_quotes(true);
    }

    #[test]
    fn the_ticker_opens_markets_where_a_quote_opens_its_page_and_quotes_turn_off() {
        let mut app = test_app();
        app.handle(Event::Quotes(Some(some_quotes())));
        screen_text(&mut app);
        let ticker = find_on_screen(&mut app, "BTC 48,111.61");
        click(&mut app, ticker);
        let Some(Modal::Pick {
            items,
            title,
            then: Then::Popover(Popover::Markets),
            ..
        }) = &app.modal
        else {
            panic!("the Markets popover")
        };
        assert!(title.starts_with("Markets · updated"), "{title}");
        assert_eq!(
            items[..3],
            [
                "BTC    48,111.61  ▼2.99%  Bitcoin in US dollars",
                "EUR       1.0850  ▲0.10%  EUR/USD",
                "SP500   7,258.07  0.00%   S&P 500 · closed",
            ]
        );
        let screen = screen_text(&mut app);
        assert!(screen.contains(&format!("✓ {SHOW_QUOTES}")), "{screen}");
        let (column, row) = find_on_screen(&mut app, "▲0.10%  EUR/USD");
        assert_eq!(
            render(&mut app, 140, 40)[(column, row)].fg,
            theme::RISE,
            "the rows' changes are colored too, but for the selected one's"
        );

        // News while it's open shows in it.
        let mut moved = some_quotes();
        moved[0].change = 1.5;
        app.handle(Event::Quotes(Some(moved)));
        assert!(screen_text(&mut app).contains("▲1.50%  Bitcoin"));
        app.handle(Event::Quotes(None));
        assert!(screen_text(&mut app).contains("Markets · offline, from"));

        type_text(&mut app, "bitcoin");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.modal.is_none());
        assert_eq!(
            app.message.as_deref(),
            Some("Opening https://finance.yahoo.com/quote/BTC-USD")
        );

        let markets = commands::popover_command(Popover::Markets);
        app.run_command(markets);
        let toggle = find_on_screen(&mut app, SHOW_QUOTES);
        click(&mut app, toggle);
        assert!(!app.show_quotes);
        assert_eq!(app.servers.config["market_quotes"], false);
        assert!(app.modal.is_some(), "a setting keeps it open");
        assert!(screen_text(&mut app).contains(&format!("  {SHOW_QUOTES}")));
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        let footer = row_text(&render(&mut app, 140, 40), 39);
        assert!(!footer.contains("BTC"), "{footer}");
        app.set_show_quotes(true);
    }

    #[test]
    fn the_footer_fits_every_width_and_its_items_line_up_with_their_text() {
        let (mut app, dir) = app_in("footer-widths");
        app.branch = Some("feature/a-rather-long-branch-name-for-the-footer".into());
        app.upstream = Some((12, 3));
        app.repo = true;
        app.status = vec![(" M".into(), dir.join("a.txt"))];
        app.update = Some("v9.9.9".into());
        let mut quotes = Vec::new();
        for (i, &(label, ..)) in market::SYMBOLS.iter().enumerate() {
            quotes.push(market::quote(
                label,
                10f64.powi(i as i32 % 7),
                i as f64 - 5.5,
            ));
        }
        app.handle(Event::Quotes(Some(quotes)));
        let long = "a message far longer than any footer could ever hope to show ".repeat(6);
        for message in [None, Some("Saved."), Some(long.as_str())] {
            app.message = message.map(str::to_owned);
            for height in [1, 2, 3, 12] {
                for width in 0..=260 {
                    let buffer = render(&mut app, width, height);
                    let mut right = 0;
                    for (command, rect) in &app.footer {
                        assert_eq!(rect.y, height - 1, "on the last row");
                        assert!(rect.x >= right, "{width}: {} overlaps", command.name);
                        assert!(rect.right() <= width, "{width}: {} is cut", command.name);
                        right = rect.right();
                        let text: String = (rect.x..rect.right())
                            .map(|x| buffer[(x, rect.y)].symbol())
                            .collect();
                        // What it runs is what it shows: a button, the branch info or the
                        // version, cut short at most. The ticker is checked below.
                        let buttons = (commands::FOOTER.iter())
                            .filter(|(_, name)| *name == command.name)
                            .flat_map(|(label, _)| [format!(" {label} ▴ "), format!(" {label} ")]);
                        let info = (app.project_info().into_iter())
                            .filter(|&(_, kind)| {
                                commands::popover_command(kind).name == command.name
                            })
                            .map(|(span, _)| span.content.into_owned());
                        let mut shown = buttons.chain(info);
                        assert!(
                            command.name == commands::popover_command(Popover::Markets).name
                                || shown.any(|item| item.starts_with(&text)),
                            "{width}: {} shows {text:?}",
                            command.name
                        );
                    }
                }
            }
        }
        // At any width, every quote has its turn.
        app.message = None;
        let footer = row_text(&render(&mut app, 260, 10), 9);
        assert!(
            footer.contains(" ⎇ feature/a-rather-long-b… ↑12 ↓3"),
            "{footer}"
        );
        for width in [170, 200] {
            let mut seen = BTreeSet::new();
            for tick in 0..(QUOTE_TURN * market::SYMBOLS.len() as u32) {
                app.ticks = tick;
                let footer = row_text(&render(&mut app, width, 10), 9);
                for (label, ..) in market::SYMBOLS {
                    if footer.contains(&format!(" {label} ")) {
                        seen.insert(label);
                    }
                }
            }
            assert_eq!(seen.len(), market::SYMBOLS.len(), "{width}: {seen:?}");
        }
        let footer = row_text(&render(&mut app, 260, 10), 9);
        assert!(footer.ends_with("  update v9.9.9 ▴ "), "{footer}");
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_mouse_lights_up_the_footer_item_under_it() {
        let mut app = test_app();
        screen_text(&mut app);
        let theme_button = find_on_screen(&mut app, " Theme ▴");
        let mouse = |(column, row): (u16, u16)| {
            Event::Input(TermEvent::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            }))
        };
        let style =
            |app: &mut App| render(app, 140, 40)[(theme_button.0 + 1, theme_button.1)].style();
        assert_eq!(style(&mut app).fg, Some(Color::Reset));
        app.needs_draw = false;
        app.handle(mouse((theme_button.0 + 2, theme_button.1)));
        assert!(app.needs_draw);
        let lit = style(&mut app);
        assert_eq!(lit.fg, Some(theme::accent()));
        assert!(lit.add_modifier.contains(Modifier::BOLD));
        app.needs_draw = false;
        app.handle(mouse((theme_button.0 + 3, theme_button.1)));
        assert!(!app.needs_draw, "the same button");
        app.handle(mouse((theme_button.0, 2)));
        assert!(app.needs_draw && app.hover.is_none());
        assert_eq!(style(&mut app).fg, Some(Color::Reset));
    }

    #[test]
    fn the_footer_shows_the_project_and_the_theme_popover_tries_colors_out() {
        let (mut app, dir) = app_in("footer");
        app.branch = Some("feat/x".into());
        app.upstream = Some((2, 1));
        app.repo = true;
        app.status = vec![(" M".into(), dir.join("a.txt"))];
        let screen = screen_text(&mut app);
        let version = format!("v{} ▴", env!("CARGO_PKG_VERSION"));
        for text in [
            "⎇ feat/x ↑2 ↓1",
            "● 1 changed",
            "Keys ▴",
            "Theme ▴",
            &version,
        ] {
            assert!(screen.contains(text), "{text}");
        }

        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let (column, row) = find_on_screen(&mut app, &format!(" {name} "));
        assert_eq!(row, 0, "the name is on the top border");
        assert!(
            (app.areas.editor.x..app.areas.editor.right()).contains(&column),
            "of the editor"
        );

        let theme = find_on_screen(&mut app, "Theme ▴");
        click(&mut app, theme);
        let Some(Modal::Pick {
            items,
            anchor: Some(_),
            then: Then::Popover(Popover::Theme),
            ..
        }) = &app.modal
        else {
            panic!("expected the themes and accents above the button")
        };
        assert!(items.contains(&"Theme: Netrunner".to_owned()));
        assert!(items.contains(&"Accent: Magenta".to_owned()));
        screen_text(&mut app);
        assert_eq!(app.modal_area.bottom(), theme.1, "right above its button");

        // It starts on the terminal's own colors. Moving tries the next theme out, and Esc
        // puts the saved colors back.
        press(&mut app, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(app.to_terminal, theme::sequence("Neon Pastel").unwrap());
        assert!(app.themed);
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.modal.is_none());
        assert!(app.to_terminal.ends_with(theme::RESET));
        assert!(!app.themed);
        assert!(app.servers.config["theme"].is_null(), "nothing was saved");

        click(&mut app, theme);
        type_text(&mut app, "netrunner");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let netrunner = theme::sequence("Netrunner").unwrap();
        assert!(app.to_terminal.ends_with(&netrunner));
        assert!(app.themed, "the terminal's colors go back on quitting");
        assert_eq!(
            app.servers.config["theme"], "Netrunner",
            "and it's remembered"
        );
        assert!(app.modal.is_some(), "a setting keeps the popover open");
        assert!(screen_text(&mut app).contains("✓ Theme: Netrunner"));
        click(&mut app, theme);
        assert!(app.modal.is_none(), "its button closes it");
        assert!(app.to_terminal.ends_with(&netrunner), "keeping the choice");

        app.apply_setting(&format!("{THEME}{}", theme::OWN));
        assert!(!app.themed);
        assert!(app.to_terminal.ends_with(theme::RESET));
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn popover_open(app: &App) -> Option<Popover> {
        match &app.modal {
            Some(Modal::Pick {
                then: Then::Popover(kind),
                ..
            }) => Some(*kind),
            _ => None,
        }
    }

    #[test]
    fn popovers_run_commands_change_settings_and_close_on_a_click_outside() {
        let (mut app, dir) = app_in("popovers");
        app.focus = Focus::Editor;
        let claude = find_on_screen(&mut app, "Claude ▴");
        click(&mut app, claude);
        let effort = find_on_screen(&mut app, "Effort: high");
        click(&mut app, effort);
        assert_eq!(app.claude.effort, "high", "for the next Claude tab");
        assert_eq!(app.servers.config["claude_effort"], "high");
        assert!(screen_text(&mut app).contains("✓ Effort: high"));

        let layout = find_on_screen(&mut app, "Layout ▴");
        click(&mut app, layout);
        assert_eq!(
            popover_open(&app),
            Some(Popover::Layout),
            "another button switches"
        );
        let hidden = find_on_screen(&mut app, SHOW_HIDDEN);
        click(&mut app, hidden);
        assert!(!app.files.show_hidden);
        assert_eq!(app.servers.config["show_hidden"], false);
        click(&mut app, (70, 5));
        assert!(app.modal.is_none(), "a click outside closes it");

        let at = find_on_screen(&mut app, "Keys ▴");
        click(&mut app, at);
        let Some(Modal::Pick { items, title, .. }) = &app.modal else {
            panic!("expected the keys")
        };
        assert_eq!(title, "Keys in 2 Editor");
        let has = |name: &str| items.iter().any(|item| item.starts_with(name));
        assert!(has("Editor: save") && has("Go to the Files pane"));
        assert!(!has("Files: new file"), "only the focused pane's");
        assert!(!has("Show the keys"), "and only commands with keys");

        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        click(&mut app, layout);
        type_text(&mut app, "zoom");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.zoom, "a command's row runs it");
        assert!(app.modal.is_none());
        press(&mut app, KeyCode::Char('z'), KeyModifiers::ALT);

        app.focus = Focus::Files;
        type_text(&mut app, ".");
        assert!(app.files.show_hidden);
        assert_eq!(
            app.servers.config["show_hidden"], true,
            "the Files pane's . is remembered too"
        );

        let version = format!("v{} ▴", env!("CARGO_PKG_VERSION"));
        let at = find_on_screen(&mut app, &version);
        click(&mut app, at);
        assert_eq!(popover_open(&app), Some(Popover::Kalipso));
        let at = find_on_screen(&mut app, AUTO_UPDATE);
        click(&mut app, at);
        assert!(!app.auto_update);
        assert_eq!(app.servers.config["auto_update"], false);
        app.handle(Event::Update("v9.0.0".into()));
        assert!(app.update.is_none(), "no update is offered");

        let (tx, _rx) = mpsc::sync_channel(8);
        let mut again = App::new(dir.clone(), tx);
        again.servers.config = app.servers.config.clone();
        let again = again.with_saved_settings();
        assert_eq!(again.claude.effort, "high", "settings come back next time");
        assert!(again.files.show_hidden && !again.auto_update);
        app.apply_setting(AUTO_UPDATE);
        assert!(update::ENABLED.load(std::sync::atomic::Ordering::Relaxed));
        drop((app, again));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_stats_popover_fills_in_when_counted() {
        let mut app = test_app();
        app.open_popover(Popover::Stats);
        let rows = |app: &App| match &app.modal {
            Some(Modal::Pick { items, .. }) => items.clone(),
            _ => Vec::new(),
        };
        assert!(rows(&app).iter().any(|row| row.starts_with("Problems")));
        assert!(rows(&app).contains(&"Counting...".to_owned()));
        app.handle(Event::Stats(vec![stats::row("Files", 3)]));
        assert!(rows(&app).contains(&stats::row("Files", 3)));
        assert!(!rows(&app).contains(&"Counting...".to_owned()));
    }

    #[test]
    fn tab_line_keeps_the_active_tab_visible_when_crowded() {
        let titles: Vec<String> = (0..10).map(|i| format!("tab-number-{i}")).collect();
        let area = Rect::new(5, 2, 40, 1);
        let (line, hits) = tab_line(&titles, 9, area);
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains("tab-number-9"));
        assert!(!text.contains("tab-number-0"));
        assert_eq!(
            hits.at(5, 2),
            Some(8),
            "14-column tabs: only 8 and 9 fit in 40 columns"
        );
        assert_eq!(hits.at(5, 3), None);
    }

    fn alt(code: KeyCode) -> Event {
        Event::Input(TermEvent::Key(KeyEvent::new(code, KeyModifiers::ALT)))
    }

    #[test]
    fn ctrl_b_hides_the_files_and_going_to_them_brings_them_back() {
        let mut app = test_app();
        let ctrl_b = |app: &mut App| press(app, KeyCode::Char('b'), KeyModifiers::CONTROL);
        ctrl_b(&mut app);
        assert!(app.hide_files);
        assert_eq!(app.focus, Focus::Editor, "focus leaves the hidden pane");
        screen_text(&mut app);
        assert!(app.areas.files.is_empty());
        app.handle(alt(KeyCode::Char('1')));
        assert!(!app.hide_files);
        app.focus = Focus::Claude;
        ctrl_b(&mut app);
        assert!(!app.hide_files, "Ctrl+B belongs to Claude in its pane");
    }

    #[test]
    fn alt_numbers_focus_the_panes() {
        let mut app = test_app();
        for (key, pane) in [
            ('3', Focus::Claude),
            ('2', Focus::Editor),
            ('1', Focus::Files),
        ] {
            app.handle(alt(KeyCode::Char(key)));
            assert_eq!(app.focus, pane);
        }
    }

    #[test]
    fn zoom_gives_focused_pane_everything_except_the_footer() {
        let area = Rect::new(0, 0, 100, 40);
        let areas = Areas::compute(area, Some(Focus::Claude), 0.18, 0.4);
        assert_eq!(areas.claude, Rect::new(0, 0, 100, 39));
        assert!(areas.files.is_empty() && areas.editor.is_empty());
    }

    #[test]
    fn all_panes_render_with_titles() {
        let mut app = test_app();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        for title in ["1 Files", "2 Editor", "3 Terminal"] {
            assert!(text.contains(title), "missing {title}");
        }
    }

    #[test]
    fn project_search_opens_the_match_with_it_selected() {
        let (mut app, dir) = app_in("search");
        let (tx, rx) = mpsc::sync_channel(8);
        app.tx = tx;
        fs::create_dir(dir.join("src")).unwrap();
        fs::write(dir.join("src/a.rs"), "first\nthe needle: here\n").unwrap();
        fs::write(dir.join(".gitignore"), "skipped.txt\n").unwrap();
        fs::write(dir.join("skipped.txt"), "needle").unwrap();
        fs::write(dir.join(".env"), "needle=secret").unwrap();
        app.files.refresh();

        press(&mut app, KeyCode::Char('3'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        assert!(app.modal.is_none(), "Claude Code uses Alt+F");
        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        type_text(&mut app, "needle");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app.handle(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());

        let Some(Modal::Pick { items, title, .. }) = &app.modal else {
            panic!("expected results")
        };
        assert_eq!(title, "1 match for needle");
        assert_eq!(
            items,
            &["src/a.rs:2: the needle: here"],
            "ignored and private files stay out"
        );
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Editor);
        assert_eq!(
            app.editor.doc().unwrap().buf.selected_text().as_deref(),
            Some("needle")
        );
        assert_eq!(app.editor.doc().unwrap().buf.selection().unwrap().0.line, 1);

        type_text(&mut app, "x");
        press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
        type_text(&mut app, "zzzzz");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app.handle(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
        assert!(app.modal.is_none());
        assert_eq!(app.message.as_deref(), Some("No matches for zzzzz."));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn git_state_reaches_the_tree_and_the_gutter() {
        let (mut app, dir) = app_in("gitmarks");
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/a.txt"), "one\nnew line\nthree\n").unwrap();
        fs::write(dir.join("b.txt"), "b\n").unwrap();
        app.files.refresh();
        press(&mut app, KeyCode::Right, KeyModifiers::NONE);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.editor.known_bases(), [(dir.join("sub/a.txt"), None)]);

        let changes = [
            (dir.join("sub/a.txt"), git::Change::Modified),
            (dir.join("b.txt"), git::Change::Added),
        ]
        .into_iter()
        .collect();
        let snapshot = git::Snapshot {
            head: Some("abc".to_owned()),
            refs: String::new(),
            changes,
            bases: vec![(dir.join("sub/a.txt"), Some("one\ntwo\nthree\n".to_owned()))],
            status: Vec::new(),
            counts: Default::default(),
        };
        app.handle(Event::Git(Some(snapshot)));
        assert!(!app.git_running);
        assert_eq!(
            app.editor.known_bases(),
            [(dir.join("sub/a.txt"), Some("abc".to_owned()))],
            "not reloaded until HEAD moves"
        );

        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let rows: Vec<String> = (0..30)
            .map(|y| {
                (0..120)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol().to_owned())
                    .collect()
            })
            .collect();
        let row_with = |text: &str| {
            rows.iter()
                .find(|row| row.contains(text))
                .unwrap_or_else(|| panic!("{text}: {rows:#?}"))
        };
        // Marks sit just left of the Files pane's right border.
        let tree_row = |name: &str| {
            let width = app.areas.files.width as usize - 1;
            (rows.iter())
                .map(|row| row.chars().take(width).collect::<String>())
                .find(|row| row.contains(name))
                .unwrap_or_else(|| panic!("{name}: {rows:#?}"))
                .trim_end()
                .to_owned()
        };
        assert!(
            tree_row("sub").ends_with('•'),
            "folders show changes inside"
        );
        assert!(tree_row("a.txt").ends_with('M'), "{rows:#?}");
        assert!(tree_row("b.txt").ends_with('A'), "{rows:#?}");
        assert!(
            row_with("new line").contains("2▎new line"),
            "the changed line is marked"
        );
        assert!(row_with("one").contains("1 one"), "unchanged lines aren't");

        app.handle(Event::Git(None));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(
            !text.contains("a.txt M"),
            "marks clear if the repository goes away"
        );
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn popups_are_solid_so_the_panes_behind_do_not_show_through() {
        let (mut app, dir) = app_in("solid");
        app.modal = Some(Modal::input("Search project", "", Then::SearchProject));
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let area = app.modal_area;
        assert!(!area.is_empty());
        for position in area.positions() {
            assert_eq!(buffer[position].bg, Color::Black, "{position:?}");
        }
        assert_eq!(buffer[(area.x, area.y)].fg, theme::accent());
        let bottom: String = (area.x..area.right())
            .map(|x| buffer[(x, area.bottom() - 1)].symbol())
            .collect();
        assert!(bottom.contains("Enter ok  Esc cancel"), "{bottom}");
        let behind = buffer[(0, 0)].modifier;
        assert!(behind.contains(Modifier::DIM), "the panes behind fade");
        assert!(!buffer[(area.x, area.y)].modifier.contains(Modifier::DIM));

        // A footer popover is a small menu, so it leaves the panes as they are.
        let anchor = Some(Rect::new(10, 39, 8, 1));
        let items = vec!["one".to_owned()];
        app.modal = Some(Modal::popover(
            Popover::Theme,
            "Theme".into(),
            items,
            anchor,
        ));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        assert!(!buffer[(0, 0)].modifier.contains(Modifier::DIM));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn screen_text(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer.content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn the_changes_tab_picks_files_compares_branches_and_runs_git_actions_once_confirmed() {
        let (mut app, dir) = app_in("gitactions");
        let (tx, rx) = mpsc::sync_channel(64);
        app.tx = tx;
        let git_in = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        git_in(&["init", "-q", "-b", "main"]);
        git_in(&["config", "user.name", "t"]);
        git_in(&["config", "user.email", "t@example.com"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        git_in(&["add", "."]);
        git_in(&["commit", "-qm", "first"]);
        git_in(&["checkout", "-qb", "side"]);
        fs::write(dir.join("b.txt"), "b\n").unwrap();
        git_in(&["add", "."]);
        git_in(&["commit", "-qm", "add b"]);
        git_in(&["checkout", "-q", "main"]);
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        fs::write(dir.join("new.txt"), "n\n").unwrap();
        app.handle(Event::Git(git::snapshot(&dir, &[])));
        app.branch = Some("main".into());
        app.set_left(CHANGES);

        press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert_eq!(app.picked, BTreeSet::from(["a.txt".to_owned()]));
        let screen = screen_text(&mut app);
        assert!(
            screen.contains("● a.txt") && screen.contains("1 of 2 chosen"),
            "{screen}"
        );
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        assert!(app.picked.is_empty(), "a clears a choice");
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(app.picked.len(), 2, "then picks everything");
        press(&mut app, KeyCode::Char('p'), KeyModifiers::NONE);
        assert!(app.modal.is_none(), "nothing to cherry-pick here");

        let button = find_on_screen(&mut app, "b  Compare");
        click(&mut app, button);
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("expected the branches")
        };
        assert_eq!(items, &[UNCOMMITTED, "main", "side"]);
        type_text(&mut app, "side");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("expected the bases")
        };
        assert_eq!(items, &["main"]);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.compare.is_some());
        let screen = screen_text(&mut app);
        for text in [
            "side → main",
            "Commits 1 ─",
            "add b",
            "Files 1 ─",
            "b.txt",
            "p  Cherry-pick",
        ] {
            assert!(screen.contains(text), "{text}: {screen}");
        }

        app.changes.selected = 3;
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            app.editor.docs[app.editor.active].title(),
            "b.txt main...side"
        );
        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('g'), KeyModifiers::NONE);
        let Some(Modal::Confirm { title, .. }) = &app.modal else {
            panic!("taking a file asks first")
        };
        assert!(title.contains("Make b.txt as on side?"), "{title}");
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(!dir.join("b.txt").exists(), "no means no");

        app.changes.selected = 1;
        press(&mut app, KeyCode::Char('p'), KeyModifiers::NONE);
        let Some(Modal::Confirm { title, .. }) = &app.modal else {
            panic!("cherry-picking asks first")
        };
        assert!(
            title.starts_with("Cherry-pick ") && title.ends_with(" onto main?"),
            "{title}"
        );
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.modal.is_none());
        assert!(
            app.message
                .as_deref()
                .unwrap_or_default()
                .starts_with("Cherry-picked")
        );
        assert_eq!(git_in(&["log", "-1", "--format=%s"]), "add b\n");
        assert!(app.compare.is_some(), "still comparing, read again");

        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(
            app.compare.is_none(),
            "Esc goes back to the uncommitted changes"
        );
        let plan = changes::Plan {
            commits: vec![changes::Commit {
                message: "feat: add a new file".into(),
                files: vec!["new.txt".into()],
            }],
            left_out: vec!["a.txt".into()],
        };
        app.handle(Event::CommitPlan(Ok(plan)));
        assert_eq!(
            app.editor.docs[app.editor.active].title(),
            "commits to make"
        );
        assert!(
            matches!(&app.modal, Some(Modal::Confirm { title, .. }) if title == "Make this commit?")
        );
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.modal.is_none());
        assert_eq!(app.message.as_deref(), Some("Made 1 commit."));
        assert_eq!(
            git_in(&["log", "-1", "--format=%B"]),
            "feat: add a new file\n\n"
        );
        assert_eq!(git_in(&["status", "--porcelain"]), " M a.txt\n");

        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Claude, "the review runs in a Claude tab");
        assert_eq!(
            (app.claude.tabs.len(), app.claude.active),
            (2, 1),
            "next to the tab the pane started with"
        );
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_history_tab_finds_tags_resets_and_branches_once_confirmed() {
        let (mut app, dir) = app_in("historyactions");
        let (tx, rx) = mpsc::sync_channel(64);
        app.tx = tx;
        let git_in = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git_in(&["init", "-q", "-b", "main"]);
        git_in(&["config", "user.name", "t"]);
        git_in(&["config", "user.email", "t@example.com"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        git_in(&["add", "."]);
        git_in(&["commit", "-qm", "first"]);
        git_in(&["checkout", "-qb", "side"]);
        git_in(&["commit", "-q", "--allow-empty", "-m", "on side"]);
        git_in(&["checkout", "-q", "main"]);
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        git_in(&["commit", "-qam", "second"]);
        app.handle(Event::Git(git::snapshot(&dir, &[])));
        app.branch = Some("main".into());
        app.set_left(HISTORY);
        pump(&mut app, &rx, |app| !app.history_running);
        assert_eq!(app.history_commits.len(), 3);

        // As an agent would, from outside: HEAD stays put, a ref moves.
        git_in(&["tag", "outside"]);
        app.handle(Event::Git(git::snapshot(&dir, &[])));
        pump(&mut app, &rx, |app| {
            app.history_commits
                .iter()
                .any(|c| c.refs.contains(&Ref::Tag("outside".into())))
        });
        let selected = |app: &App| app.selected_commit().unwrap().clone();

        press(&mut app, KeyCode::Char('/'), KeyModifiers::NONE);
        type_text(&mut app, "ON SIDE");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let side = selected(&app);
        assert_eq!(side.subject, "on side");
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(app.clipboard, side.hash);
        press(&mut app, KeyCode::Char('c'), KeyModifiers::NONE);
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("checking out asks where")
        };
        assert_eq!(
            items,
            &["side".to_owned(), format!("{} (detached)", side.short)]
        );
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

        press(&mut app, KeyCode::Char('t'), KeyModifiers::NONE);
        type_text(&mut app, "v1");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        pump(&mut app, &rx, |app| {
            app.history_commits
                .iter()
                .any(|c| c.refs.contains(&Ref::Tag("v1".into())))
        });
        assert_eq!(
            git_in(&["rev-parse", "v1"]),
            side.hash,
            "the history reloads"
        );

        press(&mut app, KeyCode::Char('/'), KeyModifiers::NONE);
        type_text(&mut app, "first");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let first = selected(&app);
        fs::write(dir.join("a.txt"), "edited\n").unwrap();
        press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
        type_text(&mut app, "hard");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let Some(Modal::Confirm { title, .. }) = &app.modal else {
            panic!("a hard reset asks again")
        };
        assert!(
            title.starts_with("Discard every uncommitted change and reset main"),
            "{title}"
        );
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "edited\n");
        press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
        type_text(&mut app, "soft");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.modal.is_none());
        assert_eq!(git_in(&["rev-parse", "HEAD"]), first.hash);
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "edited\n");

        press(&mut app, KeyCode::Char('b'), KeyModifiers::NONE);
        type_text(&mut app, "feature");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.modal.is_none());
        assert_eq!(git_in(&["branch", "--show-current"]), "feature");

        pump(&mut app, &rx, |app| !app.history_running);
        press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| !app.history_running);
        assert_eq!(app.history_commits.len(), 1, "only the current branch");
        assert!(screen_text(&mut app).contains("Only "));
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changed_files_sort_into_sections_and_fit_their_width() {
        let root = Path::new("/r");
        let status: Vec<(String, PathBuf)> = [
            ("UU", "conflict.rs"),
            ("M ", "src/staged.rs"),
            ("MM", "src/both.rs"),
            ("??", "a/very/long/folder/name/new_file_with_a_long_name.rs"),
            (" D", "gone.rs"),
        ]
        .iter()
        .map(|(code, path)| (code.to_string(), root.join(path)))
        .collect();
        let counts = HashMap::from([(root.join("src/both.rs"), (12, 3))]);
        let picked = BTreeSet::from(["gone.rs".to_owned()]);
        let rows = change_rows(root, &status, &counts, &picked, 30);
        let text = |line: &Line| {
            line.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let keys: Vec<&str> = rows.iter().map(|(_, key)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "",
                "conflict.rs",
                "",
                "src/staged.rs",
                "",
                "src/both.rs",
                "a/very/long/folder/name/new_file_with_a_long_name.rs",
                "gone.rs"
            ]
        );
        for (line, _) in &rows {
            assert_eq!(line.width(), 30, "{:?}", text(line));
        }
        assert!(text(&rows[0].0).starts_with("Merge conflicts 1 ─"));
        assert!(text(&rows[1].0).ends_with(" !"));
        assert!(
            text(&rows[3].0).ends_with(" M"),
            "staged shows its staged letter"
        );
        assert!(text(&rows[5].0).starts_with("○ both.rs src"));
        assert!(text(&rows[5].0).ends_with("+12 -3 M"));
        assert!(
            text(&rows[6].0).starts_with("○ new_file_with_a_lo"),
            "names cut last"
        );
        assert!(text(&rows[6].0).contains("…") && text(&rows[6].0).ends_with(" U"));
        assert!(text(&rows[7].0).starts_with("● gone.rs") && text(&rows[7].0).ends_with(" D"));

        for (age, short) in [
            ("5 seconds ago", "5s"),
            ("3 hours ago", "3h"),
            ("1 year, 2 months ago", "1y"),
            ("4 months ago", "4mo"),
            ("now", "now"),
        ] {
            assert_eq!(files::short_age(age), short);
        }
    }

    #[test]
    fn changes_and_history_tabs_open_read_only_diffs() {
        let (mut app, dir) = app_in("gittabs");
        let run = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        };
        run(&["init", "-q"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "first commit"]);
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        fs::write(dir.join("new.txt"), "brand new\n").unwrap();
        app.handle(Event::Git(git::snapshot(&dir, &[])));

        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(app.left, CHANGES, "Tab switches the Files pane's tabs");
        press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
        assert_eq!(app.left, 0);
        press(&mut app, KeyCode::PageDown, KeyModifiers::ALT);
        assert_eq!(app.left, CHANGES);
        press(&mut app, KeyCode::Right, KeyModifiers::SHIFT);
        assert_eq!(app.left, HISTORY, "so do Shift+←/→");
        press(&mut app, KeyCode::Left, KeyModifiers::SHIFT);
        assert_eq!(app.left, CHANGES);
        let screen = screen_text(&mut app);
        for text in [
            "2 changed",
            "Changes 2 ─",
            "○ a.txt",
            "+1 -1 M",
            "○ new.txt",
        ] {
            assert!(screen.contains(text), "{text}: {screen}");
        }
        assert_eq!(
            app.changes.selected, 1,
            "a section's title can't be selected"
        );

        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Editor);
        let diff = |app: &App| app.editor.docs[app.editor.active].buf.text();
        assert_eq!(app.editor.docs[app.editor.active].title(), "a.txt diff");
        assert!(diff(&app).contains("-one\n+two"), "{}", diff(&app));
        let before = diff(&app);
        type_text(&mut app, "x");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert!(app.modal.is_none(), "a diff can't be saved");
        assert_eq!(diff(&app), before, "or typed into");

        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            app.editor.docs[app.editor.active].buf.text(),
            "brand new\n",
            "a new file has no diff, so it opens"
        );

        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::PageDown, KeyModifiers::ALT);
        assert_eq!(app.left, HISTORY);
        assert!(app.history_running, "opening the tab reads the history");
        app.handle(Event::History(git::history(&dir, true, HISTORY_PAGE)));
        press(&mut app, KeyCode::Char('z'), KeyModifiers::ALT);
        let screen = screen_text(&mut app);
        press(&mut app, KeyCode::Char('z'), KeyModifiers::ALT);
        assert!(screen.contains("◉ "), "{screen}");
        assert!(screen.contains("(HEAD -> "), "{screen}");
        assert!(screen.contains("first commit  t, "), "{screen}");
        assert!(
            screen.contains("t <t@example.com>"),
            "the details: {screen}"
        );

        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Editor);
        assert!(diff(&app).contains("first commit") && diff(&app).contains("+one"));
        let views = app
            .editor
            .docs
            .iter()
            .filter(|doc| doc.path.is_none())
            .count();
        assert_eq!(views, 1, "the commit replaced the diff in the same tab");

        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::PageDown, KeyModifiers::ALT);
        assert_eq!(app.left, 0, "tabs wrap around");
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn server_rig(name: &str) -> (App, PathBuf, std::sync::mpsc::Receiver<Event>, PathBuf) {
        let (mut app, dir) = app_in(name);
        let (tx, rx) = mpsc::sync_channel(256);
        app.servers = Servers::with_config(dir.clone(), tx, dir.join("config.json"));
        let log = dir.join("server.log");
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mock_lsp.py");
        let command = format!("MOCK_LSP_LOG='{}' exec python3 '{script}'", log.display());
        app.servers.command_override = Some(vec!["sh".to_owned(), "-c".to_owned(), command]);
        (app, dir, rx, log)
    }

    /// Handles worker messages until `done` says so.
    fn pump(app: &mut App, rx: &std::sync::mpsc::Receiver<Event>, done: impl Fn(&App) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if done(app) {
                return;
            }
            if let Ok(event) = rx.recv_timeout(std::time::Duration::from_millis(50)) {
                app.handle(event);
            }
        }
        panic!("timed out waiting; message: {:?}", app.message);
    }

    fn logged_methods(log: &std::path::Path) -> Vec<String> {
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|entry| entry["method"].as_str().map(str::to_owned))
            .collect()
    }

    /// A column in a line with a character outside the BMP, where bytes, chars and UTF-16 all differ.
    const CODE: &str = "fn target() {}\nfn main() { let s = \"😀\"; target(); }\nBAD line\n";

    fn open_code(app: &mut App, dir: &std::path::Path) -> PathBuf {
        let path = dir.join("code.rs");
        fs::write(&path, CODE).unwrap();
        app.open_file(&path);
        path
    }

    fn cursor_on_call(app: &mut App) {
        let line = CODE.lines().nth(1).unwrap();
        let col = line.find("target();").unwrap();
        app.editor
            .doc()
            .unwrap()
            .buf
            .set_cursor(crate::editor::Pos { line: 1, col }, false);
    }

    #[test]
    fn language_servers_never_start_until_the_user_says_so_and_it_is_remembered() {
        let (mut app, dir, rx, log) = server_rig("trust");
        open_code(&mut app, &dir);
        for _ in 0..3 {
            app.handle(Event::Tick);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !log.exists(),
            "nothing may start just because a file is open"
        );

        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        let Some(Modal::Confirm { title, .. }) = &app.modal else {
            panic!("expected a question")
        };
        assert!(
            title.contains("rust-analyzer") && title.contains("run code"),
            "{title}"
        );
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        app.handle(Event::Tick);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!log.exists(), "n means no");
        assert!(!app.servers.trusts("rust-analyzer"));

        press(&mut app, KeyCode::F(8), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        assert!(app.servers.is_running(0));
        assert!(app.servers.trusts("rust-analyzer"));
        assert!(
            fs::read_to_string(dir.join("config.json"))
                .unwrap()
                .contains(dir.to_str().unwrap()),
            "saved for this project"
        );

        // Another run in this project starts it without asking; another project still asks.
        let (tx, _rx2) = mpsc::sync_channel(8);
        let again = Servers::with_config(dir.clone(), tx.clone(), dir.join("config.json"));
        assert!(again.trusts("rust-analyzer"));
        let elsewhere = Servers::with_config(
            PathBuf::from("/some/other/project"),
            tx,
            dir.join("config.json"),
        );
        assert!(!elsewhere.trusts("rust-analyzer"));
        drop(rx);
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_trusted_server_starts_by_itself_and_reports_problems_and_saves() {
        let (mut app, dir, rx, log) = server_rig("diagnostics");
        app.servers.trust("rust-analyzer").unwrap();
        let path = open_code(&mut app, &dir);
        app.handle(Event::Tick);
        assert!(app.servers.is_running(0));
        pump(&mut app, &rx, |app| {
            app.editor
                .diagnostics
                .get(&path)
                .is_some_and(|list| !list.is_empty())
        });

        let problems = &app.editor.diagnostics[&path];
        assert_eq!((problems[0].line, problems[0].severity), (2, 1));
        assert_eq!(
            problems[0].message, "mock problem: BAD",
            "only the first line of a message"
        );

        let mut terminal = Terminal::new(TestBackend::new(150, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(
            text.contains("BAD line   mock problem: BAD"),
            "shown at the end of the line"
        );

        press(&mut app, KeyCode::F(8), KeyModifiers::NONE);
        assert_eq!(
            app.editor.doc().unwrap().buf.cursor.line,
            2,
            "F8 jumps to it"
        );
        assert_eq!(app.message.as_deref(), Some("1 problem: mock problem: BAD"));

        // Edits reach the server. Fixing the line clears the problem.
        let doc = app.editor.doc().unwrap();
        doc.buf.replace_all("fn target() {}\nfine\n");
        app.handle(Event::Tick);
        pump(&mut app, &rx, |app| {
            app.editor.diagnostics[&path].is_empty()
        });

        // Saves reach the server, which is when rust-analyzer runs cargo check.
        press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
        app.handle(Event::Tick);
        pump(&mut app, &rx, |app| {
            app.editor.diagnostics[&path]
                .iter()
                .any(|problem| problem.message == "mock saw the save")
        });

        // Closing the tab tells the server too, and the server sends the whole file on change.
        press(&mut app, KeyCode::Char('w'), KeyModifiers::ALT);
        app.handle(Event::Tick);
        pump(&mut app, &rx, |_| {
            logged_methods(&log).contains(&"textDocument/didClose".to_owned())
        });
        let methods = logged_methods(&log);
        assert_eq!(methods[0], "initialize", "the handshake comes first");
        assert_eq!(methods[1], "initialized");
        let reply = fs::read_to_string(&log).unwrap();
        assert!(
            reply
                .lines()
                .any(|line| line.contains("\"id\":900") || line.contains("\"id\": 900")),
            "the server's own request got an answer"
        );
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn go_to_definition_converts_columns_and_shift_f12_comes_back() {
        let (mut app, dir, rx, _log) = server_rig("definition");
        let path = open_code(&mut app, &dir);
        cursor_on_call(&mut app);
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| app.editor.docs[0].buf.cursor.line == 0);
        let cursor = app.editor.docs[0].buf.cursor;
        assert_eq!(cursor.col, 3, "on the name of `fn target`");
        assert_eq!(app.message, None);

        press(&mut app, KeyCode::F(12), KeyModifiers::SHIFT);
        let back = app.editor.docs[0].buf.cursor;
        assert_eq!(
            (back.line, back.col),
            (1, CODE.lines().nth(1).unwrap().find("target();").unwrap()),
            "back where it started"
        );
        press(&mut app, KeyCode::F(12), KeyModifiers::SHIFT);
        assert_eq!(app.message.as_deref(), Some("Nowhere to go back to."));

        // A word with no definition, and a jump into another file.
        app.editor
            .doc()
            .unwrap()
            .buf
            .set_cursor(crate::editor::Pos { line: 2, col: 0 }, false);
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| {
            app.message.as_deref() == Some("No definition found.")
        });

        let other = dir.join("other.rs");
        fs::write(&other, "// a comment first\nfn elsewhere() {}\n").unwrap();
        app.open_file(&other);
        app.handle(Event::Tick);
        app.open_file(&path);
        let doc = app.editor.doc().unwrap();
        doc.buf.replace_all("elsewhere();\n");
        doc.buf
            .set_cursor(crate::editor::Pos { line: 0, col: 0 }, false);
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| {
            app.editor.docs[app.editor.active].path.as_deref() == Some(other.as_path())
        });
        assert_eq!(app.editor.docs[app.editor.active].buf.cursor.line, 1);
        press(&mut app, KeyCode::F(12), KeyModifiers::SHIFT);
        assert_eq!(
            app.editor.docs[app.editor.active].path.as_deref(),
            Some(path.as_path()),
            "back across files"
        );
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_definition_says_when_the_server_is_still_loading() {
        let (mut app, dir, rx, _log) = server_rig("loading");
        app.servers.trust("rust-analyzer").unwrap();
        let path = dir.join("code.rs");
        fs::write(&path, "STILL_LOADING\nunknown_word\n").unwrap();
        app.open_file(&path);
        app.handle(Event::Tick);
        // A problem-free first report means the server has seen the file and reported its work.
        pump(&mut app, &rx, |app| {
            app.editor.diagnostics.contains_key(&path)
        });
        let doc = app.editor.doc().unwrap();
        doc.buf
            .set_cursor(crate::editor::Pos { line: 1, col: 0 }, false);
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| {
            app.message
                .as_deref()
                .is_some_and(|text| text.starts_with("Nothing found yet"))
        });
        assert_eq!(
            app.message.as_deref(),
            Some(
                "Nothing found yet, but rust-analyzer is still working (Indexing). Try again soon."
            )
        );

        // The server finishes, and now "nothing" means nothing.
        let doc = app.editor.doc().unwrap();
        doc.buf.replace_all("done\nunknown_word\n");
        doc.buf
            .set_cursor(crate::editor::Pos { line: 1, col: 0 }, false);
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        pump(&mut app, &rx, |app| {
            app.message.as_deref() == Some("No definition found.")
        });
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_late_definition_answer_does_not_pull_the_user_away() {
        let (mut app, dir, rx, _log) = server_rig("late");
        app.servers.trust("rust-analyzer").unwrap();
        open_code(&mut app, &dir);
        app.handle(Event::Tick);
        let asked = |app: &mut App| {
            cursor_on_call(app);
            press(app, KeyCode::F(12), KeyModifiers::NONE);
            assert!(app.message.is_some());
        };

        // Moved to another pane: keystrokes must stay there.
        asked(&mut app);
        press(&mut app, KeyCode::Char('3'), KeyModifiers::ALT);
        pump(&mut app, &rx, |app| app.message.is_none());
        assert_eq!(app.focus, Focus::Claude);
        assert_eq!(app.editor.docs[0].buf.cursor.line, 1, "no jump");
        press(&mut app, KeyCode::Char('2'), KeyModifiers::ALT);

        // Moved the cursor.
        asked(&mut app);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        app.message = Some("waiting".to_owned());
        pump(&mut app, &rx, |app| app.message.is_none());
        assert_eq!(app.editor.docs[0].buf.cursor.line, 2, "no jump");

        // Kept typing.
        asked(&mut app);
        type_text(&mut app, "x");
        app.message = Some("waiting".to_owned());
        pump(&mut app, &rx, |app| app.message.is_none());
        assert_eq!(app.editor.docs[0].buf.cursor.line, 1, "no jump");

        // Stayed put: it jumps.
        app.editor.doc().unwrap().buf.undo();
        asked(&mut app);
        pump(&mut app, &rx, |app| app.editor.docs[0].buf.cursor.line == 0);
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_server_that_cannot_launch_reports_it_once() {
        let (mut app, dir, rx, _log) = server_rig("nolaunch");
        app.servers.command_override = Some(vec!["/nonexistent/server".to_owned()]);
        app.servers.trust("rust-analyzer").unwrap();
        open_code(&mut app, &dir);
        app.handle(Event::Tick);
        assert!(
            app.message
                .as_deref()
                .unwrap()
                .starts_with("Can't start rust-analyzer")
        );
        app.message = None;
        app.handle(Event::Tick);
        assert_eq!(app.message, None, "not repeated every second");
        assert!(app.servers.has_failed(0));
        drop(rx);
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_server_that_dies_explains_why_and_does_not_restart_in_a_loop() {
        let (mut app, dir, rx, _log) = server_rig("crash");
        // Like rustup's placeholder for a component that isn't installed.
        let command =
            "echo \"error: Unknown binary 'rust-analyzer' in official toolchain\" >&2; exit 1";
        app.servers.command_override =
            Some(vec!["sh".to_owned(), "-c".to_owned(), command.to_owned()]);
        app.servers.trust("rust-analyzer").unwrap();
        open_code(&mut app, &dir);
        app.handle(Event::Tick);
        pump(&mut app, &rx, |app| !app.servers.is_running(0));
        assert_eq!(
            app.message.as_deref(),
            Some(
                "rust-analyzer stopped: error: Unknown binary 'rust-analyzer' in official toolchain"
            )
        );

        app.handle(Event::Tick);
        assert!(!app.servers.is_running(0), "no restart loop");
        assert!(app.servers.has_failed(0));

        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        assert!(app.modal.is_some(), "asking explicitly can try again");
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn language_servers_do_not_get_api_keys_and_die_with_the_app() {
        let (mut app, dir, rx, log) = server_rig("secrets");
        // SAFETY: tests only read this variable in child processes.
        unsafe { std::env::set_var("OPENROUTER_API_KEY", "sk-should-not-leak") };
        app.servers.trust("rust-analyzer").unwrap();
        open_code(&mut app, &dir);
        app.handle(Event::Tick);
        pump(&mut app, &rx, |_| {
            log.exists() && logged_methods(&log).len() >= 2
        });
        let first: serde_json::Value =
            serde_json::from_str(fs::read_to_string(&log).unwrap().lines().next().unwrap())
                .unwrap();
        assert_eq!(first["secret"], serde_json::Value::Null);
        let pid = first["pid"].as_i64().unwrap();
        drop(app);
        let alive = std::path::Path::new("/proc").join(pid.to_string()).exists();
        assert!(!alive, "the server must not outlive the app");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_with_no_server_explain_what_to_install() {
        let (mut app, dir) = app_in("noserver");
        fs::write(dir.join("notes.txt"), "text").unwrap();
        app.open_file(&dir.join("notes.txt"));
        press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
        assert_eq!(
            app.message.as_deref(),
            Some("No language server is known for this kind of file.")
        );
        assert!(app.modal.is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fuzzy_matching_ranks_what_you_probably_meant_first() {
        let items: Vec<String> = [
            "tests/app_helpers/mod.rs",
            "src/chat.rs",
            "src/app.rs",
            "docs/a/p/p.md",
            "README.md",
        ]
        .map(String::from)
        .to_vec();
        let top = |query: &str| {
            rank(&items, query)
                .first()
                .map(|&index| items[index].as_str())
        };
        assert_eq!(
            top("app"),
            Some("src/app.rs"),
            "the file name beats a folder name"
        );
        assert_eq!(top("chat"), Some("src/chat.rs"));
        assert_eq!(top("CHAT"), Some("src/chat.rs"), "case doesn't matter");
        assert_eq!(top("schr"), Some("src/chat.rs"), "letters may have gaps");
        assert_eq!(top("zzz"), None);
        assert_eq!(
            rank(&items, ""),
            [0, 1, 2, 3, 4],
            "no filter keeps the original order"
        );
        assert_eq!(fuzzy_score("abc", "cba"), None, "order matters");
    }

    #[test]
    fn ctrl_p_finds_a_file_and_stays_out_of_claudes_way() {
        let (mut app, dir) = app_in("ctrlp");
        fs::create_dir_all(dir.join("src/deep")).unwrap();
        fs::write(dir.join("src/deep/needle.rs"), "found it").unwrap();
        fs::write(dir.join(".gitignore"), "skipped.txt\n").unwrap();
        fs::write(dir.join("skipped.txt"), "").unwrap();
        app.files.refresh();

        press(&mut app, KeyCode::Char('3'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        assert!(app.modal.is_none(), "Claude Code uses Ctrl+P");

        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        let Some(Modal::Pick { items, .. }) = &app.modal else {
            panic!("expected the picker")
        };
        assert!(!items.iter().any(|item| item == "skipped.txt"));
        type_text(&mut app, "ndl");
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.focus, Focus::Editor);
        assert_eq!(app.editor.docs[0].buf.text(), "found it");
        assert_eq!(
            app.files.rows[app.files.selected].name, "needle.rs",
            "the tree reveals it"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn selections_read_like_text_and_cope_with_wide_characters() {
        let area = Rect::new(0, 0, 12, 4);
        let mut buffer = ScreenBuffer::empty(area);
        buffer.set_string(0, 0, "first line", Style::new());
        buffer.set_string(0, 1, "日本語 wide", Style::new());
        buffer.set_string(0, 2, "third", Style::new());
        let rect = Rect::new(0, 0, 12, 3);
        assert_eq!(
            read_selection(&mut buffer, rect, (6, 0), (4, 2)),
            "line\n日本語 wide\nthird"
        );
        assert_eq!(
            read_selection(&mut buffer, rect, (4, 2), (6, 0)),
            "line\n日本語 wide\nthird",
            "dragging backwards"
        );
        assert_eq!(read_selection(&mut buffer, rect, (0, 1), (5, 1)), "日本語");
        assert_eq!(
            read_selection(&mut buffer, rect, (0, 0), (99, 99)),
            "first line\n日本語 wide\nthird",
            "clamped to the pane"
        );
        assert!(buffer[(6, 0)].modifier.contains(SELECTED));
    }

    #[test]
    fn dragging_a_border_between_panes_resizes_them() {
        let mouse = |app: &mut App, kind, column| {
            app.handle(Event::Input(TermEvent::Mouse(MouseEvent {
                kind,
                column,
                row: 10,
                modifiers: KeyModifiers::NONE,
            })));
            screen_text(app);
        };
        let down = MouseEventKind::Down(MouseButton::Left);
        let drag = MouseEventKind::Drag(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        let (mut app, dir) = app_in("resize");
        let (tx, _rx) = mpsc::sync_channel(8);
        app.servers = Servers::with_config(dir.clone(), tx, dir.join("config.json"));
        screen_text(&mut app);
        let editor = app.areas.editor;

        // Grabbing the Files pane's own border doesn't move it by a column.
        mouse(&mut app, down, editor.x - 1);
        mouse(&mut app, drag, editor.x - 1);
        assert_eq!(app.areas.editor, editor);
        mouse(&mut app, drag, 40);
        assert_eq!(
            app.areas.files.right() - 1,
            40,
            "the grabbed border follows"
        );
        mouse(&mut app, up, 40);
        mouse(&mut app, drag, 60);
        assert_eq!(app.areas.files.right() - 1, 40, "letting go ends the drag");

        let claude = app.areas.claude;
        mouse(&mut app, down, claude.x);
        mouse(&mut app, drag, 0);
        assert_eq!(
            app.areas.editor.width, MIN_PANE_WIDTH,
            "Claude can't squeeze the editor away"
        );
        mouse(&mut app, drag, 139);
        assert_eq!(app.areas.claude.width, MIN_PANE_WIDTH);
        mouse(&mut app, up, 139);
        assert!(app.selection.is_none(), "the drag didn't select text");
        assert_eq!(app.focus, Focus::Files, "nor focus a pane");

        app.handle(Event::Tick);
        let saved = fs::read_to_string(dir.join("config.json")).unwrap();
        let saved = saved_widths(&serde_json::from_str(&saved).unwrap());
        assert_eq!(saved, (app.files_width, app.claude_width));
        assert_eq!(saved_widths(&json!({"panes": {"files": 7}})), (0.18, 0.4));
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn alt_shift_arrows_move_the_focused_panes_border() {
        let mut app = test_app();
        screen_text(&mut app);
        let (files, claude) = (app.areas.files.width, app.areas.claude.x);
        let mut press_and_draw = |pane, code| {
            app.focus = pane;
            press(&mut app, code, KeyModifiers::ALT | KeyModifiers::SHIFT);
            screen_text(&mut app);
            (app.areas.files.width, app.areas.claude.x)
        };
        assert_eq!(
            press_and_draw(Focus::Files, KeyCode::Right),
            (files + 2, claude)
        );
        assert_eq!(
            press_and_draw(Focus::Editor, KeyCode::Left),
            (files, claude)
        );
        assert_eq!(
            press_and_draw(Focus::Editor, KeyCode::Right),
            (files, claude + 2)
        );
        assert_eq!(
            press_and_draw(Focus::Claude, KeyCode::Left),
            (files, claude)
        );
    }

    #[test]
    fn dragging_in_the_claude_pane_copies_but_a_plain_click_does_not() {
        let mouse = |kind, column, row| {
            Event::Input(TermEvent::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            }))
        };
        let down = MouseEventKind::Down(MouseButton::Left);
        let drag = MouseEventKind::Drag(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);

        let mut app = test_app();
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        app.claude.close_tab();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let claude = app.areas.claude;
        let (x, y) = (claude.x + 1, claude.y + 1); // "No Claude session open."

        app.handle(mouse(down, x, y));
        app.handle(mouse(up, x, y));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(app.clipboard, "", "a click isn't a selection");

        app.handle(mouse(down, x, y));
        app.handle(mouse(drag, x + 4, y));
        app.handle(mouse(up, x + 4, y));
        assert_eq!(app.clipboard, "", "copied on the next draw");
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(app.clipboard, "No ta");
        assert_eq!(app.message.as_deref(), Some("Copied 5 characters."));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(
            app.message.as_deref(),
            Some("Copied 5 characters."),
            "copies once"
        );

        app.handle(Event::Input(TermEvent::Key(KeyEvent::new(
            KeyCode::Char('x'),
            KeyModifiers::NONE,
        ))));
        assert!(app.selection.is_none(), "a key press clears the highlight");
    }

    /// Every pane has content, and a popup is open, at every small terminal size.
    #[test]
    fn drawing_never_panics_at_any_terminal_size() {
        let (mut app, dir) = app_in("sizes");
        fs::write(dir.join("a.txt"), "日本語\n\tindented\n".repeat(50)).unwrap();
        app.files.refresh();
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);

        let draw_all = |app: &mut App| {
            for width in 1..50 {
                for height in 1..16 {
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|frame| app.draw(frame)).unwrap();
                }
            }
        };
        draw_all(&mut app);
        let status = vec![(" M".to_owned(), dir.join("a.txt"))];
        app.handle(Event::Git(Some(git::Snapshot {
            head: None,
            refs: String::new(),
            changes: Default::default(),
            bases: Vec::new(),
            status,
            counts: Default::default(),
        })));
        let commit = git::LogLine {
            hash: "abc1234".to_owned(),
            subject: "日本語 subject".to_owned(),
            date: "now".to_owned(),
        };
        let commits = (0..30).map(|i| git::Commit {
            hash: format!("{i:040x}"),
            short: format!("{i:07x}"),
            parents: vec![format!("{:040x}", i + 1), format!("{:040x}", i + 7)],
            refs: vec![Ref::Head(Some("日本語".into())), Ref::Tag("v1".into())],
            subject: "日本語 subject".to_owned(),
            body: "日本語 ".repeat(40),
            ..git::Commit::default()
        });
        app.handle(Event::History(Some(commits.collect())));
        for tab in [CHANGES, HISTORY, 0] {
            app.left = tab;
            draw_all(&mut app);
        }
        app.repo = true;
        app.compare = Some(git::Comparison {
            base: "main".to_owned(),
            head: "日本語-branch".to_owned(),
            commits: vec![commit.clone(); 5],
            files: vec![("M".to_owned(), "a.txt".to_owned())],
            counts: Default::default(),
        });
        app.left = CHANGES;
        app.claude.new_menu();
        draw_all(&mut app);
        app.compare = None;
        app.left = 0;
        for pane in ['1', '2', '3'] {
            press(&mut app, KeyCode::Char(pane), KeyModifiers::ALT);
            press(&mut app, KeyCode::Char('z'), KeyModifiers::ALT);
            let mut terminal = Terminal::new(TestBackend::new(3, 3)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            press(&mut app, KeyCode::Char('z'), KeyModifiers::ALT);
        }
        press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
        type_text(&mut app, "n");
        draw_all(&mut app);
        app.modal = Some(Modal::pick(
            "Pick",
            vec!["a very long item ".repeat(20); 40],
            Then::OpenFile,
        ));
        draw_all(&mut app);
        app.modal = Some(Modal::Confirm {
            title: "A long question ".repeat(20),
            then: Then::Quit,
        });
        draw_all(&mut app);
        for kind in [
            Popover::Keys,
            Popover::Claude,
            Popover::Git,
            Popover::Layout,
            Popover::Theme,
            Popover::Stats,
            Popover::Kalipso,
        ] {
            app.modal = None;
            screen_text(&mut app); // Leaves the footer of a bigger screen to anchor to.
            app.open_popover(kind);
            draw_all(&mut app);
        }
        drop(app);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn click_focuses_the_pane_under_the_mouse() {
        let mut app = test_app();
        app.areas = Areas::compute(Rect::new(0, 0, 100, 30), None, 0.18, 0.4);
        let claude = app.areas.claude;
        app.handle(Event::Input(TermEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: claude.x + 1,
            row: claude.y + 1,
            modifiers: KeyModifiers::NONE,
        })));
        assert_eq!(app.focus, Focus::Claude);
    }
}
