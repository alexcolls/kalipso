mod app;

/// Claude Code and the other coding agents: their table, Ctrl+K, the IDE link and skills.
mod agents {
    pub mod assist;
    pub mod claude;
    pub mod ide;
    pub mod skills;
}
/// The footer's popovers: quotes, Stats, and Kalipso's version and updates.
mod footer {
    pub mod market;
    pub mod stats;
    pub mod update;
}
/// The panes: Explorer, Editor with its previews, and Terminal with its shells' prompt.
mod panes {
    pub mod editor;
    pub mod files;
    pub mod markdown;
    pub mod media;
    pub mod shell;
    pub mod term;
}
/// What belongs to the open project: language servers, search, its session and its tasks.
mod project {
    pub mod lsp;
    pub mod search;
    pub mod session;
    pub mod tasks;
}
/// git: read-only snapshots, the Changes and History tabs' actions, and the branch graph.
mod repo {
    pub mod changes;
    pub mod git;
    pub mod graph;
}
/// Drawing shared by the panes: commands and keys, popups, themes, the welcome and widgets.
mod ui {
    pub mod commands;
    pub mod modal;
    pub mod theme;
    pub mod welcome;
    pub mod widgets;
}

#[cfg(test)]
#[path = "../tests/unit/support.rs"]
mod test_support;

use std::io::{self, IsTerminal, stdout};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::SetTitle;

use agents::{claude, ide};
use app::{App, Event};
use footer::{market, stats, update};
use panes::{editor, media, shell};
use project::{lsp, session};
use ui::theme;
use ui::welcome::{self, Choice};

/// Tells terminals that support it (WezTerm) that Kalipso is running, so a config can
/// pass Alt+arrows and Alt+1-4 through to us. The value is base64 for "1". See README.
const USER_VAR_SET: &str = "\x1b]1337;SetUserVar=KALIPSO=MQ==\x07";
/// Also clears what the Kalipso window's tab record reads, see `desktop/kalipso.lua`, and what
/// its agents were doing, for the project's tab.
const USER_VAR_CLEAR: &str = concat!(
    "\x1b]1337;SetUserVar=KALIPSO=\x07",
    "\x1b]1337;SetUserVar=KALIPSO_ROOT=\x07",
    "\x1b]1337;SetUserVar=KALIPSO_UNSAVED=\x07",
    "\x1b]1337;SetUserVar=KALIPSO_AGENTS=\x07",
    "\x1b]1337;SetUserVar=KALIPSO_TABS=\x07",
);
/// Set by the Kalipso window for a second tab on a project, as a duplicate: see `App::fresh`.
const FRESH_VAR: &str = "KALIPSO_FRESH";
/// Saves the terminal's title, and puts it back, where the terminal keeps a stack of them.
const TITLE_PUSH: &str = "\x1b[22;0t";
const TITLE_POP: &str = "\x1b[23;0t";

const FRAME: Duration = Duration::from_millis(16);
/// How long one batch may drain events before a frame gets a chance to draw.
const DRAIN_BUDGET: Duration = Duration::from_millis(8);
/// Bounded so a flood like `yes` blocks the reader instead of growing memory. Keys wait
/// behind whatever is queued, so this also caps input lag during a flood.
const CHANNEL_SIZE: usize = 32;

fn main() -> ExitCode {
    // The Kalipso window's shells start through here, for the git branch in their prompt.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--shell")
    {
        eprintln!("kalipso-cli: {}", shell::login());
        return ExitCode::FAILURE;
    }
    let resume = std::env::var_os(update::CONTINUE_VAR).is_some();
    let welcome = std::env::var_os(welcome::VAR).is_some();
    let fresh = std::env::var_os(FRESH_VAR).is_some();
    // SAFETY: no other thread has started yet. Removed so programs started from here don't pass
    // them on to a later Kalipso.
    unsafe {
        std::env::remove_var(update::CONTINUE_VAR);
        std::env::remove_var(welcome::VAR);
        std::env::remove_var(FRESH_VAR);
    }
    let arg = std::env::args().nth(1);
    let root = PathBuf::from(arg.as_deref().unwrap_or("."));
    let root = match root.canonicalize() {
        Ok(root) if root.is_dir() => root,
        _ => {
            eprintln!("usage: kalipso-cli [directory]");
            return ExitCode::from(2);
        }
    };
    // With no folder from home or `/`, as the app's icon starts it: the project worked in last,
    // or else the welcome. `None` is the welcome.
    let config = lsp::default_config_path();
    let start = if welcome {
        None
    } else if arg.is_none() && session::nowhere(&root) {
        session::recent(&config).into_iter().next()
    } else {
        Some(root)
    };
    if !stdout().is_terminal() {
        eprintln!("kalipso-cli must run in a terminal");
        return ExitCode::from(2);
    }

    let mut shell = false; // The welcome's Terminal, started once the terminal is released.
    let result = ratatui::run(|terminal| {
        // Wraps ratatui's hook, which leaves raw mode and the alternate screen. Only the main
        // thread's panic ends the app: another thread's would leave it running on a torn-down
        // screen. ponytail: that thread dies without a word; log it to a file if one ever needs
        // debugging. And this runs first, while still on the alternate screen, whose keyboard
        // flags are its own.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if thread::current().name() == Some("main") {
                let _ = release_terminal();
                hook(info);
            }
        }));
        execute!(
            stdout(),
            EnableMouseCapture,
            EnableBracketedPaste,
            // A paste while the window is unfocused is files dropped on it from elsewhere.
            EnableFocusChange,
            Print(USER_VAR_SET),
            Print(TITLE_PUSH),
            SetTitle("Kalipso")
        )?;
        // Where the terminal offers it (WezTerm with enable_kitty_keyboard, kitty, foot, Ghostty),
        // this tells Shift+Enter from Enter, so Shift+Enter can start a new line in Claude.
        // Asked before the input thread starts, which would otherwise take the answer.
        if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
            execute!(
                stdout(),
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?;
        }
        // Also asks the terminal, so before anything reads input: the welcome and the input thread.
        media::init();
        let root = match start {
            Some(root) => Ok(Some(Choice::Folder(root))),
            None => welcome::run(terminal, &config),
        };
        let result = match root {
            Ok(Some(Choice::Folder(root))) => {
                run(terminal, root.clone(), resume, fresh).map(|next| Some((root, next)))
            }
            Ok(Some(Choice::Terminal)) => {
                shell = true;
                Ok(None)
            }
            other => other.map(|_| None),
        };
        release_terminal()?;
        result
    });
    let result = result.and_then(|next| match next {
        Some((root, (Some(resume), _))) => Err(update::reopen(&root, resume)),
        Some((_, (None, Some(folder)))) => Err(welcome::reexec(folder.as_deref())),
        _ if shell => Err(welcome::shell()),
        _ => Ok(()),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kalipso-cli: {err}");
            ExitCode::FAILURE
        }
    }
}

