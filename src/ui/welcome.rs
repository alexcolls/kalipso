//! The welcome: what kalipso-cli shows when the app's icon starts it with no project to reopen,
//! and after Alt+O. It opens a project (a recent one, a git repository found in the home folder,
//! any folder typed in, or the one a shell `cd`s to), or a page of kalipso.sh in the browser.

use std::env;
use std::fs;
use std::io;
use std::ops::ControlFlow::{self, Break, Continue};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use crossterm::event::{
    self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::SetTitle;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::app;
use crate::panes::editor::{Buffer, col_to_display, render_line};
use crate::panes::term::{self, Term};
use crate::project::session;
use crate::ui::widgets::TabHits;
use crate::ui::{modal, theme};

/// Set to show the welcome whatever the folder: how Alt+O reopens kalipso-cli.
pub const VAR: &str = "KALIPSO_WELCOME";

/// kalipso.sh's tutorials and docs, and the code: (kind, title, URL).
pub const LINKS: [(&str, &str, &str); 18] = [
    (
        "Tutorial",
        "Your first session",
        "https://kalipso.sh/tutorials/first-session/",
    ),
    (
        "Tutorial",
        "Commits that write themselves",
        "https://kalipso.sh/tutorials/git-flow/",
    ),
    (
        "Tutorial",
        "A team of agents",
        "https://kalipso.sh/tutorials/agents/",
    ),
    (
        "Tutorial",
        "Make it yours",
        "https://kalipso.sh/tutorials/make-it-yours/",
    ),
    (
        "Tutorial",
        "Ask in the editor",
        "https://kalipso.sh/tutorials/ask-in-the-editor/",
    ),
    (
        "Tutorial",
        "Find and read",
        "https://kalipso.sh/tutorials/find-and-read/",
    ),
    (
        "Tutorial",
        "Several projects in one window",
        "https://kalipso.sh/tutorials/projects-in-tabs/",
    ),
    (
        "Tutorial",
        "Tab menus",
        "https://kalipso.sh/tutorials/tab-menus/",
    ),
    ("Docs", "Overview", "https://kalipso.sh/docs/"),
    (
        "Docs",
        "Installation",
        "https://kalipso.sh/docs/installation/",
    ),
    ("Docs", "Using kalipso-cli", "https://kalipso.sh/docs/cli/"),
    ("Docs", "Coding agents", "https://kalipso.sh/docs/agents/"),
    (
        "Docs",
        "Keyboard shortcuts",
        "https://kalipso.sh/docs/keys/",
    ),
    (
        "Docs",
        "Kalipso desktop",
        "https://kalipso.sh/docs/desktop/",
    ),
    (
        "Docs",
        "Language servers",
        "https://kalipso.sh/docs/language-servers/",
    ),
    (
        "Docs",
        "Troubleshooting",
        "https://kalipso.sh/docs/troubleshooting/",
    ),
    ("Website", "kalipso.sh", "https://kalipso.sh/"),
    (
        "Code",
        "Kalipso on GitHub",
        "https://github.com/nexow-ai/kalipso",
    ),
];

/// How many folders deep under the home folder git repositories are looked for.
const DEPTH: usize = 3;
/// The most folders listed at once, so the links stay in sight. Typing finds the others.
const FOLDER_ROWS: usize = 10;
/// The shell row's label, the same as the Project popover's (a test checks it).
pub const SHELL: &str = "Switch from a shell: cd, then Ctrl+O";
/// How often what the open shell prints is drawn.
const FRAME: Duration = Duration::from_millis(16);

/// What the welcome opens.
#[derive(Debug, PartialEq)]
pub enum Choice {
    Folder(PathBuf),
    /// A shell, the user's own, in this tab of the Kalipso window: no project.
    Terminal,
}

/// One line of the list. `More` and `Heading` are never selected.
#[derive(Debug, PartialEq)]
enum Row {
    /// A folder to open, and what it is: "recent", "git" or "".
    Folder(PathBuf, &'static str),
    /// No folder to open: none matches what's typed, or there are none yet.
    Nothing,
    /// How many more folders there are than `FOLDER_ROWS`.
    More(usize),
    /// A shell to `cd` in, whose folder Ctrl+O opens.
    Shell,
    /// A shell instead, in the Kalipso window.
    Terminal,
    /// A gap between groups, or a group's title.
    Heading(&'static str),
    /// One of `LINKS`.
    Link(usize),
}

struct Welcome {
    home: PathBuf,
    /// Recent projects, then the repositories found in `home`.
    projects: Vec<(PathBuf, &'static str)>,
    input: Buffer,
    rows: Vec<Row>,
    list: ListState,
    /// Where the list was drawn, for clicks.
    list_area: Rect,
    message: Option<String>,
    /// Whether to offer a shell: in the Kalipso window, where kalipso-cli is a tab of its own.
    /// Elsewhere quitting gives the shell it was started from back.
    shell: bool,
    /// The shell `Row::Shell` opens, while it's open.
    popup: Option<ShellPopup>,
}

/// The shell to `cd` in before opening its folder, as the Project popover's.
struct ShellPopup {
    term: Term,
    /// The folder it is in, after its last `cd`.
    cwd: PathBuf,
    /// What it prints.
    output: Receiver<app::Event>,
    /// Where it and its Open button were drawn, for clicks.
    area: Rect,
    button: TabHits,
}

impl ShellPopup {
    /// The folder to open: the one it is in now, or else after its last `cd`.
    fn folder(&self) -> PathBuf {
        self.term.cwd().unwrap_or_else(|| self.cwd.clone())
    }
}

/// Shows the welcome until a folder or a shell is picked, or `None` to quit. Reads the terminal's
/// events itself, so it runs before anything else does.
pub fn run(terminal: &mut DefaultTerminal, config: &Path) -> io::Result<Option<Choice>> {
    let settings: Value = (fs::read(config).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if let Some(accent) = settings["accent"].as_str() {
        theme::set_accent(accent);
    }
    // The saved theme and window opacity, as the IDE has them. `main` puts the terminal's own
    // colors back on the way out.
    let mut look = String::new();
    if let Some(name) = settings["theme"]
        .as_str()
        .filter(|name| *name != theme::OWN)
        && let Some(colors) = theme::sequence(name)
    {
        look += &colors;
        theme::THEMED.store(true, Ordering::Relaxed);
    }
    if let Some(percent) = theme::saved_opacity(&settings) {
        look += &theme::opacity(percent);
    }
    execute!(io::stdout(), Print(look))?;
    let home = home();
    let mut projects: Vec<_> = (session::recent(config).into_iter())
        .map(|root| (root, "recent"))
        .collect();
    let mut repos = Vec::new();
    find_repos(&home, DEPTH, &mut repos);
    repos.sort();
    for repo in repos {
        if !projects.iter().any(|(root, _)| *root == repo) {
            projects.push((repo, "git"));
        }
    }
    let shell = env::var_os("KALIPSO_APP").is_some();
    let mut welcome = Welcome::new(home, projects, shell);
    let mut draw = true;
    loop {
        if draw {
            terminal.draw(|frame| welcome.draw(frame))?;
        }
        // While the shell is open, what it prints comes in between keys, and is drawn as it does.
        draw = welcome.on_output();
        if welcome.popup.is_none() || event::poll(FRAME)? {
            if let Break(choice) = welcome.handle(event::read()?) {
                return Ok(choice);
            }
            draw = true;
        }
    }
}

/// Starts kalipso-cli again in this terminal, in `folder`, or else on the welcome. Returns only
/// if that fails.
pub fn reexec(folder: Option<&Path>) -> io::Error {
    // By the name it was started with, so PATH finds a newer kalipso-cli if one was installed since.
    let program = env::args_os()
        .next()
        .unwrap_or_else(|| "kalipso-cli".into());
    let mut command = Command::new(program);
    match folder {
        // Where it works, too: WezTerm opens its splits in the folder of the program running.
        Some(folder) => command.arg(folder).current_dir(folder),
        None => command.env(VAR, "1"),
    };
    command.exec()
}

/// Makes this terminal a shell, the user's own, where kalipso-cli was. Returns only if that fails.
pub fn shell() -> io::Error {
    let shell = (env::var_os("SHELL").filter(|shell| !shell.is_empty()))
        .map_or_else(|| PathBuf::from("/bin/sh"), PathBuf::from);
    // Named after it in the window's tabs, which still say Kalipso, as WezTerm names a shell's.
    if let Some(name) = shell.file_name() {
        let _ = execute!(io::stdout(), SetTitle(name.to_string_lossy()));
    }
    crate::panes::shell::login()
}

/// The home folder, as `canonicalize` gives it, so the projects' paths start with it.
pub fn home() -> PathBuf {
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.canonicalize().unwrap_or(home)
}

/// Git repositories in `dir`, down to `depth` folders deep, skipping hidden folders and those
/// inside another repository. Symlinks aren't followed, so it can't loop.
// ponytail: runs before the first frame; move it to a thread if a big home folder makes that slow.
fn find_repos(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if hidden || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let path = entry.path();
        if path.join(".git").exists() {
            found.push(path);
        } else if depth > 1 {
            find_repos(&path, depth - 1, found);
        }
    }
}

/// `path` with the home folder as `~`.
pub fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// The folders `text` points at. A path (from `/` or `~/`) gives the subfolders that start with
/// its last part, after the folder itself when it ends in `/`. Other text filters `projects`.
fn candidates(
    text: &str,
    projects: &[(PathBuf, &'static str)],
    home: &Path,
) -> Vec<(PathBuf, &'static str)> {
    if text.is_empty() {
        return projects.to_vec();
    }
    if !(text.starts_with('/') || text == "~" || text.starts_with("~/")) {
        let names: Vec<String> = projects.iter().map(|(path, _)| tilde(path, home)).collect();
        // Words in order, as "aurea web" for aurea-web: the letters only have to come in order.
        return (modal::rank(&names, &text.replace(' ', "")).into_iter())
            .map(|index| projects[index].clone())
            .collect();
    }
    let expanded = match text.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", home.display()),
        None => text.to_owned(),
    };
    let (dir, prefix) = expanded.rsplit_once('/').unwrap_or(("", &expanded));
    let dir = Path::new(if dir.is_empty() { "/" } else { dir });
    let tag = |path: &Path| {
        (projects.iter())
            .find(|(root, _)| root == path)
            .map_or("", |p| p.1)
    };
    let mut found = Vec::new();
    if prefix.is_empty() && dir.is_dir() {
        found.push((dir.to_path_buf(), tag(dir)));
    }
    let mut subfolders: Vec<PathBuf> = (fs::read_dir(dir).into_iter().flatten().flatten())
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(prefix) && (prefix.starts_with('.') || !name.starts_with('.'))
        })
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    subfolders.sort();
    found.extend(subfolders.into_iter().map(|path| {
        let tag = tag(&path);
        (path, tag)
    }));
    found
}

impl Welcome {
    fn new(home: PathBuf, projects: Vec<(PathBuf, &'static str)>, shell: bool) -> Welcome {
        let mut welcome = Welcome {
            home,
            projects,
            input: Buffer::from_text(""),
            rows: Vec::new(),
            list: ListState::default(),
            list_area: Rect::default(),
            message: None,
            shell,
            popup: None,
        };
        welcome.refilter();
        welcome
    }

    /// The rows for what's typed now, with the first selected.
    fn refilter(&mut self) {
        let folders = candidates(&self.input.text(), &self.projects, &self.home);
        let more = folders.len().saturating_sub(FOLDER_ROWS);
        self.rows = (folders.into_iter().take(FOLDER_ROWS))
            .map(|(path, tag)| Row::Folder(path, tag))
            .collect();
        if self.rows.is_empty() {
            self.rows.push(Row::Nothing);
        }
        if more > 0 {
            self.rows.push(Row::More(more));
        }
        self.rows.push(Row::Shell);
        if self.shell {
            self.rows.push(Row::Terminal);
        }
        self.rows
            .extend([Row::Heading(""), Row::Heading("Learn on kalipso.sh")]);
        self.rows.extend((0..LINKS.len()).map(Row::Link));
        self.list.select(Some(0));
    }

    fn handle(&mut self, event: Event) -> ControlFlow<Option<Choice>> {
        if self.popup.is_some() {
            return self.on_shell(event);
        }
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                self.message = None;
                let page = self.list_area.height.max(2) as isize - 1;
                match key.code {
                    KeyCode::Esc if !self.input.text().is_empty() => {
                        self.input = Buffer::from_text("");
                        self.refilter();
                    }
                    KeyCode::Esc => return Break(None),
                    KeyCode::Char('q' | 'c') if key.modifiers == KeyModifiers::CONTROL => {
                        return Break(None);
                    }
                    KeyCode::Char('t') if key.modifiers == KeyModifiers::CONTROL && self.shell => {
                        return Break(Some(Choice::Terminal));
                    }
                    KeyCode::Enter => return self.open(),
                    KeyCode::Tab => self.complete(),
                    KeyCode::Up => self.step(-1),
                    KeyCode::Down => self.step(1),
                    KeyCode::PageUp => self.step(-page),
                    KeyCode::PageDown => self.step(page),
                    _ => {
                        let before = self.input.text();
                        self.input.edit_key(key, 1, "");
                        if self.input.text() != before {
                            self.refilter();
                        }
                    }
                }
            }
            Event::Paste(text) => {
                self.input.insert(&text.replace(['\r', '\n'], ""));
                self.refilter();
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::ScrollUp => self.step(-1),
                MouseEventKind::ScrollDown => self.step(1),
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(row) = self.row_at(mouse.column, mouse.row) {
                        self.list.select(Some(row));
                        return self.open();
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Continue(())
    }

    /// A key, paste or click while the shell is open: Ctrl+O or its Open button opens its folder,
    /// Esc or a click outside closes it, and the rest goes to it.
    fn on_shell(&mut self, event: Event) -> ControlFlow<Option<Choice>> {
        let Some(popup) = &mut self.popup else {
            return Continue(());
        };
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match (key.code, key.modifiers)
            {
                (KeyCode::Esc, _) => self.popup = None,
                (KeyCode::Char('o'), KeyModifiers::CONTROL) => {
                    return Break(Some(Choice::Folder(popup.folder())));
                }
                _ => popup.term.on_key(key, &mut false),
            },
            Event::Paste(text) => popup.term.paste(&text),
            Event::Mouse(mouse) => {
                let inside = popup.area.contains(Position::new(mouse.column, mouse.row));
                match mouse.kind {
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                        let up = mouse.kind == MouseEventKind::ScrollUp;
                        popup.term.wheel(up, mouse.column, mouse.row);
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if popup.button.at(mouse.column, mouse.row).is_some() {
                            return Break(Some(Choice::Folder(popup.folder())));
                        }
                        if !inside {
                            self.popup = None;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Continue(())
    }

    /// Opens the shell where kalipso-cli started, as Alt+O leaves it in the project, or else in
    /// the home folder.
    fn open_shell(&mut self) {
        let start = (env::current_dir().ok())
            .filter(|dir| !session::nowhere(dir))
            .unwrap_or_else(|| self.home.clone());
        let (tx, output) = mpsc::sync_channel(32);
        match term::shell_in(&start, tx) {
            Ok(term) => {
                self.popup = Some(ShellPopup {
                    term,
                    cwd: start,
                    output,
                    area: Rect::default(),
                    button: TabHits::default(),
                });
            }
            Err(err) => self.message = Some(format!("Can't start a shell: {err}")),
        }
    }

    /// Feeds the shell what it printed since, and closes it once it ends, as after `exit`.
    /// Returns whether it printed anything, for a new frame.
    fn on_output(&mut self) -> bool {
        let Some(popup) = &mut self.popup else {
            return false;
        };
        let (mut printed, mut ended) = (false, false);
        while let Ok(event) = popup.output.try_recv() {
            match event {
                app::Event::PtyOutput { bytes, .. } => {
                    popup.term.feed(&bytes);
                    printed = true;
                }
                app::Event::PtyExit { .. } => ended = true,
                _ => {}
            }
        }
        if ended {
            self.popup = None;
            return true;
        }
        // A `cd` ends with the prompt coming back.
        if printed && let Some(dir) = popup.term.cwd() {
            popup.cwd = dir;
        }
        printed
    }

    /// Moves the selection `by` rows, on past those never selected, which are never first or last.
    fn step(&mut self, by: isize) {
        let last = self.rows.len() as isize - 1;
        let mut at = (self.list.selected().unwrap_or(0) as isize + by).clamp(0, last);
        while matches!(self.rows[at as usize], Row::Heading(_) | Row::More(_)) {
            at += by.signum();
        }
        self.list.select(Some(at as usize));
    }

    /// The row at a screen position, unless it's one never selected.
    fn row_at(&self, column: u16, row: u16) -> Option<usize> {
        if !self.list_area.contains(Position::new(column, row)) {
            return None;
        }
        let index = self.list.offset() + (row - self.list_area.y) as usize;
        (self.rows.get(index)).filter(|row| !matches!(row, Row::Heading(_) | Row::More(_)))?;
        Some(index)
    }

    /// Opens the selected row: a folder or the Terminal ends the welcome, the shell opens over it
    /// and a link opens in the browser.
    fn open(&mut self) -> ControlFlow<Option<Choice>> {
        match &self.rows[self.list.selected().unwrap_or(0)] {
            Row::Folder(path, _) => return Break(Some(Choice::Folder(path.clone()))),
            Row::Shell => self.open_shell(),
            Row::Terminal => return Break(Some(Choice::Terminal)),
            Row::Link(index) => {
                let url = LINKS[*index].2;
                self.message = Some(match term::open_url(url) {
                    Ok(()) => format!("Opening {url}"),
                    Err(err) => format!("Can't open {url}: {err}"),
                });
            }
            Row::Nothing | Row::More(_) | Row::Heading(_) => {}
        }
        Continue(())
    }

    /// Tab: the selected folder's path in the field, to go on into its subfolders.
    fn complete(&mut self) {
        let Some(Row::Folder(path, _)) = self.list.selected().map(|index| &self.rows[index]) else {
            return;
        };
        let mut text = tilde(path, &self.home);
        if !text.ends_with('/') {
            text.push('/');
        }
        self.input = Buffer::from_text("");
        self.input.insert(&text);
        self.refilter();
    }

    fn draw(&mut self, frame: &mut Frame) {
        let screen = frame.area();
        let width = screen.width.min(100);
        let area = Rect {
            x: screen.x + (screen.width - width) / 2,
            width,
            ..screen
        };
        let [title, field, list, footer] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let accent = Style::new().fg(theme::accent());
        let muted = Style::new().fg(theme::MUTED);
        let bold = Style::new().add_modifier(Modifier::BOLD);

        let version = concat!(" v", env!("CARGO_PKG_VERSION"));
        let heading = Line::from(vec![
            Span::styled("Kalipso", accent.add_modifier(Modifier::BOLD)),
            Span::styled(version, muted),
            Span::raw("  Multi-agent open-source IDE for the terminal"),
        ]);
        frame.render_widget(Paragraph::new(vec![Line::default(), heading]), title);

        let label = "Open a folder › ";
        let [label_area, input_area] =
            Layout::horizontal([Constraint::Length(label.width() as u16), Constraint::Min(1)])
                .areas(Rect { height: 1, ..field });
        frame.render_widget(Paragraph::new(Span::styled(label, bold)), label_area);
        let text = &self.input.lines()[0];
        let display = col_to_display(text, self.input.cursor.col);
        let left = (display + 1).saturating_sub(input_area.width as usize);
        if text.is_empty() {
            let hint = "a path like ~/code/app, or a word to find a project";
            frame.render_widget(Paragraph::new(Span::styled(hint, muted)), input_area);
        } else {
            let selected = self
                .input
                .selection()
                .map(|(start, end)| (start.col, end.col));
            let line = render_line(text, &[], selected, left, input_area.width as usize);
            frame.render_widget(Paragraph::new(line), input_area);
        }
        frame.set_cursor_position((input_area.x + (display - left) as u16, input_area.y));

        let width = list.width as usize;
        let items: Vec<ListItem> = (self.rows.iter())
            .map(|row| ListItem::new(self.row_line(row, width)))
            .collect();
        let highlight = Style::new().fg(Color::Black).bg(theme::accent());
        frame.render_stateful_widget(
            List::new(items).highlight_style(highlight),
            list,
            &mut self.list,
        );
        self.list_area = list;

        let line = match &self.message {
            Some(message) => Line::from(Span::styled(message.clone(), muted)),
            None => {
                let mut spans = Vec::new();
                let mut keys = vec![("↑↓", "move"), ("Enter", "open"), ("Tab", "complete")];
                if self.shell {
                    keys.push(("Ctrl+T", "terminal"));
                }
                keys.push(("Esc", "quit"));
                for (key, what) in keys {
                    spans.push(Span::styled(key, accent.add_modifier(Modifier::BOLD)));
                    spans.push(Span::raw(format!(" {what}  ")));
                }
                Line::from(spans)
            }
        };
        frame.render_widget(Paragraph::new(line), footer);

        if let Some(popup) = &mut self.popup {
            let shown = tilde(&popup.cwd, &self.home);
            (popup.area, popup.button) = modal::draw_shell(frame, &mut popup.term, &shown, None);
        }
    }

    /// A row as shown: what it opens on the left, what it is on the right.
    fn row_line(&self, row: &Row, width: usize) -> Line<'static> {
        let muted = Style::new().fg(theme::MUTED);
        let (left, right) = match row {
            Row::Folder(path, tag) => (vec![Span::raw(tilde(path, &self.home))], *tag),
            Row::Nothing => {
                let text = if self.input.text().is_empty() {
                    "No projects yet: type a folder's path to open it"
                } else {
                    "No folder matches"
                };
                (vec![Span::styled(text, muted)], "")
            }
            Row::More(more) => {
                let text = format!("… and {more} more: type to find them");
                (vec![Span::styled(text, muted)], "")
            }
            Row::Shell => (vec![Span::raw(SHELL)], ""),
            Row::Terminal => (
                vec![Span::raw("Terminal: just a shell, no project")],
                "Ctrl+T",
            ),
            Row::Heading(title) => {
                let bold = Style::new().add_modifier(Modifier::BOLD);
                return Line::from(Span::styled(*title, bold));
            }
            Row::Link(index) => {
                let (kind, title, url) = LINKS[*index];
                let url = url.trim_start_matches("https://");
                let spans = vec![Span::styled(format!("{kind:<10}"), muted), Span::raw(title)];
                (spans, url)
            }
        };
        let mut spans = vec![Span::raw("  ")];
        spans.extend(left);
        let used: usize = spans.iter().map(Span::width).sum();
        let gap = width.saturating_sub(used + right.width() + 2).max(2);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(right, muted));
        Line::from(spans)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/welcome.rs"]
mod tests;
