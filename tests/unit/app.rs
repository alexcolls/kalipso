//! Unit tests for `src/app.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use crate::ui::modal::fuzzy_score;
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
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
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
    let input = json!({"old_file_path": pipe, "new_file_path": pipe, "new_file_contents": "x\n"});
    app.open_diff(1, json!({}), &input);
    assert_eq!(app.editor.doc().unwrap().title(), "pipe (proposed)");
}

#[test]
fn alt_arrows_walk_tabs_across_panes() {
    use Focus::*;
    // Files' 3 tabs, 2 open files, 2 terminal tabs.
    let tabs = [3, 2, 2];
    assert_eq!(walk(tabs, Files, 0, 1), (Files, 1));
    assert_eq!(
        walk(tabs, Files, 2, 1),
        (Editor, 0),
        "past History into the editor"
    );
    assert_eq!(walk(tabs, Editor, 1, 1), (Claude, 0));
    assert_eq!(
        walk(tabs, Claude, 0, -1),
        (Editor, 1),
        "the editor's last tab"
    );
    assert_eq!(
        walk(tabs, Claude, 1, 1),
        (Files, 0),
        "round to the Files tab"
    );
    assert_eq!(walk(tabs, Files, 0, -1), (Claude, 1));
    // A pane with no tabs is one stop.
    assert_eq!(walk([3, 0, 0], Files, 2, 1), (Editor, 0));
    assert_eq!(walk([3, 0, 0], Editor, 0, 1), (Claude, 0));
    assert_eq!(walk([3, 0, 0], Claude, 0, 1), (Files, 0));
}

fn test_app() -> App {
    let (tx, _rx) = mpsc::sync_channel(8);
    App::new(PathBuf::from("."), tx)
}

fn app_in(name: &str) -> (App, PathBuf) {
    let (app, dir, _events) = app_with_events(name);
    (app, dir)
}

/// An app in a fresh folder, with the events its background work sends.
fn app_with_events(name: &str) -> (App, PathBuf, mpsc::Receiver<Event>) {
    let dir = crate::test_support::dir(&format!("app-{name}"));
    let (tx, rx) = mpsc::sync_channel(8);
    (App::new(dir.clone(), tx), dir, rx)
}

/// Handles the app's events until a copy in the Files tab finishes.
fn wait_for_copy(app: &mut App, events: &mpsc::Receiver<Event>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let copied = matches!(event, Event::Copied { .. });
        app.handle(event);
        if copied {
            return;
        }
    }
    panic!("the copy didn't finish");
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
}

#[test]
fn rename_moves_the_open_buffer_and_delete_needs_confirmation() {
    let (mut app, dir) = app_in("rename");
    fs::write(dir.join("old.txt"), "text").unwrap();
    app.files.refresh();
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    app.set_focus(Focus::Files);

    type_text(&mut app, "r");
    type_text(&mut app, "new.txt");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.join("new.txt").is_file() && !dir.join("old.txt").exists());
    assert_eq!(
        app.editor.docs[0].path.as_deref(),
        Some(dir.join("new.txt").as_path())
    );

    type_text(&mut app, "d");
    assert!(
        matches!(&app.modal, Some(Modal::Confirm { title, .. }) if title == "Move new.txt to the Trash?")
    );
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(
        dir.join("new.txt").is_file(),
        "Enter and Esc must not confirm a delete"
    );
    type_text(&mut app, "dy");
    assert!(!dir.join("new.txt").exists());
}

#[test]
fn quit_and_close_ask_only_when_there_are_unsaved_changes() {
    let (mut app, _) = app_in("quit");
    app.set_focus(Focus::Editor);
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
}

#[test]
fn updates_are_offered_when_idle_with_nothing_unsaved_and_reopen_once_installed() {
    let (mut app, _) = app_in("update");
    let idle = |app: &mut App| (0..OFFER_UPDATE_WHEN_IDLE).for_each(|_| app.handle(Event::Tick));
    app.handle(Event::Update("v9.0.0".into()));
    app.set_focus(Focus::Editor);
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
}

#[test]
fn an_update_in_the_kalipso_window_closes_all_its_tabs_to_reopen_them() {
    let (mut app, _) = app_in("harbor");
    app.in_window = true;
    app.window_pane = Some(7);
    let record = session::window_file(&app.servers.config_path);
    let tabs = json!([
        {"pane": 3, "root": "/x/tides", "unsaved": true},
        {"pane": 7, "root": "/x/harbor"},
        {"pane": 9, "cwd": "/x"},
    ]);
    fs::write(&record, json!([{"active": 0, "tabs": tabs}]).to_string()).unwrap();
    app.handle(Event::Update("v9.0.0".into()));
    (0..OFFER_UPDATE_WHEN_IDLE).for_each(|_| app.handle(Event::Tick));
    let Some(Modal::Confirm { title, .. }) = &app.modal else {
        panic!("no offer");
    };
    assert_eq!(
        title,
        "Kalipso v9.0.0 is out. All 3 tabs will close and reopen. \
         Unsaved files in tides will be lost. Update and reopen?"
    );

    app.to_terminal.clear();
    app.modal = Some(Modal::Wait("Updating".into()));
    app.handle(Event::Installed(Ok(())));
    assert!(!app.should_quit, "the window closes it with the rest");
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_DO", "quit 1"));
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

/// A press and a release, as a terminal sends a click.
fn click(app: &mut App, at: (u16, u16)) {
    mouse(app, MouseEventKind::Down(MouseButton::Left), at);
    mouse(app, MouseEventKind::Up(MouseButton::Left), at);
}

fn mouse(app: &mut App, kind: MouseEventKind, (column, row): (u16, u16)) {
    app.handle(Event::Input(TermEvent::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })));
}

#[test]
fn terminal_tabs_are_numbered_by_place_as_they_open_and_close() {
    let mut app = test_app();
    screen_text(&mut app); // The first draw starts tab 1.
    app.claude.new_tab(Kind::Shell, None).unwrap();
    app.claude.new_tab(Kind::Shell, None).unwrap();
    app.set_focus(Focus::Claude);
    assert!(screen_text(&mut app).contains("3 terminal"));
    app.claude.active = 1;
    app.claude.close_tab();
    let screen = screen_text(&mut app);
    assert!(
        screen.contains("2 terminal") && !screen.contains("3 terminal"),
        "the tab after the closed one takes its number"
    );
    app.claude.new_tab(Kind::Shell, None).unwrap();
    let screen = screen_text(&mut app);
    assert!(
        screen.contains("3 terminal") && !screen.contains("4 terminal"),
        "a new tab takes the next place, not the next number ever used"
    );
}

#[test]
fn alt_t_opens_a_tab_that_asks_what_to_run_in_it_and_shift_arrows_switch_tabs() {
    use crate::panes::term::Tab;
    let mut app = test_app();
    screen_text(&mut app);
    assert_eq!(app.claude.tabs.len(), 1, "the pane starts with Claude");
    app.set_focus(Focus::Claude);
    press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
    assert!(app.modal.is_none(), "the new tab asks, not a popup");
    assert_eq!((app.claude.tabs.len(), app.claude.active), (2, 1));
    let screen = screen_text(&mut app);
    for text in [
        "2 new",
        "What should this tab run?",
        "1 Terminal",
        "3 Codex",
        "4 Antigravity CLI",
        "a Amp",
        "d Droid",
    ] {
        assert!(screen.contains(text), "{text}");
    }
    assert!(
        app.notice()
            .unwrap()
            .to_string()
            .contains("Enter, 1-9 or a-d")
    );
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

    press(&mut app, KeyCode::Char('t'), KeyModifiers::ALT);
    press(&mut app, KeyCode::Char('a'), KeyModifiers::NONE);
    let (tabs, active) = app.claude.saved();
    assert_eq!(
        tabs[active].0.name(),
        "amp",
        "a letter starts the tenth choice"
    );
}

#[test]
fn f1_lists_every_command_and_runs_the_one_picked() {
    let mut app = test_app();
    app.set_focus(Focus::Claude);
    press(&mut app, KeyCode::F(1), KeyModifiers::NONE);
    let Some(Modal::Pick { items, .. }) = &app.modal else {
        panic!("expected the commands")
    };
    let offered = commands::COMMANDS.iter().filter(|c| app.offers(c)).count();
    assert_eq!(items.len(), offered, "all but the window's own");
    assert!(offered < commands::COMMANDS.len());
    assert!(
        items
            .iter()
            .any(|item| item.contains("Close the focused tab") && item.ends_with("Alt+W"))
    );
    type_text(&mut app, "back into the previous pane");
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
    app.handle(Event::Quotes(app.timeframe, Some(some_quotes())));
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

    app.handle(Event::Quotes(app.timeframe, None));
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
    app.handle(Event::Quotes(app.timeframe, Some(some_quotes())));
    app.set_show_quotes(false);
    let footer = row_text(&render(&mut app, 220, 30), 29);
    assert!(!footer.contains("BTC"), "{footer}");
    app.set_show_quotes(true);
}

