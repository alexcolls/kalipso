use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use tui_term::widget::{Cursor, PseudoTerminal};

use crate::app::Event;
use crate::ui::widgets::{Clicks, TabHits, tab_line};

pub const MENU_HINTS: &str = "↑↓ choose  Enter, 1-9 or a-d start  Esc close  Shift+←→ tabs";
/// The keys that start each of Alt+T's choices, in order.
const MENU_KEYS: &str = "123456789abcd";
pub const SCROLL_HINTS: &str = "SCROLL MODE  ↑↓ PgUp/PgDn Home/End move  Esc leaves";

const SCROLLBACK: usize = 10_000;
const READ_CHUNK: usize = 8192;
/// The status records a tab keeps, as the Program Status Protocol asks at least.
const MAX_RECORDS: usize = 64;
/// Output this soon after a key is taken for its echo, not for work.
const ECHO: Duration = Duration::from_secs(1);
/// Output that goes on at least this long is taken for work, and that stops this long for done.
const MIN_BURST: Duration = Duration::from_secs(2);
const QUIET: Duration = Duration::from_secs(3);

/// What the program in a tab is doing, least pressing first: a tab shows the most pressing of
/// its records. Coding agents say it with the Program Status Protocol (OSC 7501), whose states
/// these are; `Blocked` waits on the user, for a permission, an answer or a login.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Done,
    Working,
    Error,
    Blocked,
}

/// What a tab in the Claude pane runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Shell,
    Claude,
    Agent(&'static crate::agents::claude::Agent),
}

impl Kind {
    /// In the order of Alt+T's menu.
    pub fn all() -> impl Iterator<Item = Kind> {
        let agents = crate::agents::claude::AGENTS.iter().map(Kind::Agent);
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
    /// The program's status records, by id, the last updated last.
    records: Vec<(String, Status)>,
    /// Whether the program speaks the Program Status Protocol: it asked or reported.
    speaks: bool,
}

impl Hooks {
    /// A status report, `state=working:id=a/b` and other keys, which replaces the record of its
    /// id. `state=clear` removes the record and those under it, or every record without an id.
    /// Without a state it isn't a report, and is ignored.
    fn report(&mut self, body: &[u8]) {
        let body = String::from_utf8_lossy(body);
        let (mut state, mut id) = (None, "");
        for pair in body.split(':') {
            match pair
                .split_once('=')
                .map(|(key, value)| (key.trim(), value.trim()))
            {
                Some(("state", value)) => state = Some(value),
                Some(("id", value)) => id = value,
                _ => {}
            }
        }
        let status = match state {
            Some("idle") => Status::Idle,
            Some("working") => Status::Working,
            Some("blocked") => Status::Blocked,
            Some("done") => Status::Done,
            Some("error") => Status::Error,
            Some("clear") if id.is_empty() => {
                self.speaks = true;
                self.records.clear();
                return;
            }
            Some("clear") => {
                self.speaks = true;
                let under = format!("{id}/");
                (self.records).retain(|(record, _)| record != id && !record.starts_with(&under));
                return;
            }
            _ => return,
        };
        self.speaks = true;
        self.records.retain(|(record, _)| record != id);
        self.records.push((id.to_owned(), status));
        if self.records.len() > MAX_RECORDS {
            self.records.remove(0);
        }
    }
}

impl vt100::Callbacks for Hooks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let text = String::from_utf8_lossy(title);
        self.title = Some(text.chars().filter(|c| !c.is_control()).take(24).collect());
    }

    /// The launch script's own sequence, on while it waits to hear whether to install, and the
    /// Program Status Protocol's.
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        match params {
            [b"kalipso-install", state] => self.asks_install = *state == b"on",
            // Asks whether reports are taken. The answer goes before that to the device
            // attributes query sent next, whose answer coming first would mean no.
            [b"7501", b"?"] => {
                self.speaks = true;
                self.reply.extend(b"\x1b]7501;?\x1b\\");
            }
            [b"7501", body] => self.report(body),
            _ => {}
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
    /// The name it was given, in place of the program's title.
    name: Option<String>,
    /// Where the Install button was drawn, while the launch script asks.
    install: Option<Rect>,
    /// For a guess at what an agent that doesn't say is doing: when a key was last sent, none
    /// before the first, when output last came, when the output that may be work began, and the
    /// guess.
    last_key: Option<Instant>,
    last_output: Instant,
    burst: Option<Instant>,
    guess: Status,
}

