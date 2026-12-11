use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use tui_term::widget::{Cursor, PseudoTerminal};

use crate::app::Event;
use crate::ui::{TabHits, tab_line};

pub const MENU_HINTS: &str = "↑↓ choose  Enter, 1-9 or a-d start  Esc close  Shift+←→ tabs";
/// The keys that start each of Alt+T's choices, in order.
const MENU_KEYS: &str = "123456789abcd";
pub const SCROLL_HINTS: &str = "SCROLL MODE  ↑↓ PgUp/PgDn Home/End move  Esc leaves";

const SCROLLBACK: usize = 10_000;
const READ_CHUNK: usize = 8192;

/// What a tab in the Claude pane runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Shell,
    Claude,
    Agent(&'static crate::claude::Agent),
}

impl Kind {
    /// In the order of Alt+T's menu.
    pub fn all() -> impl Iterator<Item = Kind> {
        let agents = crate::claude::AGENTS.iter().map(Kind::Agent);
        [Kind::Shell, Kind::Claude].into_iter().chain(agents)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Shell => "Terminal",
            Kind::Claude => "Claude Code",
            Kind::Agent(agent) => agent.label,
        }
    }

    /// The tab's title until the program sets one, and its name in a saved session.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Shell => "terminal",
            Kind::Claude => "claude",
            Kind::Agent(agent) => agent.program,
        }
    }
}

/// Output from every terminal, in any pane, arrives on one channel, so ids are unique across them.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Answers the questions programs ask their terminal. Without this, anything that
/// queries the cursor position or terminal type stalls until it times out.
#[derive(Default)]
struct Hooks {
    reply: Vec<u8>,
    title: Option<String>,
    /// Whether the launch script is asking to install the tab's program.
    asks_install: bool,
}

impl vt100::Callbacks for Hooks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let text = String::from_utf8_lossy(title);
        self.title = Some(text.chars().filter(|c| !c.is_control()).take(24).collect());
    }

    /// The launch script's own sequence, on while it waits to hear whether to install.
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"kalipso-install", state] = params {
            self.asks_install = *state == b"on";
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c, first) {
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                self.reply
                    .extend(format!("\x1b[{};{}R", row + 1, col + 1).bytes());
            }
            (None, 'n', 5) => self.reply.extend(b"\x1b[0n"),
            (None, 'c', 0) => self.reply.extend(b"\x1b[?62;22c"),
            (Some(b'>'), 'c', 0) => self.reply.extend(b"\x1b[>1;10;0c"),
            _ => {}
        }
    }
}

pub struct Term {
    id: u64,
    kind: Kind,
    number: u64,
    parser: vt100::Parser<Hooks>,
    input: Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    size: (u16, u16),
    /// The screen's top-left cell on the last draw, to place mouse reports.
    origin: (u16, u16),
    /// A Claude tab's conversation id, to resume it when Kalipso reopens.
    session: Option<String>,
    /// Where the Install button was drawn, while the launch script asks.
    install: Option<Rect>,
}

impl Drop for Term {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Term {
    #[cfg(test)]
    pub fn id(&self) -> u64 {
        self.id
    }

    #[cfg(test)]
    pub fn contents(&self) -> String {
        self.parser.screen().contents()
    }

    /// The tab's number, so tabs that share a title can be told apart, and the program's title.
    fn title(&self) -> String {
        match &self.parser.callbacks().title {
            Some(title) if !title.is_empty() => format!("{} {title}", self.number),
            _ => format!("{} {}", self.number, self.kind.name()),
        }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        let _ = self.input.send(bytes);
    }

    /// Collects the exit status of a program that has ended.
    pub fn reap(&mut self) {
        let _ = self.child.try_wait();
    }

    /// Sends a key to the program, or moves through the scrollback while `scroll_mode` is on.
    pub fn on_key(&mut self, key: KeyEvent, scroll_mode: &mut bool) {
        if *scroll_mode {
            let page = self.size.0 as isize;
            // Full-screen programs like Claude Code keep no scrollback here, so they scroll themselves.
            let full_screen = self.parser.screen().alternate_screen();
            match key.code {
                KeyCode::Up | KeyCode::Down if full_screen => {
                    self.wheel(key.code == KeyCode::Up, self.origin.0, self.origin.1)
                }
                KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
                    if full_screen =>
                {
                    // Claude Code's top and bottom are Ctrl+Home and Ctrl+End.
                    let modifiers = match key.code {
                        KeyCode::Home | KeyCode::End => KeyModifiers::CONTROL,
                        _ => KeyModifiers::NONE,
                    };
                    let key = KeyEvent::new(key.code, modifiers);
                    let bytes = key_to_bytes(key, self.parser.screen().application_cursor());
                    self.send(bytes);
                }
                KeyCode::Up => self.scroll(1),
                KeyCode::Down => self.scroll(-1),
                KeyCode::PageUp => self.scroll(page),
                KeyCode::PageDown => self.scroll(-page),
                KeyCode::Home => self.scroll(SCROLLBACK as isize),
                KeyCode::End => self.scroll(-(SCROLLBACK as isize)),
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.parser.screen_mut().set_scrollback(0);
                    *scroll_mode = false;
                }
                _ => {}
            }
            return;
        }
        if key.modifiers == KeyModifiers::ALT && key.code == KeyCode::Char('s') {
            *scroll_mode = true;
            return;
        }
        let bytes = key_to_bytes(key, self.parser.screen().application_cursor());
        if !bytes.is_empty() {
            self.parser.screen_mut().set_scrollback(0);
            self.send(bytes);
        }
    }