#[test]
fn the_ticker_opens_markets_where_a_quote_opens_its_page_and_quotes_turn_off() {
    let mut app = test_app();
    app.handle(Event::Quotes(app.timeframe, Some(some_quotes())));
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
            "BTC   48,111.61  ▼2.99%  Bitcoin in US dollars",
            "EUR      1.0850  ▲0.10%  EUR/USD",
            "SP500  7,258.07  0.00%   S&P 500 · closed",
        ]
    );
    app.quotes.push(market::quote("STOXX50", 5981.21, -2.28));
    let stoxx = app.markets_rows()[3].clone();
    assert!(
        stoxx.starts_with("STOXX50  5,981.21"),
        "a space before the price: {stoxx}"
    );
    app.quotes.pop();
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
    app.handle(Event::Quotes(app.timeframe, Some(moved)));
    assert!(screen_text(&mut app).contains("▲1.50%  Bitcoin"));
    app.handle(Event::Quotes(app.timeframe, None));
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
fn the_markets_tabs_pick_the_timeframe_of_the_changes() {
    let mut app = test_app();
    let label = |app: &App| market::TIMEFRAMES[app.timeframe].0;
    app.handle(Event::Quotes(app.timeframe, Some(some_quotes())));
    app.run_command(commands::popover_command(Popover::Markets));
    let screen = screen_text(&mut app);
    assert!(
        screen.contains(" H1  H4  D1  WK  MN  QT  ST  YR  Y3  Y5  Y10 "),
        "{screen}"
    );
    let week = find_on_screen(&mut app, "WK  MN");
    click(&mut app, week);
    assert_eq!(label(&app), "WK");
    assert_eq!(app.servers.config["market_timeframe"], "WK");
    assert!(
        screen_text(&mut app).contains("Loading quotes..."),
        "today's changes are gone"
    );
    app.handle(Event::Quotes(market::D1, Some(some_quotes())));
    assert!(
        screen_text(&mut app).contains("Loading quotes..."),
        "today's came too late"
    );
    let mut quotes = some_quotes();
    quotes[0].change = 12.5;
    app.handle(Event::Quotes(app.timeframe, Some(quotes)));
    assert!(screen_text(&mut app).contains("▲12.50%  Bitcoin"));

    press(&mut app, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(label(&app), "MN");
    app.handle(Event::Quotes(app.timeframe, Some(some_quotes())));
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    let footer = row_text(&render(&mut app, 220, 30), 29);
    assert!(footer.contains(" MN BTC 48,111.61 ▼2.99% "), "{footer}");
    for _ in 0..20 {
        app.step_tab(false);
    }
    assert_eq!(label(&app), "MN", "only in the Markets popover");
    app.run_command(commands::popover_command(Popover::Markets));
    for _ in 0..20 {
        press(&mut app, KeyCode::Left, KeyModifiers::NONE);
    }
    assert_eq!(label(&app), "H1", "it stops at the first");
}

#[test]
fn the_quote_under_the_mouse_in_markets_shows_its_chart_beside_it() {
    let mut app = test_app();
    let mut quotes = some_quotes();
    quotes[0].chart = vec![(0.0, 50_000.0), (1800.0, 47_000.0), (3600.0, 48_111.61)];
    quotes[1].chart = vec![(0.0, 1.08), (3600.0, 1.085)];
    app.handle(Event::Quotes(app.timeframe, Some(quotes)));
    app.run_command(commands::popover_command(Popover::Markets));
    let screen = screen_text(&mut app);
    assert!(
        screen.contains("Bitcoin in US dollars · D1 ▼2.99%"),
        "{screen}"
    );
    for label in ["50,000.00", "47,000.00", "1 h ago", "now"] {
        assert!(screen.contains(label), "{label}: {screen}");
    }
    assert!(
        screen
            .chars()
            .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)),
        "a line of braille dots"
    );

    let eur = find_on_screen(&mut app, "EUR      1.0850");
    mouse(&mut app, MouseEventKind::Moved, eur);
    let screen = screen_text(&mut app);
    assert!(screen.contains("EUR/USD · D1 ▲0.10%"), "{screen}");
    assert!(!screen.contains("Bitcoin in US dollars · D1"));
    press(&mut app, KeyCode::Right, KeyModifiers::NONE);
    let mut quotes = some_quotes();
    quotes[1].chart = vec![(0.0, 1.0), (7.0 * 86400.0, 1.085)];
    app.handle(Event::Quotes(app.timeframe, Some(quotes)));
    let screen = screen_text(&mut app);
    assert!(
        screen.contains("EUR/USD · WK ▲0.10%") && screen.contains("7 d ago"),
        "EUR stays picked through the switch: {screen}"
    );
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert!(
        !screen_text(&mut app).contains(" · WK "),
        "SP500 has no prices to draw"
    );
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert!(
        !screen_text(&mut app).contains(" · WK "),
        "nor does the setting"
    );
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
    app.handle(Event::Quotes(app.timeframe, Some(quotes)));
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
                        .filter(|&(_, kind)| commands::popover_command(kind).name == command.name)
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
    for width in [185, 200] {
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
    let style = |app: &mut App| render(app, 140, 40)[(theme_button.0 + 1, theme_button.1)].style();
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

    // It starts on the terminal's own colors. Moving tries the next theme out, the last one
    // above it, and Esc puts the saved colors back.
    press(&mut app, KeyCode::Up, KeyModifiers::NONE);
    let last = theme::THEMES[theme::THEMES.len() - 1].0;
    assert_eq!(app.to_terminal, theme::sequence(last).unwrap());
    assert!(app.themed);
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(app.modal.is_none());
    assert!(
        app.to_terminal
            .ends_with(&theme::sequence(theme::OWN).unwrap())
    );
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
    assert!(
        app.to_terminal
            .ends_with(&theme::sequence(theme::OWN).unwrap())
    );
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
    assert!(has("Editor: save") && has("Next tab, on into the next pane"));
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
        "the Explorer's . is remembered too"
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
fn the_stats_popover_has_machine_and_kalipso_tabs_of_small_charts() {
    let mut app = test_app();
    app.open_popover(Popover::Stats);
    assert!(screen_text(&mut app).contains(" Repo  Machine  Kalipso "));
    press(&mut app, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(app.stats_tab, stats::MACHINE);
    assert!(
        screen_text(&mut app).contains("Measuring..."),
        "until it's sampled"
    );

    let tile = |title, value: &str, lines: &[&str]| stats::Tile {
        title,
        value: value.into(),
        detail: "load 0.5".into(),
        history: vec![10, 50, 100],
        max: 100,
        lines: lines.iter().map(|line| line.to_string()).collect(),
    };
    app.handle(Event::Usage(stats::Usage {
        machine: vec![tile("CPU", "42%", &[]), tile("RAM", "61%", &[])],
        kalipso: vec![tile("Programs", "by RAM", &["wezterm-gui   512M"])],
    }));
    let screen = screen_text(&mut app);
    for wanted in [" CPU ", "42%", "load 0.5", " RAM ", "61%", "█"] {
        assert!(screen.contains(wanted), "{wanted}: {screen}");
    }
    assert!(!screen.contains("wezterm-gui"), "that's the Kalipso tab's");

    let kalipso = find_on_screen(&mut app, "Kalipso ");
    click(&mut app, kalipso);
    assert_eq!(app.stats_tab, stats::KALIPSO);
    let screen = screen_text(&mut app);
    assert!(screen.contains(" Programs ") && screen.contains("wezterm-gui   512M"));
    for _ in 0..5 {
        press(&mut app, KeyCode::Left, KeyModifiers::NONE);
    }
    assert_eq!(app.stats_tab, stats::REPO, "it stops at the first");
    assert!(
        screen_text(&mut app).contains("Problems"),
        "the Repo tab's rows"
    );
}

#[test]
fn a_message_clears_by_itself_after_a_few_seconds() {
    let mut app = test_app();
    app.open_url("https://example.com".into());
    assert_eq!(app.message.as_deref(), Some("Opening https://example.com"));
    for _ in 0..MESSAGE_SECONDS {
        app.handle(Event::Tick);
    }
    assert!(
        app.message.is_some(),
        "it shows for {MESSAGE_SECONDS} seconds"
    );
    app.message = Some("Something else".into());
    app.handle(Event::Tick);
    assert!(app.message.is_some(), "a new message starts over");
    for _ in 0..MESSAGE_SECONDS {
        app.handle(Event::Tick);
    }
    assert_eq!(app.message, None, "then it goes, without a key press");
}

#[test]
fn tab_line_keeps_the_active_tab_visible_when_crowded() {
    let titles: Vec<String> = (0..10).map(|i| format!("tab-number-{i}")).collect();
    let area = Rect::new(5, 2, 40, 1);
    let (line, hits) = tab_line(&titles, &[], 9, area);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(text.contains("tab-number-9"));
    assert!(!text.contains("tab-number-0"));
    assert!(text.starts_with('…') && !text.ends_with('…'), "{text}");
    assert_eq!(hits.at(5, 2), Some(7), "the … goes to the tab just before");
    assert_eq!(
        hits.at(6, 2),
        Some(8),
        "14-column tabs: only 8 and 9 fit in 40 columns, after the …"
    );
    assert_eq!(hits.at(5, 3), None);

    let (line, hits) = tab_line(&titles, &[], 0, area);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(
        text, " tab-number-0  tab-number-1 …",
        "the rest are cut off"
    );
    assert_eq!(hits.at(5 + 28, 2), Some(2));
}

#[test]
fn tab_line_puts_a_mark_after_its_title() {
    let titles = vec!["1 claude".to_owned(), "2 codex".to_owned()];
    let marks = [
        Span::styled("?", Style::new().fg(Color::Black).bg(Color::Yellow)),
        Span::styled("✓", Style::new().fg(Color::Green)),
    ];
    let (line, hits) = tab_line(&titles, &marks, 1, Rect::new(0, 0, 40, 1));
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, " 1 claude ?  2 codex ✓ ");
    assert_eq!(hits.at(11, 0), Some(0), "a mark is part of its tab");
    assert_eq!(hits.at(12, 0), Some(1));
    let style = |icon: &str| line.spans.iter().find(|s| s.content == icon).unwrap().style;
    assert_eq!(style("?").bg, Some(Color::Yellow));
    assert_eq!(
        style("✓").fg,
        Some(Color::Black),
        "the active tab's own colors"
    );
}

#[test]
fn the_window_hears_what_the_agents_are_doing() {
    let mut app = test_app();
    app.claude.new_tab(Kind::Shell, None).unwrap();
    let id = match &app.claude.tabs[0] {
        term::Tab::Run(term) => term.id(),
        term::Tab::Menu { .. } => unreachable!(),
    };
    let report = |state: &str| Event::PtyOutput {
        id,
        bytes: format!("\x1b]7501;state={state}\x07").into_bytes(),
    };
    app.handle(report("blocked"));
    assert!(
        !app.to_terminal.contains("KALIPSO_AGENTS"),
        "only to the Kalipso window"
    );

    app.in_window = true;
    app.handle(Event::Tick);
    assert!(
        app.to_terminal
            .contains(&theme::user_var("KALIPSO_AGENTS", "1 0 0 0"))
    );
    app.to_terminal.clear();
    app.handle(Event::Tick);
    assert!(
        !app.to_terminal.contains("KALIPSO_AGENTS"),
        "only when it changes"
    );
    app.handle(report("done"));
    assert_eq!(
        app.to_terminal,
        theme::user_var("KALIPSO_AGENTS", "0 0 1 0")
    );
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
    app.handle(alt(KeyCode::Left));
    assert!(!app.hide_files && app.focus == Focus::Files);
    app.focus = Focus::Claude;
    ctrl_b(&mut app);
    assert!(!app.hide_files, "Ctrl+B belongs to Claude in its pane");
}

#[test]
fn layouts_show_hidden_panes_end_a_zoom_and_the_default_resets_everything() {
    let mut app = test_app();
    app.focus = Focus::Claude;
    app.apply_setting(SHOW_TERMINAL);
    assert!(app.hide_claude);
    assert_eq!(app.focus, Focus::Editor, "focus leaves the hidden pane");
    press(&mut app, KeyCode::Char('b'), KeyModifiers::CONTROL);
    app.zoom = true;
    let (default, halves) = (LAYOUTS[0].0, LAYOUTS[3].0);
    assert_eq!(app.is_set(default), Some(false));

    app.apply_setting(halves);
    assert!(app.hide_files && !app.hide_claude && !app.zoom);
    assert_eq!(app.is_set(halves), Some(true));
    assert_eq!(app.is_set(default), Some(false));

    app.apply_setting(default);
    assert!(!app.hide_files && !app.hide_claude && !app.zoom);
    assert_eq!(
        (app.files_width, app.claude_width),
        saved_widths(&Value::Null)
    );
    assert_eq!(app.is_set(default), Some(true));
    screen_text(&mut app);
    assert!(!app.areas.files.is_empty() && !app.areas.claude.is_empty());
}

#[test]
fn alt_minus_splits_the_terminal_pane_and_alt_arrows_go_between_its_halves() {
    let mut app = test_app();
    screen_text(&mut app); // Its first tab starts.
    app.focus = Focus::Claude;
    app.in_window = true;
    app.to_terminal.clear();
    app.handle(alt(KeyCode::Char('-')));
    assert_eq!(app.claude.half(), Some("below"));
    assert_eq!(app.is_set(SPLIT_TERMINAL), Some(true));
    assert!(
        (app.to_terminal).contains("SetUserVar=KALIPSO_SPLIT=YmVsb3c=\x07"),
        "the window hears that Alt+↑ stays in Kalipso: {:?}",
        app.to_terminal
    );
    app.handle(alt(KeyCode::Up));
    assert_eq!((app.claude.active, app.claude.half()), (0, Some("above")));
    app.handle(alt(KeyCode::Down));
    assert_eq!(app.claude.half(), Some("below"));

    app.to_terminal.clear();
    app.focus = Focus::Editor;
    app.handle(alt(KeyCode::Up));
    assert_eq!(
        app.claude.half(),
        Some("below"),
        "only in the Terminal pane"
    );
    assert!((app.to_terminal).contains("KALIPSO_SPLIT=\x07"));

    app.open_popover(Popover::Layout);
    let Some(Modal::Pick { items, .. }) = app.modal.take() else {
        panic!("expected the Layout popover")
    };
    assert!(
        items.contains(&format!("{SPLIT_TERMINAL}  Alt+-")),
        "{items:?}"
    );
    app.run_command(commands::named(SPLIT_TERMINAL).unwrap());
    assert_eq!(app.focus, Focus::Claude);
    assert_eq!(app.is_set(SPLIT_TERMINAL), Some(false));
    assert_eq!(app.claude.tabs.len(), 2, "both tabs stay open");
}

#[test]
fn window_opacity_is_offered_in_the_kalipso_window_and_sent_to_it() {
    let mut app = test_app();
    let opacity_rows = |app: &mut App| {
        app.open_popover(Popover::Layout);
        let Some(Modal::Pick { items, .. }) = app.modal.take() else {
            panic!("expected the Layout popover")
        };
        items
            .into_iter()
            .filter(|item| item.starts_with(OPACITY))
            .count()
    };
    app.in_window = false;
    assert_eq!(opacity_rows(&mut app), 0, "other terminals can't change it");
    app.in_window = true;
    assert_eq!(opacity_rows(&mut app), OPACITIES.len());
    assert_eq!(app.is_set("Window opacity: 70% (default)"), Some(true));

    app.to_terminal.clear();
    app.apply_setting("Window opacity: 85%");
    assert_eq!(app.is_set("Window opacity: 85%"), Some(true));
    assert_eq!(app.servers.config["opacity"], 85);
    assert_eq!(
        app.to_terminal, "\x1b]1337;SetUserVar=KALIPSO_OPACITY=ODU=\x07",
        "base64 for 85"
    );
}

#[test]
fn alt_enter_s_full_screen_is_in_the_keys_and_layout_popovers_of_the_kalipso_window() {
    let mut app = test_app();
    let full = commands::named(FULL_SCREEN).unwrap();
    assert_eq!(full.keys, "Alt+Enter");
    let offers = |app: &mut App, popover| {
        app.open_popover(popover);
        let Some(Modal::Pick { items, .. }) = app.modal.take() else {
            panic!("expected a popover")
        };
        items.contains(&full.item())
    };
    app.in_window = false;
    assert!(
        !offers(&mut app, Popover::Keys),
        "another terminal's own key"
    );
    assert!(!offers(&mut app, Popover::Layout));
    app.in_window = true;
    assert!(offers(&mut app, Popover::Keys));
    assert!(offers(&mut app, Popover::Layout));

    app.to_terminal.clear();
    app.run_command(full);
    assert_eq!(
        app.to_terminal,
        theme::user_var("KALIPSO_DO", "fullscreen 1")
    );
}

#[test]
fn alt_numbers_pick_a_tab_in_the_focused_pane_and_alt_arrows_walk_on() {
    let mut app = test_app();
    app.handle(alt(KeyCode::Char('2')));
    assert_eq!((app.focus, app.left), (Focus::Files, CHANGES));
    app.handle(alt(KeyCode::Char('9')));
    assert_eq!(app.left, CHANGES, "no ninth tab: nothing happens");

    app.set_focus(Focus::Editor);
    app.handle(alt(KeyCode::Char('t')));
    app.handle(alt(KeyCode::Char('t')));
    app.handle(alt(KeyCode::Char('1')));
    assert_eq!((app.focus, app.editor.active), (Focus::Editor, 0));
    app.handle(alt(KeyCode::Right));
    assert_eq!((app.focus, app.editor.active), (Focus::Editor, 1));
    app.handle(alt(KeyCode::Right));
    assert_eq!(app.focus, Focus::Claude, "on past the editor's last tab");
    app.handle(alt(KeyCode::Right));
    assert_eq!(
        (app.focus, app.left),
        (Focus::Files, 0),
        "round to the Files tab"
    );
    app.handle(alt(KeyCode::Left));
    app.handle(alt(KeyCode::Left));
    assert_eq!(
        (app.focus, app.editor.active),
        (Focus::Editor, 1),
        "back into the editor's last tab"
    );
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
    for title in ["1 Explorer", "2 Editor", "3 Terminal"] {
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

    app.set_focus(Focus::Claude);
    press(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
    assert!(app.modal.is_none(), "Claude Code uses Alt+F");
    app.set_focus(Focus::Files);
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
    // Marks sit just left of the Explorer's right border.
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
}

#[test]
fn open_files_and_tabs_are_saved_as_they_change_and_reopened() {
    let (mut app, dir) = app_in("session");
    fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(dir.join("b.txt"), "b\n").unwrap();
    app.editor.open(&dir.join("a.txt")).unwrap();
    app.editor.go_to(2, |_| 3);
    app.editor.open_view("a diff".into(), "+x\n");
    app.editor.open(&dir.join("b.txt")).unwrap();
    let codex = Kind::all().find(|kind| kind.name() == "codex").unwrap();
    for kind in [Kind::Claude, Kind::Shell, codex] {
        app.claude.new_tab(kind, None).unwrap();
    }
    app.claude.cycle(-1);
    app.handle(Event::Tick);

    let path = session::file(&app.servers.config_path, &app.root);
    let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
    let saved = read();
    let id = saved["tabs"][0]["session"].as_str().unwrap().to_owned();
    assert!(claude::is_id(&id), "{saved}");
    assert_eq!(
        saved["tabs"][1],
        json!({"kind": "terminal", "session": null})
    );
    assert_eq!(saved["tabs"][2]["kind"], "codex");
    assert_eq!(saved["tab"], 1);
    let a = json!({"path": dir.join("a.txt").to_string_lossy(), "line": 2, "column": 3});
    assert_eq!(saved["files"][0], a);
    assert_eq!(
        saved["files"].as_array().unwrap().len(),
        2,
        "not the diff: {saved}"
    );
    assert_eq!(saved["file"], 1);

    // Another app opened on the same folder, with the same settings, gets it all back.
    let (tx, _rx) = mpsc::sync_channel(8);
    let mut again = App::new(dir.clone(), tx.clone());
    again.servers = Servers::with_config(dir.clone(), tx, app.servers.config_path.clone());
    fs::remove_file(dir.join("b.txt")).unwrap();
    again.restore_session();
    let (files, active) = again.editor.saved();
    assert_eq!(
        files,
        [(dir.join("a.txt"), editor::Pos { line: 2, col: 3 })]
    );
    assert_eq!(active, 0, "b.txt is gone, so a.txt is the one left");
    let (tabs, active) = again.claude.saved();
    let kinds: Vec<Kind> = tabs.iter().map(|(kind, ..)| *kind).collect();
    assert_eq!(kinds, [Kind::Claude, Kind::Shell, codex]);
    assert_eq!(
        tabs[0].1.as_deref(),
        Some(id.as_str()),
        "Claude's own conversation"
    );
    assert_eq!(active, 1);

    // Closing a tab is saved on the next tick.
    again.claude.close_tab();
    again.handle(Event::Tick);
    assert_eq!(read()["tabs"].as_array().unwrap().len(), 2);
}

#[test]
fn actions_that_dont_fit_their_row_wait_behind_its_ellipsis() {
    let (mut app, dir) = app_in("ellipsis");
    let out = std::process::Command::new("git")
        .current_dir(&dir)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap();
    assert!(out.status.success());
    app.handle(Event::Git(git::snapshot(&dir, &[])));
    app.set_focus(Focus::Files);
    app.set_left(CHANGES);

    // A narrow pane shows the first actions on one row, then a … for the rest.
    let screen = screen_text(&mut app);
    assert!(screen.contains("c Commit  P PR  …"), "{screen}");
    assert!(!screen.contains("Compare"), "{screen}");
    let (x, y) = find_on_screen(&mut app, "P PR  …");
    let (x, y) = (x + "P PR  ".len() as u16, y);
    click(&mut app, (x, y));
    let Some(Modal::Pick { items, then, .. }) = &app.modal else {
        panic!("the … opens a popover")
    };
    assert!(matches!(then, Then::Popover(Popover::Actions)));
    let rest: Vec<&str> = items
        .iter()
        .map(|item| item.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(rest, ["Review", "Compare"]);

    // Picking one runs it, as its key would, beside the ….
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let Some(Modal::Pick { items, .. }) = &app.modal else {
        panic!("Compare asks for a branch")
    };
    assert_eq!(items, &[UNCOMMITTED], "no commits yet, so no branches");
    screen_text(&mut app);
    assert_eq!(app.modal_area.y, y + 1);
}

#[test]
fn buttons_open_their_popups_beside_them_and_keys_do_the_same() {
    let (mut app, dir) = app_in("beside");
    let out = std::process::Command::new("git")
        .current_dir(&dir)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap();
    assert!(out.status.success());
    fs::write(dir.join("a.txt"), "").unwrap();
    app.handle(Event::Git(git::snapshot(&dir, &[])));
    app.set_focus(Focus::Files);
    app.set_left(CHANGES);
    app.files_width = 0.3; // Room for every action, Compare last.

    // A button high in a pane opens its popup below it, and the panes don't fade.
    let (x, y) = find_on_screen(&mut app, "b Compare");
    click(&mut app, (x, y));
    assert!(matches!(app.modal, Some(Modal::Pick { .. })));
    screen_text(&mut app);
    assert_eq!((app.modal_area.x, app.modal_area.y), (x, y + 1));
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let corner = terminal.backend().buffer()[(0, 0)].modifier;
    assert!(!corner.contains(Modifier::DIM));
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(app.modal.is_none() && app.anchor.is_none());

    // Its key opens it in the same place.
    press(&mut app, KeyCode::Char('b'), KeyModifiers::NONE);
    screen_text(&mut app);
    assert_eq!((app.modal_area.x, app.modal_area.y), (x, y + 1));
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    // Ctrl+P is the footer's Find, so the file list opens above that button.
    press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
    let find = app.anchor.expect("by the Find button");
    screen_text(&mut app);
    assert_eq!(app.modal_area.bottom(), find.y, "right above the footer");
}

#[test]
fn popups_are_solid_so_the_panes_behind_do_not_show_through() {
    let (mut app, _) = app_in("solid");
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
    app.files_width = 0.3; // Room for every action, Compare last.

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

    let button = find_on_screen(&mut app, "b Compare");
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
        "p Cherry-pick",
    ] {
        assert!(screen.contains(text), "{text}: {screen}");
    }

    app.changes.selected = 3;
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        app.editor.docs[app.editor.active].title(),
        "b.txt main...side"
    );
    app.set_focus(Focus::Files);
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

    app.set_focus(Focus::Files);
    press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
    assert_eq!(app.focus, Focus::Claude, "the review runs in a Claude tab");
    assert_eq!(
        (app.claude.tabs.len(), app.claude.active),
        (2, 1),
        "next to the tab the pane started with"
    );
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
    assert_eq!(app.left, CHANGES, "Tab switches the Explorer's tabs");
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

    app.set_focus(Focus::Files);
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        app.editor.docs[app.editor.active].buf.text(),
        "brand new\n",
        "a new file has no diff, so it opens"
    );

    app.set_focus(Focus::Files);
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

    app.set_focus(Focus::Files);
    press(&mut app, KeyCode::PageDown, KeyModifiers::ALT);
    assert_eq!(app.left, 0, "tabs wrap around");
}

fn server_rig(name: &str) -> (App, PathBuf, std::sync::mpsc::Receiver<Event>, PathBuf) {
    let (mut app, dir) = app_in(name);
    let (tx, rx) = mpsc::sync_channel(256);
    app.servers = Servers::with_config(dir.clone(), tx, dir.join("config.json"));
    let log = dir.join("server.log");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mock_lsp.py");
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
        .set_cursor(crate::panes::editor::Pos { line: 1, col }, false);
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
        .set_cursor(crate::panes::editor::Pos { line: 2, col: 0 }, false);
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
        .set_cursor(crate::panes::editor::Pos { line: 0, col: 0 }, false);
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
        .set_cursor(crate::panes::editor::Pos { line: 1, col: 0 }, false);
    press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
    pump(&mut app, &rx, |app| {
        app.message
            .as_deref()
            .is_some_and(|text| text.starts_with("Nothing found yet"))
    });
    assert_eq!(
        app.message.as_deref(),
        Some("Nothing found yet, but rust-analyzer is still working (Indexing). Try again soon.")
    );

    // The server finishes, and now "nothing" means nothing.
    let doc = app.editor.doc().unwrap();
    doc.buf.replace_all("done\nunknown_word\n");
    doc.buf
        .set_cursor(crate::panes::editor::Pos { line: 1, col: 0 }, false);
    press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
    pump(&mut app, &rx, |app| {
        app.message.as_deref() == Some("No definition found.")
    });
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
    app.set_focus(Focus::Claude);
    pump(&mut app, &rx, |app| app.message.is_none());
    assert_eq!(app.focus, Focus::Claude);
    assert_eq!(app.editor.docs[0].buf.cursor.line, 1, "no jump");
    app.set_focus(Focus::Editor);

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
}

#[test]
fn a_server_that_dies_explains_why_and_does_not_restart_in_a_loop() {
    let (mut app, dir, rx, _log) = server_rig("crash");
    // Like rustup's placeholder for a component that isn't installed.
    let command =
        "echo \"error: Unknown binary 'rust-analyzer' in official toolchain\" >&2; exit 1";
    app.servers.command_override = Some(vec!["sh".to_owned(), "-c".to_owned(), command.to_owned()]);
    app.servers.trust("rust-analyzer").unwrap();
    open_code(&mut app, &dir);
    app.handle(Event::Tick);
    pump(&mut app, &rx, |app| !app.servers.is_running(0));
    assert_eq!(
        app.message.as_deref(),
        Some("rust-analyzer stopped: error: Unknown binary 'rust-analyzer' in official toolchain")
    );

    app.handle(Event::Tick);
    assert!(!app.servers.is_running(0), "no restart loop");
    assert!(app.servers.has_failed(0));

    press(&mut app, KeyCode::F(12), KeyModifiers::NONE);
    assert!(app.modal.is_some(), "asking explicitly can try again");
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
        serde_json::from_str(fs::read_to_string(&log).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(first["secret"], serde_json::Value::Null);
    let pid = first["pid"].as_i64().unwrap();
    drop(app);
    let alive = std::path::Path::new("/proc").join(pid.to_string()).exists();
    assert!(!alive, "the server must not outlive the app");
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

    app.set_focus(Focus::Claude);
    press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert!(app.modal.is_none(), "Claude Code uses Ctrl+P");

    app.set_focus(Focus::Files);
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

    // Grabbing the Explorer's own border doesn't move it by a column.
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

    // Ctrl+C over a highlight copies it again instead of interrupting, and puts it away.
    app.handle(mouse(down, x, y));
    app.handle(mouse(drag, x + 1, y));
    app.handle(mouse(up, x + 1, y));
    terminal.draw(|frame| app.draw(frame)).unwrap();
    app.clipboard.clear();
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    app.handle(Event::Input(TermEvent::Key(ctrl_c)));
    assert_eq!(app.clipboard, "No");
    assert_eq!(app.message.as_deref(), Some("Copied 2 characters."));
    assert!(app.selection.is_none());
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
    app.set_focus(Focus::Files);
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
        Popover::Skills,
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

#[test]
fn a_right_click_opens_the_files_menu_whose_rows_act_on_that_row() {
    let (mut app, dir) = app_in("file-menu");
    fs::write(dir.join("old.txt"), "").unwrap();
    app.files.refresh();
    let at = find_on_screen(&mut app, "old.txt");
    mouse(&mut app, MouseEventKind::Down(MouseButton::Right), at);
    assert_eq!(popover_open(&app), Some(Popover::Files));
    let by_click = Some(Rect::new(at.0, at.1, 1, 1));
    assert!(matches!(&app.modal, Some(Modal::Pick { anchor, .. }) if *anchor == by_click));
    let menu = screen_text(&mut app);
    // A row's label, as its menu shows it. Its keys are a keycap at the end of its row.
    let row = |name| {
        let row = file_menu_row(commands::named(name).unwrap());
        commands::split_row(&row).unwrap().0.to_owned()
    };
    let trash = (screen_rows(&mut app).into_iter())
        .find(|line| line.contains(&row("Files: move to the Trash")));
    assert!(trash.is_some_and(|line| line.contains(" Delete ")));
    assert!(menu.contains("old.txt"));
    type_text(&mut app, "rename");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(&app.modal, Some(Modal::Input { title, .. }) if title == "Rename old.txt to"));
    type_text(&mut app, "new.txt");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.join("new.txt").is_file() && !dir.join("old.txt").exists());

    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Right),
        (at.0, at.1 + 4),
    );
    let menu = screen_text(&mut app);
    assert!(
        menu.contains(&row("Files: new file")) && !menu.contains(&row("Files: rename")),
        "below the rows, the menu is for the project root"
    );
    let file = find_on_screen(&mut app, "new.txt");
    mouse(&mut app, MouseEventKind::Down(MouseButton::Right), file);
    assert!(
        screen_text(&mut app).contains(&row("Files: rename")),
        "a right-click outside the menu opens one there"
    );
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(app.modal.is_none());
}

