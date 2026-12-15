//! Unit tests for `src/panes/shell.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items. They run the real zsh and bash, where they're installed.

use super::*;
use std::process::Command;

/// Kali's two-line zsh prompt, from its .zshrc.
const KALI: &str = "%F{%(#.blue.green)}┌──(%B%F{%(#.red.blue)}%n㉿%m%b%F{%(#.blue.green)})-[%B%F{reset}%(6~.%-1~/…/%4~.%5~)%b%F{%(#.blue.green)}]\n└─%B%(#.%F{red}#.%F{blue}$)%b%F{reset} ";

/// A repository on branch `feat/x`, in a folder of its own.
fn repo(name: &str) -> PathBuf {
    let dir = crate::test_support::dir(&format!("shell-{name}"));
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    git(&["init", "-q", "-b", "feat/x"]);
    dir
}

/// `shell`'s output for `args` in `dir`, or `None` if `shell` isn't installed.
fn run(shell: &str, args: &[&str], dir: &Path, env: &[(&str, &str)]) -> Option<String> {
    let out = Command::new(shell)
        .args(args)
        .current_dir(dir)
        .env_remove("PROMPT_COMMAND")
        .envs(env.iter().copied())
        .output()
        .ok()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8(out.stdout).unwrap())
}

/// What a prompt shows, without its colors and its marks for zero-width text.
fn visible(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            '\x01' | '\x02' => {}
            c => out.push(c),
        }
    }
    out
}

/// zsh's PROMPT once `branch.zsh` has hooked `prompt`, and what it shows in `dir`.
fn zsh(prompt: &str, dir: &Path) -> Option<(String, String)> {
    let script = format!(
        "{}\nPROMPT=$KALIPSO_TEST_PROMPT\n_kalipso_branch\nprint -rn -- $PROMPT $'\\0' \"${{(%)${{(e)PROMPT}}}}\"",
        ZSH[3].1
    );
    let out = run(
        "zsh",
        &["-f", "-c", &script],
        dir,
        &[("KALIPSO_TEST_PROMPT", prompt)],
    )?;
    let (hooked, shown) = out.split_once(" \0 ")?;
    Some((hooked.to_owned(), visible(shown)))
}

#[cfg(unix)]
#[test]
fn zsh_shows_the_branch_after_the_directory() {
    let dir = repo("zsh");
    let Some((hooked, shown)) = zsh(KALI, &dir) else {
        eprintln!("no zsh: skipped");
        return;
    };
    // After Kali's -[dir], another bracket, and the prompt's own green back for it.
    assert!(
        hooked.contains("%b%F{%(#.blue.green)}]${_kalipso_b:+-[}%F{13}${_kalipso_b}%F{%(#.blue.green)}${_kalipso_b:+]}\n└─"),
        "{hooked}"
    );
    let folder = dir.file_name().unwrap().to_str().unwrap();
    assert!(
        shown.contains(&format!("{folder}]-[feat/x]\n└─")),
        "{shown}"
    );

    // A one-line prompt: a space, then the bracket.
    let (_, shown) = zsh("%n@%m:%~%# ", &dir).unwrap();
    assert!(shown.ends_with(&format!("{folder} [feat/x]% ")), "{shown}");
    // Outside a repository, nothing.
    let (_, shown) = zsh("%n@%m:%~%# ", &std::env::temp_dir()).unwrap();
    assert!(!shown.contains('['), "{shown}");
    // A window title's directory is skipped for the prompt's own.
    let (hooked, _) = zsh("%{\x1b]0;%~\x07%}%~%# ", &dir).unwrap();
    assert!(
        hooked.starts_with("%{\x1b]0;%~\x07%}%~${_kalipso_b"),
        "{hooked}"
    );
    // Prompts that show git already, or no directory, stay as they are.
    for prompt in ["%~ $(git_prompt_info)%# ", "%n@%m%# "] {
        assert_eq!(zsh(prompt, &dir).unwrap().0, prompt);
    }
}

