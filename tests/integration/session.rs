//! A whole session: start, the Claude pane's program, quitting, the terminal left behind, and
//! reopening.

use std::fs;

use crate::support::{Sandbox, lock_file, wait_until};

/// From the Files tab, round to the Terminal pane's last tab.
const ALT_LEFT: &str = "\x1b[1;3D";
const CTRL_Q: &str = "\x11";
const CLAUDE: &str = "--model claude-opus-5-5 --effort xhigh";

/// Where `on` was written, and the last `off` after it.
fn toggled(raw: &[u8], on: &str, off: &str) -> bool {
    let find = |text: &str| {
        raw.windows(text.len())
            .rposition(|window| window == text.as_bytes())
    };
    matches!((find(on), find(off)), (Some(on), Some(off)) if off > on)
}

/// The conversation id a `claude` run was given with `flag`.
fn id_after<'a>(run: &'a str, flag: &str) -> &'a str {
    let id = (run.strip_prefix(&format!("{CLAUDE} {flag} ")))
        .unwrap_or_else(|| panic!("{run:?} has no {flag}"));
    assert_eq!((id.len(), id.matches('-').count()), (36, 4), "a UUID: {id}");
    id
}

#[test]
fn it_starts_with_every_pane_and_quits_leaving_the_terminal_as_it_was() {
    let sandbox = Sandbox::new("session");
    fs::write(sandbox.project.join("hello.rs"), "fn main() {}\n").unwrap();
    let mut kalipso = sandbox.start(&[]);
    for title in ["1 Files", "2 Editor", "3 Terminal", "hello.rs"] {
        kalipso.wait_for(title);
    }
    kalipso.keys(ALT_LEFT);
    kalipso.wait_for("continue var: unset");
    id_after(&sandbox.claude_runs()[0], "--session-id");
    let (_, _, lock) = lock_file(&sandbox.lock_dir());

    kalipso.keys(CTRL_Q);
    kalipso.wait_for("Terminal will be closed. Quit?");
    kalipso.keys("y");
    assert_eq!(kalipso.wait_exit(), 0);
    assert!(!lock.exists(), "the lock file goes with it");

    let raw = kalipso.raw();
    for (what, on, off) in [
        ("the alternate screen", "\x1b[?1049h", "\x1b[?1049l"),
        ("mouse reporting", "\x1b[?1000h", "\x1b[?1000l"),
        ("bracketed paste", "\x1b[?2004h", "\x1b[?2004l"),
        (
            "the variable that tells WezTerm Kalipso runs",
            "\x1b]1337;SetUserVar=KALIPSO=MQ==\x07",
            "\x1b]1337;SetUserVar=KALIPSO=\x07",
        ),
        ("the cursor", "\x1b[?25l", "\x1b[?25h"),
    ] {
        assert!(toggled(&raw, on, off), "{what} is turned back off on quit");
    }
}

#[test]
fn claude_continues_after_an_update_only_where_it_saved_a_conversation() {
    let sandbox = Sandbox::new("continue");
    let started = |sandbox: &Sandbox| {
        let kalipso = sandbox.start(&[("KALIPSO_CONTINUE", "1")]);
        kalipso.keys(ALT_LEFT);
        kalipso.wait_for("continue var: unset");
        sandbox.claude_runs().pop().unwrap()
    };
    let run = started(&sandbox);
    id_after(&run, "--session-id"); // With nothing to continue, claude would exit.

    let id = "0b6a3f2e-1c4d-4e5f-8a9b-0c1d2e3f4a5b";
    fs::write(sandbox.conversation(id), "{}\n").unwrap();
    // Only the update's variable picks it, not the tab the last session saved.
    fs::remove_dir_all(sandbox.sessions()).unwrap();
    assert_eq!(id_after(&started(&sandbox), "--resume"), id);
}

#[test]
fn reopening_the_project_resumes_the_conversation_its_claude_tab_had() {
    let sandbox = Sandbox::new("reopen");
    let mut kalipso = sandbox.start(&[]);
    kalipso.keys(ALT_LEFT);
    kalipso.wait_for("continue var: unset");
    let id = id_after(&sandbox.claude_runs()[0], "--session-id").to_owned();
    fs::write(sandbox.conversation(&id), "{}\n").unwrap(); // As Claude Code would.
    let saved = || {
        let files = fs::read_dir(sandbox.sessions())
            .into_iter()
            .flatten()
            .flatten();
        files
            .filter_map(|file| fs::read_to_string(file.path()).ok())
            .any(|text| text.contains(&id))
    };
    wait_until("saved the Claude tab's conversation", saved);
    kalipso.keys(CTRL_Q);
    kalipso.wait_for("Quit?");
    kalipso.keys("y");
    assert_eq!(kalipso.wait_exit(), 0);

    let kalipso = sandbox.start(&[]);
    kalipso.keys(ALT_LEFT);
    wait_until("started claude again", || sandbox.claude_runs().len() == 2);
    assert_eq!(id_after(&sandbox.claude_runs()[1], "--resume"), id);
}