fn release_terminal() -> io::Result<()> {
    if theme::THEMED.load(Ordering::Relaxed) {
        execute!(stdout(), Print(theme::RESET))?;
    }
    // Popping with nothing pushed is ignored, so this is safe either way.
    execute!(
        stdout(),
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
        DisableFocusChange,
        DisableMouseCapture,
        Print(USER_VAR_CLEAR),
        Print(TITLE_POP)
    )
}

/// Runs until the user quits, with Claude continuing its last conversation if `resume`, and with
/// no session restored or saved if `fresh` (a duplicated project tab). Returns
/// `App::reopen` and `App::switch`, to open an update, another folder or the welcome once the
/// terminal is released.
fn run(
    terminal: &mut ratatui::DefaultTerminal,
    root: PathBuf,
    resume: bool,
    fresh: bool,
) -> io::Result<(Option<bool>, Option<Option<PathBuf>>)> {
    let (tx, rx) = mpsc::sync_channel(CHANNEL_SIZE);

    let input_tx = tx.clone();
    thread::spawn(move || {
        while let Ok(event) = event::read() {
            if input_tx.send(Event::Input(event)).is_err() {
                break;
            }
        }
    });
    let tick_tx = tx.clone();
    thread::spawn(move || {
        while tick_tx.send(Event::Tick).is_ok() {
            thread::sleep(Duration::from_secs(1));
        }
    });

    thread::spawn(editor::syntax); // Slow to load, so have it ready before the first file opens.
    // The project's name for the window's tab, and its folder for WezTerm's splits, which open
    // where the program running is. Nothing here depends on the folder it started in.
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    // And the folder itself, for the Kalipso window to reopen this tab here next time.
    let folder = theme::user_var("KALIPSO_ROOT", &root.to_string_lossy());
    execute!(
        stdout(),
        SetTitle(name.unwrap_or_else(|| "Kalipso".into())),
        Print(folder)
    )?;
    let _ = std::env::set_current_dir(&root);
    let mut app = App::new(root, tx.clone());
    market::watch(tx.clone());
    stats::watch(tx.clone(), app.in_window);
    update::watch(tx); // After the settings say whether to.
    app.claude.resume = resume
        .then(|| claude::latest_conversation(&ide::claude_dir(), &app.root))
        .flatten();
    app.fresh = fresh;
    app.start_ide(); // Before any tab starts, for Claude's to connect.
    app.restore_session();
    let mut next_frame = Instant::now();
    loop {
        let first = if app.needs_draw {
            rx.recv_timeout(next_frame.saturating_duration_since(Instant::now()))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match first {
            Ok(event) => {
                app.handle(event);
                let budget = Instant::now() + DRAIN_BUDGET;
                while Instant::now() < budget {
                    let Ok(event) = rx.try_recv() else { break };
                    app.handle(event);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if app.should_quit {
            break;
        }
        if !app.to_terminal.is_empty() {
            execute!(stdout(), Print(std::mem::take(&mut app.to_terminal)))?;
            theme::THEMED.store(app.themed, Ordering::Relaxed);
        }
        if app.needs_draw && Instant::now() >= next_frame {
            // A blank frame first, so the next one sends every cell again. Not `terminal.clear()`:
            // it asks the terminal where its cursor is, and the input thread takes the answer.
            if app.repaint_all() {
                terminal
                    .draw(|frame| frame.render_widget(ratatui::widgets::Clear, frame.area()))?;
            }
            terminal.draw(|frame| app.draw(frame))?;
            app.needs_draw = false;
            next_frame = Instant::now() + FRAME;
        }
    }
    Ok((app.reopen, app.switch))
}
