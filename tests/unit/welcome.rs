//! Unit tests for `src/ui/welcome.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    crate::test_support::dir(&format!("welcome-{name}"))
}

#[test]
fn links_follow_the_site_pages() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let urls: Vec<&str> = LINKS.iter().map(|(.., url)| *url).collect();
    for entry in fs::read_dir(docs.join("tutorials")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let slug = name
            .trim_end_matches(".md")
            .trim_start_matches(|c: char| c.is_ascii_digit());
        let url = format!(
            "https://kalipso.sh/tutorials/{}/",
            slug.trim_start_matches('-')
        );
        assert!(urls.contains(&url.as_str()), "{name} has no link: {url}");
    }
    for url in urls {
        if let Some(page) = url.strip_prefix("https://kalipso.sh/docs/") {
            let name = page.trim_end_matches('/');
            let name = if name.is_empty() { "index" } else { name };
            assert!(
                docs.join(format!("{name}.md")).exists(),
                "{url} has no page"
            );
        }
    }
}

#[test]
fn it_finds_repositories_but_not_hidden_nested_or_deep_ones() {
    let home = temp_dir("repos");
    for repo in [
        "code/app",
        "code/app/vendor/lib",
        ".hidden/x",
        "a/b/c",
        "a/b/c2/d",
        "notes",
    ] {
        fs::create_dir_all(home.join(repo)).unwrap();
    }
    for repo in [
        "code/app",
        "code/app/vendor/lib",
        ".hidden/x",
        "a/b/c",
        "a/b/c2/d",
    ] {
        fs::create_dir_all(home.join(repo).join(".git")).unwrap();
    }
    let mut found = Vec::new();
    find_repos(&home, DEPTH, &mut found);
    found.sort();
    assert_eq!(found, [home.join("a/b/c"), home.join("code/app")]);
}

#[test]
fn typing_filters_projects_or_completes_a_path() {
    let home = temp_dir("candidates");
    for dir in ["code/app", "code/apple", "code/.hidden", "notes"] {
        fs::create_dir_all(home.join(dir)).unwrap();
    }
    fs::write(home.join("code/apricot.txt"), "").unwrap();
    let app = home.join("code/app");
    let projects = vec![(app.clone(), "recent"), (home.join("notes"), "git")];
    let folders = |text: &str| -> Vec<(PathBuf, &str)> { candidates(text, &projects, &home) };

    assert_eq!(folders(""), projects);
    assert_eq!(folders("pp"), [(app.clone(), "recent")]);
    assert_eq!(folders("code app"), [(app.clone(), "recent")]);
    assert_eq!(
        folders("~/code/"),
        [
            (home.join("code"), ""),
            (app.clone(), "recent"),
            (home.join("code/apple"), ""),
        ]
    );
    assert_eq!(
        folders("~/code/ap"),
        [(app.clone(), "recent"), (home.join("code/apple"), "")]
    );
    assert_eq!(folders("~/code/."), [(home.join("code/.hidden"), "")]);
    let absolute = format!("{}/no", home.display());
    assert_eq!(folders(&absolute), [(home.join("notes"), "git")]);
    assert!(folders("~/nothing/").is_empty());
}

#[test]
fn keys_move_past_headings_and_tab_completes_the_folder() {
    let home = temp_dir("keys");
    let mut welcome = Welcome::new(home.clone(), Vec::new(), false);
    assert_eq!(welcome.rows[0], Row::Nothing);
    welcome.step(1);
    assert_eq!(welcome.rows[welcome.list.selected().unwrap()], Row::Shell);
    welcome.step(1);
    assert_eq!(welcome.rows[welcome.list.selected().unwrap()], Row::Link(0));
    welcome.step(-1);
    assert_eq!(welcome.rows[welcome.list.selected().unwrap()], Row::Shell);
    welcome.step(-1);
    assert_eq!(welcome.list.selected(), Some(0));
    welcome.step(100);
    assert_eq!(welcome.list.selected(), Some(welcome.rows.len() - 1));

    // Past the folders that fit, a row says how many more there are, and is passed over.
    let many: Vec<_> = (0..12).map(|n| (home.join(n.to_string()), "git")).collect();
    let mut welcome = Welcome::new(home.clone(), many, false);
    assert_eq!(welcome.rows[FOLDER_ROWS], Row::More(2));
    welcome.step(FOLDER_ROWS as isize - 1);
    welcome.step(1);
    assert_eq!(welcome.rows[welcome.list.selected().unwrap()], Row::Shell);

    fs::create_dir_all(home.join("code/app")).unwrap();
    let mut welcome = Welcome::new(home.clone(), vec![(home.join("code"), "git")], false);
    welcome.complete();
    assert_eq!(welcome.input.text(), "~/code/");
    welcome.step(1);
    welcome.complete();
    assert_eq!(welcome.input.text(), "~/code/app/");
    assert_eq!(
        welcome.open(),
        Break(Some(Choice::Folder(home.join("code/app")))),
        "Enter opens the folder itself"
    );
}

