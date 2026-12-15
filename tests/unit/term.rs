//! Unit tests for `src/panes/term.rs`. Compiled as its `tests` module through the `#[path]` there, so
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
    // Words, as Claude Code and the shells delete them.
    assert_eq!(key(KeyCode::Backspace, CTRL), [0x17]);
    assert_eq!(key(KeyCode::Delete, CTRL), b"\x1bd");
    assert_eq!(key(KeyCode::Delete, SHIFT), b"\x1b[3;2~");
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
    static FAKE: crate::agents::claude::Agent = crate::agents::claude::Agent {
        label: "Fake",
        program: "kalipso-fake-agent",
        install: "mkdir -p \"$HOME/.local/bin\" && printf '#!/bin/sh\\necho fake agent $((40+2)); sleep 5\\n' >\"$HOME/.local/bin/kalipso-fake-agent\" && chmod +x \"$HOME/.local/bin/kalipso-fake-agent\"",
        args: &[],
        resume: &[],
    };
    let home = crate::test_support::dir("term-install");
    let env = [("HOME", home.to_str().unwrap()), ("PATH", "/usr/bin:/bin")]
        .map(|(key, value)| (key.to_owned(), value.to_owned()));
    let command = crate::agents::claude::agent(&FAKE, &home, &env, false);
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
        name: None,
        install: None,
        last_key: None,
        last_output: Instant::now(),
        burst: None,
        guess: Status::Idle,
    }
}

#[test]
fn agents_hear_that_status_reports_are_taken_before_the_device_attributes() {
    let mut p = parser();
    p.process(b"\x1b]7501;?\x07\x1b[c");
    assert_eq!(p.callbacks().reply, b"\x1b]7501;?\x1b\\\x1b[?62;22c");
    assert!(p.callbacks().speaks);
}

#[test]
fn a_tab_shows_the_most_pressing_status_its_program_reports() {
    let (input, _sent) = mpsc::channel();
    let mut term = fake_term(input);
    assert_eq!(term.status(), Status::Idle);
    term.feed(b"\x1b]7501;state=working\x07");
    assert_eq!(term.status(), Status::Working);
    term.feed(b"\x1b]7501;state=blocked:kind=permission:msg=UnVuIGxz\x1b\\");
    assert_eq!(term.status(), Status::Blocked, "ended by ST too");
    term.feed(b"\x1b]7501;state=done\x07\x1b]7501;id=sub:state=blocked\x07");
    assert_eq!(
        term.status(),
        Status::Blocked,
        "a subagent waits while the rest is done"
    );
    term.feed(b"\x1b]7501;state=clear:id=sub\x07");
    assert_eq!(term.status(), Status::Done);
    term.feed(b"\x1b]7501;state=bogus\x07\x1b]7501;id=x\x07\x1b]7501;?no\x07");
    assert_eq!(term.status(), Status::Done, "not reports, so ignored");
    term.feed(b"\x1b]7501; id = a/b : state = error \x07");
    assert_eq!(term.status(), Status::Error);
    term.feed(b"\x1b]7501;state=clear:id=a\x07");
    assert_eq!(term.status(), Status::Done, "with the records under it");
    term.feed(b"\x1b]7501;id=c:state=working\x07\x1b]7501;state=clear\x07");
    assert_eq!(term.status(), Status::Idle, "a bare clear clears them all");
    for id in 0..100 {
        term.feed(format!("\x1b]7501;id={id}:state=working\x07").as_bytes());
    }
    assert_eq!(term.parser.callbacks().records.len(), MAX_RECORDS);
}

#[test]
fn typing_in_a_tab_sees_what_its_program_finished() {
    let (input, _sent) = mpsc::channel();
    let mut term = fake_term(input);
    term.feed(b"\x1b]7501;state=done\x07\x1b]7501;id=w:state=working\x07");
    let mut scroll_mode = false;
    term.on_key(
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
        &mut scroll_mode,
    );
    assert_eq!(term.status(), Status::Working, "only what's done is seen");
    term.feed(b"\x1b]7501;state=clear\x07\x1b]7501;state=error\x07");
    term.paste("x");
    assert_eq!(term.status(), Status::Idle);
}

#[test]
fn an_agent_that_does_not_say_is_guessed_from_its_output() {
    let (input, _sent) = mpsc::channel();
    let mut term = fake_term(input);
    assert!(term.guesses(), "a Claude tab, until it speaks");
    let start = Instant::now();
    let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
    term.output(at(0.1));
    term.output(at(3.0));
    assert!(
        !term.tick(at(9.0)),
        "no task before the user types: a logo shown on start isn't one"
    );
    term.last_key = Some(start);
    term.output(at(0.5));
    term.output(at(0.9));
    assert!(!term.tick(at(5.0)), "a key's echo isn't work");
    term.output(at(10.0));
    term.output(at(11.0));
    assert!(!term.tick(at(11.5)), "nor is a moment's output");
    term.output(at(12.5));
    assert!(term.tick(at(13.0)));
    assert_eq!(term.status(), Status::Working, "output that goes on is");
    assert!(!term.tick(at(15.0)), "still at work");
    assert!(term.tick(at(15.5)));
    assert_eq!(term.status(), Status::Done, "until it stops");
    term.output(at(20.0));
    assert!(!term.tick(at(25.0)));
    assert_eq!(term.status(), Status::Done, "a redraw leaves it done");
    let mut scroll_mode = false;
    term.on_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut scroll_mode,
    );
    assert_eq!(term.status(), Status::Idle, "seen");

    term.feed(b"\x1b]7501;?\x07");
    assert!(!term.guesses(), "it speaks for itself");
    term.kind = Kind::Shell;
    term.parser.callbacks_mut().speaks = false;
    assert!(!term.guesses(), "a shell's output is no agent's work");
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