    pub fn paste(&mut self, text: &str) {
        // Removes control characters, so pasted text can't end the bracket early and run commands.
        let clean: String = text
            .replace("\r\n", "\r")
            .replace('\n', "\r")
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
            .collect();
        let bytes = if self.parser.screen().bracketed_paste() {
            format!("\x1b[200~{clean}\x1b[201~")
        } else {
            clean
        };
        self.parser.screen_mut().set_scrollback(0);
        self.send(bytes.into_bytes());
    }

    /// The http(s) URL at `column`, `row` of the window, if there's one. A URL too long for
    /// its row goes on at the start of the next.
    pub fn url_at(&self, column: u16, row: u16) -> Option<String> {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let (row, col) = (
            row.checked_sub(self.origin.1)?,
            column.checked_sub(self.origin.0)?,
        );
        if row >= rows || col >= cols {
            return None;
        }
        // One char per cell, so a char's index is its column.
        let text = |r: u16| -> Vec<char> {
            (0..cols)
                .map(|c| {
                    let cell = screen.cell(r, c);
                    (cell.and_then(|cell| cell.contents().chars().next())).unwrap_or(' ')
                })
                .collect()
        };
        // ponytail: a row whose text reaches the last 3 columns is taken to wrap onto the next,
        // so a URL that ends right there may get the next row's first word.
        let last_text = |r: u16| text(r).iter().rposition(|c| !c.is_whitespace());
        let wraps = |r: u16| r + 1 < rows && last_text(r) >= Some(cols.saturating_sub(3) as usize);
        let (mut first, mut last) = (row, row);
        while first > 0 && wraps(first - 1) {
            first -= 1;
        }
        while wraps(last) {
            last += 1;
        }
        let (mut chars, mut at) = (Vec::new(), None);
        for r in first..=last {
            let line = text(r);
            let start = match r {
                _ if r == first => 0,
                _ => line.iter().position(|c| !c.is_whitespace()).unwrap_or(0),
            };
            let end = match r {
                _ if r == last => line.len(),
                _ => last_text(r).map_or(start, |end| end + 1),
            };
            for (c, &ch) in line.iter().enumerate().take(end).skip(start) {
                if (r, c as u16) == (row, col) {
                    at = Some(chars.len());
                }
                chars.push(ch);
            }
        }
        let at = at?;
        let stop = |c: &char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`');
        if stop(&chars[at]) {
            return None;
        }
        let left = chars[..at].iter().rposition(stop).map_or(0, |i| i + 1);
        let right = chars[at..]
            .iter()
            .position(stop)
            .map_or(chars.len(), |i| at + i);
        let word: String = chars[left..right].iter().collect();
        let start = word.find("https://").or_else(|| word.find("http://"))?;
        let url = word[start..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
        url.split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty())
            .then(|| url.to_owned())
    }

    /// The wheel at `column`, `row` of the window.
    pub fn wheel(&mut self, up: bool, column: u16, row: u16) {
        let screen = self.parser.screen();
        if screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None {
            // Programs that read the mouse, like Claude Code, scroll themselves.
            let button = if up { 64 } else { 65 };
            let x = column.saturating_sub(self.origin.0) + 1;
            let y = row.saturating_sub(self.origin.1) + 1;
            let report = match screen.mouse_protocol_encoding() {
                vt100::MouseProtocolEncoding::Sgr => {
                    format!("\x1b[<{button};{x};{y}M").into_bytes()
                }
                vt100::MouseProtocolEncoding::Utf8 => {
                    let field = |v: u16| char::from_u32(32 + v as u32).unwrap_or(' ');
                    format!("\x1b[M{}{}{}", field(button), field(x), field(y)).into_bytes()
                }
                vt100::MouseProtocolEncoding::Default => {
                    let field = |v: u16| (32 + v).min(255) as u8;
                    [b'\x1b', b'[', b'M', field(button), field(x), field(y)].to_vec()
                }
            };
            self.send(report);
        } else if screen.alternate_screen() {
            // Full-screen programs like less have no scrollback, so the wheel moves them instead.
            let code = if up { KeyCode::Up } else { KeyCode::Down };
            let arrow = key_to_bytes(
                KeyEvent::new(code, KeyModifiers::NONE),
                self.parser.screen().application_cursor(),
            );
            self.send(arrow.repeat(3));
        } else {
            self.scroll(if up { 3 } else { -3 });
        }
    }

    /// Draws the screen into `area`, sized to fit it.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool, scroll_mode: bool) {
        self.resize(area.height, area.width);
        self.origin = (area.x, area.y);
        let screen = self.parser.screen();
        // The widget draws its own cursor block. The real one looks right in every terminal.
        let mut hidden = Cursor::default();
        hidden.hide();
        frame.render_widget(PseudoTerminal::new(screen).cursor(hidden), area);
        if focused && !screen.hide_cursor() && screen.scrollback() == 0 && !scroll_mode {
            let (row, col) = screen.cursor_position();
            frame.set_cursor_position((
                area.x + col.min(area.width - 1),
                area.y + row.min(area.height - 1),
            ));
        }
        self.install = None;
        if self.parser.callbacks().asks_install && screen.scrollback() == 0 {
            // Below the line the answer is typed on.
            let row = (screen.cursor_position().0 + 1).min(area.height - 1);
            let label = format!(" Install {} ", self.kind.label());
            let button = Rect::new(area.x + 4, area.y + row, label.len() as u16, 1);
            let button = button.intersection(area);
            frame.render_widget(Paragraph::new(label).style(button_style()), button);
            self.install = Some(button);
        }
    }

    /// Answers the launch script's question with yes if `column`, `row` is on the Install
    /// button. Returns whether it was.
    fn click_install(&mut self, column: u16, row: u16) -> bool {
        let hit = (self.install).is_some_and(|button| button.contains((column, row).into()));
        if hit {
            self.install = None;
            self.send(b"y\r".to_vec());
        }
        hit
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        if self.size != (rows, cols) {
            self.size = (rows, cols);
            let size = PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            };
            let _ = self.master.resize(size);
            self.parser.screen_mut().set_size(rows, cols);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        let reply = std::mem::take(&mut self.parser.callbacks_mut().reply);
        if !reply.is_empty() {
            self.send(reply);
        }
    }

    fn scroll(&mut self, delta: isize) {
        let current = self.parser.screen().scrollback() as isize;
        self.parser
            .screen_mut()
            .set_scrollback((current + delta).max(0) as usize);
    }
}

/// What a new `kind` of tab runs in `root`. Tests run `sh`, so they never start a real program.
/// `conversation` is a Claude tab's, `resume_last` whether another agent picks up its last session.
fn program(
    kind: Kind,
    root: &Path,
    env: &[(String, String)],
    claude: (&str, &str),
    conversation: (&str, bool),
    resume_last: bool,
    prompt: Option<&str>,
) -> CommandBuilder {
    match kind {
        _ if cfg!(test) => {
            let mut command = CommandBuilder::new("/bin/sh");
            command.cwd(root);
            command
        }
        Kind::Shell => {
            // The user's login shell.
            let mut command = CommandBuilder::new_default_prog();
            command.cwd(root);
            for (key, value) in env {
                command.env(key, value);
            }
            command
        }
        Kind::Claude => crate::claude::launch(root, env, claude, conversation, prompt),
        Kind::Agent(agent) => crate::claude::agent(agent, root, env, resume_last),
    }
}

/// Starts `command` in a new terminal. `kind` and `number` name the tab until the program sets
/// a title.
pub fn spawn(
    mut command: CommandBuilder,
    kind: Kind,
    number: u64,
    size: (u16, u16),
    tx: SyncSender<Event>,
) -> Result<Term, String> {
    fn text(err: impl std::fmt::Display) -> String {
        err.to_string()
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let (rows, cols) = size;
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(text)?;
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "kalipso");
    // This pane is the program's terminal, even when Kalipso itself runs inside tmux.
    command.env_remove("TMUX");
    command.env_remove("TMUX_PANE");
    let child = pair.slave.spawn_command(command).map_err(text)?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().map_err(text)?;
    let mut writer = pair.master.take_writer().map_err(text)?;

    // Writes go through their own thread: a program that isn't reading its input must
    // never be able to block the UI, for example while pasting a lot of text.
    let (input, queued) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        while let Ok(bytes) = queued.recv() {
            if writer
                .write_all(&bytes)
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        let mut chunk = [0; READ_CHUNK];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let bytes = chunk[..n].to_vec();
                    if tx.send(Event::PtyOutput { id, bytes }).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Event::PtyExit { id });
    });

    Ok(Term {
        id,
        kind,
        number,
        parser: vt100::Parser::new_with_callbacks(rows, cols, SCROLLBACK, Hooks::default()),
        input,
        master: pair.master,
        child,
        size,
        origin: (0, 0),
        session: None,
        install: None,
    })
}

/// Opens `url` in the default browser. Not in tests.
pub fn open_url(url: &str) -> std::io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || child.wait()); // Not left a zombie.
    Ok(())
}

/// A tab in the Claude pane. Alt+T's new tab first asks what to run, then runs it in place.
pub enum Tab {
    Menu { number: u64, selected: usize },
    Run(Box<Term>),
}

impl Tab {
    fn title(&self) -> String {
        match self {
            Tab::Menu { number, .. } => format!("{number} new"),
            Tab::Run(term) => term.title(),
        }
    }

    #[cfg(test)]
    pub fn term(&mut self) -> &mut Term {
        match self {
            Tab::Run(term) => term,
            Tab::Menu { .. } => panic!("a menu, not a program"),
        }
    }
}

pub struct Terminals {
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_number: u64,
    root: PathBuf,
    tx: SyncSender<Event>,
    started: bool,
    pub scroll_mode: bool,
    last_size: (u16, u16),
    hits: TabHits,
    /// Where the menu's choices were drawn, for clicks.
    choices: TabHits,
    /// Added to each new tab's environment.
    pub env: Vec<(String, String)>,
    /// The conversation the next Claude tab continues, as after an update.
    pub resume: Option<String>,
    /// The agents whose next tab picks up its last session, while reopening saved tabs.
    resume_last: Vec<&'static crate::claude::Agent>,
    /// The model and effort new Claude tabs start with.
    pub model: String,
    pub effort: String,
}

impl Terminals {
    pub fn new(root: PathBuf, tx: SyncSender<Event>) -> Terminals {
        Terminals {
            tabs: Vec::new(),
            active: 0,
            next_number: 1,
            root,
            tx,
            started: false,
            scroll_mode: false,
            last_size: (24, 80),
            hits: TabHits::default(),
            choices: TabHits::default(),
            env: Vec::new(),
            resume: None,
            resume_last: Vec::new(),
            model: crate::claude::DEFAULT.0.to_owned(),
            effort: crate::claude::DEFAULT.1.to_owned(),
        }
    }

    /// Opens a tab running `kind`. A Claude tab gets `prompt` as its first message.
    pub fn new_tab(&mut self, kind: Kind, prompt: Option<&str>) -> Result<(), String> {
        let term = self.start(kind, self.next_number, prompt, None)?;
        self.next_number += 1;
        self.tabs.push(Tab::Run(Box::new(term)));
        self.active = self.tabs.len() - 1;
        self.scroll_mode = false;
        Ok(())
    }

    /// Alt+T: opens a tab that asks what to run in it.
    pub fn new_menu(&mut self) {
        self.tabs.push(Tab::Menu {
            number: self.next_number,
            selected: 0,
        });
        self.next_number += 1;
        self.active = self.tabs.len() - 1;
        self.scroll_mode = false;
    }

    /// Starts `kind` in tab `number`. A Claude tab gets `saved`'s conversation, or else one of
    /// its own.
    fn start(
        &mut self,
        kind: Kind,
        number: u64,
        prompt: Option<&str>,
        saved: Option<String>,
    ) -> Result<Term, String> {
        let session = (kind == Kind::Claude).then(|| {
            let continued = prompt.is_none().then(|| self.resume.take()).flatten();
            (saved.or(continued))
                .filter(|id| crate::claude::is_id(id))
                .unwrap_or_else(crate::claude::new_id)
        });
        let id = session.as_deref().unwrap_or_default();
        let claude_dir = crate::ide::claude_dir();
        let resume =
            session.is_some() && crate::claude::conversation(&claude_dir, &self.root, id).is_file();
        let resume_last = match kind {
            Kind::Agent(agent) => (self.resume_last.iter().position(|a| *a == agent))
                .map(|index| self.resume_last.swap_remove(index))
                .is_some(),
            _ => false,
        };
        let claude = (self.model.as_str(), self.effort.as_str());
        let command = program(
            kind,
            &self.root,
            &self.env,
            claude,
            (id, resume),
            resume_last,
            prompt,
        );
        let mut term = spawn(command, kind, number, self.last_size, self.tx.clone())?;
        term.session = session;
        Ok(term)
    }

    /// The programs open in tabs, with each Claude tab's conversation, and which is active.
    pub fn saved(&self) -> (Vec<(Kind, Option<String>)>, usize) {
        let mut active = 0;
        let mut tabs = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Tab::Run(term) = tab {
                if index == self.active {
                    active = tabs.len();
                }
                tabs.push((term.kind, term.session.clone()));
            }
        }
        (tabs, active)
    }

    /// Reopens tabs as `saved` gave them. Claude tabs resume their conversations, each other
    /// agent's first tab its last session, and terminals start afresh. Returns why one couldn't
    /// start.
    pub fn restore(&mut self, tabs: Vec<(Kind, Option<String>)>, active: usize) -> Option<String> {
        let mut error = None;
        self.resume_last = crate::claude::AGENTS.iter().collect();
        for (kind, session) in tabs {
            match self.start(kind, self.next_number, None, session) {
                Ok(term) => {
                    self.tabs.push(Tab::Run(Box::new(term)));
                    self.next_number += 1;
                }
                Err(err) => {
                    error.get_or_insert(format!("Can't start {}: {err}", kind.label()));
                }
            }
        }
        self.resume_last.clear();
        if !self.tabs.is_empty() {
            self.started = true;
            self.resume = None;
            self.active = active.min(self.tabs.len() - 1);
        }
        error
    }

    /// Runs the `choice`th kind in the active menu tab.
    fn pick(&mut self, choice: usize) -> Result<(), String> {
        let (Some(kind), Some(Tab::Menu { number, .. })) =
            (Kind::all().nth(choice), self.tabs.get(self.active))
        else {
            return Ok(());
        };
        let term = (self.start(kind, *number, None, None))
            .map_err(|err| format!("Can't start {}: {err}", kind.label()))?;
        self.tabs[self.active] = Tab::Run(Box::new(term));
        Ok(())
    }

    pub fn close_tab(&mut self) {
        if self.active < self.tabs.len() {
            self.tabs.remove(self.active);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.scroll_mode = false;
        }
    }

    pub fn cycle(&mut self, delta: isize) {
        if !self.tabs.is_empty() {
            let count = self.tabs.len() as isize;
            self.active = (self.active as isize + delta).rem_euclid(count) as usize;
            self.scroll_mode = false;
        }
    }

    fn running(&mut self, id: u64) -> Option<(usize, &mut Term)> {
        self.tabs
            .iter_mut()
            .enumerate()
            .find_map(|(index, tab)| match tab {
                Tab::Run(term) if term.id == id => Some((index, &mut **term)),
                _ => None,
            })
    }

    pub fn on_output(&mut self, id: u64, bytes: &[u8]) {
        if let Some((_, term)) = self.running(id) {
            term.feed(bytes);
        }
    }

    pub fn on_exit(&mut self, id: u64) {
        if let Some((index, term)) = self.running(id) {
            term.reap();
            self.tabs.remove(index);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.scroll_mode = false;
        }
    }

    /// Shift+←/→ switch tabs. Every other key goes to the active tab, or picks in its menu.
    /// Returns why the picked program couldn't start.
    pub fn on_key(&mut self, key: KeyEvent) -> Result<(), String> {
        match (key.modifiers, key.code) {
            (KeyModifiers::SHIFT, KeyCode::Left) => self.cycle(-1),
            (KeyModifiers::SHIFT, KeyCode::Right) => self.cycle(1),
            _ => match self.tabs.get_mut(self.active) {
                Some(Tab::Run(term)) => term.on_key(key, &mut self.scroll_mode),
                Some(Tab::Menu { selected, .. }) => {
                    let last = Kind::all().count() - 1;
                    match key.code {
                        KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
                        KeyCode::Down | KeyCode::Char('j') => *selected = (*selected + 1).min(last),
                        KeyCode::Enter => {
                            let choice = *selected;
                            return self.pick(choice);
                        }
                        // ASCII keys, so the byte index is the choice's.
                        KeyCode::Char(c) => {
                            if let Some(choice) = MENU_KEYS.find(c) {
                                return self.pick(choice);
                            }
                        }
                        KeyCode::Esc => self.close_tab(),
                        _ => {}
                    }
                }
                None => {}
            },
        }
        Ok(())
    }

    /// The URL at `column`, `row` of the window in the open tab, if there's one.
    pub fn url_at(&self, column: u16, row: u16) -> Option<String> {
        match self.tabs.get(self.active)? {
            Tab::Run(term) => term.url_at(column, row),
            Tab::Menu { .. } => None,
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active) {
            term.paste(text);
        }
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Result<(), String> {
        if let MouseEventKind::Down(MouseButton::Left) = mouse.kind {
            if let Some(index) = self.hits.at(mouse.column, mouse.row) {
                self.active = index;
                self.scroll_mode = false;
                return Ok(());
            }
            if matches!(self.tabs.get(self.active), Some(Tab::Menu { .. }))
                && let Some(choice) = self.choices.at(mouse.column, mouse.row)
            {
                return self.pick(choice);
            }
            if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active)
                && term.click_install(mouse.column, mouse.row)
            {
                return Ok(());
            }
        }
        if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active) {
            match mouse.kind {
                MouseEventKind::ScrollUp => term.wheel(true, mouse.column, mouse.row),
                MouseEventKind::ScrollDown => term.wheel(false, mouse.column, mouse.row),
                _ => {}
            }
        }
        Ok(())
    }

    /// The keys of the Alt+T menu or scroll mode, for the footer while either is open.
    pub fn hints(&self) -> Option<&'static str> {
        match self.tabs.get(self.active) {
            Some(Tab::Menu { .. }) => Some(MENU_HINTS),
            _ if self.scroll_mode => Some(SCROLL_HINTS),
            _ => None,
        }
    }

    /// Returns an error to show if the first tab could not start.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, focused: bool) -> Option<String> {
        if area.height < 2 || area.width == 0 {
            return None;
        }
        let body = Rect {
            y: area.y + 1,
            height: area.height - 1,
            ..area
        };
        self.last_size = (body.height, body.width);
        let mut error = None;
        if !self.started {
            self.started = true;
            error = self
                .new_tab(Kind::Claude, None)
                .err()
                .map(|err| format!("Can't start Claude Code: {err}"));
        }
        if self.tabs.is_empty() {
            let hint = Paragraph::new(
                "No tab open. Alt+T opens a terminal, Claude Code, Codex or another coding agent.",
            )
            .style(Style::new().fg(Color::DarkGray));
            frame.render_widget(hint, area);
            return error;
        }
        let titles: Vec<String> = self.tabs.iter().map(Tab::title).collect();
        let (tabs, hits) = tab_line(&titles, self.active, area);
        self.hits = hits;
        frame.render_widget(Paragraph::new(tabs), Rect { height: 1, ..area });

        match &mut self.tabs[self.active] {
            Tab::Run(term) => term.draw(frame, body, focused, self.scroll_mode),
            Tab::Menu { selected, .. } => self.choices = draw_menu(frame, body, *selected),
        }
        error
    }
}

/// The menu's chosen row and the Install button.
fn button_style() -> Style {
    (Style::new().bg(crate::theme::accent()).fg(Color::Black)).add_modifier(Modifier::BOLD)
}

/// The new tab's question, in the middle of where the program will run. Returns where each
/// choice is, for clicks.
fn draw_menu(frame: &mut Frame, area: Rect, selected: usize) -> TabHits {
    let choices: Vec<String> = (MENU_KEYS.chars().zip(Kind::all()))
        .map(|(key, kind)| format!("  {key} {}  ", kind.label()))
        .collect();
    let width = (choices.iter().map(String::len).max().unwrap_or(0) as u16 + 8).min(area.width);
    let height = choices.len() as u16 + 2;
    let x = area.x + (area.width - width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    let title = Line::styled("What should this tab run?", Style::new().fg(Color::Gray));
    frame.render_widget(
        Paragraph::new(title).centered(),
        Rect::new(area.x, y, area.width, 1).intersection(area),
    );
    let mut hits = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let row = Rect::new(x, y + 2 + index as u16, width, 1).intersection(area);
        let style = if index == selected {
            button_style()
        } else {
            Style::new().fg(Color::White)
        };
        let text = format!("{choice:<width$}", width = width as usize);
        frame.render_widget(Paragraph::new(text).style(style), row);
        hits.push((index, row));
    }
    TabHits(hits)
}

/// The bytes a terminal sends for a key press.
pub fn key_to_bytes(key: KeyEvent, application_cursor: bool) -> Vec<u8> {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    // xterm's modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let csi_letter = |letter: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else if application_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let csi_tilde = |number: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{number};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{number}~").into_bytes()
        }
    };
    let with_alt = |mut bytes: Vec<u8>| -> Vec<u8> {
        if alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };
    match key.code {
        KeyCode::Char(c) if ctrl => {
            let control = match c.to_ascii_lowercase() {
                c @ 'a'..='z' => c as u8 - b'a' + 1,
                ' ' | '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' => 0x1f,
                '?' | '8' => 0x7f,
                _ => return Vec::new(),
            };
            with_alt(vec![control])
        }
        KeyCode::Char(c) => with_alt(c.to_string().into_bytes()),
        // Meta+Enter, which Claude Code takes as a new line, as it does Option+Enter on macOS.
        KeyCode::Enter if shift => vec![0x1b, b'\r'],
        KeyCode::Enter => with_alt(vec![b'\r']),
        KeyCode::Tab => with_alt(vec![b'\t']),
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace if ctrl => with_alt(vec![0x08]),
        KeyCode::Backspace => with_alt(vec![0x7f]),
        KeyCode::Esc => with_alt(vec![0x1b]),
        KeyCode::Up => csi_letter('A'),
        KeyCode::Down => csi_letter('B'),
        KeyCode::Right => csi_letter('C'),
        KeyCode::Left => csi_letter('D'),
        KeyCode::Home => csi_letter('H'),
        KeyCode::End => csi_letter('F'),
        KeyCode::Insert => csi_tilde(2),
        KeyCode::Delete => csi_tilde(3),
        KeyCode::PageUp => csi_tilde(5),
        KeyCode::PageDown => csi_tilde(6),
        KeyCode::F(n @ 1..=4) => {
            let letter = (b'P' + n - 1) as char;
            if modifier > 1 {
                format!("\x1b[1;{modifier}{letter}").into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            }
        }
        KeyCode::F(n @ 5..=12) => csi_tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn every_kind_has_a_menu_key_and_its_own_saved_name() {
        assert!(Kind::all().count() <= MENU_KEYS.len());
        let mut names: Vec<&str> = Kind::all().map(Kind::name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Kind::all().count(), "{names:?}");
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Vec<u8> {
        key_to_bytes(KeyEvent::new(code, modifiers), false)
    }

    #[test]
    fn keys_map_to_the_bytes_a_terminal_sends() {
        const NONE: KeyModifiers = KeyModifiers::NONE;
        const CTRL: KeyModifiers = KeyModifiers::CONTROL;
        const ALT: KeyModifiers = KeyModifiers::ALT;
        const SHIFT: KeyModifiers = KeyModifiers::SHIFT;
        assert_eq!(key(KeyCode::Char('a'), NONE), b"a");
        assert_eq!(key(KeyCode::Char('é'), NONE), "é".as_bytes());
        assert_eq!(key(KeyCode::Char('c'), CTRL), [3]);
        assert_eq!(key(KeyCode::Char('w'), CTRL), [0x17]);
        assert_eq!(key(KeyCode::Char('C'), CTRL), [3]);
        assert_eq!(key(KeyCode::Char(' '), CTRL), [0]);
        assert_eq!(key(KeyCode::Char('b'), ALT), b"\x1bb");
        assert_eq!(key(KeyCode::Enter, NONE), b"\r");
        assert_eq!(
            key(KeyCode::Enter, SHIFT),
            b"\x1b\r",
            "a new line in Claude Code"
        );
        assert_eq!(key(KeyCode::Backspace, NONE), [0x7f]);
        assert_eq!(key(KeyCode::Backspace, ALT), b"\x1b\x7f");
        assert_eq!(key(KeyCode::Esc, NONE), [0x1b]);
        assert_eq!(key(KeyCode::Up, NONE), b"\x1b[A");
        assert_eq!(key(KeyCode::Left, CTRL), b"\x1b[1;5D");
        assert_eq!(key(KeyCode::Right, SHIFT), b"\x1b[1;2C");
        assert_eq!(key(KeyCode::Delete, NONE), b"\x1b[3~");
        assert_eq!(key(KeyCode::PageUp, SHIFT), b"\x1b[5;2~");
        assert_eq!(key(KeyCode::F(1), NONE), b"\x1bOP");
        assert_eq!(key(KeyCode::F(5), NONE), b"\x1b[15~");
        assert_eq!(key(KeyCode::F(12), NONE), b"\x1b[24~");
        assert_eq!(
            key_to_bytes(KeyEvent::new(KeyCode::Up, NONE), true),
            b"\x1bOA"
        );
    }

    fn parser() -> vt100::Parser<Hooks> {
        vt100::Parser::new_with_callbacks(24, 80, 0, Hooks::default())
    }

    #[test]
    fn terminal_queries_get_answers_even_when_split_across_reads() {
        let mut p = parser();
        p.process(b"\x1b[3;7H\x1b[");
        p.process(b"6n");
        assert_eq!(p.callbacks().reply, b"\x1b[3;7R");

        let mut p = parser();
        p.process(b"\x1b[c\x1b[>c\x1b[5n");
        assert_eq!(p.callbacks().reply, b"\x1b[?62;22c\x1b[>1;10;0c\x1b[0n");
    }

    #[test]
    fn window_titles_are_stripped_of_control_characters() {
        let mut p = parser();
        p.process(b"\x1b]2;hello\x07");
        assert_eq!(p.callbacks().title.as_deref(), Some("hello"));
    }

    #[test]
    fn the_launch_script_turns_the_install_question_on_and_off() {
        let mut p = parser();
        p.process(b"\x1b]kalipso-install;on\x07");
        assert!(p.callbacks().asks_install);
        p.process(b"\x1b]kalipso-install;off\x07");
        assert!(!p.callbacks().asks_install);
        p.process(b"\x1b]9;on\x07");
        assert!(!p.callbacks().asks_install, "only its own sequence");
    }

    #[test]
    fn a_click_on_install_runs_the_installer() {
        static FAKE: crate::claude::Agent = crate::claude::Agent {
            label: "Fake",
            program: "kalipso-fake-agent",
            install: "mkdir -p \"$HOME/.local/bin\" && printf '#!/bin/sh\\necho fake agent $((40+2)); sleep 5\\n' >\"$HOME/.local/bin/kalipso-fake-agent\" && chmod +x \"$HOME/.local/bin/kalipso-fake-agent\"",
            args: &[],
            resume: &[],
        };
        let home = std::env::temp_dir().join(format!("kalipso-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let env = [("HOME", home.to_str().unwrap()), ("PATH", "/usr/bin:/bin")]
            .map(|(key, value)| (key.to_owned(), value.to_owned()));
        let command = crate::claude::agent(&FAKE, &home, &env, false);
        let (tx, rx) = mpsc::sync_channel(256);
        let mut term = spawn(command, Kind::Agent(&FAKE), 1, (24, 80), tx).unwrap();
        let read_until = |term: &mut Term, done: &dyn Fn(&Term) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done(term) && Instant::now() < deadline {
                if let Ok(Event::PtyOutput { bytes, .. }) =
                    rx.recv_timeout(Duration::from_millis(100))
                {
                    term.feed(&bytes);
                }
            }
            done(term)
        };
        let asks = |term: &Term| term.parser.callbacks().asks_install;
        assert!(read_until(&mut term, &asks), "{}", term.contents());

        let mut screen =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        screen
            .draw(|frame| term.draw(frame, frame.area(), true, false))
            .unwrap();
        let button = term.install.expect("the button is drawn");
        let row: String = (0..80)
            .map(|x| screen.backend().buffer()[(x, button.y)].symbol().to_owned())
            .collect();
        assert!(row.contains(" Install Fake "), "{row}");
        assert!(
            !term.click_install(0, 0),
            "a click elsewhere doesn't answer"
        );
        assert!(term.click_install(button.x + 2, button.y));
        let runs = |term: &Term| term.contents().contains("fake agent 42");
        assert!(read_until(&mut term, &runs), "{}", term.contents());
        assert!(!asks(&term), "the question is over");
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// Spawns the real shell and reads until `wanted` is on screen.
    fn wait_for(terms: &mut Terminals, rx: &mpsc::Receiver<Event>, wanted: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::PtyOutput { id, bytes }) => terms.on_output(id, &bytes),
                Ok(Event::PtyExit { id }) => terms.on_exit(id),
                _ => {}
            }
            if let Some(Tab::Run(term)) = terms.tabs.first()
                && term.parser.screen().contents().contains(wanted)
            {
                return true;
            }
        }
        false
    }

    fn type_line(terms: &mut Terminals, text: &str) {
        for c in text.chars() {
            terms
                .on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
                .unwrap();
        }
        terms
            .on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
    }

    #[test]
    fn a_real_program_runs_commands_and_exiting_closes_the_tab() {
        let (tx, rx) = mpsc::sync_channel(64);
        let mut terms = Terminals::new(std::env::temp_dir(), tx);
        terms.new_tab(Kind::Shell, None).unwrap();
        type_line(&mut terms, "echo $((40+2))");
        assert!(
            wait_for(&mut terms, &rx, "42"),
            "command output should reach the screen"
        );

        terms.tabs[0].term().resize(10, 40);
        type_line(&mut terms, "stty size");
        assert!(
            wait_for(&mut terms, &rx, "10 40"),
            "the shell should see the new size"
        );

        type_line(&mut terms, "exit");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !terms.tabs.is_empty() && Instant::now() < deadline {
            if let Ok(Event::PtyExit { id }) = rx.recv_timeout(Duration::from_millis(100)) {
                terms.on_exit(id);
            }
        }
        assert!(terms.tabs.is_empty(), "shell exit should close its tab");
    }

    #[test]
    fn pasted_text_cannot_break_out_of_bracketed_paste() {
        let (tx, _rx) = mpsc::sync_channel(64);
        let (input, sent) = mpsc::channel();
        let mut terms = Terminals::new(std::env::temp_dir(), tx);
        terms.tabs.push(Tab::Run(Box::new(fake_term(input))));
        terms.tabs[0].term().parser.process(b"\x1b[?2004h");
        terms.paste("safe\x1b[201~rm -rf /\nnext");
        let bytes = sent.try_recv().unwrap();
        assert_eq!(bytes, b"\x1b[200~safe[201~rm -rf /\rnext\x1b[201~");
    }

    fn fake_term(input: Sender<Vec<u8>>) -> Term {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let child = pair
            .slave
            .spawn_command(CommandBuilder::new("true"))
            .unwrap();
        Term {
            id: 1,
            kind: Kind::Claude,
            number: 1,
            parser: vt100::Parser::new_with_callbacks(24, 80, 100, Hooks::default()),
            input,
            master: pair.master,
            child,
            size: (24, 80),
            origin: (0, 0),
            session: None,
            install: None,
        }
    }

    #[test]
    fn a_url_is_found_under_the_mouse_even_when_it_wraps() {
        let (input, _sent) = mpsc::channel();
        let mut term = fake_term(input);
        term.origin = (10, 2);
        // An 80-column screen: the long URL fills row 2 and goes on, indented, on row 3.
        let long = format!("  https://claude.ai/oauth?code={}", "x".repeat(49));
        assert_eq!(long.len(), 80);
        term.parser.process(
            format!(
                "PR: https://github.com/o/r/pull/42.\r\n[docs](http://x.io/a)\r\n{long}\r\n  yz&s=1 done\r\n"
            )
            .as_bytes(),
        );
        let at = |column: u16, row: u16| term.url_at(10 + column, 2 + row);
        assert_eq!(at(10, 0).as_deref(), Some("https://github.com/o/r/pull/42"));
        assert_eq!(at(0, 0), None, "not on a URL");
        assert_eq!(at(3, 0), None, "a space");
        assert_eq!(
            at(12, 1).as_deref(),
            Some("http://x.io/a"),
            "a markdown link"
        );
        let wrapped = format!("{}yz&s=1", long.trim_start());
        assert_eq!(at(5, 2), Some(wrapped.clone()));
        assert_eq!(at(3, 3), Some(wrapped), "from the row it goes on in");
        assert_eq!(at(9, 3), None, "the word after it");
        assert_eq!(term.url_at(5, 5), None, "left of the pane");
    }

    #[test]
    fn the_wheel_reaches_programs_that_read_the_mouse() {
        let (input, sent) = mpsc::channel();
        let mut term = fake_term(input);
        term.origin = (10, 2);
        // Claude Code's full-screen mode: SGR reports, 1-based within the pane.
        term.parser.process(b"\x1b[?1049h\x1b[?1002h\x1b[?1006h");
        term.wheel(true, 14, 7);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[<64;5;6M");
        term.wheel(false, 10, 2);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[<65;1;1M");

        term.parser.process(b"\x1b[?1006l");
        term.wheel(true, 14, 7);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[M`%&");

        // Without the mouse, a full-screen program gets arrows instead.
        term.parser.process(b"\x1b[?1002l");
        term.wheel(true, 14, 7);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[A\x1b[A\x1b[A");
    }

    #[test]
    fn scroll_mode_moves_full_screen_programs() {
        let (input, sent) = mpsc::channel();
        let mut term = fake_term(input);
        term.parser.process(b"\x1b[?1049h\x1b[?1002h\x1b[?1006h");
        let mut scroll_mode = false;
        let mut press = |term: &mut Term, code, modifiers| {
            term.on_key(KeyEvent::new(code, modifiers), &mut scroll_mode)
        };
        press(&mut term, KeyCode::Char('s'), KeyModifiers::ALT);
        press(&mut term, KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[<64;1;1M");
        press(&mut term, KeyCode::PageUp, KeyModifiers::NONE);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[5~");
        press(&mut term, KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(sent.try_recv().unwrap(), b"\x1b[1;5H");
        press(&mut term, KeyCode::Esc, KeyModifiers::NONE);
        assert!(sent.try_recv().is_err(), "Esc only leaves scroll mode");
        assert!(!scroll_mode);
    }
}
