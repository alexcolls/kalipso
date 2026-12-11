//! Claude Code's side of the IDE protocol, against the running app: the lock file, the
//! WebSocket, and tool calls that reach the editor on screen.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

use crate::support::{Claude, Kalipso, Sandbox, lock_file, wait_until};

/// From the Files tab, round to the Terminal pane's last tab; from its first, the editor's last.
const ALT_LEFT: &str = "\x1b[1;3D";
const ALT_W: &str = "\x1bw";
const CTRL_S: &str = "\x13";

/// Starts Kalipso on a project with `hello.txt`, and connects to it like Claude does.
fn connected(sandbox: &Sandbox) -> (Kalipso, Claude) {
    fs::write(sandbox.project.join("hello.txt"), "hello from disk\n").unwrap();
    let kalipso = sandbox.start(&[]);
    kalipso.wait_for("1 Files");
    let (port, info, _) = lock_file(&sandbox.lock_dir());
    let mut claude = Claude::connect(port, info["authToken"].as_str().unwrap()).unwrap();
    let init = claude.request("initialize", json!({"protocolVersion": "2024-11-05"}));
    assert_eq!(init["result"]["serverInfo"]["name"], "kalipso");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    claude.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    (kalipso, claude)
}

fn parsed(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

#[test]
fn claude_finds_the_editor_through_its_lock_file_and_the_port_it_was_given() {
    let sandbox = Sandbox::new("lock");
    let kalipso = sandbox.start(&[]);
    let (port, info, lock) = lock_file(&sandbox.lock_dir());
    assert_eq!(info["ideName"], "Kalipso");
    assert_eq!(info["transport"], "ws");
    assert_eq!(info["pid"], kalipso.pid());
    assert_eq!(info["workspaceFolders"], json!([sandbox.project]));
    let mode = fs::metadata(&lock).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "only the user may read the token");

    kalipso.keys(ALT_LEFT);
    kalipso.wait_for(&format!("ide port: {port} true"));

    let refused = Claude::connect(port, "not-the-token").err().unwrap();
    assert!(refused.starts_with("HTTP/1.1 400"), "{refused}");
    let token = info["authToken"].as_str().unwrap();
    assert!(Claude::connect(port, token).is_ok());
}

#[test]
fn tool_calls_read_and_drive_the_running_editor() {
    let sandbox = Sandbox::new("tools");
    let (kalipso, mut claude) = connected(&sandbox);
    let tools = claude.request("tools/list", json!({}))["result"]["tools"].clone();
    let names: Vec<&str> = (tools.as_array().unwrap().iter())
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for wanted in ["openFile", "openDiff", "getOpenEditors", "getDiagnostics"] {
        assert!(names.contains(&wanted), "{wanted} in {names:?}");
    }

    let folders = parsed(claude.call("getWorkspaceFolders", json!({})));
    assert_eq!(folders["rootPath"], json!(sandbox.project));
    assert_eq!(folders["folders"][0]["name"], "project");

    let opened = claude.call("openFile", json!({"filePath": "hello.txt"}));
    assert!(opened.starts_with("Opened file: "), "{opened}");
    kalipso.wait_for("hello from disk");
    let editors = parsed(claude.call("getOpenEditors", json!({})));
    assert_eq!(editors["tabs"][0]["label"], "hello.txt");
    assert_eq!(editors["tabs"][0]["isActive"], true);
    let dirty = parsed(claude.call("checkDocumentDirty", json!({"filePath": "hello.txt"})));
    assert_eq!(
        (dirty["success"].clone(), dirty["isDirty"].clone()),
        (json!(true), json!(false))
    );
    let closed = parsed(claude.call("checkDocumentDirty", json!({"filePath": "nope.txt"})));
    assert_eq!(closed["success"], false);

    let unknown = claude.request("tools/call", json!({"name": "rmRf", "arguments": {}}));
    assert_eq!(unknown["error"]["code"], -32601);
    let method = claude.request("resources/list", json!({}));
    assert_eq!(method["error"]["code"], -32601);
}

/// Sends `openDiff` as request `id`, which is answered once the user decides.
fn propose(kalipso: &Kalipso, claude: &mut Claude, file: &Path, id: u64) {
    let input = json!({
        "old_file_path": file,
        "new_file_path": file,
        "new_file_contents": "hello from claude\n",
        "tab_name": "edit hello.txt",
    });
    let params = json!({"name": "openDiff", "arguments": input});
    claude.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}));
    kalipso.wait_for("hello.txt (proposed)");
    kalipso.wait_for("hello from claude");
}

#[test]
fn a_proposed_change_waits_for_the_user_and_claude_gets_their_answer() {
    let sandbox = Sandbox::new("diff");
    let (kalipso, mut claude) = connected(&sandbox);
    let file = sandbox.project.join("hello.txt");

    propose(&kalipso, &mut claude, &file, 100);
    kalipso.keys(ALT_LEFT); // The terminal,
    kalipso.keys(ALT_LEFT); // then the editor's last tab: the proposal.
    kalipso.keys(CTRL_S);
    let accepted = claude.answer(100);
    let content = &accepted["result"]["content"];
    assert_eq!(content[0]["text"], "FILE_SAVED", "{accepted}");
    assert_eq!(content[1]["text"], "hello from claude\n");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "hello from disk\n",
        "Claude writes the file itself"
    );
    // Otherwise the next proposal could be matched on a screen not yet redrawn.
    let closed = || !kalipso.screen().contains("(proposed)");
    wait_until("closed the accepted proposal", closed);

    propose(&kalipso, &mut claude, &file, 101);
    kalipso.keys(ALT_W); // Still in the editor, where the new proposal is the active tab.
    let rejected = claude.answer(101);
    assert_eq!(rejected["result"]["content"][0]["text"], "DIFF_REJECTED");
}