#[test]
fn in_the_window_a_row_and_ctrl_t_open_a_terminal() {
    let home = temp_dir("terminal");
    let projects = vec![(home.join("app"), "recent")];
    let welcome = Welcome::new(home.clone(), projects.clone(), false);
    assert!(
        !welcome.rows.contains(&Row::Terminal),
        "only in the Kalipso window"
    );

    let mut welcome = Welcome::new(home.clone(), projects, true);
    assert_eq!(
        welcome.rows[2],
        Row::Terminal,
        "after the folders and the shell"
    );
    assert_eq!(
        welcome.open(),
        Break(Some(Choice::Folder(home.join("app")))),
        "Enter still opens the first project"
    );
    welcome.step(2);
    assert_eq!(welcome.open(), Break(Some(Choice::Terminal)));
    let ctrl_t = Event::Key(event::KeyEvent::new(
        KeyCode::Char('t'),
        KeyModifiers::CONTROL,
    ));
    welcome.step(-1);
    assert_eq!(welcome.handle(ctrl_t), Break(Some(Choice::Terminal)));
}

/// Types `text` into the welcome a key at a time, `\r` as Enter.
fn type_keys(welcome: &mut Welcome, text: &str) {
    for c in text.chars() {
        let code = match c {
            '\r' => KeyCode::Enter,
            c => KeyCode::Char(c),
        };
        let key = event::KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(welcome.handle(Event::Key(key)), Continue(()));
    }
}

/// Feeds the shell what it prints until `done` says so.
fn pump(welcome: &mut Welcome, done: impl Fn(&Welcome) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !done(welcome) {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out on the shell"
        );
        welcome.on_output();
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn its_shell_opens_the_folder_it_cds_to() {
    let home = temp_dir("shell");
    let app = home.join("code/app");
    fs::create_dir_all(&app).unwrap();
    let mut welcome = Welcome::new(home.clone(), Vec::new(), false);
    assert_eq!(
        welcome.rows[1],
        Row::Shell,
        "after the folders, in any terminal"
    );
    welcome.step(1);
    assert_eq!(welcome.open(), Continue(()));
    assert!(welcome.popup.is_some(), "{:?}", welcome.message);

    type_keys(&mut welcome, &format!("cd {}\r", app.display()));
    pump(&mut welcome, |welcome| {
        (welcome.popup.as_ref()).is_some_and(|popup| popup.cwd == app)
    });
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| welcome.draw(frame)).unwrap();
    let screen: String = (terminal.backend().buffer().content().iter())
        .map(|cell| cell.symbol())
        .collect();
    assert!(screen.contains(" Open ~/code/app ^O "), "{screen}");
    let ctrl_o = event::KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
    assert_eq!(
        welcome.handle(Event::Key(ctrl_o)),
        Break(Some(Choice::Folder(app.clone())))
    );
    let button = (welcome.popup.as_ref().unwrap().button.rect(0)).unwrap();
    let click = event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: button.x,
        row: button.y,
        modifiers: KeyModifiers::NONE,
    };
    assert_eq!(
        welcome.handle(Event::Mouse(click)),
        Break(Some(Choice::Folder(app)))
    );

    let esc = event::KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(welcome.handle(Event::Key(esc)), Continue(()));
    assert!(welcome.popup.is_none(), "Esc closes it, back on the list");
    assert_eq!(welcome.open(), Continue(()));
    type_keys(&mut welcome, "exit\r");
    pump(&mut welcome, |welcome| welcome.popup.is_none());
}
