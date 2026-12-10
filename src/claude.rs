//! Claude Code, and Codex, run unmodified in the Claude pane. People sign in through their own
//! logins, with their plan or a key. Kalipso never sees or stores those credentials: each tab is a
//! terminal running `claude` or `codex`, as if it had been typed in a shell.

use std::fs;
use std::path::Path;

use portable_pty::CommandBuilder;

/// The models and efforts a new Claude tab can start with, chosen in the footer's Claude popover.
/// `/model` and `/effort` change them within a session.
pub const MODELS: [&str; 4] = [
    "claude-fable-5-2",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The model and effort until the user picks others.
pub const DEFAULT: (&str, &str) = ("claude-opus-5-5", "xhigh");
const INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";
const CODEX_INSTALL: &str = "npm install -g @openai/codex";

/// Runs a program, or offers its installer first. $1 is the program, $2 its name, $3 the install
/// command, and the rest are the program's arguments.
const LAUNCH: &str = r#"program=$1 name=$2 install=$3
shift 3
shell=${SHELL:-/bin/sh}
# Where installers put programs, even before the shell config says so. Last,
# so a copy the user put earlier on PATH still wins.
PATH=$PATH:$HOME/.local/bin
export PATH

start() {
    if command -v "$program" >/dev/null 2>&1; then
        exec "$program" "$@"
    fi
    # Installed through nvm, pnpm and the like, it may only be on the interactive shell's PATH.
    if "$shell" -i -c "command -v $program" </dev/null >/dev/null 2>&1; then
        exec "$shell" -i -c 'exec "$0" "$@"' "$program" "$@"
    fi
}

start "$@"
printf "%s isn't installed. Its official installer is:\n\n    %s\n\nType y and press Enter to run it here. Anything else closes this tab.\n" "$name" "$install"
# Only an explicit yes runs it: an Enter typed ahead, while picking the tab, must not.
read -r answer || exit 1
case $answer in
y | Y | yes | Yes) ;;
*) exit 1 ;;
esac
sh -c "$install" && start "$@"
printf "\n%s didn't install. Press Enter to close this tab.\n" "$name"
read -r _"#;

/// The command for a Claude tab in `root`, with `env` added to what it inherits, running
/// `model` at `effort`. With `resume`, it continues the last conversation there. A `prompt` is
/// sent as the first message.
pub fn launch(
    root: &Path,
    env: &[(String, String)],
    (model, effort): (&str, &str),
    resume: bool,
    prompt: Option<&str>,
) -> CommandBuilder {
    let mut command = command("claude", "Claude Code", INSTALL, root, env);
    command.args(["--model", model, "--effort", effort]);
    if resume {
        command.arg("--continue");
    }
    if let Some(prompt) = prompt {
        command.arg(prompt);
    }
    command
}

/// The command for a Codex tab in `root`, with `env` added to what it inherits.
pub fn codex(root: &Path, env: &[(String, String)]) -> CommandBuilder {
    command("codex", "Codex", CODEX_INSTALL, root, env)
}

/// Whether Claude Code, with its folder at `claude_dir`, saved a conversation in `root`. Without
/// one, `--continue` only says so and exits. It saves them as .jsonl files, in a folder named
/// after `root` with every character but ASCII letters and digits made a `-`.
pub fn has_conversation(claude_dir: &Path, root: &Path) -> bool {
    let name: String = root
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    fs::read_dir(claude_dir.join("projects").join(name)).is_ok_and(|mut entries| {
        entries.any(|entry| {
            entry.is_ok_and(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        })
    })
}

/// `program` in `root`, or its installer. `env` is added to what the tab inherits.
fn command(
    program: &str,
    name: &str,
    install: &str,
    root: &Path,
    env: &[(String, String)],
) -> CommandBuilder {
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", LAUNCH, "kalipso", program, name, install]);
    command.cwd(root);
    for (key, value) in env {
        command.env(key, value);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Event;
    use crate::term::{Kind, Term, spawn};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kalipso-claude-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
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
        start(launch(home, &env(home, shell, path), DEFAULT, false, None))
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
            if let Ok(Event::PtyOutput { bytes, .. }) = rx.recv_timeout(Duration::from_millis(100))
            {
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
    fn only_a_folder_with_a_saved_conversation_is_continued() {
        let claude = dir("continue");
        let root = Path::new("/home/me/my.project_x");
        assert!(!has_conversation(&claude, root), "Claude never ran there");
        let saved = claude.join("projects/-home-me-my-project-x");
        fs::create_dir_all(&saved).unwrap();
        assert!(!has_conversation(&claude, root), "an empty folder has none");
        fs::write(saved.join("4f1c.jsonl"), "{}\n").unwrap();
        assert!(has_conversation(&claude, root));

        let argv = |resume| launch(root, &[], DEFAULT, resume, None).get_argv().clone();
        assert_eq!(argv(true).last().unwrap(), "--continue");
        assert!(!argv(false).iter().any(|arg| arg == "--continue"));
        let asked = launch(root, &[], DEFAULT, false, Some("Review it"))
            .get_argv()
            .clone();
        let words = |command: CommandBuilder| -> String {
            let argv = command.get_argv().iter().map(|arg| arg.to_string_lossy());
            argv.collect::<Vec<_>>().join(" ")
        };
        assert!(
            words(launch(root, &[], DEFAULT, false, None))
                .contains("--model claude-opus-5-5 --effort xhigh")
        );
        let picked = launch(root, &[], ("claude-sonnet-5-5", "high"), false, None);
        assert!(words(picked).contains("--model claude-sonnet-5-5 --effort high"));
        assert_eq!(
            asked.last().unwrap(),
            "Review it",
            "the prompt is the first message"
        );
        fs::remove_dir_all(&claude).unwrap();
    }
}