impl Drop for Term {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Term {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The folder the program in the foreground works in: a shell's after its last `cd`.
    pub fn cwd(&self) -> Option<PathBuf> {
        let pid = (self.master.process_group_leader())
            .or_else(|| self.child.process_id().map(|pid| pid as i32))?;
        if let Ok(dir) = std::fs::read_link(format!("/proc/{pid}/cwd")) {
            return Some(dir);
        }
        // macOS has no /proc. Its lsof is in /usr/sbin, which a PATH can leave out.
        let out = Command::new("/usr/sbin/lsof")
            .args(["-a", "-d", "cwd", "-Fn", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        let dir = text.lines().find_map(|line| line.strip_prefix('n'))?;
        Some(PathBuf::from(dir))
    }

    /// What the program is doing: as it says, or else, for a coding agent, as its output
    /// suggests.
    pub fn status(&self) -> Status {
        let hooks = self.parser.callbacks();
        if hooks.speaks {
            hooks
                .records
                .iter()
                .map(|(_, status)| *status)
                .max()
                .unwrap_or_default()
        } else {
            self.guess
        }
    }

    /// Whether its status is guessed: an agent's that doesn't say it.
    fn guesses(&self) -> bool {
        matches!(self.kind, Kind::Claude | Kind::Agent(_)) && !self.parser.callbacks().speaks
    }

    /// The user typed in the tab, so what the program finished has been seen.
    fn seen(&mut self) {
        self.last_key = Some(Instant::now());
        let records = &mut self.parser.callbacks_mut().records;
        records.retain(|(_, status)| !matches!(status, Status::Done | Status::Error));
        if self.guess == Status::Done {
            self.guess = Status::Idle;
        }
    }

    /// Brings the guess up to `now`: output that went on for `MIN_BURST` is work while it goes
    /// on, and done once it has stopped for `QUIET`. Returns whether the guess changed.
    /// ponytail: output is all there is to go on, so a question goes unseen, and an agent that
    /// animates while it waits looks busy. Each agent that sends OSC 7501 is exact instead.
    pub fn tick(&mut self, now: Instant) -> bool {
        let before = self.guess;
        if let Some(start) = self.burst {
            let long = self.last_output.duration_since(start) >= MIN_BURST;
            if now.duration_since(self.last_output) >= QUIET {
                self.burst = None;
                if long {
                    self.guess = Status::Done;
                }
            } else if long {
                self.guess = Status::Working;
            }
        }
        self.guess != before
    }

    /// Output at `now`. From an agent that doesn't say what it's doing, it may be work: once the
    /// user has typed, as there's no task before, and long enough after a key not to be its echo.
    fn output(&mut self, now: Instant) {
        if self.guesses() {
            self.tick(now); // A burst that ended before this output began is done first.
            if self
                .last_key
                .is_some_and(|key| now.duration_since(key) > ECHO)
            {
                self.burst.get_or_insert(now);
            }
        }
        self.last_output = now;
    }

    /// Types `text` into the program as if from the keyboard, unlike `paste`.
    pub fn type_text(&mut self, text: &str) {
        self.send(text.as_bytes().to_vec());
    }

    #[cfg(test)]
    pub fn contents(&self) -> String {
        self.parser.screen().contents()
    }

    /// The name the tab was given, or else the program's title, or else what it runs.
    fn label(&self) -> String {
        match self
            .name
            .as_ref()
            .or(self.parser.callbacks().title.as_ref())
        {
            Some(title) if !title.is_empty() => title.clone(),
            _ => self.kind.name().to_owned(),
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
        self.seen();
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
        self.seen();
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
        self.output(Instant::now());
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
            // The user's login shell, with the git branch in its prompt.
            let mut command = CommandBuilder::new_default_prog();
            command.cwd(root);
            for (key, value) in env {
                command.env(key, value);
            }
            crate::panes::shell::hook(&mut command);
            command
        }
        Kind::Claude => crate::agents::claude::launch(root, env, claude, conversation, prompt),
        Kind::Agent(agent) => crate::agents::claude::agent(agent, root, env, resume_last),
    }
}

/// A shell that starts in `dir`, on its own rather than in a Terminal pane: the welcome's.
pub fn shell_in(dir: &Path, tx: SyncSender<Event>) -> Result<Term, String> {
    let command = program(Kind::Shell, dir, &[], ("", ""), ("", false), false, None);
    spawn(command, Kind::Shell, 1, (24, 80), tx)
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
        name: None,
        install: None,
        last_key: None,
        last_output: Instant::now(),
        burst: None,
        guess: Status::Idle,
    })
}

/// Opens `url`, or a folder, with the system's default app. Not in tests.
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
    /// The tab's `place` in the row, counted from 1 as Alt+1…9 count, so tabs that share a label
    /// can be told apart and the numbers close up as tabs open, close and move. Then its label.
    fn title(&self, place: usize) -> String {
        match self {
            Tab::Menu { .. } => format!("{place} new"),
            Tab::Run(term) => format!("{place} {}", term.label()),
        }
    }