#[test]
fn alt_minus_splits_the_pane_and_a_tab_picked_goes_in_the_focused_half() {
    let (tx, _rx) = mpsc::sync_channel(64);
    let mut terms = Terminals::new(std::env::temp_dir(), tx);
    terms.new_menu();
    terms.new_menu();
    terms.cycle(-1);
    let alt_minus = KeyEvent::new(KeyCode::Char('-'), KeyModifiers::ALT);
    terms.on_key(alt_minus).unwrap();
    assert_eq!(terms.tabs.len(), 3, "a new tab, below");
    let split = |tabs, focus| Some(Split { tabs, focus });
    assert_eq!(terms.split, split([1, 3], 1));
    assert_eq!(terms.half(), Some("below"));

    terms.climb(true);
    assert_eq!((terms.active, terms.half()), (0, Some("above")));
    terms.climb(true);
    assert_eq!(terms.active, 0, "nothing above the half above");
    // Tab 2, in neither half, takes the place of the focused half's.
    terms.cycle(1);
    assert_eq!(terms.split, split([2, 3], 0));
    terms.climb(false);
    assert_eq!(terms.tabs[terms.active].number(), 3);
    terms.new_menu();
    assert_eq!(
        terms.split,
        split([2, 4], 1),
        "a new tab opens in the focused half"
    );

    // Closing a tab the split shows makes the pane whole again, with the other half's tab.
    terms.close_tab();
    assert_eq!((terms.split, terms.half()), (None, None));
    assert_eq!(terms.tabs[terms.active].number(), 2);
    assert_eq!(terms.tabs.len(), 3);

    // Alt+- again puts the split away, and both tabs stay open.
    terms.on_key(alt_minus).unwrap();
    assert!(terms.half().is_some());
    terms.on_key(alt_minus).unwrap();
    assert_eq!((terms.split, terms.tabs.len()), (None, 4));
}

#[test]
fn each_half_draws_its_tab_and_the_mouse_goes_to_the_one_under_it() {
    let (tx, _rx) = mpsc::sync_channel(64);
    let (input, sent) = mpsc::channel();
    let mut terms = Terminals::new(std::env::temp_dir(), tx);
    terms.started = true;
    terms.tabs.push(Tab::Run(Box::new(fake_term(input))));
    terms.next_number = 2;
    terms.tabs[0]
        .term()
        .parser
        .process(b"above https://kalipso.sh");
    terms.toggle_split();

    let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(40, 12)).unwrap();
    let mut draw = |terms: &mut Terminals| {
        screen
            .draw(|frame| assert!(terms.draw(frame, frame.area(), true).is_none()))
            .unwrap();
        let buffer = screen.backend().buffer().clone();
        move |y: u16| -> String {
            (0..40)
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect()
        }
    };
    // The tab row, then 5 rows above, the rule, and 5 rows below.
    let row = draw(&mut terms);
    assert!(row(1).starts_with("above https://kalipso.sh"), "{}", row(1));
    assert_eq!(row(6), "─".repeat(40));
    assert!(row(7).contains("What should this tab run?"), "{}", row(7));
    assert_eq!(terms.tabs[0].term().size, (5, 40), "sized to its half");
    assert_eq!(terms.half_at(3, 2), Some(Rect::new(0, 1, 40, 5)));
    assert_eq!(terms.half_at(3, 6), None, "not on the rule");

    assert_eq!(terms.url_at(10, 1).as_deref(), Some("https://kalipso.sh"));
    let click = |column, row| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    // The wheel scrolls the tab under it, without moving the focus.
    terms.tabs[0]
        .term()
        .parser
        .process(b"\x1b[?1000h\x1b[?1006h");
    let wheel = MouseEvent {
        kind: MouseEventKind::ScrollUp,
        ..click(2, 3)
    };
    terms.on_mouse(wheel).unwrap();
    assert_eq!(sent.try_recv().unwrap(), b"\x1b[<64;3;3M");
    assert_eq!(terms.half(), Some("below"));

    terms.on_mouse(click(3, 2)).unwrap();
    assert_eq!((terms.active, terms.half()), (0, Some("above")));
    let row = draw(&mut terms);
    assert!(row(7).contains("What should this tab run?"), "{}", row(7));
    assert!(row(1).starts_with("above"), "each half keeps its tab");
}
