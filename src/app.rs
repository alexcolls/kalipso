use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::Frame;
use ratatui::buffer::Buffer as ScreenBuffer;
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use serde_json::{Value, json};
use unicode_width::UnicodeWidthStr;

use crate::assist::{self, Ask, AskCmd, Mode, Turn};
use crate::changes;
use crate::claude;
use crate::commands::{self, Action, Command, Place, Popover};
use crate::editor::{self, Doc, Editor, EditorCmd, Proposal, SELECTED};
use crate::files::{self, FileTree, FilesCmd, safe_join};
use crate::git::{self, Ref};
use crate::graph;
use crate::ide::{self, Ide};
use crate::lsp::{self, LspEvent, SERVERS, Servers};
use crate::market;
use crate::modal::{Modal, Then, draw_chart, draw_modal, draw_shell, rank};
use crate::search;
use crate::session;
use crate::skills;
use crate::stats;
use crate::tasks;
use crate::term::{self, Kind, Terminals};
use crate::theme;
use crate::ui::{TabHits, action_row, tab_line};
use crate::update;
use crate::welcome::{self, home};

const MAX_SEARCH_HITS: usize = 1000;
/// Seconds between checks of git's state.
const GIT_CHECK_EVERY: u32 = 2;
/// The tabs of the Explorer, and the indexes of the git ones.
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
/// The command whose row has a ✓ while zoomed.
const ZOOM: &str = "Zoom the focused pane";
/// The command whose row has a ✓ while the Terminal pane is split.
const SPLIT_TERMINAL: &str = "Terminal pane: split in two, one tab above the other";
const FULL_SCREEN: &str = "Full screen, and back to the small window";
const SHOW_FILES: &str = "Show the Explorer";
const SHOW_TERMINAL: &str = "Show the Terminal pane";
/// The Layout popover's arrangements: the Explorer and Terminal panes' shares of the width, 0 for
/// hidden. Each also shows the Terminal pane and ends a zoom. The first is the default.
const LAYOUTS: [(&str, f32, f32); 4] = [
    ("Layout: default", 0.18, 0.4),
    ("Layout: wide editor", 0.15, 0.25),
    ("Layout: wide terminal", 0.15, 0.6),
    ("Layout: editor and terminal, half each", 0.0, 0.5),
];
const SHOW_QUOTES: &str = "Show market quotes in the footer";
/// Followed by a percent. Only in the Kalipso window, whose `kalipso.lua` reads it.
const OPACITY: &str = "Window opacity: ";
const OPACITIES: [u8; 5] = [40, 55, 70, 85, 100];
// The Project popover's rows that aren't commands. Its recent projects are paths.
const SHELL: &str = "Switch from a shell: cd, then Ctrl+O";
const NEW_PROJECT: &str = "New project…";
const CLONE: &str = "Clone a repository…";
const RUN_TASK: &str = "Run a task…";
const REVEAL_ROOT: &str = "Open the project in the file manager";
const COPY_ROOT: &str = "Copy the project's path";
/// The window's own, from the `window_background_opacity` of its `base.lua`.
const DEFAULT_OPACITY: u8 = 70;
const AI_COMPLETE: &str = "Suggest code as you type (uses Claude quota)";
/// Followed by a release's tag.
const UPDATE_TO: &str = "Update and reopen: ";
/// Ctrl+Q's choice in the Kalipso window with other tabs, followed by how many there are.
const QUIT_ALL: &str = "Quit Kalipso: all ";
/// The Files tab's right-click menu, in VS Code's order. The first four, paste and collapse
/// also work with nothing selected, on the project root.
const FILE_MENU: [&str; 15] = [
    "Files: new file",
    "Files: new folder",
    "Files: open the folder in the file manager",
    "Files: open a terminal in the folder",
    "Files: mention in Claude's prompt",
    "Files: cut",
    "Files: copy",
    "Files: paste",
    "Files: duplicate",
    "Files: copy the path",
    "Files: copy the relative path",
    "Files: rename",
    "Files: move to the Trash",
    "Files: delete for good",
    "Files: collapse all folders",
];
/// The right-click menu of an editor or Terminal tab: each row's label, and the command it runs.
const TAB_MENU: [(&str, &str); 5] = [
    ("New tab", "New tab in the focused pane"),
    ("Reopen the tab closed last", "Reopen the tab closed last"),
    ("Duplicate", "Duplicate the focused tab"),
    ("Rename", "Rename the focused tab"),
    ("Close", "Close the focused tab"),
];
/// A project tab's, on the Kalipso window's tab row.
const PROJECT_TAB_MENU: [(&str, &str); 5] = [
    ("New project tab", "New project tab: the welcome"),
    (
        "Reopen the tab closed last",
        "Reopen the project tab closed last",
    ),
    ("Duplicate", "Duplicate the project tab"),
    ("Rename", "Rename the project tab"),
    ("Close", "Close the project tab"),
];
/// Seconds before the footer's quotes move on by one, when they don't all fit.
const QUOTE_TURN: u32 = 3;
/// Seconds a status message shows, unless a key clears it first.
const MESSAGE_SECONDS: u32 = 5;
/// The most of the branch's name the footer shows.
const BRANCH_CHARS: usize = 24;
/// How old quotes are when the footer grays them out, as the requests keep failing.
const QUOTES_STALE: Duration = Duration::from_secs(3 * 60);

/// Everything the main thread reacts to. Worker threads only ever send these.
pub enum Event {
    Input(TermEvent),
    Tick,
    /// A playing video has a new frame, or has ended.
    Frame,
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
    /// A copy in the Files tab finished: the last thing made, and what stopped it, if anything.
    Copied {
        last: Option<PathBuf>,
        error: Option<String>,
    },
    /// The installer finished, or why it failed.
    Installed(Result<(), String>),
    /// A repository the Project popover cloned, or why it couldn't.
    Cloned(Result<PathBuf, String>),
    /// The commits Claude wrote for the chosen changes.
    CommitPlan(Result<changes::Plan, String>),
    /// The pull request Claude wrote.
    PrDraft(Result<changes::PrDraft, String>),
    /// The Stats popover's rows from `stats::collect`.
    Stats(Vec<String>),
    /// The Stats popover's charts, from `stats::watch`.
    Usage(stats::Usage),
    /// The skills the Claude conversation with this id has called, from `skills::used`.
    SkillsUsed(String, HashSet<String>),
    /// A git action from the Changes or History tab finished, with what to tell the user.
    GitDone(Result<String, String>),
    /// `git::compare` of `head` with `base`, or `None` when it failed.
    Compared {
        base: String,
        head: String,
        comparison: Option<git::Comparison>,
    },
    /// The footer's market quotes from `market::watch` and the timeframe of their changes, or
    /// `None` when the request failed.
    Quotes(usize, Option<Vec<market::Quote>>),
    /// What Claude wrote for the editor's request with this id.
    Assist(u64, assist::Reply),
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
            Focus::Files => " 1 Explorer ",
            Focus::Editor => " 2 Editor ",
            Focus::Claude => " 3 Terminal ",
        }
    }
}

/// The folder a Project popover row names: a recent project, as `welcome::tilde` writes it.
fn project_in(item: &str) -> Option<PathBuf> {
    match item.strip_prefix('~') {
        Some(rest) => Some(home().join(rest.trim_start_matches('/'))),
        None => item.starts_with('/').then(|| PathBuf::from(item)),
    }
}

/// A folder as typed: from `~` or `/`, or else in `base`.
fn typed_folder(text: &str, base: &Path) -> PathBuf {
    project_in(text).unwrap_or_else(|| base.join(text))
}

/// Whether tab `at` of pane `from` is the first stop of [`walk`], or the last: where Alt+← or
/// Alt+→ may leave Kalipso for a pane of the window beside it.
pub fn edge(tabs: [usize; 3], from: Focus, at: usize) -> &'static str {
    match from {
        Focus::Files if at == 0 => "first",
        Focus::Claude if at + 1 >= tabs[2] => "last",
        _ => "",
    }
}