    /// The number it was opened with, which stays as it moves.
    fn number(&self) -> u64 {
        match self {
            Tab::Menu { number, .. } => *number,
            Tab::Run(term) => term.number,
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

/// A tab as a session saves it: what it runs, a Claude tab's conversation, and its name.
pub type Saved = (Kind, Option<String>, Option<String>);

/// A tab that runs a program, as the Skills popover lists it.
pub struct Running {
    pub number: u64,
    pub title: String,
    pub kind: Kind,
    /// A Claude tab's conversation id.
    pub session: Option<String>,
    pub active: bool,
}

/// The pane split in two, one tab above the other: the tab each half shows, by number, and the
/// half the active tab is in, 0 above and 1 below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Split {
    tabs: [u64; 2],
    focus: usize,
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
    /// The tab the left button went down on, which a release on another tab moves there.
    pub dragging: Option<usize>,
    /// The tabs clicked, for a double click to rename one.
    clicks: Clicks<usize>,
    /// Where the menu's choices were drawn, for clicks.
    choices: TabHits,
    /// Added to each new tab's environment.
    pub env: Vec<(String, String)>,
    /// The conversation the next Claude tab continues, as after an update.
    pub resume: Option<String>,
    /// The agents whose next tab picks up its last session, while reopening saved tabs.
    resume_last: Vec<&'static crate::agents::claude::Agent>,
    /// The model and effort new Claude tabs start with.
    pub model: String,
    pub effort: String,
    /// The tabs that closed, the last last, for Alt+Shift+T: each as a session saves it, and a
    /// terminal's folder when it could still be read.
    closed: Vec<(Saved, Option<PathBuf>)>,
    /// The pane split in two, while it is, and where each half was drawn, for the mouse.
    split: Option<Split>,
    halves: Option<[Rect; 2]>,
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
            dragging: None,
            clicks: Clicks::default(),
            choices: TabHits::default(),
            env: Vec::new(),
            resume: None,
            resume_last: Vec::new(),
            model: crate::agents::claude::DEFAULT.0.to_owned(),
            effort: crate::agents::claude::DEFAULT.1.to_owned(),
            closed: Vec::new(),
            split: None,
            halves: None,
        }
    }

    /// Opens a tab running `kind`. A Claude tab gets `prompt` as its first message.
    pub fn new_tab(&mut self, kind: Kind, prompt: Option<&str>) -> Result<(), String> {
        let term = self.start(kind, self.next_number, prompt, None)?;
        self.push(term);
        Ok(())
    }

    /// Opens a terminal tab whose shell starts in `dir`.
    pub fn new_shell_in(&mut self, dir: &Path) -> Result<(), String> {
        let term = self.shell_in(dir)?;
        self.push(term);
        Ok(())
    }

    /// A shell that starts in `dir`, for a tab or the Project popover.
    pub fn shell_in(&self, dir: &Path) -> Result<Term, String> {
        let claude = (self.model.as_str(), self.effort.as_str());
        let command = program(
            Kind::Shell,
            dir,
            &self.env,
            claude,
            ("", false),
            false,
            None,
        );
        spawn(
            command,
            Kind::Shell,
            self.next_number,
            self.last_size,
            self.tx.clone(),
        )
    }

    fn push(&mut self, term: Term) {
        self.next_number += 1;
        self.tabs.push(Tab::Run(Box::new(term)));
        self.active = self.tabs.len() - 1;
        self.scroll_mode = false;
        self.follow();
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
        self.follow();
    }

