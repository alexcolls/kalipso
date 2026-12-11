//! Claude Code, and the other coding agents' CLIs, run unmodified in the Claude pane. People sign
//! in through their own logins, with their plan or a key. Kalipso never sees or stores those
//! credentials: each tab is a terminal running `claude`, `codex` and the like, as if it had been
//! typed in a shell.

use std::fs;
use std::path::{Path, PathBuf};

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

/// A coding agent's CLI other than Claude Code, which runs as it is, offered for install first if
/// it's missing. It can't be told a session id, so a reopened tab runs it with `resume`, which
/// picks up its last session there: as close as it gets to its own.
#[derive(PartialEq, Eq, Debug)]
pub struct Agent {
    pub label: &'static str,
    pub program: &'static str,
    pub install: &'static str,
    pub args: &'static [&'static str],
    pub resume: &'static [&'static str],
}

const fn agent_row(
    label: &'static str,
    program: &'static str,
    install: &'static str,
    resume: &'static [&'static str],
) -> Agent {
    Agent {
        label,
        program,
        install,
        args: &[],
        resume,
    }
}

/// In the order of Alt+T's menu, after the terminal and Claude Code.
pub static AGENTS: [Agent; 11] = [
    agent_row(
        "Codex",
        "codex",
        "npm install -g @openai/codex",
        &["resume", "--last"],
    ),
    agent_row(
        "Antigravity CLI",
        "agy",
        "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        &["--continue"],
    ),
    agent_row(
        "OpenCode",
        "opencode",
        "curl -fsSL https://opencode.ai/install | bash",
        &["--continue"],
    ),
    agent_row(
        "Copilot CLI",
        "copilot",
        "npm install -g @github/copilot",
        &["--continue"],
    ),
    agent_row(
        "Aider",
        "aider",
        "curl -LsSf https://aider.chat/install.sh | sh",
        &["--restore-chat-history"],
    ),
    agent_row(
        "Qwen Code",
        "qwen",
        "npm install -g @qwen-code/qwen-code@latest",
        &["--continue"],
    ),
    // Its installer also makes `agent`, a name some other program may have.
    agent_row(
        "Cursor CLI",
        "cursor-agent",
        "curl https://cursor.com/install -fsS | bash",
        &["resume"],
    ),
    // No flag picks up Amp's last thread, so a reopened tab starts a new one.
    agent_row(
        "Amp",
        "amp",
        "curl -fsSL https://ampcode.com/install.sh | bash",
        &[],
    ),
    agent_row(
        "Crush",
        "crush",
        "npm install -g @charmland/crush",
        &["--continue"],
    ),
    Agent {
        label: "Goose",
        program: "goose",
        install: "curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh | bash",
        args: &["session"],
        resume: &["session", "--resume"],
    },
    agent_row(
        "Droid",
        "droid",
        "curl -fsSL https://app.factory.ai/cli | sh",
        &["--resume"],
    ),
];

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
printf "%s isn't installed. Its official installer is:\n\n    %s\n\nClick Install, or type y and press Enter, to run it here. Anything else closes this tab.\n" "$name" "$install"
# Kalipso shows an Install button while this is on, and a click on it types y.
printf '\033]kalipso-install;on\007'
# Only an explicit yes runs it: an Enter typed ahead, while picking the tab, must not.
read -r answer || exit 1
printf '\033]kalipso-install;off\007'
case $answer in
y | Y | yes | Yes) ;;
*) exit 1 ;;
esac
sh -c "$install" && start "$@"
printf "\n%s didn't install. Press Enter to close this tab.\n" "$name"
read -r _"#;

/// The command for a Claude tab in `root`, with `env` added to what it inherits, running
/// `model` at `effort`. The conversation is `id`'s: resumed if `resume`, as it has been saved,
/// or else started under that id, so the tab can resume it when Kalipso reopens. A `prompt` is
/// sent as the first message.
pub fn launch(
    root: &Path,
    env: &[(String, String)],
    (model, effort): (&str, &str),
    (id, resume): (&str, bool),
    prompt: Option<&str>,
) -> CommandBuilder {
    let mut command = command("claude", "Claude Code", INSTALL, root, env);
    command.args(["--model", model, "--effort", effort]);
    command.args([if resume { "--resume" } else { "--session-id" }, id]);
    if let Some(prompt) = prompt {
        command.arg(prompt);
    }
    command
}

/// The command for `agent`'s tab in `root`, with `env` added to what it inherits. With `resume`,
/// it picks up the last session there.
pub fn agent(agent: &Agent, root: &Path, env: &[(String, String)], resume: bool) -> CommandBuilder {
    let mut command = command(agent.program, agent.label, agent.install, root, env);
    command.args(if resume { agent.resume } else { agent.args });
    command
}

/// `root` as Claude Code names its folder of conversations: every character but ASCII letters
/// and digits made a `-`.
pub fn folder_name(root: &Path) -> String {
    (root.to_string_lossy().chars())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Where Claude Code, with its folder at `claude_dir`, saves the conversation `id` had in `root`.
pub fn conversation(claude_dir: &Path, root: &Path, id: &str) -> PathBuf {
    let folder = claude_dir.join("projects").join(folder_name(root));
    folder.join(format!("{id}.jsonl"))
}

/// The id of the conversation last written in `root`, the one `claude --continue` would pick.
pub fn latest_conversation(claude_dir: &Path, root: &Path) -> Option<String> {
    let folder = claude_dir.join("projects").join(folder_name(root));
    (fs::read_dir(folder).ok()?.flatten())
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .and_then(|entry| Some(entry.path().file_stem()?.to_str()?.to_owned()))
}

/// Whether `id` looks like a conversation's id. One read from a file mustn't pass as an option.
pub fn is_id(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('-') && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// A new random (version 4) UUID, for a conversation's id.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    // ponytail: std's randomly keyed hasher as the randomness, rather than a crate for it. Each
    // RandomState gets new keys, so ids don't repeat; they aren't secrets.
    let random = || {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        hasher.write_u128(now.map_or(0, |since| since.as_nanos()));
        hasher.finish()
    };
    let (a, b) = (random(), random());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        (b >> 48) & 0x3fff | 0x8000,
        b & 0xffff_ffff_ffff
    )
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
        fs::remove_dir_all(&claude).unwrap();
    }
}