#[cfg(unix)]
#[test]
fn bash_shows_the_branch_after_the_directory() {
    let dir = repo("bash");
    // Debian's, with the window title it sets in front.
    let debian =
        r"\[\e]0;\u@\h: \w\a\]\[\033[01;32m\]\u@\h\[\033[00m\]:\[\033[01;34m\]\w\[\033[00m\]\$ ";
    // ${PS1@P}, what the prompt shows, is bash 4.4's: macOS's bash 3.2 checks the hook only.
    let script = "PS1=$KALIPSO_TEST_PROMPT; eval \"$KALIPSO_PROMPT\"; printf '%s\\0' \"$PS1\"; \
        ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404)) && printf '%s' \"${PS1@P}\"; true";
    let env = [("KALIPSO_PROMPT", BASH), ("KALIPSO_TEST_PROMPT", debian)];
    let Some(out) = run("bash", &["--norc", "--noprofile", "-c", script], &dir, &env) else {
        eprintln!("no bash: skipped");
        return;
    };
    let (hooked, shown) = out.split_once('\0').unwrap();
    assert!(
        hooked.ends_with(
            r"\w\[\033[00m\]${_kalipso_b:+ [}\[\e[95m\]${_kalipso_b}\[\033[00m\]${_kalipso_b:+]}\$ "
        ),
        "{hooked}"
    );
    let folder = dir.file_name().unwrap().to_str().unwrap();
    if !shown.is_empty() {
        assert!(
            visible(shown).ends_with(&format!("{folder} [feat/x]$ ")),
            "{shown}"
        );
    }
}

#[test]
fn shells_get_the_hook_and_zsh_its_startup_files() {
    let mut command = CommandBuilder::new_default_prog();
    command.env("SHELL", "/bin/bash");
    command.env("PROMPT_COMMAND", "history -a");
    hook(&mut command);
    if command.get_shell().ends_with("bash") {
        let env = |key: &str| {
            command
                .get_env(key)
                .and_then(|v| v.to_str())
                .map(str::to_owned)
        };
        assert_eq!(
            env("PROMPT_COMMAND").as_deref(),
            Some("history -a\neval \"$KALIPSO_PROMPT\"")
        );
        assert_eq!(env("KALIPSO_PROMPT").as_deref(), Some(BASH));
        // A bash hooked already, as the window's are, is hooked once.
        let mut again = command.clone();
        hook(&mut again);
        assert_eq!(again, command);
    }

    let mut command = CommandBuilder::new_default_prog();
    command.env("SHELL", "/usr/bin/zsh");
    command.env("ZDOTDIR", "/home/someone/.config/zsh");
    hook(&mut command);
    if command.get_shell().ends_with("zsh") {
        let dir = PathBuf::from(command.get_env("ZDOTDIR").unwrap());
        // By the settings: each test has its own.
        assert!(dir.ends_with("shell/zsh"), "{dir:?}");
        for (name, text) in ZSH {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), text, "{name}");
        }
        let own = command.get_env("KALIPSO_USER_ZDOTDIR").unwrap();
        assert_eq!(own, "/home/someone/.config/zsh");
    }
}

#[cfg(unix)]
#[test]
fn x_exits_unless_it_is_the_users_already() {
    let dir = repo("x");
    let zsh = |before: &str| {
        run(
            "zsh",
            &["-f", "-c", &format!("{before}\n{}\nwhence -v x", ZSH[3].1)],
            &dir,
            &[],
        )
    };
    let bash = |before: &str| {
        run(
            "bash",
            // Interactive, as a terminal's bash is, it sees aliases.
            &[
                "-c",
                &format!("shopt -s expand_aliases\n{before}\n{BASH}\nalias x"),
            ],
            &dir,
            &[],
        )
    };
    if let Some(out) = zsh("") {
        assert_eq!(out, "x is an alias for exit\n");
        assert!(
            zsh("x() { :; }")
                .unwrap()
                .starts_with("x is a shell function")
        );
    }
    if let Some(out) = bash("") {
        assert_eq!(out, "alias x='exit'\n");
        assert_eq!(bash("alias x=xdg-open").unwrap(), "alias x='xdg-open'\n");
    }
}