    /// Alt+-: splits the pane in two, the active tab above and a new one below that asks what
    /// to run, as Alt+T's does. Again, the pane shows one tab again, and both stay open.
    pub fn toggle_split(&mut self) {
        if self.split.take().is_some() {
            return;
        }
        let above = self.tabs.get(self.active).map(Tab::number);
        self.new_menu();
        if let Some(above) = above {
            let below = self.tabs[self.active].number();
            self.split = Some(Split {
                tabs: [above, below],
                focus: 1,
            });
        }
    }

    /// The split as it stands with the tabs now: the active tab in one of its halves, and a tab
    /// picked that neither shows in the focused half, in place of the one there. None once a
    /// tab it showed has closed, which makes the pane whole again.
    fn arranged(&self) -> Option<Split> {
        let mut split = self.split?;
        let open = |number: &u64| self.tabs.iter().any(|tab| tab.number() == *number);
        if !split.tabs.iter().all(open) {
            return None;
        }
        let active = self.tabs.get(self.active)?.number();
        match split.tabs.iter().position(|&number| number == active) {
            Some(half) => split.focus = half,
            None => split.tabs[split.focus] = active,
        }
        Some(split)
    }

    fn follow(&mut self) {
        // A tab a half showed has closed: the other half's tab fills the pane, with the focus.
        if let Some(split) = self.split
            && let [Some(index), None] | [None, Some(index)] =
                split.tabs.map(|number| self.index_of(number))
        {
            self.active = index;
        }
        self.split = self.arranged();
    }

