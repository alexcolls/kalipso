//! Starting with no folder from home, as the app's icon does: the welcome, or the project worked
//! in last. And Alt+O, back to the welcome, or the Project popover's shell, to another folder. And
//! the welcome's own shell, to a folder.

use std::fs;

use serde_json::json;

use crate::support::{Sandbox, wait_until};

const ESC: &str = "\x1b";
const ALT_O: &str = "\x1bo";
const F1: &str = "\x1bOP";
const CTRL_O: &str = "\x0f";
const DOWN: &str = "\x1b[B";

#[test]
fn from_home_with_no_project_yet_the_welcome_opens_a_typed_folder() {
    let sandbox = Sandbox::new("welcome");
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("Your first session");
    kalipso.wait_for("No projects yet");
    kalipso.keys(sandbox.project.to_str().unwrap());
    kalipso.wait_for("Learn on kalipso.sh");
    kalipso.keys("\r");
    kalipso.wait_for("1 Explorer");
    // A redraw can arrive in two reads, the project's top before the welcome's bottom is gone.
    wait_until("the welcome closed", || {
        !kalipso.screen().contains("Learn on kalipso.sh")
    });
    drop(kalipso);

    // Its session was saved, so from home it's the project that opens now.
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("1 Explorer");
    assert!(!kalipso.screen().contains("Learn on kalipso.sh"));
    drop(kalipso);

    // Esc clears what's typed, then quits.
    fs::remove_dir_all(sandbox.sessions()).unwrap();
    let mut kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("Your first session");
    kalipso.keys("~/x");
    kalipso.wait_for("No folder matches");
    kalipso.keys(ESC);
    kalipso.wait_for("No projects yet");
    kalipso.keys(ESC);
    assert_eq!(kalipso.wait_exit(), 0);
}

#[test]
fn from_home_the_project_worked_in_last_reopens_with_its_files() {
    let sandbox = Sandbox::new("last-project");
    let hello = sandbox.project.join("hello.rs");
    fs::write(&hello, "fn main() {}\n").unwrap();
    fs::create_dir_all(sandbox.sessions()).unwrap();
    let saved = json!({
        "root": sandbox.project,
        "files": [{"path": hello, "line": 0, "column": 0}],
        "file": 0,
        "tabs": [],
        "tab": 0,
    });
    fs::write(sandbox.sessions().join("project.json"), saved.to_string()).unwrap();
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("1 Explorer");
    kalipso.wait_for("hello.rs");
}

#[test]
fn alt_o_asks_then_goes_back_to_the_welcome() {
    let sandbox = Sandbox::new("alt-o");
    let mut kalipso = sandbox.start(&[]);
    kalipso.wait_for("1 Explorer");
    kalipso.wait_for("claude args:"); // Its tab is open, so Alt+O asks first.
    kalipso.keys(ALT_O);
    kalipso.wait_for("Terminal will be closed. Open another folder?");
    kalipso.keys("y");
    kalipso.wait_for("Learn on kalipso.sh");
    kalipso.keys(ESC);
    assert_eq!(kalipso.wait_exit(), 0);
}

#[test]
fn the_project_shell_reopens_kalipso_in_the_folder_it_went_to() {
    let sandbox = Sandbox::new("project-shell");
    let elsewhere = sandbox.dir.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("notes.md"), "").unwrap();
    let kalipso = sandbox.start(&[]);
    kalipso.wait_for("1 Explorer");
    kalipso.wait_for("claude args:");
    kalipso.keys(F1);
    kalipso.keys("Project: switch");
    kalipso.keys("\r");
    kalipso.wait_for("Switch from a shell");
    kalipso.keys("\r");
    kalipso.wait_for("Ctrl+O opens it as the project");
    kalipso.keys("cd ../elsewhere\r");
    kalipso.wait_for("elsewhere ^O");
    kalipso.keys(CTRL_O);
    kalipso.wait_for("Terminal will be closed. Open");
    kalipso.keys("y");
    kalipso.wait_for("notes.md");
}

#[test]
fn the_welcome_shell_opens_the_folder_it_went_to() {
    let sandbox = Sandbox::new("welcome-shell");
    fs::write(sandbox.project.join("notes.md"), "").unwrap();
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("No projects yet");
    kalipso.keys(DOWN);
    kalipso.keys("\r");
    kalipso.wait_for("Ctrl+O opens it as the project");
    kalipso.wait_for("Open ~ ^O"); // In the home folder, where the window starts a new tab.
    kalipso.keys(&format!("cd {}\r", sandbox.project.display()));
    kalipso.wait_for("/project ^O");
    kalipso.keys(CTRL_O);
    kalipso.wait_for("1 Explorer");
    kalipso.wait_for("notes.md");
}

#[test]
fn the_welcome_wears_the_saved_theme_and_opacity_and_gives_the_colors_back() {
    let sandbox = Sandbox::new("welcome-look");
    let settings = json!({
        "auto_update": false,
        "market_quotes": false,
        "theme": "Netrunner",
        "opacity": 40,
    });
    let config = sandbox.dir.join("config/kalipso/config.json");
    fs::write(config, settings.to_string()).unwrap();
    let mut kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("Your first session");
    let find = |raw: &[u8], text: &str| {
        (raw.windows(text.len())).position(|window| window == text.as_bytes())
    };
    let raw = kalipso.raw();
    assert!(
        find(&raw, "\x1b]11;rgb:00/1a/22\x07").is_some(),
        "Netrunner's background"
    );
    assert!(
        find(&raw, "\x1b]1337;SetUserVar=KALIPSO_OPACITY=NDA=\x07").is_some(),
        "base64 for 40"
    );
    kalipso.keys(ESC);
    assert_eq!(kalipso.wait_exit(), 0);
    let raw = kalipso.raw();
    let themed = find(&raw, "\x1b]11;rgb:00/1a/22\x07").unwrap();
    let reset = find(&raw, "\x1b]104\x07\x1b]110\x07\x1b]111\x07\x1b]112\x07");
    assert!(reset > Some(themed), "the terminal's own colors come back");
}
