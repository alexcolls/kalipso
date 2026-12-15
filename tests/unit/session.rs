//! Unit tests for `src/project/session.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use std::time::{Duration, SystemTime};

use super::*;

#[test]
fn recent_lists_existing_projects_last_worked_in_first() {
    let dir = crate::test_support::dir("session");
    let sessions = dir.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    for name in ["old", "new"] {
        fs::create_dir_all(dir.join(name)).unwrap();
    }
    let home = std::env::var("HOME").unwrap();
    let now = SystemTime::now();
    // Saved most recently first, so only the times can put them in order.
    for (name, root, ago) in [
        ("home", home.as_str(), 0),
        ("top", "/", 0),
        ("gone", dir.join("gone").to_str().unwrap(), 0),
        ("new", dir.join("new").to_str().unwrap(), 10),
        ("old", dir.join("old").to_str().unwrap(), 20),
    ] {
        let path = sessions.join(format!("{name}.json"));
        fs::write(&path, json!({"root": root}).to_string()).unwrap();
        let file = fs::File::options().append(true).open(&path).unwrap();
        file.set_modified(now - Duration::from_secs(ago)).unwrap();
    }
    fs::write(sessions.join("broken.json"), "{").unwrap();

    let config = dir.join("config.json");
    assert_eq!(recent(&config), [dir.join("new"), dir.join("old")]);
    assert!(nowhere(Path::new("/")));
    assert!(nowhere(&Path::new(&home).canonicalize().unwrap()));
    assert!(!nowhere(&dir));
}

#[test]
fn other_tabs_are_the_window_record_but_this_pane() {
    let dir = crate::test_support::dir("session-window");
    let config = dir.join("config.json");
    assert!(other_tabs(&config, 1).is_empty(), "no record yet");
    fs::write(window_file(&config), "[").unwrap();
    assert!(other_tabs(&config, 1).is_empty(), "a broken one");

    // As kalipso.lua writes it: two windows, a project tab, a shell's and another project's.
    let record = json!([
        {"active": 1, "tabs": [
            {"pane": 1, "root": "/code/app", "unsaved": false},
            {"pane": 2, "root": "/code/site", "unsaved": true},
        ]},
        {"active": 0, "tabs": [{"pane": 5, "cwd": "/home"}]},
    ]);
    fs::write(window_file(&config), record.to_string()).unwrap();
    assert_eq!(
        other_tabs(&config, 1),
        [(Some(PathBuf::from("/code/site")), true), (None, false)]
    );
    assert_eq!(
        other_tabs(&config, 9).len(),
        3,
        "a pane it hasn't recorded yet"
    );
}

#[test]
fn window_tabs_are_those_of_the_window_with_this_pane_each_with_its_title() {
    let dir = crate::test_support::dir("session-window-tabs");
    let config = dir.join("config.json");
    assert!(window_tabs(&config, 1).is_empty(), "no record yet");
    // Titles as its tab shows them, or else from the folder: an older record has none.
    let record = json!([
        {"active": 0, "tabs": [{"pane": 9, "cwd": "/elsewhere", "title": "zsh"}]},
        {"active": 1, "tabs": [
            {"pane": 1, "root": "/code/app", "unsaved": false, "agents": "2 1 0 0"},
            {"pane": 2, "welcome": true, "title": "Kalipso"},
            {"pane": 3, "cwd": "/home/me", "title": "api"},
        ]},
    ]);
    fs::write(window_file(&config), record.to_string()).unwrap();
    let tab = |pane, title: &str, agents| WindowTab {
        pane,
        title: title.to_owned(),
        agents,
    };
    assert_eq!(
        window_tabs(&config, 3),
        [
            tab(1, "app", [2, 1, 0, 0]),
            tab(2, "Kalipso", [0; 4]),
            tab(3, "api", [0; 4]),
        ]
    );
    assert!(window_tabs(&config, 4).is_empty(), "a pane in none of them");
}