#[test]
fn copy_cut_paste_and_duplicate_and_open_files_follow_a_move() {
    let (mut app, dir, events) = app_with_events("file-clipboard");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("a.txt"), "a").unwrap();
    app.files.refresh();
    let ctrl = |app: &mut App, c| press(app, KeyCode::Char(c), KeyModifiers::CONTROL);

    // A click opens the file and leaves the focus in the Explorer, for Ctrl+C to copy the file.
    let a = find_on_screen(&mut app, "a.txt");
    click(&mut app, a);
    assert_eq!(app.editor.docs[0].path, Some(dir.join("a.txt")));
    assert_eq!(app.focus, Focus::Files);
    ctrl(&mut app, 'c');
    ctrl(&mut app, 'v');
    wait_for_copy(&mut app, &events);
    assert_eq!(fs::read_to_string(dir.join("a copy.txt")).unwrap(), "a");
    assert_eq!(
        app.files.rows[app.files.selected].name, "a copy.txt",
        "the tree shows the copy"
    );

    app.files.reveal(&dir.join("a.txt"));
    ctrl(&mut app, 'x');
    press(&mut app, KeyCode::Home, KeyModifiers::NONE);
    ctrl(&mut app, 'v');
    assert!(dir.join("sub/a.txt").is_file() && !dir.join("a.txt").exists());
    assert_eq!(
        app.editor.docs[0].path.as_deref(),
        Some(dir.join("sub/a.txt").as_path())
    );
    assert!(app.files.clip.is_empty(), "what was cut is pasted once");

    type_text(&mut app, "D");
    wait_for_copy(&mut app, &events);
    assert!(dir.join("sub/a copy.txt").is_file());
}