/// Where Alt+←/→ lands: `delta` tabs on from tab `at` of pane `from`, through the panes' tabs
/// in a row, the Explorer's then the editor's then the terminal's, and round. `tabs` counts each pane's;
/// a pane with none is one stop, so the walk still reaches it.
pub fn walk(tabs: [usize; 3], from: Focus, at: usize, delta: isize) -> (Focus, usize) {
    let stops: Vec<(Focus, usize)> = (Focus::ALL.into_iter().zip(tabs))
        .flat_map(|(pane, count)| (0..count.max(1)).map(move |tab| (pane, tab)))
        .collect();
    let here = stops
        .iter()
        .position(|&stop| stop == (from, at))
        .unwrap_or(0);
    stops[(here as isize + delta).rem_euclid(stops.len() as isize) as usize]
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

/// A row of the Files tab's menu: its command's name without "Files: ", then its keys.
fn file_menu_row(command: &Command) -> String {
    let name = command.name.trim_start_matches("Files: ");
    let mut letters = name.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
    commands::row(
        &(first.unwrap_or_default() + letters.as_str()),
        command.keys,
    )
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

/// The files a paste names, when it names nothing else: how a terminal hands over files dropped
/// on it, as absolute paths quoted for a shell.
fn dropped_files(text: &str) -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = (shlex::split(text.trim())?.into_iter())
        .map(PathBuf::from)
        .collect();
    let all = paths.iter().all(|path| path.is_absolute() && path.exists());
    (all && !paths.is_empty()).then_some(paths)
}

/// A tool result holding `value` as JSON text, as Claude expects.
fn json_text(value: Value) -> Value {
    ide::texts(&[&value.to_string()])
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
    /// The text highlighted in the last draw, for Ctrl+C.
    text: String,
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
    pub hide_claude: bool,
    /// The Files and Claude panes' shares of the width. The editor gets the rest.
    files_width: f32,
    claude_width: f32,
    /// The border being dragged, and the grab's offset from it.
    resizing: Option<(Focus, u16)>,
    /// Whether the widths changed since they were saved.
    resized: bool,
    pub areas: Areas,
    pub needs_draw: bool,
    /// Whether the last frame had a popup over a picture, see [`App::repaint_all`].
    covered_picture: bool,
    pub should_quit: bool,
    /// Once an update is installed, to open it after quitting: whether Claude had a
    /// conversation to continue.
    pub reopen: Option<bool>,
    /// Set on quitting to reopen in another folder, or on the welcome with `Some(None)` (Alt+O).
    pub switch: Option<Option<PathBuf>>,
    pub files: FileTree,
    /// Which of [`LEFT_TABS`] the Explorer shows.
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
    /// Shown in the status line until the next key press, or for [`MESSAGE_SECONDS`].
    pub message: Option<String>,
    /// The message the last tick saw, and for how many ticks it had shown.
    message_seen: (Option<String>, u32),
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
    /// The window's last update answer when this tab asked, for a new one to put it away.
    update_seen: Option<(String, SystemTime)>,
    /// Seconds since the last input.
    idle: u32,
    /// Whether the window has the keyboard, as far as the terminal says.
    window_focused: bool,
    /// Files dropped on the window, waiting for the mouse to show which pane they're for.
    dropped: Vec<PathBuf>,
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
    /// Where the open popover's tabs are, from the last draw.
    modal_tabs: TabHits,
    /// The button the open popup came from, clicked or pressed by its key, for the popup to
    /// open by it, as do any it leads to. `None` centers it.
    anchor: Option<Rect>,
    /// Whether a theme or accent is showing on trial, to put the saved one back.
    previewing: bool,
    /// The session as last saved, or as reopened, to save it again only when it changes.
    session: Value,
    /// The Stats popover's last rows from `stats::collect`.
    stats: Vec<String>,
    /// The Stats popover's tab, an index into `stats::TABS`.
    stats_tab: usize,
    /// The Machine and Kalipso tabs' last charts.
    usage: stats::Usage,
    /// The Skills popover's agents, skills and rows.
    skills: skills::View,
    /// Whether to look for updates.
    auto_update: bool,
    /// The footer's market quotes, the last ones `market::watch` got, and when.
    quotes: Vec<market::Quote>,
    quotes_at: Option<Instant>,
    /// Whether the last request for quotes failed.
    quotes_failed: bool,
    /// Whether the footer shows the quotes, and they are fetched.
    show_quotes: bool,
    /// The quotes' timeframe, an index into `market::TIMEFRAMES`: the Markets popover's tabs.
    timeframe: usize,
    /// The quote picked in the Markets popover when the timeframe changed, to pick again when
    /// the new quotes come.
    repick: Option<&'static str>,
    /// Where the mouse is over a footer item, to light it up.
    hover: Option<(u16, u16)>,
    /// Ctrl+K's popover, and where it was last drawn.
    ask: Option<Ask>,
    ask_area: Rect,
    /// Whether Claude suggests code while typing, and the suggestion asked for last: its id,
    /// and where it goes.
    ai_complete: bool,
    /// The window's opacity in percent, and whether this runs in the Kalipso window, which can
    /// change it.
    opacity: u8,
    pub in_window: bool,
    /// What the Kalipso window was last told of where Alt+←/→ would leave Kalipso, and how many
    /// times it was asked to do something, to tell each ask from the last.
    edge_sent: Option<&'static str>,
    /// What the Kalipso window was last told of the half of the split Terminal pane that has the
    /// focus, where Alt+↑/↓ stay in Kalipso rather than go to the window's splits.
    half_sent: Option<&'static str>,
    /// Whether the Kalipso window was last told there are unsaved files, which its other tabs'
    /// "Quit Kalipso" warns of.
    unsaved_sent: Option<bool>,
    /// What the Kalipso window was last told of the Terminal tabs: how many are blocked, working,
    /// done and failed, for this project's tab. None of each until told otherwise.
    agents_sent: [usize; 4],
    window_asks: u32,
    asked_ghost: Option<(u64, editor::Ghost)>,
    /// In the Kalipso window: this tab's pane, and the window's tabs as its record last had
    /// them, which this draws on its top row in place of WezTerm's tab bar, so a right-click on
    /// one opens its menu. See `desktop/kalipso.lua`.
    window_pane: Option<u64>,
    window_tabs: Vec<session::WindowTab>,
    /// When the record last changed, to read it again only then.
    window_read: Option<std::time::SystemTime>,
    /// Where each of those tabs was drawn, and the + after them, at `window_tabs.len()`.
    window_hits: TabHits,
    /// Whether the window was last told that this draws its tabs.
    tabs_sent: Option<bool>,
    /// The pane of the project tab whose menu is open.
    menu_pane: Option<u64>,
    /// The project tab the left button went down on: a release on it goes to it, and on
    /// another tab moves it there.
    window_drag: Option<usize>,
    /// Set for a second tab on a project, as a duplicate is: it starts afresh, and leaves the
    /// project's saved session to the first.
    pub fresh: bool,
}

impl App {
    pub fn new(root: PathBuf, tx: SyncSender<Event>) -> App {
        let servers = Servers::new(root.clone(), tx.clone());
        let (files_width, claude_width) = saved_widths(&servers.config);
        let mut editor = Editor::default();
        editor.tx = Some(tx.clone());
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
            editor,
            claude: Terminals::new(root.clone(), tx.clone()),
            servers,
            root,
            tx,
            focus: Focus::Files,
            zoom: false,
            hide_files: false,
            hide_claude: false,
            files_width,
            claude_width,
            resizing: None,
            resized: false,
            areas: Areas::default(),
            needs_draw: true,
            covered_picture: false,
            should_quit: false,
            reopen: None,
            switch: None,
            modal: None,
            message: None,
            message_seen: (None, 0),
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
            update_seen: None,
            idle: 0,
            window_focused: true,
            dropped: Vec::new(),
            to_terminal: String::new(),
            themed: false,
            upstream: None,
            footer: Vec::new(),
            modal_area: Rect::default(),
            modal_hits: TabHits::default(),
            modal_tabs: TabHits::default(),
            anchor: None,
            previewing: false,
            session: Value::Null,
            stats: Vec::new(),
            stats_tab: stats::REPO,
            usage: stats::Usage::default(),
            skills: skills::View::default(),
            auto_update: true,
            quotes: Vec::new(),
            quotes_at: None,
            quotes_failed: false,
            show_quotes: true,
            timeframe: market::D1,
            repick: None,
            hover: None,
            ask: None,
            ask_area: Rect::default(),
            ai_complete: false,
            opacity: DEFAULT_OPACITY,
            // Off in tests, so they act the same inside the Kalipso window as outside it.
            in_window: !cfg!(test) && std::env::var_os("KALIPSO_APP").is_some(),
            edge_sent: None,
            half_sent: None,
            unsaved_sent: None,
            agents_sent: [0; 4],
            window_asks: 0,
            asked_ghost: None,
            window_pane: (std::env::var("WEZTERM_PANE").ok()).and_then(|pane| pane.parse().ok()),
            window_tabs: Vec::new(),
            window_read: None,
            window_hits: TabHits::default(),
            tabs_sent: None,
            menu_pane: None,
            window_drag: None,
            fresh: false,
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
        self.ai_complete = config["ai_complete"].as_bool().unwrap_or(false);
        let auto_update = config["auto_update"].as_bool().unwrap_or(true);
        let show_quotes = config["market_quotes"].as_bool().unwrap_or(true);
        let timeframe = (market::TIMEFRAMES.iter())
            .position(|(label, ..)| config["market_timeframe"] == *label)
            .unwrap_or(market::D1);
        let theme = config["theme"].as_str().map(str::to_owned);
        let opacity = theme::saved_opacity(config);
        self.set_auto_update(auto_update);
        self.set_show_quotes(show_quotes);
        self.timeframe = timeframe;
        market::TIMEFRAME.store(timeframe, std::sync::atomic::Ordering::Relaxed);
        if let Some(name) = theme {
            self.set_theme(&name);
        }
        if let Some(percent) = opacity {
            self.set_opacity(percent);
        }
        self
    }

    fn set_theme(&mut self, name: &str) {
        if let Some(sequence) = theme::sequence(name) {
            self.to_terminal += &sequence;
            self.themed = name != theme::OWN;
        }
    }

    fn set_opacity(&mut self, percent: u8) {
        self.opacity = percent;
        self.to_terminal += &theme::opacity(percent);
    }

    fn set_show_quotes(&mut self, on: bool) {
        self.show_quotes = on;
        market::ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// The Markets popover's tab `timeframe`: fetches its quotes now, and saves it. The quotes
    /// shown until they come are gone, as their changes are for the last one.
    fn change_timeframe(&mut self, timeframe: usize) {
        if timeframe == self.timeframe || timeframe >= market::TIMEFRAMES.len() {
            return;
        }
        self.timeframe = timeframe;
        market::TIMEFRAME.store(timeframe, std::sync::atomic::Ordering::Relaxed);
        market::refresh();
        self.repick = self.picked_quote().map(|quote| quote.label).or(self.repick);
        self.quotes.clear();
        self.quotes_at = None;
        self.quotes_failed = false;
        self.refresh_markets();
        let label = market::TIMEFRAMES[timeframe].0;
        self.save_setting("market_timeframe", json!(label));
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
                .filter(|command| self.offers(command) && wanted(command))
                .map(Command::item)
                .collect()
        };
        let (title, items) = match kind {
            Popover::Project => {
                let command = |name| commands::named(name).map(Command::item);
                let mut items = vec![SHELL.to_owned()];
                items.extend(command("Open another folder: the welcome"));
                if self.in_window {
                    items.extend(command("New project tab: the welcome"));
                    items.extend(command("New window: the welcome"));
                }
                items.extend(
                    [NEW_PROJECT, CLONE, RUN_TASK, REVEAL_ROOT, COPY_ROOT].map(str::to_owned),
                );
                items.extend(command("New terminal tab"));
                let home = home();
                let recent = session::recent(&self.servers.config_path);
                items.extend(recent.iter().map(|root| welcome::tilde(root, &home)));
                (
                    format!("Project: {}", welcome::tilde(&self.root, &home)),
                    items,
                )
            }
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
                items.push(AI_COMPLETE.to_owned());
                (
                    "Claude: model and effort are for new tabs".to_owned(),
                    items,
                )
            }
            Popover::Layout => {
                let panes = [
                    "Next tab, on into the next pane",
                    "Previous tab, back into the previous pane",
                    ZOOM,
                    SPLIT_TERMINAL,
                ];
                let mut items: Vec<String> = (panes.into_iter())
                    .filter_map(commands::named)
                    .map(Command::item)
                    .collect();
                // A setting rather than Ctrl+B's command, which would move the focus first.
                items.push(commands::row(SHOW_FILES, "Ctrl+B"));
                items.push(SHOW_TERMINAL.to_owned());
                items.extend(LAYOUTS.map(|(name, ..)| name.to_owned()));
                if self.in_window {
                    let splits = ["above", "below", "on the left", "on the right"];
                    let splits = splits.map(|side| format!("Split: a terminal {side}"));
                    let window = [FULL_SCREEN.to_owned()].into_iter().chain(splits);
                    items.extend(
                        window.filter_map(|name| commands::named(&name).map(Command::item)),
                    );
                    items.extend(OPACITIES.map(|percent| match percent {
                        DEFAULT_OPACITY => format!("{OPACITY}{percent}% (default)"),
                        _ => format!("{OPACITY}{percent}%"),
                    }));
                }
                items.extend([SHOW_HIDDEN, SHOW_QUOTES].map(str::to_owned));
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
                (
                    format!("Stats: {}", self.project_name()),
                    self.stats_items(),
                )
            }
            Popover::Markets => (self.markets_title(), self.markets_rows()),
            Popover::Skills => {
                self.find_skills();
                let title = "Skills: Enter types it in its tab · Tab turns it on/off";
                (
                    title.to_owned(),
                    self.skills.rebuild(&self.claude.programs()),
                )
            }
            Popover::Files => {
                let targets = self.files.targets();
                let title = match targets.as_slice() {
                    [] => format!("{}/", self.project_name()),
                    [path] => self.display_path(path),
                    paths => format!("{} selected", paths.len()),
                };
                (
                    title,
                    self.menu(kind).into_iter().map(|(row, _)| row).collect(),
                )
            }
            Popover::Tab => {
                let title = match self.focus {
                    Focus::Editor => self.editor.docs.get(self.editor.active).map(Doc::title),
                    _ => (self.claude.programs().into_iter())
                        .find(|tab| tab.active)
                        .map(|tab| tab.title),
                };
                let title = title.unwrap_or_else(|| format!("{} tab", self.focus.title().trim()));
                (
                    title,
                    self.menu(kind).into_iter().map(|(row, _)| row).collect(),
                )
            }
            Popover::ProjectTab => {
                let tabs = &self.window_tabs;
                let at = tabs.iter().position(|tab| Some(tab.pane) == self.menu_pane);
                let title = at.map_or("Project tab".to_owned(), |at| {
                    format!("{}: {}", at + 1, tabs[at].title)
                });
                (
                    title,
                    self.menu(kind).into_iter().map(|(row, _)| row).collect(),
                )
            }
            Popover::Actions => {
                let hidden = &self.left_actions()[self.actions_shown()..];
                let items = (hidden.iter())
                    .map(|(title, _)| {
                        let (key, label) = title.split_once(' ').unwrap_or((title, ""));
                        commands::row(label, key)
                    })
                    .collect();
                (format!("More in {}", LEFT_TABS[self.left]), items)
            }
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

    /// A right-click menu's rows, each with the command it runs. Empty for other popovers.
    fn menu(&self, kind: Popover) -> Vec<(String, &'static Command)> {
        let table: &[(&str, &str)] = match kind {
            Popover::Tab => &TAB_MENU,
            Popover::ProjectTab => &PROJECT_TAB_MENU,
            Popover::Files => {
                let targets = self.files.targets();
                return (FILE_MENU.iter().enumerate())
                    .filter(|&(index, name)| {
                        let anywhere = ["Files: paste", "Files: collapse all folders"];
                        !targets.is_empty() || index < 4 || anywhere.contains(name)
                    })
                    .filter_map(|(_, name)| commands::named(name))
                    .map(|command| (file_menu_row(command), command))
                    .collect();
            }
            _ => return Vec::new(),
        };
        (table.iter())
            .filter_map(|&(label, name)| Some((label, commands::named(name)?)))
            .map(|(label, command)| (commands::row(label, command.keys), command))
            .collect()
    }

    /// A Project popover row that isn't a command: a recent project to switch to, or what to do.
    fn project_row(&mut self, item: &str) {
        let shown = welcome::tilde(&self.projects_dir(), &home());
        match item {
            SHELL => self.open_shell(),
            NEW_PROJECT => {
                let title = "New project: its folder, made and opened with git".to_owned();
                self.prompt_by_button(title, &format!("{shown}/"), Then::NewProject);
            }
            CLONE => {
                let title = format!("Clone a repository into {shown}/: its URL");
                self.prompt_by_button(title, "", Then::Clone);
            }
            RUN_TASK => {
                let tasks = tasks::find(&self.root);
                if tasks.is_empty() {
                    self.message =
                        Some("No tasks: no package.json, Cargo.toml, Makefile or justfile".into());
                    return;
                }
                self.keep_anchor();
                let title = "Run a task in a new terminal tab";
                self.modal = Some(Modal::pick(title, tasks, Then::RunTask));
            }
            REVEAL_ROOT => {
                self.modal = None;
                if let Err(err) = term::open_url(&self.root.to_string_lossy()) {
                    self.message = Some(format!("Can't open the file manager: {err}"));
                }
            }
            COPY_ROOT => {
                self.modal = None;
                let path = self.root.display().to_string();
                self.message = Some(format!("Copied {path}"));
                self.copy(path);
            }
            _ => {
                if let Some(dir) = project_in(item) {
                    self.open_project(dir);
                }
            }
        }
    }

    /// Where new projects and clones go: next to this one.
    fn projects_dir(&self) -> PathBuf {
        self.root.parent().unwrap_or(&self.root).to_path_buf()
    }

    /// Keeps the open popover's button, for what replaces it to open by the same one.
    fn keep_anchor(&mut self) {
        if let Some(Modal::Pick { anchor, .. }) = &self.modal {
            self.anchor = self.anchor.or(*anchor);
        }
    }

    /// A prompt by the same button, with `text` typed in and the cursor after it.
    fn prompt_by_button(&mut self, title: String, text: &str, then: Then) {
        self.keep_anchor();
        let mut input = editor::Buffer::from_text("");
        input.insert(text);
        self.modal = Some(Modal::Input { title, input, then });
    }

    /// The Project popover's shell, in the project, by the same button.
    fn open_shell(&mut self) {
        self.keep_anchor();
        self.modal = match self.claude.shell_in(&self.root) {
            Ok(term) => Some(Modal::Shell {
                term: Box::new(term),
                cwd: self.root.clone(),
            }),
            Err(err) => {
                self.message = Some(format!("Can't start a shell: {err}"));
                None
            }
        };
    }

    /// Reopens Kalipso in `dir`, asking first if that would lose anything.
    fn open_project(&mut self, dir: PathBuf) {
        self.modal = None;
        if dir == self.root {
            self.message = Some("That's the project open now".into());
        } else {
            self.leave(Then::Switch(Some(dir)));
        }
    }

    /// Clones `url` next to the project in the background, to open it when done.
    fn clone_repo(&mut self, url: &str) -> Result<(), String> {
        let name = (url.trim_end_matches('/').trim_end_matches(".git"))
            .rsplit(['/', ':'])
            .next()
            .unwrap_or_default()
            .to_owned();
        if name.is_empty() || name.starts_with('.') {
            return Err(format!("{url:?} isn't a repository's URL"));
        }
        let (dir, home) = (self.projects_dir(), home());
        let dest = dir.join(&name);
        if dest.exists() {
            return Err(format!("{} is already there", welcome::tilde(&dest, &home)));
        }
        let shown = welcome::tilde(&dest, &home);
        self.modal = Some(Modal::Wait(format!("Cloning {url} into {shown}...")));
        let (tx, url) = (self.tx.clone(), url.to_owned());
        thread::spawn(move || {
            let result = changes::clone(&dir, &url, &name).map(|_| dest);
            let _ = tx.send(Event::Cloned(result));
        });
        Ok(())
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

    fn skill_dirs(&self) -> skills::Dirs {
        skills::Dirs {
            home: std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default(),
            claude: ide::claude_dir(),
            root: self.root.clone(),
        }
    }

    /// Finds the skills of every agent the user has, and starts looking for those the active
    /// Claude tab has called.
    fn find_skills(&mut self) {
        let dirs = self.skill_dirs();
        let tabs = self.claude.programs();
        let open: Vec<&str> = tabs.iter().map(|tab| tab.kind.name()).collect();
        self.skills.agents = (skills::agents(&dirs, &open).into_iter())
            .map(|spec| (spec, skills::list(spec, &dirs)))
            .collect();
        self.scan_used();
    }

    /// Reads, in the background, which skills the active Claude tab's conversation called.
    fn scan_used(&mut self) {
        self.skills.used.clear();
        let active = self.claude.programs().into_iter().find(|tab| tab.active);
        let Some(session) = active.and_then(|tab| tab.session) else {
            return;
        };
        let transcript = claude::conversation(&ide::claude_dir(), &self.root, &session);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::SkillsUsed(session, skills::used(&transcript)));
        });
    }

    /// Rebuilds the open Skills popover's rows, keeping what was typed and the selection.
    fn refresh_skills(&mut self) {
        let rows = self.skills.rebuild(&self.claude.programs());
        if let Some(Modal::Pick {
            then: Then::Popover(Popover::Skills),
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

    /// The Skills popover's row `index`: a tab becomes the one skills go to, and a skill is typed
    /// into a tab of its agent.
    fn choose_skill(&mut self, index: usize) {
        match self.skills.rows.get(index) {
            Some(&skills::Row::Tab { number, .. }) => {
                self.claude.show(number);
                self.scan_used();
                self.refresh_skills();
            }
            Some(&skills::Row::Skill { agent, skill }) => {
                let (spec, skills) = &self.skills.agents[agent];
                let (spec, name) = (*spec, skills[skill].name.clone());
                self.type_skill(spec, &name);
            }
            _ => {}
        }
    }

    /// Types the call of skill `name` into a tab of `spec`'s agent, without Enter: the active
    /// tab if it runs that agent, else its newest tab, else a new one.
    fn type_skill(&mut self, spec: &'static skills::Spec, name: &str) {
        if spec.call.is_empty() {
            self.message = Some(format!("{} runs skills from its own menu", spec.label));
            return;
        }
        self.modal = None;
        self.set_focus(Focus::Claude);
        let tabs = self.claude.programs();
        let runs = |tab: &&term::Running| tab.kind.name() == spec.program;
        if !tabs.iter().any(|tab| tab.active && runs(&tab)) {
            match tabs.iter().rev().find(runs) {
                Some(tab) => self.claude.show(tab.number),
                None => {
                    let kind = Kind::all().find(|kind| kind.name() == spec.program);
                    let kind = kind.expect("every skills agent has a tab");
                    if let Err(err) = self.claude.new_tab(kind, None) {
                        self.message = Some(format!("Can't start {}: {err}", spec.label));
                        return;
                    }
                }
            }
        }
        self.claude.paste(&spec.call.replace("{}", name));
    }

    /// Tab, or a click on the ✓, on a Skills popover row: turns that skill on or off for every
    /// new session of its agent, in the agent's own config.
    fn toggle_skill(&mut self) {
        let Some(Modal::Pick {
            then: Then::Popover(Popover::Skills),
            shown,
            selected,
            ..
        }) = &self.modal
        else {
            return;
        };
        let row = shown
            .get(*selected)
            .and_then(|&index| self.skills.rows.get(index));
        let Some(&skills::Row::Skill { agent, skill }) = row else {
            return;
        };
        let dirs = self.skill_dirs();
        let (spec, skills) = &mut self.skills.agents[agent];
        let skill = &mut skills[skill];
        if skill.locked {
            let plugin = skill.name.split(':').next().unwrap_or_default();
            self.message = Some(format!(
                "{} goes on and off with the {plugin} plugin, in Claude Code's /plugin",
                skill.name
            ));
            return;
        }
        match skills::set(spec, &dirs, &skill.name, !skill.on) {
            Ok(()) => {
                skill.on = !skill.on;
                let state = if skill.on { "on" } else { "off" };
                let label = spec.label;
                self.message = Some(format!(
                    "{} is {state} for {label} from its next session",
                    skill.name
                ));
                self.refresh_skills();
            }
            Err(err) => self.message = Some(err),
        }
    }

    /// The Stats popover's rows: the Repo tab's, as the others draw charts instead.
    fn stats_items(&self) -> Vec<String> {
        match self.stats_tab {
            stats::REPO => self.stats_rows(),
            _ => Vec::new(),
        }
    }

    /// Puts the Stats popover's rows for its tab in it, if it's open.
    fn refresh_stats(&mut self) {
        let rows = self.stats_items();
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

    /// The Stats popover's tab `tab`: Repo, Machine or Kalipso.
    fn change_stats_tab(&mut self, tab: usize) {
        if tab < stats::TABS.len() {
            self.stats_tab = tab;
            self.refresh_stats();
        }
    }

    /// The Stats popover's Repo rows: what's known now, then the last count.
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
        if let Some(dir) = project_in(item) {
            Some(dir == self.root)
        } else if let Some(name) = item.strip_prefix(THEME) {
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
        } else if item == AI_COMPLETE {
            Some(self.ai_complete)
        } else if let Some(percent) = opacity_in(item) {
            Some(percent == self.opacity)
        } else if item.starts_with(ZOOM) {
            Some(self.zoom)
        } else if item.starts_with(SPLIT_TERMINAL) {
            Some(self.claude.half().is_some())
        } else if item.starts_with(SHOW_FILES) {
            Some(!self.hide_files)
        } else if item == SHOW_TERMINAL {
            Some(!self.hide_claude)
        } else if let Some(&(_, files, claude)) = LAYOUTS.iter().find(|layout| layout.0 == item) {
            let near = |a: f32, b: f32| (a - b).abs() < 0.005;
            let (shown_files, shown_claude) = self.shown_widths();
            Some(!self.zoom && near(shown_files, files) && near(shown_claude, claude))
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
        } else if item == AI_COMPLETE {
            self.ai_complete = !self.ai_complete;
            self.editor.ghost = None;
            ("ai_complete", json!(self.ai_complete))
        } else if let Some(quote) = self.quote_in(item) {
            let url = quote.url();
            self.modal = None;
            return self.open_url(url);
        } else if let Some(percent) = opacity_in(item) {
            self.set_opacity(percent);
            ("opacity", json!(percent))
        } else if item.starts_with(SHOW_FILES) {
            return self.show_panes(self.hide_files, !self.hide_claude);
        } else if item == SHOW_TERMINAL {
            return self.show_panes(!self.hide_files, self.hide_claude);
        } else if let Some(&(_, files, claude)) = LAYOUTS.iter().find(|layout| layout.0 == item) {
            self.zoom = false;
            self.show_panes(files > 0.0, true);
            if files > 0.0 {
                self.files_width = files;
            }
            self.claude_width = claude;
            self.resized = true; // Saved on the next tick.
            return;
        } else if let Some(tag) = item.strip_prefix(UPDATE_TO) {
            self.update = None;
            return self.confirm_update(tag.to_owned());
        } else {
            return self.project_row(item);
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
        let items = (commands::COMMANDS.iter())
            .filter(|command| self.offers(command))
            .map(Command::item)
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
                    self.press(KeyEvent::new(code, modifiers));
                }
            }
            Action::Popover(kind) => self.open_popover(kind),
            Action::Window(what) => self.ask_window(what),
        }
    }

    /// Reopens the files and tabs that were open here last time.
    pub fn restore_session(&mut self) {
        self.read_window(); // Before the first frame, which draws its tabs.
        if self.fresh {
            return;
        }
        let path = session::file(&self.servers.config_path, &self.root);
        let Some(saved) =
            (fs::read(&path).ok()).and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            return;
        };
        self.message = session::restore(&saved, &self.root, &mut self.editor, &mut self.claude);
        self.session = saved;
        self.needs_draw = true;
    }

    /// Saves what's open, when it has changed, so closing the window loses none of it.
    fn save_session(&mut self) {
        let now = session::save(&self.root, &self.editor, &self.claude);
        if now == self.session || self.fresh {
            return;
        }
        let path = session::file(&self.servers.config_path, &self.root);
        let saved = (path.parent().map_or(Ok(()), fs::create_dir_all))
            .and_then(|()| editor::write_atomic(&path, now.to_string().as_bytes()));
        if let Err(err) = saved {
            self.message = Some(format!("Can't save the open files and tabs: {err}"));
        }
        self.session = now; // Tried once until it changes again.
    }

    /// Offers an update once the user pauses, with nothing unsaved for a restart to lose. Once the
    /// user answers it in one of the Kalipso window's tabs, the others stop asking too.
    fn offer_update(&mut self) {
        if let Some(Modal::Confirm {
            then: Then::Update(tag),
            ..
        }) = &self.modal
            && let Some(answer) = self.last_update_answer()
            && answer.0 == *tag
            && Some(&answer) != self.update_seen.as_ref()
        {
            self.modal = None;
            self.needs_draw = true;
        }
        if self.idle < OFFER_UPDATE_WHEN_IDLE || self.modal.is_some() || self.editor.has_unsaved() {
            return;
        }
        let Some(tag) = self.update.take() else {
            return;
        };
        let answered = self.last_update_answer();
        if !answered.is_some_and(|answer| update::still_answered(&answer, &tag)) {
            self.confirm_update(tag);
            self.needs_draw = true;
        }
    }

    /// The release the user last said yes or no to in a tab of the Kalipso window, and when.
    fn last_update_answer(&self) -> Option<(String, SystemTime)> {
        (self.in_window)
            .then(|| update::last_answer(&self.servers.config_path))
            .flatten()
    }

    /// In the Kalipso window, all its tabs close and it reopens them, each with its session.
    fn confirm_update(&mut self, tag: String) {
        let others = self.other_tabs().len();
        let unsaved = self.unsaved_tabs();
        let stop = if others > 0 {
            let lost = match unsaved.is_empty() {
                true => String::new(),
                false => format!(" Unsaved files in {} will be lost.", unsaved.join(", ")),
            };
            format!(" All {} tabs will close and reopen.{lost}", others + 1)
        } else if self.claude.tabs.is_empty() {
            String::new()
        } else {
            " Terminal will be closed.".to_owned()
        };
        self.modal = Some(Modal::Confirm {
            title: format!("Kalipso {tag} is out.{stop} Update and reopen?"),
            then: Then::Update(tag),
        });
        self.update_seen = self.last_update_answer();
    }

    fn on_installed(&mut self, result: Result<(), String>) {
        // Esc closes the popup to keep working, so then there's no reopening.
        let waiting = matches!(self.modal, Some(Modal::Wait(_)));
        if waiting {
            self.modal = None;
        }
        match result {
            // The new window waits for this one, whose tabs it reopens, to close.
            Ok(()) if waiting && self.in_window => match update::relaunch() {
                Ok(()) => self.ask_window("quit"),
                Err(err) => {
                    self.message = Some(format!("Kalipso is updated, but can't reopen: {err}"))
                }
            },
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
                            "uri": lsp::path_to_uri(doc.path.as_ref()?),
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
                let folder =
                    json!({"name": name, "uri": lsp::path_to_uri(&self.root), "path": self.root});
                json_text(json!({"success": true, "folders": [folder], "rootPath": self.root}))
            }
            "getDiagnostics" => {
                let wanted = input["uri"].as_str();
                let files: Vec<Value> = (self.editor.diagnostics.iter())
                    .filter(|(path, _)| {
                        wanted.is_none_or(|wanted| wanted == lsp::path_to_uri(path))
                    })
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
                        json!({"uri": lsp::path_to_uri(path), "diagnostics": problems})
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
            "fileUrl": lsp::path_to_uri(path),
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
        self.type_in_claude(&mention);
    }

    /// Types @-mentions of `paths` into Claude's prompt. Folders end in /.
    fn mention_files(&mut self, paths: &[PathBuf]) {
        let mentions: Vec<String> = (paths.iter())
            .map(|path| {
                let mut shown = self.display_path(path);
                if path.is_dir() {
                    shown.push('/');
                }
                mention(&shown, None)
            })
            .collect();
        if !mentions.is_empty() {
            self.type_in_claude(&mentions.join(" "));
        }
    }

    /// Goes to the Claude pane, starting Claude Code if no tab is open, and types `text`.
    fn type_in_claude(&mut self, text: &str) {
        self.set_focus(Focus::Claude);
        if self.claude.tabs.is_empty()
            && let Err(err) = self.claude.new_tab(Kind::Claude, None)
        {
            self.message = Some(format!("Can't start Claude Code: {err}"));
        }
        self.claude.paste(&format!("{text} "));
    }

    /// Ctrl+K: the popover by the cursor, about the selection. Without one, a problem on the
    /// cursor's line is offered to fix, or else it's about the cursor.
    fn open_ask(&mut self) {
        let index = self.editor.active;
        let editable = !self.editor.read_only();
        let Some(doc) = self.editor.docs.get(index) else {
            return;
        };
        let cursor = doc.buf.cursor;
        let problem = (doc.path.as_ref())
            .and_then(|path| self.editor.diagnostics.get(path))
            .and_then(|list| list.iter().find(|problem| problem.line == cursor.line))
            .filter(|_| editable && doc.buf.selection().is_none());
        let line_end = editor::Pos {
            line: cursor.line,
            col: doc.buf.lines()[cursor.line].len(),
        };
        let (start, end) = match problem {
            Some(_) => (
                editor::Pos {
                    line: cursor.line,
                    col: 0,
                },
                line_end,
            ),
            None => doc.buf.selection().unwrap_or((cursor, cursor)),
        };
        let name = (doc.path.as_deref())
            .and_then(Path::file_name)
            .map_or_else(|| doc.title(), |name| name.to_string_lossy().into_owned());
        // A selection ending at the start of a line doesn't take that line.
        let last = match end.col == 0 && end.line > start.line {
            true => end.line,
            false => end.line + 1,
        };
        let place = match last == start.line + 1 {
            true => format!("{name}:{last}"),
            false => format!("{name}:{}-{last}", start.line + 1),
        };
        let mut ask = Ask::new(index, doc.buf.revision(), (start, end), place);
        ask.editable = editable;
        if let Some(problem) = problem {
            let message = problem.message.lines().next().unwrap_or_default();
            ask = ask.with_request(&format!("Fix: {message}"));
        }
        self.ask = Some(ask);
    }

    fn on_ask_key(&mut self, key: KeyEvent) {
        let Some(ask) = &mut self.ask else {
            return;
        };
        match ask.on_key(key, &self.clipboard) {
            AskCmd::None => {}
            AskCmd::Send => self.send_ask(),
            AskCmd::Close => self.close_ask(),
            AskCmd::Handoff => self.hand_off(),
        }
    }

    /// Sends what's typed in the popover: a question, or an edit to make.
    fn send_ask(&mut self) {
        let Some(ask) = &self.ask else {
            return;
        };
        let question = ask.input.text().trim().to_owned();
        if ask.busy.is_some() || question.is_empty() {
            return;
        }
        let current =
            (self.editor.docs.get(ask.doc)).filter(|doc| doc.buf.revision() == ask.revision);
        let Some(doc) = current else {
            self.close_ask();
            self.message = Some("The file changed. Press Ctrl+K to ask again.".to_owned());
            return;
        };
        let path = match &doc.path {
            Some(path) => self.display_path(path),
            None => doc.title(),
        };
        let place = assist::Place {
            path: &path,
            language: doc.language(),
            lines: doc.buf.lines(),
            start: ask.start,
            end: ask.end,
        };
        let (mode, prompt) = match ask.mode {
            Mode::Ask => (Mode::Ask, assist::ask_prompt(&place, &ask.turns, &question)),
            Mode::Edit => (
                Mode::Edit,
                assist::edit_prompt(&place, &ask.turns, &question),
            ),
        };
        let id = assist::next_id();
        let (root, tx) = (self.root.clone(), self.tx.clone());
        let Some(ask) = &mut self.ask else {
            return;
        };
        ask.take_question();
        ask.busy = Some((id, Instant::now()));
        ask.turns.push(Turn {
            question,
            answer: String::new(),
            failed: false,
        });
        match mode {
            Mode::Ask => assist::stream(id, root, prompt, tx),
            Mode::Edit => assist::edit(id, root, prompt, tx),
        }
    }

    /// Puts the popover away, stopping Claude if it's still writing.
    fn close_ask(&mut self) {
        self.ask = None;
        assist::cancel();
    }

    /// Alt+K in the popover: the thread goes on in a Claude Code tab, which can use tools.
    fn hand_off(&mut self) {
        let Some(ask) = self.ask.take() else {
            return;
        };
        assist::cancel();
        let typed = ask.input.text().trim().to_owned();
        let transcript = ask.transcript();
        if transcript.is_empty() && typed.is_empty() {
            return self.mention_in_claude();
        }
        let path = (self.editor.docs.get(ask.doc))
            .and_then(|doc| doc.path.as_deref())
            .map(|path| self.display_path(path));
        let mut prompt = String::new();
        if let Some(path) = path {
            let selection = (ask.start != ask.end).then_some((ask.start, ask.end));
            prompt += &format!("{} ", mention(&path, selection));
        }
        if !transcript.is_empty() {
            prompt += &format!("\nI asked about this in the editor:\n\n{transcript}");
        }
        prompt += &typed;
        self.ask_claude(prompt.trim());
    }

    /// What Claude wrote for the popover or a suggestion. Replies to requests that have since
    /// gone are dropped.
    fn on_assist(&mut self, id: u64, reply: assist::Reply) {
        use assist::Reply;
        self.needs_draw = true;
        if let Reply::Complete(result) = reply {
            return self.on_suggestion(id, result);
        }
        let Some(ask) =
            (self.ask.as_mut()).filter(|ask| ask.busy.is_some_and(|(busy, _)| busy == id))
        else {
            return;
        };
        let Some(turn) = ask.turns.last_mut() else {
            return;
        };
        match reply {
            Reply::Chunk(text) => turn.answer.push_str(&text),
            Reply::Done(Ok(text)) => {
                ask.busy = None;
                if !text.trim().is_empty() {
                    turn.answer = text;
                }
            }
            Reply::Done(Err(err)) | Reply::Edit(Err(err)) => {
                ask.busy = None;
                turn.answer = err;
                turn.failed = true;
            }
            Reply::Edit(Ok(code)) => {
                ask.busy = None;
                let (index, start, end) = (ask.doc, ask.start, ask.end);
                let unchanged = (self.editor.docs.get(index))
                    .is_some_and(|doc| doc.buf.revision() == ask.revision);
                if !unchanged {
                    turn.answer = format!(
                        "The file changed meanwhile, so this wasn't applied:\n```\n{code}\n```"
                    );
                    return;
                }
                self.editor
                    .apply_edit(index, start, end, &assist::fit(start, end, code));
                self.ask = None;
                self.set_focus(Focus::Editor);
                self.message = Some("Claude's edit is selected. Ctrl+Z undoes it.".to_owned());
            }
            Reply::Complete(_) => {}
        }
    }

    /// Shows Claude's suggestion, if it's for the last place one was asked for.
    fn on_suggestion(&mut self, id: u64, result: Result<String, String>) {
        let latest = (self.asked_ghost.as_ref()).is_some_and(|(asked, _)| *asked == id);
        if !latest || !assist::is_latest_completion(id) || !self.ai_complete {
            return;
        }
        let Some((_, ghost)) = self.asked_ghost.take() else {
            return;
        };
        match result {
            Ok(text) if !text.trim().is_empty() => {
                let text = text.trim_end().to_owned();
                self.editor.ghost = Some(editor::Ghost { text, ..ghost });
            }
            Ok(_) => {}
            Err(err) => self.message = Some(format!("No suggestion: {err}")),
        }
    }

    /// After typing, asks Claude for a suggestion at the cursor, when they're on and it's at
    /// the end of a line.
    fn suggest(&mut self) {
        let index = self.editor.active;
        let Some(doc) = self.editor.docs.get(index).filter(|_| self.ai_complete) else {
            return;
        };
        let cursor = doc.buf.cursor;
        if doc.buf.selection().is_some() || cursor.col != doc.buf.lines()[cursor.line].len() {
            return;
        }
        let path = match &doc.path {
            Some(path) => self.display_path(path),
            None => doc.title(),
        };
        let prompt = assist::complete_prompt(&path, doc.language(), doc.buf.lines(), cursor);
        let ghost = editor::Ghost {
            doc: index,
            revision: doc.buf.revision(),
            at: cursor,
            text: String::new(),
        };
        let id = assist::complete_later(self.root.clone(), prompt, self.tx.clone());
        self.asked_ghost = Some((id, ghost));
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
            let _ = tx.send(Event::Branch(
                git::query(&root, &["symbolic-ref", "--short", "-q", "HEAD"])
                    .filter(|name| !name.is_empty()),
                git::upstream(&root),
            ));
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
        self.actions = TabHits::default(); // Another tab's, until the next draw.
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
            // The tree follows the disk by itself; R is the backup, and brings the git marks too.
            if key.code == KeyCode::Char('R') {
                self.check_git();
            }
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

    /// The Explorer's tab's buttons, each with the key it presses.
    fn left_actions(&self) -> &'static [(&'static str, KeyCode)] {
        use KeyCode::Char;
        if self.left == 0 {
            &[
                ("n File", Char('n')),
                ("N Folder", Char('N')),
                ("F2 Rename", KeyCode::F(2)),
                ("Del Delete", KeyCode::Delete),
                ("R Refresh", Char('R')),
            ]
        } else if self.left == HISTORY {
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

    /// How many of the Explorer's tab's actions its row shows, before the … for the rest.
    fn actions_shown(&self) -> usize {
        let all = self.left_actions().len();
        (self.actions.0.iter())
            .filter(|&&(index, _)| index < all)
            .count()
    }

    fn on_left_mouse(&mut self, mouse: MouseEvent) {
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(tab) = self.left_tabs.at(mouse.column, mouse.row)
        {
            return self.set_left(tab);
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(index) = self.actions.at(mouse.column, mouse.row)
        {
            self.anchor = self.actions.rect(index);
            let Some(&(_, code)) = self.left_actions().get(index) else {
                return self.open_popover(Popover::Actions);
            };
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
            _ => match self.files.on_mouse(mouse) {
                // A click opens the file but keeps the focus here, as VS Code does, so Ctrl+C
                // and Ctrl+V still copy and paste files.
                FilesCmd::Open(path) => {
                    self.open_file(&path);
                    self.set_focus(Focus::Files);
                }
                cmd => self.run_files_cmd(cmd),
            },
        }
    }

    fn draw_left(&mut self, frame: &mut Frame, area: Rect, focused: bool) {
        let (tabs, hits) = tab_line(&LEFT_TABS.map(str::to_owned), &[], self.left, area);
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
        if self.left == 0 || self.repo {
            let mut rows = Vec::new();
            if self.left == CHANGES {
                rows.push(self.changes_summary(body.width as usize));
            }
            let titles: Vec<&str> = self
                .left_actions()
                .iter()
                .map(|(title, _)| *title)
                .collect();
            let below = Rect {
                y: body.y + rows.len() as u16,
                ..body
            };
            let (buttons, hits) = action_row(&titles, below);
            self.actions = hits;
            rows.push(buttons);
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
            // By the Search button, as was the question, which has closed meanwhile.
            self.anchor = self.button_for(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::ALT));
        }
    }

    pub fn handle(&mut self, event: Event) {
        let input = matches!(event, Event::Input(_));
        if !self.dropped.is_empty() {
            match &event {
                Event::Input(TermEvent::Mouse(mouse)) => {
                    let dropped = std::mem::take(&mut self.dropped);
                    return self.place_drop(dropped, Some((mouse.column, mouse.row)));
                }
                Event::Input(TermEvent::Key(key)) if key.kind != KeyEventKind::Release => {
                    let dropped = std::mem::take(&mut self.dropped);
                    self.needs_draw = true;
                    return match key.code {
                        KeyCode::Esc => self.message = Some("Drop cancelled".to_owned()),
                        _ => self.place_drop(dropped, None),
                    };
                }
                _ => {}
            }
        }
        match event {
            Event::Input(TermEvent::FocusGained) => self.window_focused = true,
            Event::Input(TermEvent::FocusLost) => self.window_focused = false,
            Event::Input(TermEvent::Key(key)) if key.kind != KeyEventKind::Release => {
                self.press(key)
            }
            Event::Input(TermEvent::Mouse(mouse)) => self.on_mouse(mouse),
            Event::Input(TermEvent::Paste(text)) => self.on_paste(&text),
            Event::Input(TermEvent::Resize(..)) => self.needs_draw = true,
            Event::Input(_) => {}
            Event::Tick => {
                self.read_window();
                self.save_session();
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
                self.expire_message();
                self.needs_draw |= self.claude.tick(Instant::now());
                // The popover counts the seconds Claude takes.
                self.needs_draw |= self.ask.as_ref().is_some_and(|ask| ask.busy.is_some());
            }
            // Those of a timeframe left before they came are dropped.
            Event::Quotes(timeframe, quotes) if timeframe == self.timeframe => {
                self.quotes_failed = quotes.is_none();
                if let Some(quotes) = quotes {
                    self.quotes = quotes;
                    self.quotes_at = Some(Instant::now());
                }
                self.refresh_markets();
            }
            Event::Quotes(..) => {}
            Event::Frame => {
                self.needs_draw = true;
                self.editor.pause_hidden();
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
                match &mut self.modal {
                    Some(Modal::Shell { term, cwd }) if term.id() == id => {
                        term.feed(&bytes);
                        // A `cd` ends with the prompt coming back.
                        if let Some(dir) = term.cwd() {
                            *cwd = dir;
                        }
                    }
                    _ => self.claude.on_output(id, &bytes),
                }
                self.needs_draw = true;
            }
            Event::PtyExit { id } => {
                match &self.modal {
                    // `exit` in the Project popover's shell closes it.
                    Some(Modal::Shell { term, .. }) if term.id() == id => self.modal = None,
                    _ => self.claude.on_exit(id),
                }
                self.needs_draw = true;
            }
            Event::Cloned(result) => {
                self.needs_draw = true;
                let free = self.stop_waiting();
                match result {
                    Ok(dir) if free => self.open_project(dir),
                    Ok(dir) => {
                        let shown = welcome::tilde(&dir, &home());
                        self.message = Some(format!("Cloned into {shown}"));
                    }
                    Err(err) => self.message = Some(err),
                }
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
                self.refresh_stats();
            }
            Event::Usage(usage) => {
                self.usage = usage;
                self.needs_draw |=
                    self.stats_tab != stats::REPO && self.popover() == Some(Popover::Stats);
            }
            Event::SkillsUsed(session, used) => {
                let active = self.claude.programs().into_iter().find(|tab| tab.active);
                if active.and_then(|tab| tab.session).as_deref() == Some(session.as_str()) {
                    self.skills.used = used;
                    self.refresh_skills();
                }
            }
            Event::Copied { last, error } => {
                if let Some(last) = last {
                    self.files.reveal(&last);
                }
                self.message = error;
                self.needs_draw = true;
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
            Event::Assist(id, reply) => self.on_assist(id, reply),
        }
        if input {
            self.idle = 0;
            self.tell_selection();
        }
        if self.modal.is_none() {
            self.anchor = None;
        }
        let (tabs, at) = self.stop();
        let edge = edge(tabs, self.focus, at);
        if self.in_window && self.edge_sent != Some(edge) {
            self.edge_sent = Some(edge);
            self.to_terminal += &theme::user_var("KALIPSO_EDGE", edge);
        }
        let half = match self.focus {
            Focus::Claude => self.claude.half().unwrap_or_default(),
            _ => "",
        };
        if self.in_window && self.half_sent != Some(half) {
            self.half_sent = Some(half);
            self.to_terminal += &theme::user_var("KALIPSO_SPLIT", half);
        }
        let drawn = self.draws_window_tabs();
        if self.in_window && self.tabs_sent != Some(drawn) {
            self.tabs_sent = Some(drawn);
            self.to_terminal += &theme::user_var("KALIPSO_TABS", if drawn { "1" } else { "" });
        }
        let unsaved = self.editor.has_unsaved();
        if self.in_window && self.unsaved_sent != Some(unsaved) {
            self.unsaved_sent = Some(unsaved);
            self.to_terminal += &theme::user_var("KALIPSO_UNSAVED", if unsaved { "1" } else { "" });
        }
        let agents = self.claude.statuses();
        if self.in_window && self.agents_sent != agents {
            self.agents_sent = agents;
            let [blocked, working, done, failed] = agents;
            let value = format!("{blocked} {working} {done} {failed}");
            self.to_terminal += &theme::user_var("KALIPSO_AGENTS", &value);
        }
    }

    /// Handles a key. A popup it opens goes by the button that runs the same key.
    fn press(&mut self, key: KeyEvent) {
        let had_popup = self.modal.is_some();
        self.on_key(key);
        if !had_popup && self.modal.is_some() && self.anchor.is_none() {
            self.anchor = self.button_for(key);
        }
    }

    /// Where the button that runs `key` is: one of the footer's, or of the Explorer's when it
    /// has the focus.
    fn button_for(&self, key: KeyEvent) -> Option<Rect> {
        let pressed = (key.code, key.modifiers);
        let footer = (self.footer.iter()).find(|(command, _)| {
            matches!(command.action, Action::Keys(keys) if keys.first() == Some(&pressed))
        });
        if let Some(&(_, rect)) = footer {
            return Some(rect);
        }
        if self.focus != Focus::Files {
            return None;
        }
        let index = (self.left_actions().iter()).position(|&(_, code)| code == key.code)?;
        self.actions.rect(index)
    }

    fn set_focus(&mut self, pane: Focus) {
        self.focus = pane;
        // Going to a hidden pane brings it back.
        self.hide_files &= pane != Focus::Files;
        self.hide_claude &= pane != Focus::Claude;
    }

    /// The Files and Claude panes' shares of the width, 0 when hidden.
    fn shown_widths(&self) -> (f32, f32) {
        let shown = |hidden, width| if hidden { 0.0 } else { width };
        (
            shown(self.hide_files, self.files_width),
            shown(self.hide_claude, self.claude_width),
        )
    }

    /// Shows or hides the Explorer and Terminal panes, moving the focus off one that hides.
    fn show_panes(&mut self, files: bool, claude: bool) {
        (self.hide_files, self.hide_claude) = (!files, !claude);
        if (self.focus == Focus::Files && !files) || (self.focus == Focus::Claude && !claude) {
            self.focus = Focus::Editor;
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        self.needs_draw = true;
        self.message = None;
        // Any key puts the highlight away. Ctrl+C copies it, as in VS Code's terminal, rather
        // than interrupt the program.
        if let Some(selection) = self.selection.take()
            && (key.code, key.modifiers) == (KeyCode::Char('c'), KeyModifiers::CONTROL)
            && !selection.text.trim().is_empty()
        {
            self.message = Some(format!(
                "Copied {} characters.",
                selection.text.chars().count()
            ));
            return self.copy(selection.text);
        }
        if self.modal.is_some() {
            self.on_modal_key(key);
        } else if self.ask.is_some() {
            self.on_ask_key(key);
        } else if !self.on_global_key(key) {
            match self.focus {
                Focus::Files => self.on_left_key(key),
                Focus::Editor => {
                    let before = self.editor.doc().map(|doc| doc.buf.revision());
                    let cmd = self.editor.on_key(key, &self.clipboard);
                    self.run_editor_cmd(cmd);
                    if self.editor.doc().map(|doc| doc.buf.revision()) != before {
                        self.suggest();
                    }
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
            self.show_panes(self.hide_files, !self.hide_claude);
            return true;
        }
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('q') {
            self.quit();
            return true;
        }
        // The Kalipso window's Ctrl+Shift+W closes this project's tab, by quitting.
        if self.in_window
            && key.modifiers == KeyModifiers::CONTROL | KeyModifiers::SHIFT
            && matches!(key.code, KeyCode::Char('w' | 'W'))
        {
            self.leave(Then::Quit);
            return true;
        }
        if key.modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT {
            let step = match key.code {
                KeyCode::Left => -2,
                KeyCode::Right => 2,
                KeyCode::Char('t' | 'T') => return self.reopen_tab(),
                KeyCode::Char('d' | 'D') => return self.duplicate_tab(),
                KeyCode::Char('r' | 'R') => return self.rename_tab(),
                _ => return false,
            };
            // Alt+Shift+←/→ moves the focused pane's border, or the editor's on that side.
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
        match key.code {
            KeyCode::Left => self.walk_tabs(-1),
            KeyCode::Right => self.walk_tabs(1),
            // The panes sit in one row: only a split Terminal pane has a half above or below.
            KeyCode::Up | KeyCode::Down if self.focus == Focus::Claude => {
                self.claude.climb(key.code == KeyCode::Up)
            }
            KeyCode::Up | KeyCode::Down => {}
            KeyCode::Char(digit @ '1'..='9') => self.show_tab(digit as usize - '1' as usize),
            KeyCode::Char('z') => self.zoom = !self.zoom,
            // Not in the Claude pane, where Alt+F moves a word forward.
            KeyCode::Char('f') if self.focus != Focus::Claude => self.search_prompt(),
            KeyCode::Char('t') => self.new_tab(),
            KeyCode::Char('w') => self.close_tab(),
            KeyCode::Char('o') => self.leave(Then::Switch(None)),
            KeyCode::Home => self.walk_end(true),
            KeyCode::End => self.walk_end(false),
            KeyCode::Char('k') if self.focus == Focus::Editor => self.mention_in_claude(),
            KeyCode::Char('k') if self.focus == Focus::Files && self.left == 0 => {
                self.mention_files(&self.files.targets())
            }
            KeyCode::PageUp => self.cycle_tab(-1),
            KeyCode::PageDown => self.cycle_tab(1),
            _ => return false,
        }
        true
    }

    /// Ctrl+Q: quits, or in the Kalipso window with other tabs, asks whether to quit them too.
    fn quit(&mut self) {
        let others = self.other_tabs().len();
        if others == 0 {
            return self.leave(Then::Quit);
        }
        let items = vec![
            format!("Quit {}: this tab", self.project_name()),
            format!("{QUIT_ALL}{} tabs, to reopen them next time", others + 1),
        ];
        self.modal = Some(Modal::pick("Quit", items, Then::QuitTabs));
    }

    /// The Kalipso window's tabs but this one, as it saved them: see [`session::other_tabs`].
    fn other_tabs(&self) -> Vec<(Option<PathBuf>, bool)> {
        match self.window_pane {
            Some(pane) if self.in_window => session::other_tabs(&self.servers.config_path, pane),
            _ => Vec::new(),
        }
    }

    /// The projects of the Kalipso window's tabs that have unsaved files, this one first.
    fn unsaved_tabs(&self) -> Vec<String> {
        let mut unsaved: Vec<String> = (self.other_tabs().into_iter())
            .filter(|(_, unsaved)| *unsaved)
            .filter_map(|(root, _)| Some(root?.file_name()?.to_string_lossy().into_owned()))
            .collect();
        if self.editor.has_unsaved() {
            unsaved.insert(0, self.project_name());
        }
        unsaved
    }

    /// Closes the Kalipso window with all its tabs, which it reopens next time. Their sessions
    /// are saved as they change, so it only asks first when some tab has unsaved files.
    fn quit_all(&mut self) {
        let unsaved = self.unsaved_tabs();
        if unsaved.is_empty() {
            return self.ask_window("quit");
        }
        let title = format!(
            "Unsaved files in {} will be lost. Quit Kalipso?",
            unsaved.join(", ")
        );
        self.modal = Some(Modal::Confirm {
            title,
            then: Then::QuitAll,
        });
    }

    /// Quits, for good or to the welcome, asking first when that would lose unsaved files or tabs.
    /// Kalipso can't tell whether a tab is mid-task, so an open one always asks.
    fn leave(&mut self, then: Then) {
        let worry = match (self.editor.has_unsaved(), !self.claude.tabs.is_empty()) {
            (true, true) => "Terminal will be closed, unsaved files will be lost.",
            (true, false) => "Unsaved files will be lost.",
            (false, true) => "Terminal will be closed.",
            (false, false) => return self.finish(then, String::new()),
        };
        let what = match &then {
            Then::Switch(None) => "Open another folder?".to_owned(),
            Then::Switch(Some(dir)) => format!("Open {}?", welcome::tilde(dir, &home())),
            _ => "Quit?".to_owned(),
        };
        let title = format!("{worry} {what}");
        self.modal = Some(Modal::Confirm { title, then });
    }

    fn new_tab(&mut self) {
        match self.focus {
            Focus::Editor => self.editor.new_untitled(),
            Focus::Claude => self.claude.new_menu(),
            Focus::Files => {}
        }
    }

    /// Alt+Shift+T: opens again the focused pane's tab that closed last. Returns that it took
    /// the key, as the next two do.
    fn reopen_tab(&mut self) -> bool {
        let reopened = match self.focus {
            Focus::Editor => Ok(self.editor.reopen()),
            Focus::Claude => self.claude.reopen(),
            Focus::Files => return true,
        };
        match reopened {
            Ok(true) => {}
            Ok(false) => self.message = Some("No closed tab to reopen".to_owned()),
            Err(err) => self.message = Some(err),
        }
        true
    }

    /// Alt+Shift+D: a new tab like the focused one: a copy of its file, or the same program.
    fn duplicate_tab(&mut self) -> bool {
        let duplicated = match self.focus {
            Focus::Editor => self.editor.duplicate().map(|copy| {
                if let Some(copy) = copy {
                    self.files.reveal(&copy);
                    self.message = Some(format!("Duplicated as {}", self.display_path(&copy)));
                }
            }),
            Focus::Claude => self.claude.duplicate(),
            Focus::Files => Ok(()),
        };
        if let Err(err) = duplicated {
            self.message = Some(err);
        }
        true
    }

    /// Alt+Shift+R: renames the focused tab: its file, a Terminal tab's name, or an untitled
    /// file by saving it.
    fn rename_tab(&mut self) -> bool {
        match self.focus {
            Focus::Editor => match self.editor.doc() {
                Some(doc) if doc.is_proposal() || doc.is_view() => {
                    self.message = Some("Only a file's tab can be renamed".to_owned())
                }
                Some(doc) => match doc.path.clone() {
                    Some(path) => self.run_files_cmd(FilesCmd::Rename(path)),
                    None => self.run_editor_cmd(EditorCmd::SaveAs),
                },
                None => {}
            },
            Focus::Claude => {
                let active = self.claude.programs().into_iter().find(|tab| tab.active);
                match active {
                    Some(tab) => self.ask_tab_name(tab.number),
                    None => self.message = Some("Pick what the tab runs first".to_owned()),
                }
            }
            Focus::Files => {}
        }
        true
    }

    /// Asks the new name of the Terminal tab with this number, which is the active one.
    fn ask_tab_name(&mut self, number: u64) {
        let name = self.claude.name(number).unwrap_or_default();
        // By its place, as its title shows it.
        let place = self.claude.active + 1;
        let title = format!("Rename tab {place} to (empty for its program's title)");
        self.modal = Some(Modal::input(title, &name, Then::RenameTab(number)));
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

    /// Alt+←/→: the previous or next tab, on into the next pane past the last. See [`walk`].
    fn walk_tabs(&mut self, delta: isize) {
        let (tabs, at) = self.stop();
        let (pane, tab) = walk(tabs, self.focus, at, delta);
        self.set_focus(pane);
        self.show_tab(tab);
    }

    /// Each pane's count of tabs, and which the focused pane shows: where Alt+←/→ walks from.
    fn stop(&self) -> ([usize; 3], usize) {
        let tabs = [
            LEFT_TABS.len(),
            self.editor.docs.len(),
            self.claude.tabs.len(),
        ];
        let at = match self.focus {
            Focus::Files => self.left,
            Focus::Editor => self.editor.active,
            Focus::Claude => self.claude.active,
        };
        (tabs, at)
    }

    /// Alt+Home and Alt+End: Alt+←/→'s first stop or its last, where the Kalipso window lands
    /// when Alt+→ or Alt+← comes in from a pane beside Kalipso.
    fn walk_end(&mut self, first: bool) {
        let (pane, tab) = match first {
            true => (Focus::Files, 0),
            false => (Focus::Claude, self.claude.tabs.len().saturating_sub(1)),
        };
        self.set_focus(pane);
        self.show_tab(tab);
    }

    /// Asks the Kalipso window to do `what`, through its `kalipso.lua`.
    fn ask_window(&mut self, what: &str) {
        if !self.in_window {
            self.message = Some("Only in the Kalipso window".into());
            return;
        }
        // Counted, so asking the same again is still a change the window hears.
        self.window_asks += 1;
        let value = format!("{what} {}", self.window_asks);
        self.to_terminal += &theme::user_var("KALIPSO_DO", &value);
    }

    /// Whether to offer `command`: those the Kalipso window runs only in it.
    fn offers(&self, command: &Command) -> bool {
        self.in_window || !matches!(command.action, Action::Window(_))
    }

    /// Shows the focused pane's tab `index`, if it has one.
    fn show_tab(&mut self, index: usize) {
        match self.focus {
            Focus::Files if index < LEFT_TABS.len() => self.set_left(index),
            Focus::Editor if index < self.editor.docs.len() => self.editor.active = index,
            Focus::Claude if index < self.claude.tabs.len() => self
                .claude
                .cycle(index as isize - self.claude.active as isize),
            _ => {}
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
            FilesCmd::Message(text) => {
                self.message = Some(text);
                return;
            }
            FilesCmd::Menu(column, row) => {
                self.anchor = Some(Rect::new(column, row, 1, 1));
                return self.open_popover(Popover::Files);
            }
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
            FilesCmd::Delete { paths, .. } if paths.is_empty() => return,
            FilesCmd::Delete { paths, trash } => Modal::Confirm {
                title: self.delete_question(&paths, trash),
                then: Then::Delete { paths, trash },
            },
            FilesCmd::Move(paths, dir) => Modal::Confirm {
                title: format!(
                    "Move {} into {}/?",
                    self.describe(&paths),
                    self.display_path(&dir)
                ),
                then: Then::Move { paths, dir },
            },
            FilesCmd::Paste { sources, cut, dir } => {
                if let Err(err) = self.paste_files(&sources, &dir, cut) {
                    self.message = Some(err);
                }
                return;
            }
            FilesCmd::Duplicate(paths) => {
                for path in &paths {
                    let Some(dir) = path.parent() else { continue };
                    if let Err(err) = self.paste_files(std::slice::from_ref(path), dir, false) {
                        self.message = Some(err);
                        break;
                    }
                }
                return;
            }
            FilesCmd::CopyPath { paths, absolute } => {
                let shown = |path: &PathBuf| match absolute {
                    true => path.display().to_string(),
                    false => self.display_path(path),
                };
                let text = paths.iter().map(shown).collect::<Vec<_>>().join("\n");
                if !text.is_empty() {
                    self.message = Some(format!("Copied {}", text.replace('\n', " ")));
                    self.copy(text);
                }
                return;
            }
            FilesCmd::Reveal(dir) => {
                if let Err(err) = term::open_url(&dir.to_string_lossy()) {
                    self.message = Some(format!("Can't open the file manager: {err}"));
                }
                return;
            }
            FilesCmd::Terminal(dir) => {
                self.set_focus(Focus::Claude);
                if let Err(err) = self.claude.new_shell_in(&dir) {
                    self.message = Some(format!("Can't open a terminal: {err}"));
                }
                return;
            }
        };
        // Beside the row it's about, as VS Code edits names in place, unless a button opened it.
        self.anchor = self.anchor.or(self.files.selected_rect());
        self.modal = Some(modal);
    }

    /// One path relative to the project, or how many there are.
    fn describe(&self, paths: &[PathBuf]) -> String {
        match paths {
            [path] => self.display_path(path),
            paths => format!("{} items", paths.len()),
        }
    }

    fn delete_question(&self, paths: &[PathBuf], trash: bool) -> String {
        let what = match paths {
            [path] if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) => format!(
                "folder {} and the {} items inside",
                self.display_path(path),
                files::count_inside(path)
            ),
            paths => self.describe(paths),
        };
        match trash {
            true => format!("Move {what} to the Trash?"),
            false => format!("Delete {what} for good? It can't be undone."),
        }
    }

    /// Copies or moves files into `dir`. A copy runs in the background, since a folder may be
    /// big, and the tree shows what it made. Open files follow a move, and what was cut leaves
    /// the clipboard.
    fn paste_files(&mut self, sources: &[PathBuf], dir: &Path, cut: bool) -> Result<(), String> {
        let mut done = Vec::new();
        if !cut {
            let (sources, dir, tx) = (sources.to_vec(), dir.to_path_buf(), self.tx.clone());
            self.message = Some("Copying...".to_owned());
            thread::spawn(move || {
                let error = files::paste(&sources, &dir, false, &mut done).err();
                let last = done.pop().map(|(_, new)| new);
                let _ = tx.send(Event::Copied { last, error });
            });
            return Ok(());
        }
        let result = files::paste(sources, dir, true, &mut done);
        for (old, new) in &done {
            self.editor.path_renamed(old, new);
        }
        let clip = &mut self.files.clip;
        clip.retain(|path| !done.iter().any(|(old, _)| old == path));
        match done.last() {
            Some((_, last)) => self.files.reveal(last),
            None => self.files.refresh(),
        }
        result
    }

    fn run_editor_cmd(&mut self, cmd: EditorCmd) {
        match cmd {
            EditorCmd::None => {}
            EditorCmd::Accept => self.resolve_proposal(true),
            EditorCmd::Message(text) => self.message = Some(text),
            EditorCmd::Definition => self.go_to_definition(),
            EditorCmd::NextProblem => self.next_problem(),
            EditorCmd::Ask => self.open_ask(),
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
            Modal::Shell { term, cwd } => match (key.code, key.modifiers) {
                (KeyCode::Esc, _) => self.modal = None,
                (KeyCode::Char('o'), KeyModifiers::CONTROL) => {
                    let dir = term.cwd().unwrap_or_else(|| cwd.clone());
                    self.open_project(dir);
                }
                _ => term.on_key(key, &mut false),
            },
            Modal::Confirm { .. } => {
                let yes = matches!(key.code, KeyCode::Char('y' | 'Y'));
                if !yes && !matches!(key.code, KeyCode::Char('n' | 'N') | KeyCode::Esc) {
                    return;
                }
                let Some(Modal::Confirm { then, .. }) = self.modal.take() else {
                    return;
                };
                // The window's other tabs put the same question away.
                if let Then::Update(tag) = &then
                    && self.in_window
                {
                    update::answer(&self.servers.config_path, tag);
                }
                if yes {
                    self.finish(then, String::new());
                }
            }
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
                    KeyCode::Tab => return self.toggle_skill(),
                    KeyCode::Left | KeyCode::Right => {
                        return self.step_tab(key.code == KeyCode::Right);
                    }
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

    /// ← or → in a popover with tabs: the tab before or after, if there is one.
    fn step_tab(&mut self, later: bool) {
        let now = match self.popover() {
            Some(Popover::Markets) => self.timeframe,
            Some(Popover::Stats) => self.stats_tab,
            _ => return,
        };
        let tab = match later {
            true => Some(now + 1),
            false => now.checked_sub(1),
        };
        if let Some(tab) = tab {
            self.pick_tab(tab);
        }
    }

    /// A popover's tab `tab`: the Markets popover's timeframe, or the Stats popover's tab.
    fn pick_tab(&mut self, tab: usize) {
        match self.popover() {
            Some(Popover::Markets) => self.change_timeframe(tab),
            Some(Popover::Stats) => self.change_stats_tab(tab),
            _ => {}
        }
    }

    /// The footer popover that's open, if one is.
    fn popover(&self) -> Option<Popover> {
        match self.modal {
            Some(Modal::Pick {
                then: Then::Popover(kind),
                ..
            }) => Some(kind),
            _ => None,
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
        // The actions that didn't fit the Explorer's row, after those that did.
        if matches!(then, Then::Popover(Popover::Actions)) {
            let picked = shown.get(*selected).map(|&row| self.actions_shown() + row);
            if let Some(Modal::Pick { anchor, .. }) = self.modal.take() {
                self.anchor = self.anchor.or(anchor);
            }
            if let Some(&(_, code)) = picked.and_then(|index| self.left_actions().get(index)) {
                self.on_left_key(KeyEvent::new(code, KeyModifiers::NONE));
            }
            return;
        }
        // Its rows are told apart by where they are, not by their text.
        if matches!(then, Then::Popover(Popover::Skills)) {
            if let Some(index) = shown.get(*selected).copied() {
                self.choose_skill(index);
            }
            return;
        }
        let Some(mut choice) = shown.get(*selected).map(|&index| items[index].clone()) else {
            return;
        };
        // A right-click menu's rows are shorter than the commands they run.
        if let Then::Popover(kind) = then
            && let Some((_, command)) =
                (self.menu(*kind).into_iter()).find(|(row, _)| *row == choice)
        {
            // On the project tab clicked, which may not be this one.
            if let (Action::Window(what), Some(pane)) = (command.action, self.menu_pane)
                && *kind == Popover::ProjectTab
            {
                self.modal = None;
                return self.ask_window(&format!("{what} {pane}"));
            }
            choice = command.item();
        }
        if matches!(then, Then::Popover(_))
            && !(commands::COMMANDS.iter()).any(|command| command.item() == choice)
        {
            return self.apply_setting(&choice);
        }
        if let Some(Modal::Pick { then, anchor, .. }) = self.modal.take() {
            // What a popover's command opens stays by the same button.
            self.anchor = self.anchor.or(anchor);
            self.finish(then, choice);
        }
    }

    /// The mouse over a popup. A list follows it and takes clicks. A click outside a popover
    /// closes it, and if that was on the footer, runs what was clicked, unless it was the same
    /// popover's button.
    fn on_modal_mouse(&mut self, mouse: MouseEvent) {
        let anchored = self.anchor;
        if let Some(Modal::Shell { term, cwd }) = &mut self.modal {
            let inside = (self.modal_area).contains(Position::new(mouse.column, mouse.row));
            self.needs_draw = true;
            match mouse.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                    let up = mouse.kind == MouseEventKind::ScrollUp;
                    term.wheel(up, mouse.column, mouse.row);
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    if self.modal_hits.at(mouse.column, mouse.row).is_some() {
                        let dir = term.cwd().unwrap_or_else(|| cwd.clone());
                        return self.open_project(dir);
                    }
                    if inside {
                        return;
                    }
                    // Outside closes it, and runs the footer item clicked, unless it's its button.
                    self.modal = None;
                    if let Some((command, rect)) = self.footer_at(mouse.column, mouse.row)
                        && Some(rect) != anchored
                    {
                        self.anchor = Some(rect);
                        self.run_command(command);
                    }
                }
                _ => {}
            }
            return;
        }
        let row = self.modal_hits.at(mouse.column, mouse.row);
        let tab = self.modal_tabs.at(mouse.column, mouse.row);
        let inside = (self.modal_area).contains(Position::new(mouse.column, mouse.row));
        // The ✓ column, inside the border.
        let on_check = mouse.column <= self.modal_area.x + 2;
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
            // A right-click outside a menu opens the one there instead.
            MouseEventKind::Down(MouseButton::Right) if open.is_some() && !inside => {
                self.close_modal();
                return self.on_mouse(mouse);
            }
            MouseEventKind::ScrollUp if inside => *selected = selected.saturating_sub(1),
            MouseEventKind::ScrollDown if inside => *selected = (*selected + 1).min(last),
            MouseEventKind::Down(MouseButton::Left) => {
                self.needs_draw = true;
                if let Some(tab) = tab {
                    return self.pick_tab(tab);
                }
                if let Some(row) = row {
                    *selected = row;
                    if open == Some(Popover::Skills) && on_check {
                        return self.toggle_skill();
                    }
                    return self.choose();
                }
                // A list in the middle of the screen keeps what was typed into it.
                if inside || (open.is_none() && anchored.is_none()) {
                    return;
                }
                self.close_modal();
                // The button of what just closed only closes it.
                if let Some((command, rect)) = self.footer_at(mouse.column, mouse.row)
                    && !matches!(command.action, Action::Popover(kind) if Some(kind) == open)
                    && Some(rect) != anchored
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
            Then::QuitTabs if value.starts_with(QUIT_ALL) => self.quit_all(),
            Then::QuitTabs => self.leave(Then::Quit),
            // The window closes this tab too, once it has heard.
            Then::QuitAll => self.ask_window("quit"),
            Then::Switch(folder) => {
                self.switch = Some(folder);
                self.should_quit = true;
            }
            Then::NewProject => {
                let dir = typed_folder(value.trim(), &self.projects_dir());
                if fs::read_dir(&dir).is_ok_and(|mut entries| entries.next().is_some()) {
                    let shown = welcome::tilde(&dir, &home());
                    return Err(format!(
                        "{shown} isn't empty: open it from the Project popover"
                    ));
                }
                fs::create_dir_all(&dir).map_err(text)?;
                // A project works without git too, so this failing doesn't stop it.
                let _ = changes::init(&dir);
                self.open_project(dir.canonicalize().unwrap_or(dir));
            }
            Then::Clone => self.clone_repo(value.trim())?,
            Then::RunTask => {
                self.set_focus(Focus::Claude);
                (self.claude.new_shell_in(&self.root))
                    .map_err(|err| format!("Can't open a terminal: {err}"))?;
                // Typed, so it waits for the shell to start, and Enter runs it.
                self.claude.type_text(&format!("{value}\r"));
            }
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
            Then::RenameTab(number) => self.claude.rename(number, value),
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
            Then::Delete { paths, trash } => {
                let result = match trash {
                    true => files::to_trash(&paths),
                    false => (paths.iter().try_for_each(|path| files::delete(path))).map_err(text),
                };
                self.files.refresh();
                self.editor.check_disk();
                if let (Err(err), true) = (&result, trash) {
                    let left: Vec<PathBuf> = (paths.into_iter())
                        .filter(|path| fs::symlink_metadata(path).is_ok())
                        .collect();
                    if !left.is_empty() {
                        self.modal = Some(Modal::Confirm {
                            title: format!("Can't move to the Trash: {err}. Delete for good?"),
                            then: Then::Delete {
                                paths: left,
                                trash: false,
                            },
                        });
                        return Ok(());
                    }
                }
                result?;
            }
            Then::Move { paths, dir } => self.paste_files(&paths, &dir, true)?,
        }
        Ok(())
    }

    fn on_paste(&mut self, text: &str) {
        self.needs_draw = true;
        // A paste can't come from the keyboard while the window doesn't have it: those are
        // files dropped from another window, and the pane under the mouse takes them.
        if !self.window_focused
            && self.modal.is_none()
            && self.ask.is_none()
            && let Some(paths) = dropped_files(text)
        {
            let what = self.describe(&paths);
            self.message = Some(format!("Point at a pane to drop {what}. Esc cancels."));
            self.dropped = paths;
            return;
        }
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
            Some(Modal::Shell { term, .. }) => term.paste(text),
            Some(Modal::Confirm { .. } | Modal::Wait(_)) => {}
            None if self.ask.is_some() => {
                if let Some(ask) = &mut self.ask {
                    ask.input.insert(&text.replace(['\r', '\n'], " "));
                }
            }
            None if self.focus == Focus::Editor => self.editor.paste(text),
            None if self.focus == Focus::Claude => self.claude.paste(text),
            // Terminals that turn Ctrl+V into a paste still paste files here.
            None if self.focus == Focus::Files && self.left == 0 && !self.files.clip.is_empty() => {
                let cmd = self.files.paste_here();
                self.run_files_cmd(cmd);
            }
            None => {}
        }
    }

    /// Dropped files land in the pane at `at`, or the focused one: Explorer moves them into
    /// the folder there once asked, the Editor opens them, and the Terminal pane @-mentions
    /// them to an agent or types their paths at a shell's prompt.
    fn place_drop(&mut self, paths: Vec<PathBuf>, at: Option<(u16, u16)>) {
        self.needs_draw = true;
        self.message = None;
        let pane =
            (at.and_then(|(column, row)| self.areas.pane_at(column, row))).unwrap_or(self.focus);
        self.set_focus(pane);
        match pane {
            Focus::Files => {
                let dir = match at {
                    Some((_, row)) if self.left == 0 => self.files.drop_dir_at(row),
                    _ => self.files.target_dir(),
                };
                self.set_left(0);
                // Not where it already is, and not into itself.
                let paths: Vec<PathBuf> = (paths.into_iter())
                    .filter(|path| path.parent() != Some(dir.as_path()))
                    .filter(|path| !dir.starts_with(path))
                    .collect();
                if paths.is_empty() {
                    self.message = Some("Already there".to_owned());
                } else {
                    self.run_files_cmd(FilesCmd::Move(paths, dir));
                }
            }
            Focus::Editor => {
                let (dirs, files): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| path.is_dir());
                for file in files {
                    self.open_file(&file);
                }
                if !dirs.is_empty() {
                    self.message = Some("Folders don't open in the Editor".to_owned());
                }
            }
            Focus::Claude => {
                if let Some((column, row)) = at {
                    self.claude.activate_at(column, row);
                }
                if self.claude.active_kind() != Some(Kind::Shell) {
                    return self.mention_files(&paths);
                }
                let cwd = self.claude.active_cwd();
                let words: Vec<String> = (paths.iter())
                    .map(|path| {
                        let shown = cwd.as_deref().and_then(|cwd| path.strip_prefix(cwd).ok());
                        let shown = shown
                            .filter(|shown| !shown.as_os_str().is_empty())
                            .unwrap_or(path);
                        let shown = shown.to_string_lossy();
                        shlex::try_quote(&shown)
                            .map_or_else(|_| shown.to_string(), |quoted| quoted.into_owned())
                    })
                    .collect();
                self.claude.paste(&(words.join(" ") + " "));
            }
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
        if self.ask.is_some() {
            let inside = (self.ask_area).contains(Position::new(mouse.column, mouse.row));
            self.needs_draw = true;
            match mouse.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                    let code = match mouse.kind {
                        MouseEventKind::ScrollUp => KeyCode::Up,
                        _ => KeyCode::Down,
                    };
                    return self.on_ask_key(KeyEvent::new(code, KeyModifiers::NONE));
                }
                // A click elsewhere puts it away, and then does what it does.
                MouseEventKind::Down(_) if !inside => self.close_ask(),
                _ => return,
            }
        }
        self.needs_draw = true;
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((command, rect)) = self.footer_at(mouse.column, mouse.row)
        {
            self.anchor = Some(rect);
            return self.run_command(command);
        }
        if let MouseEventKind::Down(button) = mouse.kind
            && let Some(index) = self.window_hits.at(mouse.column, mouse.row)
        {
            return self.on_window_tab(index, button, Rect::new(mouse.column, mouse.row, 1, 1));
        }
        if let Some(from) = self.window_drag {
            match mouse.kind {
                MouseEventKind::Drag(_) => return,
                MouseEventKind::Up(_) => {
                    self.window_drag = None;
                    let to = self.window_hits.at(mouse.column, mouse.row);
                    return self.drop_window_tab(from, to);
                }
                _ => self.window_drag = None,
            }
        }
        if self.drag_border(mouse) {
            return;
        }
        let under = self.areas.pane_at(mouse.column, mouse.row);
        // A right-click on an editor or Terminal tab shows it, and opens its menu.
        if mouse.kind == MouseEventKind::Down(MouseButton::Right)
            && let Some(pane) = under
            && let Some(index) = match pane {
                Focus::Editor => self.editor.tab_at(mouse.column, mouse.row),
                Focus::Claude => self.claude.tab_at(mouse.column, mouse.row),
                Focus::Files => None,
            }
        {
            self.set_focus(pane);
            self.show_tab(index);
            self.anchor = Some(Rect::new(mouse.column, mouse.row, 1, 1));
            return self.open_popover(Popover::Tab);
        }
        self.track_selection(mouse, under);
        let target = match mouse.kind {
            MouseEventKind::Down(_) => {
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
            Some(Focus::Editor) => {
                if let Some(path) = self.editor.on_mouse(mouse) {
                    self.run_files_cmd(FilesCmd::Rename(path));
                }
            }
            Some(Focus::Claude) => {
                match self.claude.on_mouse(mouse) {
                    // The double click made it active.
                    Ok(Some(number)) => self.ask_tab_name(number),
                    Ok(None) => {}
                    Err(err) => self.message = Some(err),
                }
                // Dragging a tab doesn't select the text it passes over.
                if self.claude.dragging.is_some() {
                    self.selection = None;
                }
            }
            None => {}
        }
    }

    /// A click on the Kalipso window's tab `index`, drawn at `at`, or on the + after them: the
    /// left button goes to it, or drags it to another place, the middle one closes it and the
    /// right one opens its menu.
    fn on_window_tab(&mut self, index: usize, button: MouseButton, at: Rect) {
        let Some(pane) = self.window_tabs.get(index).map(|tab| tab.pane) else {
            return self.ask_window("tab"); // The +.
        };
        match button {
            // It goes there when the button comes up, unless that's on another tab.
            MouseButton::Left => self.window_drag = Some(index),
            MouseButton::Middle => self.ask_window(&format!("close {pane}")),
            MouseButton::Right => {
                self.menu_pane = Some(pane);
                self.anchor = Some(at);
                self.open_popover(Popover::ProjectTab);
            }
        }
    }

    /// The left button, down on project tab `from`, came up on tab `to`, if on one: the same tab
    /// is a click, which goes to it, and another moves the tab there.
    fn drop_window_tab(&mut self, from: usize, to: Option<usize>) {
        let count = self.window_tabs.len();
        let Some(to) = to.filter(|&to| to < count && from < count) else {
            return;
        };
        let pane = self.window_tabs[from].pane;
        if to != from {
            // Moved here at once, for the row not to wait on the window's record.
            let tab = self.window_tabs.remove(from);
            self.window_tabs.insert(to, tab);
            self.ask_window(&format!("move {pane} {to}"));
        } else if Some(pane) != self.window_pane {
            self.ask_window(&format!("activate {pane}"));
        }
    }

    /// Reads the Kalipso window's record of its tabs again, if it changed.
    fn read_window(&mut self) {
        let Some(pane) = self.window_pane.filter(|_| self.in_window) else {
            return;
        };
        let file = session::window_file(&self.servers.config_path);
        let changed = fs::metadata(&file).and_then(|meta| meta.modified()).ok();
        if changed.is_none() || changed != self.window_read {
            self.window_read = changed;
            let tabs = session::window_tabs(&self.servers.config_path, pane);
            self.needs_draw |= tabs != self.window_tabs;
            self.window_tabs = tabs;
        }
    }

    /// Whether this draws the Kalipso window's tabs: when it has more than this one.
    fn draws_window_tabs(&self) -> bool {
        self.in_window && self.window_tabs.len() > 1
    }

    /// The Kalipso window's tabs on the top row, as its tab bar shows them, then a +: each with
    /// its number, its title and what its agents are doing, this one's as they are now.
    fn draw_window_tabs(&mut self, frame: &mut Frame, area: Rect) {
        const PLUS: &str = " + ";
        let tabs = &self.window_tabs;
        let titles: Vec<String> = (tabs.iter().enumerate())
            .map(|(index, tab)| format!("{}: {}", index + 1, tab.title))
            .collect();
        let marks: Vec<Span<'static>> = (tabs.iter())
            .map(|tab| match Some(tab.pane) == self.window_pane {
                true => agents_mark(self.claude.statuses()),
                false => agents_mark(tab.agents),
            })
            .collect();
        let active = (tabs
            .iter()
            .position(|tab| Some(tab.pane) == self.window_pane))
        .unwrap_or(0);
        let room = Rect {
            width: area.width.saturating_sub(PLUS.width() as u16),
            ..area
        };
        let (mut line, mut hits) = tab_line(&titles, &marks, active, room);
        let plus = Rect::new(area.x + line.width() as u16, area.y, PLUS.width() as u16, 1);
        line.spans
            .push(Span::styled(PLUS, Style::new().fg(Color::Gray)));
        hits.0.push((titles.len(), plus.intersection(area)));
        frame.render_widget(Paragraph::new(line), area);
        self.window_hits = hits;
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
                    text: String::new(),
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

    /// Clears a message that has shown long enough, so it stops covering the footer for those
    /// who use the mouse.
    fn expire_message(&mut self) {
        if self.message.is_none() || self.message != self.message_seen.0 {
            self.message_seen = (self.message.clone(), 0);
            return;
        }
        self.message_seen.1 += 1;
        if self.message_seen.1 >= MESSAGE_SECONDS {
            self.message = None;
            self.needs_draw = true;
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
        let pane = self.areas.get(selection.pane).inner(Margin::new(1, 1));
        // In a split Terminal pane, only the text of the half the drag started in.
        let (column, row) = selection.start;
        let rect = match selection.pane {
            Focus::Claude => self.claude.half_at(column, row).unwrap_or(pane),
            _ => pane,
        };
        if rect.is_empty() {
            return;
        }
        let text = read_selection(frame.buffer_mut(), rect, selection.start, selection.end);
        let copy = std::mem::take(&mut selection.copy);
        selection.text = text.clone();
        if copy && !text.trim().is_empty() {
            self.message = Some(format!("Copied {} characters.", text.chars().count()));
            self.copy(text);
        }
    }

    /// Whether the next frame must repaint every cell. A picture drawn with real pixels is sent
    /// once, from its first cell, so the part a closed popup covered only comes back this way.
    pub fn repaint_all(&mut self) -> bool {
        let covered = self.modal.is_some() || self.ask.is_some();
        let repaint = self.covered_picture && !covered;
        self.covered_picture = covered && self.editor.shows_picture();
        repaint
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        // The machine is measured only while the Stats popover is open.
        stats::show(match self.popover() {
            Some(Popover::Stats) => self.stats_tab,
            _ => stats::CLOSED,
        });
        let active = (self.editor.docs.get(self.editor.active)).and_then(|doc| doc.path.as_deref());
        self.files.set_active(active);
        let (files, claude) = self.shown_widths();
        let mut area = frame.area();
        self.window_hits = TabHits::default();
        if self.draws_window_tabs() && area.height > 2 {
            self.draw_window_tabs(frame, Rect { height: 1, ..area });
            area.y += 1;
            area.height -= 1;
        }
        self.areas = Areas::compute(area, self.zoom.then_some(self.focus), files, claude);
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
        if let Some(ask) = &mut self.ask {
            let editor = self.areas.get(Focus::Editor);
            let anchor = (self.editor.cursor_at).unwrap_or(Rect::new(editor.x, editor.y, 1, 1));
            self.ask_area = assist::draw(frame, ask, anchor);
        }
        self.draw_selection(frame);
        self.draw_footer(frame, self.areas.status);
        if let Some(Modal::Shell { term, cwd }) = &mut self.modal {
            let shown = welcome::tilde(cwd, &home());
            (self.modal_area, self.modal_hits) = draw_shell(frame, term, &shown, self.anchor);
        } else if let Some(modal) = &self.modal {
            let timeframes = market::TIMEFRAMES.map(|(label, ..)| label.to_owned());
            let stats_tabs = stats::TABS.map(str::to_owned);
            let (tabs, tiles) = match self.popover() {
                Some(Popover::Markets) => (Some((&timeframes[..], self.timeframe)), None),
                Some(Popover::Stats) => {
                    let tiles = match self.stats_tab {
                        stats::MACHINE => Some(&self.usage.machine[..]),
                        stats::KALIPSO => Some(&self.usage.kalipso[..]),
                        _ => None,
                    };
                    (Some((&stats_tabs[..], self.stats_tab)), tiles)
                }
                _ => (None, None),
            };
            let is_set = |index, item: &str| match modal {
                Modal::Pick {
                    then: Then::Popover(Popover::Skills),
                    ..
                } => self.skills.mark(index),
                _ => self.is_set(item),
            };
            (self.modal_area, self.modal_hits, self.modal_tabs) =
                draw_modal(frame, modal, self.anchor, &is_set, tabs, tiles);
        }
        // The chart of the quote under the mouse, or picked by the keys.
        if let Some(quote) = self.picked_quote()
            && let Some(Modal::Pick { selected, .. }) = &self.modal
            && let Some(row) = self.modal_hits.rect(*selected)
        {
            let timeframe = market::TIMEFRAMES[self.timeframe].0;
            draw_chart(frame, quote, timeframe, self.modal_area, row);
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
        let mut x = left.x;
        let mut spans = Vec::new();
        // A message or a mode's keys hide the buttons it needs the room of, until it goes.
        let notice = self.notice();
        let room = notice
            .as_ref()
            .map_or(0, |notice| notice.width() as u16 + 1);
        for (label, name) in commands::FOOTER {
            let command = commands::named(name).expect("a footer button's command");
            let kind = match command.action {
                Action::Popover(kind) => Some(kind),
                Action::Keys(_) | Action::Window(_) => None,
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
        // A mode's keys. The usual ones are in the Keys popover.
        let hints = match self.focus {
            Focus::Files if self.left == CHANGES && self.compare.is_some() => {
                Some(files::COMPARE_HINTS)
            }
            Focus::Files => None,
            Focus::Editor => self.editor.hints(),
            Focus::Claude => self.claude.hints(),
        }?;
        Some(Line::styled(hints, Style::new().fg(theme::MUTED)))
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
        let timeframe = Span::styled(format!(" {}", market::TIMEFRAMES[self.timeframe].0), muted);
        let width = width.saturating_sub(timeframe.width());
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
        if !line.is_empty() {
            line.insert(0, timeframe);
        }
        Line::from(line)
    }

    /// Rebuilds the open Markets popover's title and rows, keeping what was typed.
    fn refresh_markets(&mut self) {
        let (title, rows) = (self.markets_title(), self.markets_rows());
        let repick = match self.quotes.is_empty() {
            true => None,
            false => self.repick.take(),
        };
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
            let label = |&index: &usize| items[index].split(' ').next();
            if let Some(row) =
                repick.and_then(|pick| shown.iter().position(|i| label(i) == Some(pick)))
            {
                *selected = row;
            }
            *selected = (*selected).min(shown.len().saturating_sub(1));
        }
        self.needs_draw = true;
    }

    /// The quote picked in the open Markets popover: under the mouse, or by the keys.
    fn picked_quote(&self) -> Option<&market::Quote> {
        let Some(Modal::Pick {
            then: Then::Popover(Popover::Markets),
            items,
            shown,
            selected,
            ..
        }) = &self.modal
        else {
            return None;
        };
        (shown.get(*selected)).and_then(|&index| self.quote_in(&items[index]))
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
        let label_width = (self.quotes.iter())
            .map(|quote| quote.label.len() + 1)
            .max()
            .unwrap_or(0);
        let change_width = (self.quotes.iter())
            .map(|quote| quote.change_text().chars().count() + 1)
            .max()
            .unwrap_or(0);
        let mut rows: Vec<String> = (self.quotes.iter())
            .map(|quote| {
                format!(
                    "{:<label_width$}{:>price_width$}  {:<change_width$} {}{}",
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

/// The percent a Layout popover's opacity row is for.
/// What a project's agents are doing, for its tab, from how many wait on an answer, work, are
/// done and failed: `?2` for two waiting, else the mark of the first of failed, working and done.
fn agents_mark([blocked, working, done, failed]: [usize; 4]) -> Span<'static> {
    let status = match () {
        _ if blocked > 0 => {
            let chip = term::mark(term::Status::Blocked);
            return Span::styled(format!("?{blocked}"), chip.style);
        }
        _ if failed > 0 => term::Status::Error,
        _ if working > 0 => term::Status::Working,
        _ if done > 0 => term::Status::Done,
        _ => term::Status::Idle,
    };
    term::mark(status)
}

fn opacity_in(item: &str) -> Option<u8> {
    let percent = item.strip_prefix(OPACITY)?.split('%').next()?;
    percent.parse().ok()
}

/// The Files and Claude panes' shares of the width from the settings, or the defaults.
fn saved_widths(config: &Value) -> (f32, f32) {
    let share = |key: &str, default: f32| {
        (config["panes"][key].as_f64())
            .map(|share| share as f32)
            .filter(|share| (0.0..0.9).contains(share))
            .unwrap_or(default)
    };
    let (_, files, claude) = LAYOUTS[0];
    (share("files", files), share("claude", claude))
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

#[cfg(test)]
#[path = "../tests/unit/app.rs"]
mod tests;
