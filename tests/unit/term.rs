//! Unit tests for `src/term.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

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
            if let Ok(Event::PtyOutput { bytes, .. }) = rx.recv_timeout(Duration::from_millis(100))
            {
                term.feed(&bytes);
            }
        }
        done(term)
    };
    let asks = |term: &Term| term.parser.callbacks().asks_install;
    assert!(read_until(&mut term, &asks), "{}", term.contents());

    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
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