#[test]
fn dragging_a_file_onto_a_folder_asks_then_moves_it() {
    let (mut app, dir) = app_in("file-drag");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("a.txt"), "").unwrap();
    app.files.refresh();
    let file = find_on_screen(&mut app, "a.txt");
    let folder = find_on_screen(&mut app, "sub");
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), file);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), folder);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), folder);
    assert!(
        matches!(&app.modal, Some(Modal::Confirm { title, .. }) if title == "Move a.txt into sub/?")
    );
    type_text(&mut app, "y");
    assert!(dir.join("sub/a.txt").is_file() && !dir.join("a.txt").exists());
}

#[test]
fn the_files_tab_has_buttons_and_a_click_below_the_rows_makes_new_files_at_the_root() {
    let (mut app, dir) = app_in("file-buttons");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/inner.txt"), "").unwrap();
    app.files.reveal(&dir.join("sub/inner.txt"));
    let button = find_on_screen(&mut app, " File ");
    click(&mut app, button);
    assert!(matches!(&app.modal, Some(Modal::Input { title, .. }) if title == "New file in sub/"));
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);

    let inner = find_on_screen(&mut app, "inner.txt");
    click(&mut app, (inner.0, inner.1 + 3));
    type_text(&mut app, "n");
    type_text(&mut app, "top.txt");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.join("top.txt").is_file());

    // Refresh shows what another program made, without waiting for the once-a-second check.
    app.files_width = 0.5; // Room for every button.
    screen_text(&mut app); // Settles the reveal of top.txt, which rebuilds the tree.
    fs::write(dir.join("agent.txt"), "").unwrap();
    assert!(!screen_text(&mut app).contains("agent.txt"));
    let button = find_on_screen(&mut app, " Refresh ");
    click(&mut app, button);
    assert!(screen_text(&mut app).contains("agent.txt"));
}