    /// The half the active tab is in, `above` or `below`, while the pane is split.
    pub fn half(&self) -> Option<&'static str> {
        self.arranged().map(|split| ["above", "below"][split.focus])
    }

    /// Alt+↑ / Alt+↓: the tab in the half above or below, while the pane is split.
    pub fn climb(&mut self, up: bool) {
        self.follow();
        if let Some(split) = self.split {
            self.show(split.tabs[usize::from(!up)]);
        }
    }

    fn index_of(&self, number: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.number() == number)
    }

    /// The tab under `column`, `row`: the one in the half there while split, or else the active
    /// one.
    fn under(&self, column: u16, row: u16) -> usize {
        let half = (self.split.zip(self.halves)).and_then(|(split, halves)| {
            let at = (halves.iter()).position(|half| half.contains((column, row).into()))?;
            self.index_of(split.tabs[at])
        });
        half.unwrap_or(self.active)
    }

    /// Makes the tab under `column`, `row` the active one: the other half's, while split.
    pub fn activate_at(&mut self, column: u16, row: u16) {
        let under = self.under(column, row);
        if under != self.active {
            self.active = under;
            self.scroll_mode = false;
            self.follow();
        }
    }

    /// What the active tab runs, if it's a program and not the menu.
    pub fn active_kind(&self) -> Option<Kind> {
        match self.tabs.get(self.active)? {
            Tab::Run(term) => Some(term.kind),
            Tab::Menu { .. } => None,
        }
    }

    /// The folder the active tab's program works in.
    pub fn active_cwd(&self) -> Option<PathBuf> {
        match self.tabs.get(self.active)? {
            Tab::Run(term) => term.cwd(),
            Tab::Menu { .. } => None,
        }
    }

    /// Where the half under `column`, `row` was drawn, while the pane is split, for a drag that
    /// starts there to copy only that tab's text.
    pub fn half_at(&self, column: u16, row: u16) -> Option<Rect> {
        self.split?;
        (self.halves?.into_iter()).find(|half| half.contains((column, row).into()))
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
                .filter(|id| crate::agents::claude::is_id(id))
                .unwrap_or_else(crate::agents::claude::new_id)
        });
        let id = session.as_deref().unwrap_or_default();
        let claude_dir = crate::agents::ide::claude_dir();
        let resume = session.is_some()
            && crate::agents::claude::conversation(&claude_dir, &self.root, id).is_file();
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
    pub fn saved(&self) -> (Vec<Saved>, usize) {
        let mut active = 0;
        let mut tabs = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Tab::Run(term) = tab {
                if index == self.active {
                    active = tabs.len();
                }
                tabs.push((term.kind, term.session.clone(), term.name.clone()));
            }
        }
        (tabs, active)
    }

    /// The tabs that run a program, in order.
    pub fn programs(&self) -> Vec<Running> {
        (self.tabs.iter().enumerate())
            .filter_map(|(index, tab)| match tab {
                Tab::Run(term) => Some(Running {
                    number: term.number,
                    title: tab.title(index + 1),
                    kind: term.kind,
                    session: term.session.clone(),
                    active: index == self.active,
                }),
                Tab::Menu { .. } => None,
            })
            .collect()
    }

    /// How many tabs are blocked, working, done and failed, for the window's tab.
    pub fn statuses(&self) -> [usize; 4] {
        let mut counts = [0; 4];
        for tab in &self.tabs {
            if let Tab::Run(term) = tab {
                match term.status() {
                    Status::Blocked => counts[0] += 1,
                    Status::Working => counts[1] += 1,
                    Status::Done => counts[2] += 1,
                    Status::Error => counts[3] += 1,
                    Status::Idle => {}
                }
            }
        }
        counts
    }

    /// Brings the tabs' guesses up to `now`. Returns whether one changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for tab in &mut self.tabs {
            if let Tab::Run(term) = tab {
                changed |= term.tick(now);
            }
        }
        changed
    }

    /// Makes tab `number` the active one.
    pub fn show(&mut self, number: u64) {
        if let Some(index) = self.index_of(number) {
            self.active = index;
            self.scroll_mode = false;
            self.follow();
        }
    }

    /// Reopens tabs as `saved` gave them. Claude tabs resume their conversations, each other
    /// agent's first tab its last session, and terminals start afresh. Returns why one couldn't
    /// start.
    pub fn restore(&mut self, tabs: Vec<Saved>, active: usize) -> Option<String> {
        let mut error = None;
        self.resume_last = crate::agents::claude::AGENTS.iter().collect();
        for (kind, session, name) in tabs {
            match self.start(kind, self.next_number, None, session) {
                Ok(mut term) => {
                    term.name = name;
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
            if let Tab::Run(term) = self.tabs.remove(self.active) {
                let cwd = (term.kind == Kind::Shell).then(|| term.cwd()).flatten();
                self.keep_closed(&term, cwd);
            }
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.scroll_mode = false;
            self.follow();
        }
    }

    fn keep_closed(&mut self, term: &Term, cwd: Option<PathBuf>) {
        let saved = (term.kind, term.session.clone(), term.name.clone());
        self.closed.push((saved, cwd));
    }

    /// Alt+Shift+T: opens again the tab that closed last, with its name. A Claude tab resumes
    /// its conversation, and a terminal starts in its folder. Returns whether there was one,
    /// or why it couldn't start.
    pub fn reopen(&mut self) -> Result<bool, String> {
        let Some(((kind, session, name), cwd)) = self.closed.pop() else {
            return Ok(false);
        };
        let term = match cwd.filter(|dir| dir.is_dir()) {
            Some(dir) => self.shell_in(&dir),
            None => self.start(kind, self.next_number, None, session),
        };
        let mut term = term.map_err(|err| format!("Can't start {}: {err}", kind.label()))?;
        term.name = name;
        self.push(term);
        Ok(true)
    }

    /// Alt+Shift+D: a new tab like the active one, as Windows Terminal duplicates one: the same
    /// program, a terminal in the same folder, a Claude tab with a new conversation.
    pub fn duplicate(&mut self) -> Result<(), String> {
        let (kind, cwd) = match self.tabs.get(self.active) {
            Some(Tab::Run(term)) => (term.kind, term.cwd()),
            Some(Tab::Menu { .. }) => {
                self.new_menu();
                return Ok(());
            }
            None => return Ok(()),
        };
        match (kind, cwd) {
            (Kind::Shell, Some(dir)) => self.new_shell_in(&dir),
            _ => self.new_tab(kind, None),
        }
        .map_err(|err| format!("Can't start {}: {err}", kind.label()))
    }

    /// The tab at `column`, `row` in the last draw.
    pub fn tab_at(&self, column: u16, row: u16) -> Option<usize> {
        (self.hits.at(column, row)).filter(|&tab| tab < self.tabs.len())
    }

    pub fn cycle(&mut self, delta: isize) {
        if !self.tabs.is_empty() {
            let count = self.tabs.len() as isize;
            self.active = (self.active as isize + delta).rem_euclid(count) as usize;
            self.scroll_mode = false;
            self.follow();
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
            if let Tab::Run(term) = self.tabs.remove(index) {
                self.keep_closed(&term, None);
            }
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.scroll_mode = false;
            self.follow();
        }
    }

    /// Shift+←/→ switch tabs and Alt+- splits the pane. Every other key goes to the active tab,
    /// or picks in its menu.
    /// Returns why the picked program couldn't start.
    pub fn on_key(&mut self, key: KeyEvent) -> Result<(), String> {
        match (key.modifiers, key.code) {
            (KeyModifiers::SHIFT, KeyCode::Left) => self.cycle(-1),
            (KeyModifiers::SHIFT, KeyCode::Right) => self.cycle(1),
            (KeyModifiers::ALT, KeyCode::Char('-')) => self.toggle_split(),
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

    /// The URL at `column`, `row` of the window in the tab shown there, if there's one.
    pub fn url_at(&self, column: u16, row: u16) -> Option<String> {
        match self.tabs.get(self.under(column, row))? {
            Tab::Run(term) => term.url_at(column, row),
            Tab::Menu { .. } => None,
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active) {
            term.paste(text);
        }
    }

    /// Types `text` into the open tab, as from the keyboard, so a `\r` in it runs a command.
    pub fn type_text(&mut self, text: &str) {
        if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active) {
            term.type_text(text);
        }
    }

    /// Returns the number of a tab to rename, on a double click on it.
    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Result<Option<u64>, String> {
        // Not a tab closed since the last draw.
        let tab = (self.hits.at(mouse.column, mouse.row)).filter(|&tab| tab < self.tabs.len());
        if let MouseEventKind::Down(_) = mouse.kind {
            self.dragging = None;
        }
        if let Some(from) = self.dragging {
            match mouse.kind {
                MouseEventKind::Drag(_) => return Ok(None),
                MouseEventKind::Up(_) => {
                    self.dragging = None;
                    if let Some(to) = tab.filter(|&to| to != from && from < self.tabs.len()) {
                        let moved = self.tabs.remove(from);
                        self.tabs.insert(to, moved);
                        self.active = to;
                        self.follow();
                        self.clicks = Clicks::default(); // It knows its tab by place.
                    }
                    return Ok(None);
                }
                _ => {}
            }
        }
        if let MouseEventKind::Down(MouseButton::Left) = mouse.kind {
            if let Some(index) = tab {
                self.active = index;
                self.scroll_mode = false;
                self.follow();
                self.dragging = Some(index);
                return Ok(match &self.tabs[index] {
                    Tab::Run(term) if self.clicks.double(index) => Some(term.number),
                    _ => None,
                });
            }
            // A click in the other half goes to its tab.
            self.activate_at(mouse.column, mouse.row);
            if matches!(self.tabs.get(self.active), Some(Tab::Menu { .. }))
                && let Some(choice) = self.choices.at(mouse.column, mouse.row)
            {
                return self.pick(choice).map(|()| None);
            }
            if let Some(Tab::Run(term)) = self.tabs.get_mut(self.active)
                && term.click_install(mouse.column, mouse.row)
            {
                return Ok(None);
            }
        }
        let under = self.under(mouse.column, mouse.row);
        if let Some(Tab::Run(term)) = self.tabs.get_mut(under) {
            match mouse.kind {
                MouseEventKind::ScrollUp => term.wheel(true, mouse.column, mouse.row),
                MouseEventKind::ScrollDown => term.wheel(false, mouse.column, mouse.row),
                _ => {}
            }
        }
        Ok(None)
    }

    /// Names tab `number`, or with an empty `name` gives it back the program's title.
    pub fn rename(&mut self, number: u64, name: &str) {
        for tab in &mut self.tabs {
            if let Tab::Run(term) = tab
                && term.number == number
            {
                term.name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
            }
        }
    }

    /// The name tab `number` was given, or else its program's title, without its place.
    pub fn name(&self, number: u64) -> Option<String> {
        self.tabs.iter().find_map(|tab| match tab {
            Tab::Run(term) if term.number == number => Some(term.label()),
            _ => None,
        })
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
            .style(Style::new().fg(crate::ui::theme::MUTED));
            frame.render_widget(hint, area);
            return error;
        }
        let titles: Vec<String> = (self.tabs.iter().enumerate())
            .map(|(index, tab)| tab.title(index + 1))
            .collect();
        let marks: Vec<Span<'static>> = (self.tabs.iter())
            .map(|tab| match tab {
                Tab::Run(term) => mark(term.status()),
                Tab::Menu { .. } => Span::raw(""),
            })
            .collect();
        let (tabs, hits) = tab_line(&titles, &marks, self.active, area);
        self.hits = hits;
        frame.render_widget(Paragraph::new(tabs), Rect { height: 1, ..area });

        self.choices = TabHits::default();
        self.follow();
        // Too short to split, it shows the active tab alone.
        self.halves = self.split.filter(|_| body.height >= 3).map(|split| {
            let above = (body.height - 1) / 2;
            let top = Rect {
                height: above,
                ..body
            };
            let rule = Rect {
                y: body.y + above,
                height: 1,
                ..body
            };
            let bottom = Rect {
                y: rule.y + 1,
                height: body.height - above - 1,
                ..body
            };
            let halves = [top, bottom];
            self.last_size = (halves[split.focus].height, body.width);
            let color = if focused {
                crate::ui::theme::accent()
            } else {
                Color::DarkGray
            };
            let line = "─".repeat(body.width as usize);
            frame.render_widget(Paragraph::new(line).style(Style::new().fg(color)), rule);
            halves
        });
        match (self.split, self.halves) {
            (Some(split), Some(halves)) => {
                for (half, area) in halves.into_iter().enumerate() {
                    if let Some(index) = self.index_of(split.tabs[half]) {
                        self.draw_tab(frame, index, area, focused && half == split.focus);
                    }
                }
            }
            _ => self.draw_tab(frame, self.active, body, focused),
        }
        error
    }

    /// Draws tab `index` into `area`: its program, or its menu.
    fn draw_tab(&mut self, frame: &mut Frame, index: usize, area: Rect, focused: bool) {
        let scroll_mode = self.scroll_mode && index == self.active;
        match &mut self.tabs[index] {
            Tab::Run(term) => term.draw(frame, area, focused, scroll_mode),
            // Each half's menu, for a click in it, which goes to its tab first.
            Tab::Menu { selected, .. } => {
                (self.choices.0).extend(draw_menu(frame, area, *selected).0);
            }
        }
    }
}

/// The icon at the end of a tab for what its program is doing: working, waiting on the user,
/// done or failed.
pub fn mark(status: Status) -> Span<'static> {
    let (icon, style) = match status {
        Status::Idle => return Span::raw(""),
        Status::Working => ("●", Style::new().fg(crate::ui::theme::accent())),
        Status::Blocked => (
            "?",
            (Style::new().fg(Color::Black).bg(Color::Yellow)).add_modifier(Modifier::BOLD),
        ),
        Status::Done => ("✓", Style::new().fg(crate::ui::theme::RISE)),
        Status::Error => ("✗", Style::new().fg(crate::ui::theme::FALL)),
    };
    Span::styled(icon, style)
}

/// The menu's chosen row and the Install button.
pub fn button_style() -> Style {
    (Style::new().bg(crate::ui::theme::accent()).fg(Color::Black)).add_modifier(Modifier::BOLD)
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
        // Words go as VS Code's terminal sends them: Ctrl+W back, Alt+D forward. Claude Code and
        // the shells take those, but a plain Backspace or Delete for 0x08 and CSI 3;5~.
        KeyCode::Backspace if ctrl => with_alt(vec![0x17]),
        KeyCode::Backspace => with_alt(vec![0x7f]),
        KeyCode::Esc => with_alt(vec![0x1b]),
        KeyCode::Up => csi_letter('A'),
        KeyCode::Down => csi_letter('B'),
        KeyCode::Right => csi_letter('C'),
        KeyCode::Left => csi_letter('D'),
        KeyCode::Home => csi_letter('H'),
        KeyCode::End => csi_letter('F'),
        KeyCode::Insert => csi_tilde(2),
        KeyCode::Delete if ctrl && !shift => with_alt(b"\x1bd".to_vec()),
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
#[path = "../../tests/unit/term.rs"]
mod tests;
