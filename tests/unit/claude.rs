//! Unit tests for `src/agents/claude.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use crate::app::Event;
use crate::panes::term::{Kind, Term, spawn};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    crate::test_support::dir(&format!("claude-{name}"))
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A tab's environment, with a fixed PATH and HOME so the real claude on this machine never
/// starts.
fn env(home: &Path, shell: &str, path: &str) -> Vec<(String, String)> {
    vec![
        ("HOME".to_owned(), home.display().to_string()),
        ("PATH".to_owned(), path.to_owned()),
        ("SHELL".to_owned(), shell.to_owned()),
    ]
}

fn start(command: CommandBuilder) -> (Term, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::sync_channel(256);
    (spawn(command, Kind::Claude, 1, (24, 100), tx).unwrap(), rx)
}

fn run(
    program: &str,
    install: &str,
    home: &Path,
    shell: &str,
    path: &str,
) -> (Term, mpsc::Receiver<Event>) {
    start(command(
        program,
        "Fake",
        install,
        home,
        &env(home, shell, path),
    ))
}

fn run_claude(home: &Path, shell: &str, path: &str) -> (Term, mpsc::Receiver<Event>) {
    let new = ("4f1c", false);
    start(launch(home, &env(home, shell, path), DEFAULT, new, None))
}

/// Types `text` and presses Enter.
fn answer(term: &mut Term, text: &str) {
    let mut scroll = false;
    for c in text.chars() {
        term.on_key(
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            &mut scroll,
        );
    }
    term.on_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut scroll,
    );
}

fn exits(term: &mut Term, rx: &mpsc::Receiver<Event>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::PtyOutput { bytes, .. }) => term.feed(&bytes),
            Ok(Event::PtyExit { id }) if id == term.id() => return true,
            _ => {}
        }
    }
    false
}

/// An installer that leaves a working `fakecli` in ~/.local/bin.
const FAKE_INSTALL: &str = "mkdir -p \"$HOME/.local/bin\" && printf '#!/bin/sh\\necho now running $*; sleep 5\\n' >\"$HOME/.local/bin/fakecli\" && chmod +x \"$HOME/.local/bin/fakecli\"";

fn wait_for(term: &mut Term, rx: &mpsc::Receiver<Event>, wanted: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(Event::PtyOutput { bytes, .. }) = rx.recv_timeout(Duration::from_millis(100)) {
            term.feed(&bytes);
        }
        if term.contents().contains(wanted) {
            return true;
        }
    }
    false
}

#[test]
fn runs_claude_in_the_project_with_opus_at_xhigh_effort() {
    let home = dir("installed");
    script(
        &home.join(".local/bin/claude"),
        "echo \"fake claude in $(pwd) with $*\"; sleep 5",
    );
    let (mut term, rx) = run_claude(&home, "/bin/sh", "/usr/bin:/bin");
    let wanted = format!(
        "fake claude in {} with --model claude-opus-5-5 --effort xhigh",
        home.display()
    );
    assert!(wait_for(&mut term, &rx, &wanted), "{}", term.contents());
}

#[test]
fn finds_claude_where_only_the_interactive_shell_knows() {
    let home = dir("shell-path");
    script(
        &home.join("nvm/claude"),
        "echo \"nvm claude with $*\"; sleep 5",
    );
    // Stands in for a shell whose config adds nvm's folder to PATH.
    let shell = home.join("shell");
    script(
        &shell,
        &format!("PATH={}/nvm:$PATH exec /bin/sh \"$@\"", home.display()),
    );
    let (mut term, rx) = run_claude(&home, &shell.display().to_string(), "/usr/bin:/bin");
    assert!(
        wait_for(&mut term, &rx, "nvm claude with --model claude-opus-5-5"),
        "{}",
        term.contents()
    );
}

#[test]
fn prefers_the_users_path_to_local_bin() {
    let home = dir("path-order");
    script(&home.join(".local/bin/claude"), "echo local copy; sleep 5");
    script(&home.join("bin/claude"), "echo chosen copy; sleep 5");
    let path = format!("{}/bin:/usr/bin:/bin", home.display());
    let (mut term, rx) = run_claude(&home, "/bin/sh", &path);
    assert!(
        wait_for(&mut term, &rx, "chosen copy"),
        "{}",
        term.contents()
    );
}

#[test]
fn offers_the_official_installer_and_runs_it_on_yes() {
    let home = dir("install");
    let env = env(&home, "/bin/sh", "/usr/bin:/bin");
    let mut command = command("fakecli", "Fake", FAKE_INSTALL, &home, &env);
    command.arg("--model");
    let (mut term, rx) = start(command);
    assert!(
        wait_for(&mut term, &rx, "Fake isn't installed"),
        "{}",
        term.contents()
    );
    // The prompt can arrive a line at a time, so wait for this line too.
    assert!(
        wait_for(&mut term, &rx, "mkdir -p"),
        "shows the install command: {}",
        term.contents()
    );
    answer(&mut term, "y");
    assert!(
        wait_for(&mut term, &rx, "now running --model"),
        "its arguments reach it once installed: {}",
        term.contents()
    );
}