/// The app with `a.rs` open in the editor, holding `text`.
fn app_editing(name: &str, text: &str) -> (App, PathBuf) {
    let (mut app, dir) = app_in(name);
    let path = dir.join("a.rs");
    fs::write(&path, text).unwrap();
    app.open_file(&path);
    (app, dir)
}

#[test]
fn ctrl_k_asks_about_the_selection_and_esc_puts_it_away() {
    let (mut app, _) = app_editing("ask", "fn main() {\n    let x = 1;\n}\n");
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, KeyCode::End, KeyModifiers::SHIFT);
    press(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    let ask = app.ask.as_ref().expect("the popover opens");
    assert_eq!(ask.mode, Mode::Ask);
    assert_eq!(ask.place, "a.rs:2");
    assert!(screen_text(&mut app).contains("Ask Claude · a.rs:2"));

    // Typing goes to the popover, not the file.
    type_text(&mut app, "why?");
    assert_eq!(app.ask.as_ref().unwrap().input.text(), "why?");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let ask = app.ask.as_ref().unwrap();
    let (id, _) = ask.busy.expect("asking");
    assert_eq!(ask.turns[0].question, "why?");

    // The answer streams in, and a stale request's is dropped.
    app.handle(Event::Assist(id, assist::Reply::Chunk("Because ".into())));
    app.handle(Event::Assist(id + 99, assist::Reply::Chunk("nope".into())));
    app.handle(Event::Assist(id, assist::Reply::Chunk("x is one.".into())));
    assert_eq!(
        app.ask.as_ref().unwrap().turns[0].answer,
        "Because x is one."
    );
    app.handle(Event::Assist(id, assist::Reply::Done(Ok("x is 1.".into()))));
    let ask = app.ask.as_ref().unwrap();
    assert!(ask.busy.is_none());
    assert_eq!(ask.turns[0].answer, "x is 1.");
    assert!(screen_text(&mut app).contains("x is 1."));

    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(app.ask.is_none());
    assert_eq!(
        app.editor.docs[0].buf.text(),
        "fn main() {\n    let x = 1;\n}\n"
    );
}

#[test]
fn ctrl_k_on_a_problem_offers_to_fix_it_and_applies_the_edit() {
    let (mut app, _) = app_editing("fix", "fn main() {\n    let x = 1\n}\n");
    let path = app.editor.docs[0].path.clone().unwrap();
    app.editor.diagnostics.insert(
        path,
        vec![lsp::Diagnostic {
            line: 1,
            severity: 1,
            message: "expected `;`\nmore detail".into(),
        }],
    );
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    let ask = app.ask.as_ref().expect("the popover opens");
    assert_eq!(ask.mode, Mode::Edit);
    assert_eq!(ask.input.text(), "Fix: expected `;`");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let (id, _) = app.ask.as_ref().unwrap().busy.expect("editing");
    app.handle(Event::Assist(
        id,
        assist::Reply::Edit(Ok("    let x = 1;".into())),
    ));
    assert!(app.ask.is_none());
    let buf = &app.editor.docs[0].buf;
    assert_eq!(buf.text(), "fn main() {\n    let x = 1;\n}\n");
    assert_eq!(buf.selected_text().as_deref(), Some("    let x = 1;"));
    assert!(app.message.as_deref().unwrap().contains("Ctrl+Z"));
}

