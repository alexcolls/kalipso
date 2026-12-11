//! Starting with no folder from home, as the app's icon does: the welcome, or the project worked
//! in last. And Alt+O, back to the welcome.

use std::fs;

use serde_json::json;

use crate::support::Sandbox;

const ESC: &str = "\x1b";
const ALT_O: &str = "\x1bo";

#[test]
fn from_home_with_no_project_yet_the_welcome_opens_a_typed_folder() {
    let sandbox = Sandbox::new("welcome");
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("Your first session");
    kalipso.wait_for("No projects yet");
    kalipso.keys(sandbox.project.to_str().unwrap());
    kalipso.wait_for("Learn on kalipso.sh");
    kalipso.keys("\r");
    kalipso.wait_for("1 Files");
    assert!(!kalipso.screen().contains("Learn on kalipso.sh"));
    drop(kalipso);

    // Its session was saved, so from home it's the project that opens now.
    let kalipso = sandbox.start_in(&sandbox.home, None, &[]);
    kalipso.wait_for("1 Files");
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
    kalipso.wait_for("1 Files");
    kalipso.wait_for("hello.rs");
}

#[test]
fn alt_o_asks_then_goes_back_to_the_welcome() {
    let sandbox = Sandbox::new("alt-o");
    let mut kalipso = sandbox.start(&[]);
    kalipso.wait_for("1 Files");
    kalipso.wait_for("claude args:"); // Its tab is open, so Alt+O asks first.
    kalipso.keys(ALT_O);
    kalipso.wait_for("Terminal will be closed. Open another folder?");
    kalipso.keys("y");
    kalipso.wait_for("Learn on kalipso.sh");
    kalipso.keys(ESC);
    assert_eq!(kalipso.wait_exit(), 0);
}