#[test]
fn enter_alone_closes_the_tab_without_installing() {
    let home = dir("install-declined");
    let (mut term, rx) = run("fakecli", FAKE_INSTALL, &home, "/bin/sh", "/usr/bin:/bin");
    assert!(
        wait_for(&mut term, &rx, "Fake isn't installed"),
        "{}",
        term.contents()
    );
    answer(&mut term, "");
    assert!(exits(&mut term, &rx), "{}", term.contents());
    assert!(!home.join(".local/bin/fakecli").exists());
}

#[test]
fn says_when_the_installer_fails() {
    let home = dir("install-fails");
    let (mut term, rx) = run("fakecli", "false", &home, "/bin/sh", "/usr/bin:/bin");
    assert!(
        wait_for(&mut term, &rx, "isn't installed"),
        "{}",
        term.contents()
    );
    answer(&mut term, "y");
    assert!(
        wait_for(&mut term, &rx, "Fake didn't install"),
        "{}",
        term.contents()
    );
}

#[test]
fn a_tab_starts_its_conversation_under_its_id_and_resumes_a_saved_one() {
    let claude = dir("continue");
    let root = Path::new("/home/me/my.project_x");
    assert_eq!(
        latest_conversation(&claude, root),
        None,
        "Claude never ran there"
    );
    let saved = claude.join("projects/-home-me-my-project-x");
    fs::create_dir_all(&saved).unwrap();
    assert_eq!(
        latest_conversation(&claude, root),
        None,
        "an empty folder has none"
    );
    let old = fs::File::create(saved.join("0ld.jsonl")).unwrap();
    old.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(9))
        .unwrap();
    fs::write(saved.join("4f1c.jsonl"), "{}\n").unwrap();
    assert_eq!(latest_conversation(&claude, root).as_deref(), Some("4f1c"));
    assert_eq!(
        conversation(&claude, root, "4f1c"),
        saved.join("4f1c.jsonl")
    );

    let words = |command: CommandBuilder| -> String {
        let argv = command.get_argv().iter().map(|arg| arg.to_string_lossy());
        argv.collect::<Vec<_>>().join(" ")
    };
    let resumed = words(launch(root, &[], DEFAULT, ("4f1c", true), None));
    assert!(
        resumed.ends_with("--effort xhigh --resume 4f1c"),
        "{resumed}"
    );
    let new = words(launch(root, &[], DEFAULT, ("9a2b", false), None));
    assert!(new.ends_with("--session-id 9a2b"), "{new}");
    assert!(new.contains("--model claude-opus-5-5 --effort xhigh"));
    let picked = launch(
        root,
        &[],
        ("claude-sonnet-5-5", "high"),
        ("9a2b", false),
        None,
    );
    assert!(words(picked).contains("--model claude-sonnet-5-5 --effort high"));
    let asked = launch(root, &[], DEFAULT, ("9a2b", false), Some("Review it"));
    assert_eq!(
        asked.get_argv().last().unwrap(),
        "Review it",
        "the prompt is the first message"
    );

    let codex = &AGENTS[0];
    assert!(words(agent(codex, root, &[], true)).ends_with(" resume --last"));
    assert!(!words(agent(codex, root, &[], false)).contains("resume"));
    let goose = AGENTS.iter().find(|a| a.program == "goose").unwrap();
    assert!(words(agent(goose, root, &[], false)).ends_with(" session"));
    assert!(words(agent(goose, root, &[], true)).ends_with(" session --resume"));

    let id = new_id();
    let parts: Vec<usize> = id.split('-').map(str::len).collect();
    assert_eq!(parts, [8, 4, 4, 4, 12], "{id}");
    assert!(
        id[14..].starts_with('4') && "89ab".contains(&id[19..20]),
        "{id}"
    );
    assert_ne!(id, new_id());
    assert!(is_id(&id) && !is_id("--dangerously-skip-permissions") && !is_id(""));
}

#[test]
fn the_agents_page_names_every_agent_and_its_installer() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/agents.md");
    // Pipes are escaped in its tables.
    let page = fs::read_to_string(path).unwrap().replace("\\|", "|");
    for agent in AGENTS.iter() {
        let program = format!("`{}", agent.program); // Its arguments may follow.
        assert!(page.contains(&program), "docs/agents.md lacks {program}");
        assert!(
            page.contains(agent.install),
            "docs/agents.md lacks {}",
            agent.install
        );
    }
    assert!(
        page.contains(INSTALL),
        "docs/agents.md lacks Claude Code's installer"
    );
}