#[test]
fn an_edit_is_not_applied_once_the_file_has_changed() {
    let (mut app, _) = app_editing("stale-edit", "one\n");
    press(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    type_text(&mut app, "two");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let (id, _) = app.ask.as_ref().unwrap().busy.expect("editing");
    app.editor.docs[0].buf.insert("zero ");
    app.handle(Event::Assist(id, assist::Reply::Edit(Ok("2".into()))));
    let ask = app.ask.as_ref().expect("still open, with the code as text");
    assert!(ask.turns[0].answer.contains("wasn't applied"));
    assert_eq!(app.editor.docs[0].buf.text(), "zero one\n");
}

#[test]
fn suggestions_are_asked_for_only_when_turned_on_and_shown_where_asked() {
    let (mut app, _) = app_editing("suggest", "");
    type_text(&mut app, "fn ma");
    assert!(app.asked_ghost.is_none(), "off by default");
    app.ai_complete = true;
    type_text(&mut app, "i");
    let (id, _) = app.asked_ghost.as_ref().expect("asked");
    let id = *id;
    app.handle(Event::Assist(
        id,
        assist::Reply::Complete(Ok("n() {}\n".into())),
    ));
    assert_eq!(app.editor.ghost_here(), Some("n() {}"));
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(app.editor.docs[0].buf.text(), "fn main() {}");
}

/// An app in `dir/proj`, so new projects and clones go in `dir`, with its events.
fn project_app(name: &str) -> (App, PathBuf, mpsc::Receiver<Event>) {
    let dir = crate::test_support::dir(&format!("project-{name}"));
    fs::create_dir_all(dir.join("proj")).unwrap();
    let (tx, rx) = mpsc::sync_channel(64);
    (App::new(dir.join("proj"), tx), dir, rx)
}

/// Opens the Project popover and chooses its row that starts with `row`.
fn project_choose(app: &mut App, row: &str) {
    app.run_command(commands::popover_command(Popover::Project));
    let Some(Modal::Pick {
        items, selected, ..
    }) = &mut app.modal
    else {
        panic!("expected the Project popover")
    };
    *selected = (items.iter().position(|item| item.starts_with(row)))
        .unwrap_or_else(|| panic!("no {row} in {items:?}"));
    press(app, KeyCode::Enter, KeyModifiers::NONE);
}

#[test]
fn the_project_popover_switches_to_a_recent_project_or_where_its_shell_went() {
    let (mut app, dir, rx) = project_app("switch");
    let other = dir.join("zebra");
    fs::create_dir_all(other.join("sub")).unwrap();
    let sessions = app.servers.config_path.with_file_name("sessions");
    fs::create_dir_all(&sessions).unwrap();
    for root in [&app.root, &other] {
        let name = format!("{}.json", claude::folder_name(root));
        let saved = json!({"root": root.to_string_lossy()}).to_string();
        fs::write(sessions.join(name), saved).unwrap();
    }
    app.run_command(commands::popover_command(Popover::Project));
    let Some(Modal::Pick { items, .. }) = &app.modal else {
        panic!("expected the Project popover")
    };
    let other_row = other.display().to_string();
    assert!(items.contains(&other_row), "{items:?}");
    assert_eq!(app.is_set(&app.root.display().to_string()), Some(true));
    assert_eq!(app.is_set(&other_row), Some(false));
    type_text(&mut app, "zebra");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        app.switch,
        Some(Some(other.clone())),
        "nothing open, so no question"
    );

    app.switch = None;
    app.should_quit = false;
    assert_eq!(SHELL, welcome::SHELL, "the welcome's row says the same");
    project_choose(&mut app, SHELL);
    assert!(matches!(app.modal, Some(Modal::Shell { .. })));
    type_text(&mut app, &format!("cd {}/sub\r", other.display()));
    let sub = other.join("sub");
    pump(
        &mut app,
        &rx,
        |app| matches!(&app.modal, Some(Modal::Shell { cwd, .. }) if *cwd == sub),
    );
    assert!(screen_text(&mut app).contains("/zebra/sub ^O"));
    let narrow = render(&mut app, 40, 20);
    let rows: String = (0..20).map(|row| row_text(&narrow, row)).collect();
    assert!(
        rows.contains(" Open …"),
        "a long folder keeps its end: {rows}"
    );
    assert!(rows.contains("/zebra/sub ^O"), "{rows}");
    press(&mut app, KeyCode::Char('o'), KeyModifiers::CONTROL);
    let Some(Modal::Confirm { title, .. }) = &app.modal else {
        panic!("drawing opened a terminal tab, so it asks")
    };
    assert!(
        title.ends_with(&format!("Open {}?", sub.display())),
        "{title}"
    );
    press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
    assert_eq!(app.switch, Some(Some(sub)));

    project_choose(&mut app, SHELL);
    type_text(&mut app, "exit\r");
    pump(&mut app, &rx, |app| app.modal.is_none());
}

#[test]
fn new_projects_and_clones_go_next_to_this_one_and_open() {
    let (mut app, dir, rx) = project_app("new");
    project_choose(&mut app, NEW_PROJECT);
    let Some(Modal::Input { input, .. }) = &app.modal else {
        panic!("expected the folder's prompt")
    };
    assert_eq!(
        input.text(),
        format!("{}/", dir.display()),
        "typed in for you"
    );
    type_text(&mut app, "fresh");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.join("fresh/.git").is_dir(), "{:?}", app.message);
    assert_eq!(app.switch, Some(Some(dir.join("fresh"))));

    app.switch = None;
    app.should_quit = false;
    project_choose(&mut app, NEW_PROJECT);
    type_text(&mut app, "proj");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    fs::write(dir.join("proj/a.txt"), "").unwrap();
    project_choose(&mut app, NEW_PROJECT);
    type_text(&mut app, "proj");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        app.message
            .as_ref()
            .is_some_and(|m| m.contains("isn't empty"))
    );
    assert_eq!(app.switch, None);

    let remote = dir.join("remote/lib.git");
    let out = std::process::Command::new("git")
        .args(["init", "-q", "--bare"])
        .arg(&remote)
        .output()
        .unwrap();
    assert!(out.status.success());
    project_choose(&mut app, CLONE);
    type_text(&mut app, &remote.display().to_string());
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(app.modal, Some(Modal::Wait(_))));
    pump(&mut app, &rx, |app| app.switch.is_some());
    assert_eq!(app.switch, Some(Some(dir.join("lib"))));
    assert!(dir.join("lib/.git").is_dir());

    app.switch = None;
    app.should_quit = false;
    project_choose(&mut app, CLONE);
    type_text(&mut app, &remote.display().to_string());
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        app.message
            .as_ref()
            .is_some_and(|m| m.contains("already there"))
    );
}

#[test]
fn run_a_task_types_it_into_a_new_terminal_tab() {
    use crate::panes::term::Tab;
    let (mut app, dir, rx) = project_app("task");
    project_choose(&mut app, RUN_TASK);
    assert!(
        app.message
            .as_ref()
            .is_some_and(|m| m.starts_with("No tasks"))
    );
    fs::write(dir.join("proj/Makefile"), "hello:\n\techo hi\n").unwrap();
    project_choose(&mut app, RUN_TASK);
    let Some(Modal::Pick { items, .. }) = &app.modal else {
        panic!("expected the tasks")
    };
    assert_eq!(items, &["make hello"]);
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!((app.focus, app.claude.tabs.len()), (Focus::Claude, 1));
    pump(&mut app, &rx, |app| match &app.claude.tabs[0] {
        Tab::Run(term) => term.contents().contains("make hello"),
        Tab::Menu { .. } => false,
    });
}

#[test]
fn the_kalipso_window_hears_where_alt_arrows_leave_and_what_to_open() {
    assert_eq!(edge([3, 2, 1], Focus::Files, 0), "first");
    assert_eq!(edge([3, 2, 1], Focus::Files, 2), "");
    assert_eq!(edge([3, 2, 1], Focus::Editor, 1), "");
    assert_eq!(edge([3, 2, 2], Focus::Claude, 0), "");
    assert_eq!(edge([3, 2, 2], Focus::Claude, 1), "last");
    assert_eq!(
        edge([3, 0, 0], Focus::Claude, 0),
        "last",
        "an empty pane is one stop"
    );

    let mut app = test_app();
    let split = commands::named("Split: a terminal on the left").unwrap();
    app.in_window = false;
    app.command_menu();
    let Some(Modal::Pick { items, .. }) = &app.modal else {
        panic!("expected F1's list")
    };
    assert!(
        !items.contains(&split.item()),
        "other terminals can't split"
    );
    app.modal = None;
    app.run_command(split);
    assert_eq!(app.message.as_deref(), Some("Only in the Kalipso window"));
    app.handle(Event::Tick);
    assert!(!app.to_terminal.contains("KALIPSO_EDGE"));

    app.in_window = true;
    app.handle(Event::Tick); // Its first: where Alt+arrows leave, and nothing unsaved.
    assert!(
        app.to_terminal
            .ends_with(&theme::user_var("KALIPSO_UNSAVED", ""))
    );
    app.to_terminal.clear();
    app.run_command(split);
    app.run_command(split);
    let asks = [
        theme::user_var("KALIPSO_DO", "split Left 1"),
        theme::user_var("KALIPSO_DO", "split Left 2"),
    ];
    assert_eq!(
        app.to_terminal,
        asks.concat(),
        "each ask differs from the last"
    );

    app.to_terminal.clear();
    press(&mut app, KeyCode::End, KeyModifiers::ALT);
    assert_eq!(app.focus, Focus::Claude);
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_EDGE", "last"));
    app.to_terminal.clear();
    app.handle(Event::Tick);
    assert!(
        !app.to_terminal.contains("KALIPSO_EDGE"),
        "only when it changes"
    );
    press(&mut app, KeyCode::Home, KeyModifiers::ALT);
    assert_eq!((app.focus, app.left), (Focus::Files, 0));
    assert!(
        app.to_terminal
            .ends_with(&theme::user_var("KALIPSO_EDGE", "first"))
    );

    // And whether it has unsaved files, which "Quit Kalipso" in its other tabs warns of.
    app.to_terminal.clear();
    app.set_focus(Focus::Editor);
    app.editor.new_untitled();
    type_text(&mut app, "x");
    assert!(
        app.to_terminal
            .ends_with(&theme::user_var("KALIPSO_UNSAVED", "1"))
    );
}

