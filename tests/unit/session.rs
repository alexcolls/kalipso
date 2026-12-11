//! Unit tests for `src/session.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use std::time::{Duration, SystemTime};

use super::*;

#[test]
fn recent_lists_existing_projects_last_worked_in_first() {
    let dir = std::env::temp_dir().join(format!("kalipso-session-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let sessions = dir.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    for name in ["old", "new"] {
        fs::create_dir_all(dir.join(name)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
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
    fs::remove_dir_all(&dir).unwrap();
}