#[test]
fn a_double_click_renames_a_tab_and_a_tab_dropped_on_another_takes_its_place() {
    use MouseButton::Left;
    use MouseEventKind::{Down, Drag, Up};
    let (mut app, dir) = app_in("tabs");
    fs::write(dir.join("a.txt"), "a\n").unwrap();
    fs::write(dir.join("b.txt"), "b\n").unwrap();
    app.editor.open(&dir.join("a.txt")).unwrap();
    app.editor.open(&dir.join("b.txt")).unwrap();

    // Editor tabs: their file is renamed.
    let (a, b) = (
        find_on_screen(&mut app, "a.txt"),
        find_on_screen(&mut app, "b.txt"),
    );
    mouse(&mut app, Down(Left), b);
    mouse(&mut app, Drag(Left), a);
    mouse(&mut app, Up(Left), a);
    let paths: Vec<_> = (app.editor.docs.iter())
        .filter_map(|doc| doc.path.clone())
        .collect();
    assert_eq!(paths, [dir.join("b.txt"), dir.join("a.txt")]);
    assert_eq!(app.editor.active, 0, "the tab moved shows");
    let a = find_on_screen(&mut app, "a.txt");
    click(&mut app, a);
    assert!(app.modal.is_none(), "one click only shows it");
    click(&mut app, a);
    assert!(matches!(&app.modal, Some(Modal::Input { title, .. }) if title == "Rename a.txt to"));
    type_text(&mut app, "c.txt");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.join("c.txt").is_file() && !dir.join("a.txt").exists());
    assert_eq!(app.editor.docs[1].path, Some(dir.join("c.txt")));

    // Terminal tabs: the tab is, and keeps its name in the session. The first draw started tab 1.
    app.claude.new_tab(Kind::Shell, None).unwrap();
    app.claude.new_tab(Kind::Shell, None).unwrap();
    app.set_focus(Focus::Claude);
    let (two, three) = (
        find_on_screen(&mut app, "2 terminal"),
        find_on_screen(&mut app, "3 terminal"),
    );
    mouse(&mut app, Down(Left), three);
    mouse(&mut app, Drag(Left), two);
    assert!(app.selection.is_none(), "dragging a tab selects no text");
    mouse(&mut app, Up(Left), two);
    let numbers: Vec<u64> = app.claude.programs().iter().map(|tab| tab.number).collect();
    assert_eq!(numbers, [1, 3, 2]);
    // The titles number tabs by place, so the moved tab is now 2 and the one it passed is 3.
    let (two, three) = (
        find_on_screen(&mut app, "2 terminal"),
        find_on_screen(&mut app, "3 terminal"),
    );
    assert!(two.0 < three.0, "numbered left to right: {two:?} {three:?}");
    click(&mut app, two);
    click(&mut app, two);
    assert!(
        matches!(&app.modal, Some(Modal::Input { title, .. }) if title.starts_with("Rename tab 2 to"))
    );
    type_text(&mut app, "server");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(screen_text(&mut app).contains("2 server"));
    app.handle(Event::Tick);
    let path = session::file(&app.servers.config_path, &app.root);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tabs"][1]["name"], "server", "{saved}");
    assert_eq!(saved["tabs"][2].get("name"), None);
    let (tx, _rx) = mpsc::sync_channel(8);
    let mut again = App::new(dir.clone(), tx.clone());
    again.servers = Servers::with_config(dir.clone(), tx, app.servers.config_path.clone());
    again.restore_session();
    assert_eq!(
        again.claude.name(2).as_deref(),
        Some("server"),
        "reopened as tab 2, with its name"
    );
    drop(again);

    app.claude.rename(3, " ");
    assert_eq!(
        app.claude.name(3).as_deref(),
        Some("terminal"),
        "back to its own"
    );
}

/// The screen's rows, as `screen_text` draws them.
fn screen_rows(app: &mut App) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..40)
        .map(|row| (0..140).map(|col| buffer[(col, row)].symbol()).collect())
        .collect()
}

/// Whether a row of the screen shows `label`, then `keys` as a keycap.
fn shows_row(rows: &[String], label: &str, keys: &str) -> bool {
    let cap = format!(" {keys} ");
    (rows.iter()).any(|row| row.find(label).is_some_and(|at| row[at..].contains(&cap)))
}

const ALT_SHIFT: KeyModifiers = KeyModifiers::ALT.union(KeyModifiers::SHIFT);

#[test]
fn a_right_click_on_an_editor_tab_opens_its_menu_and_its_keys_reopen_duplicate_and_rename() {
    use MouseEventKind::Down;
    let (mut app, dir) = app_in("tab-menu");
    fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
    fs::write(dir.join("b.txt"), "b\n").unwrap();
    app.editor.open(&dir.join("a.txt")).unwrap();
    app.editor.go_to(1, |_| 2);
    app.editor.open(&dir.join("b.txt")).unwrap();
    let paths = |app: &App| -> Vec<PathBuf> {
        (app.editor.docs.iter())
            .filter_map(|doc| doc.path.clone())
            .collect()
    };

    let a = find_on_screen(&mut app, "a.txt");
    mouse(&mut app, Down(MouseButton::Right), a);
    assert_eq!(popover_open(&app), Some(Popover::Tab));
    assert_eq!(app.editor.active, 0, "the tab clicked shows");
    let rows = screen_rows(&mut app);
    for (label, keys) in [
        ("New tab", "Alt+T"),
        ("Reopen the tab closed last", "Alt+Shift+T"),
        ("Duplicate", "Alt+Shift+D"),
        ("Rename", "Alt+Shift+R"),
        ("Close", "Alt+W"),
    ] {
        assert!(shows_row(&rows, label, keys), "{label} {keys}");
    }
    type_text(&mut app, "close");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(paths(&app), [dir.join("b.txt")]);

    press(&mut app, KeyCode::Char('T'), ALT_SHIFT);
    assert_eq!(paths(&app), [dir.join("b.txt"), dir.join("a.txt")]);
    let cursor = app.editor.doc().unwrap().buf.cursor;
    assert_eq!((cursor.line, cursor.col), (1, 2), "back where it was");
    press(&mut app, KeyCode::Char('T'), ALT_SHIFT);
    assert_eq!(app.message.as_deref(), Some("No closed tab to reopen"));
    press(&mut app, KeyCode::Char('w'), KeyModifiers::ALT);
    assert_eq!(paths(&app), [dir.join("b.txt")]);
    press(&mut app, KeyCode::Char('u'), KeyModifiers::ALT);
    assert_eq!(
        paths(&app),
        [dir.join("b.txt"), dir.join("a.txt")],
        "Alt+U too"
    );

    // A copy beside it, with what isn't saved yet.
    type_text(&mut app, "x");
    press(&mut app, KeyCode::Char('D'), ALT_SHIFT);
    let copy = dir.join("a copy.txt");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "one\ntwxo\n");
    assert_eq!(app.editor.docs[app.editor.active].path, Some(copy));
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "one\ntwo\n");

    press(&mut app, KeyCode::Char('R'), ALT_SHIFT);
    assert!(
        matches!(&app.modal, Some(Modal::Input { title, .. }) if title == "Rename a copy.txt to")
    );
}

#[test]
fn a_right_click_on_a_terminal_tab_opens_its_menu_and_its_keys_reopen_duplicate_and_rename() {
    use MouseEventKind::Down;
    let mut app = test_app();
    screen_text(&mut app); // The first draw starts tab 1.
    app.claude.new_tab(Kind::Shell, None).unwrap();
    app.set_focus(Focus::Editor);
    let kinds =
        |app: &App| -> Vec<Kind> { app.claude.programs().iter().map(|tab| tab.kind).collect() };

    let two = find_on_screen(&mut app, "2 terminal");
    mouse(&mut app, Down(MouseButton::Right), two);
    assert_eq!(popover_open(&app), Some(Popover::Tab));
    assert_eq!((app.focus, app.claude.active), (Focus::Claude, 1));
    type_text(&mut app, "duplicate");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(kinds(&app)[1..], [Kind::Shell, Kind::Shell]);
    assert_eq!(app.claude.active, 2, "the new tab shows");

    app.claude.rename(app.claude.programs()[2].number, "server");
    app.handle(alt(KeyCode::Char('w')));
    assert_eq!(app.claude.tabs.len(), 2);
    press(&mut app, KeyCode::Char('T'), ALT_SHIFT);
    assert_eq!(kinds(&app)[1..], [Kind::Shell, Kind::Shell]);
    assert!(screen_text(&mut app).contains("3 server"), "with its name");

    press(&mut app, KeyCode::Char('R'), ALT_SHIFT);
    assert!(
        matches!(&app.modal, Some(Modal::Input { title, .. }) if title.starts_with("Rename tab 3 to"))
    );
}

#[test]
fn the_kalipso_window_s_tabs_are_on_the_top_row_with_a_menu_and_move_by_dragging() {
    use MouseButton::{Left, Middle, Right};
    use MouseEventKind::{Down, Drag, Up};
    let mut app = test_app();
    app.in_window = true;
    app.window_pane = Some(7);
    let record = session::window_file(&app.servers.config_path);
    let write = |tabs: Value| fs::write(&record, json!([{"active": 0, "tabs": tabs}]).to_string());
    write(json!([
        {"pane": 3, "root": "/x/tides", "title": "tides", "agents": "1 0 0 0"},
        {"pane": 7, "root": "/x/harbor", "title": "harbor"},
        {"pane": 9, "cwd": "/x", "title": "zsh"},
    ]))
    .unwrap();
    app.handle(Event::Tick);
    let top = screen_rows(&mut app).remove(0);
    assert!(
        top.starts_with(" 1: tides ?1  2: harbor  3: zsh  + "),
        "{top}"
    );
    assert!(
        app.to_terminal
            .contains(&theme::user_var("KALIPSO_TABS", "1"))
    );

    app.to_terminal.clear();
    let zsh = find_on_screen(&mut app, "3: zsh");
    click(&mut app, zsh);
    assert_eq!(
        app.to_terminal,
        theme::user_var("KALIPSO_DO", "activate 9 1")
    );
    app.to_terminal.clear();
    mouse(&mut app, Down(Middle), zsh);
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_DO", "close 9 2"));
    app.to_terminal.clear();
    let plus = app.window_hits.rect(3).unwrap();
    mouse(&mut app, Down(Left), (plus.x + 1, plus.y));
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_DO", "tab 3"));

    // Its menu acts on the tab clicked, not on this one.
    app.to_terminal.clear();
    let tides = find_on_screen(&mut app, "1: tides");
    mouse(&mut app, Down(Right), tides);
    assert_eq!(popover_open(&app), Some(Popover::ProjectTab));
    let rows = screen_rows(&mut app);
    for (label, keys) in [
        ("New project tab", "Ctrl+Shift+T"),
        ("Reopen the tab closed last", "Ctrl+Shift+R"),
        ("Duplicate", "Ctrl+Shift+D"),
        ("Rename", "Alt+R"),
        ("Close", "Ctrl+Shift+W"),
    ] {
        assert!(shows_row(&rows, label, keys), "{label} {keys}");
    }
    type_text(&mut app, "duplicate");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(app.modal.is_none());
    assert_eq!(
        app.to_terminal,
        theme::user_var("KALIPSO_DO", "duplicate 3 4")
    );

    // Dragged onto another tab, it takes its place, at once.
    app.to_terminal.clear();
    mouse(&mut app, Down(Left), tides);
    mouse(&mut app, Drag(Left), zsh);
    assert!(app.selection.is_none(), "dragging a tab selects no text");
    mouse(&mut app, Up(Left), zsh);
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_DO", "move 3 2 5"));
    let top = screen_rows(&mut app).remove(0);
    assert!(top.starts_with(" 1: harbor  2: zsh  3: tides ?1 "), "{top}");

    // The window's own Ctrl+Shift+W closes this one, as Ctrl+Q quits.
    press(
        &mut app,
        KeyCode::Char('W'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );
    assert!(matches!(&app.modal, Some(Modal::Confirm { title, .. }) if title.ends_with("Quit?")));
    app.modal = None;

    // Alone in the window, it leaves the tabs to the window's own tab bar.
    app.to_terminal.clear();
    write(json!([{"pane": 7, "root": "/x/harbor", "title": "harbor"}])).unwrap();
    app.handle(Event::Tick);
    assert!(!screen_text(&mut app).contains("1: harbor"));
    assert_eq!(app.to_terminal, theme::user_var("KALIPSO_TABS", ""));
}

#[test]
fn a_second_tab_on_a_project_starts_afresh_and_leaves_its_session_to_the_first() {
    let (mut app, dir) = app_in("fresh");
    fs::write(dir.join("a.txt"), "a\n").unwrap();
    app.editor.open(&dir.join("a.txt")).unwrap();
    app.handle(Event::Tick);
    let path = session::file(&app.servers.config_path, &app.root);
    let saved = fs::read(&path).unwrap();

    let (tx, _rx) = mpsc::sync_channel(8);
    let mut second = App::new(dir.clone(), tx.clone());
    second.servers = Servers::with_config(dir.clone(), tx, app.servers.config_path.clone());
    second.fresh = true;
    second.restore_session();
    assert!(second.editor.docs.is_empty(), "nothing reopened");
    fs::write(dir.join("b.txt"), "b\n").unwrap();
    second.editor.open(&dir.join("b.txt")).unwrap();
    second.handle(Event::Tick);
    assert_eq!(
        fs::read(&path).unwrap(),
        saved,
        "the first's session is kept"
    );
}

#[test]
fn an_update_answered_in_one_window_tab_goes_away_in_the_others() {
    let (mut tides, _) = app_in("answer-tides");
    let (mut harbor, _) = app_in("answer-harbor");
    harbor.servers.config_path = tides.servers.config_path.clone();
    let idle = |app: &mut App| (0..OFFER_UPDATE_WHEN_IDLE).for_each(|_| app.handle(Event::Tick));
    let offered = |app: &App| matches!(app.modal, Some(Modal::Confirm { .. }));
    for app in [&mut tides, &mut harbor] {
        app.in_window = true;
        app.handle(Event::Update("v9.0.0".into()));
        idle(app);
        assert!(offered(app));
    }

    type_text(&mut harbor, "n");
    tides.handle(Event::Tick);
    assert!(tides.modal.is_none(), "no in one tab is no in all");
    tides.handle(Event::Update("v9.0.0".into()));
    idle(&mut tides);
    assert!(
        tides.modal.is_none(),
        "not asked again before the next hourly check"
    );
    tides.handle(Event::Update("v9.1.0".into()));
    idle(&mut tides);
    assert!(offered(&tides), "a newer release is asked about");

    harbor.handle(Event::Update("v9.1.0".into()));
    idle(&mut harbor);
    type_text(&mut tides, "y");
    assert!(matches!(tides.modal, Some(Modal::Wait(_))), "updating");
    harbor.handle(Event::Tick);
    assert!(
        harbor.modal.is_none(),
        "yes too, so a second install can't start"
    );
}

#[test]
fn a_paste_is_dropped_files_only_when_it_names_nothing_but_files_that_exist() {
    let dir = crate::test_support::dir("app-dropped-files");
    let (spaced, plain) = (dir.join("a b.txt"), dir.join("c.txt"));
    fs::write(&spaced, "").unwrap();
    fs::write(&plain, "").unwrap();
    // WezTerm escapes spaces, GNOME's terminals quote and add a space.
    let wezterm = format!("{} {}", spaced.display(), plain.display()).replacen(' ', "\\ ", 1);
    assert_eq!(dropped_files(&wezterm), Some(vec![spaced.clone(), plain]));
    assert_eq!(
        dropped_files(&format!("'{}' ", spaced.display())),
        Some(vec![spaced])
    );
    assert_eq!(dropped_files("some words"), None);
    assert_eq!(
        dropped_files(&dir.join("gone.txt").display().to_string()),
        None
    );
    assert_eq!(dropped_files(" "), None);
}

#[test]
fn files_dropped_on_the_window_go_to_the_focused_pane() {
    let (mut app, dir) = app_in("drop");
    fs::create_dir(dir.join("src")).unwrap();
    let outside = crate::test_support::dir("app-drop-outside");
    let file = outside.join("a b.txt");
    fs::write(&file, "dropped").unwrap();
    let pasted = file.display().to_string().replace(' ', "\\ ");
    let paste = |app: &mut App| app.handle(Event::Input(TermEvent::Paste(pasted.clone())));
    app.files.refresh();

    app.set_focus(Focus::Editor);
    paste(&mut app);
    assert!(app.editor.docs.is_empty(), "the keyboard pastes text");

    app.handle(Event::Input(TermEvent::FocusLost));
    paste(&mut app);
    assert_eq!(
        app.editor.docs[app.editor.active].path.as_deref(),
        Some(file.as_path())
    );

    app.set_focus(Focus::Files);
    paste(&mut app);
    let Some(Modal::Confirm { title, .. }) = &app.modal else {
        panic!("a move into the project wasn't asked");
    };
    assert!(title.ends_with("a b.txt into src/?"), "{title}");
    type_text(&mut app, "y");
    let moved = dir.join("src/a b.txt");
    assert!(moved.is_file() && !file.exists());
    assert_eq!(
        app.editor.docs[app.editor.active].path.as_deref(),
        Some(moved.as_path())
    );
}
