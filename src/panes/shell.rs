//! The git branch in a terminal tab's prompt, after the directory, for wherever the shell is.
//!
//! zsh starts with a ZDOTDIR of kalipso-cli's own, whose startup files run the user's own and
//! then hook the prompt, and bash with a PROMPT_COMMAND that hooks it. Other shells, and prompts
//! that show git already or no directory, are left as they are. Both also get `x` as `exit`.

use std::fs;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

/// zsh's startup files, in the ZDOTDIR kalipso-cli gives it.
const ZSH: [(&str, &str); 4] = [
    (".zshenv", include_str!("shell/zshenv")),
    (".zprofile", include_str!("shell/zprofile")),
    (".zshrc", include_str!("shell/zshrc")),
    ("branch.zsh", include_str!("shell/branch.zsh")),
];

/// What bash runs before each prompt.
const BASH: &str = include_str!("shell/branch.bash");

/// Makes `command`, the user's own shell, show the git branch in its prompt.
pub fn hook(command: &mut CommandBuilder) {
    if cfg!(windows) {
        return;
    }
    let shell = PathBuf::from(command.get_shell());
    match shell.file_name().and_then(|name| name.to_str()) {
        Some("zsh") => {
            let dir = zdotdir();
            if write(&dir).is_ok() {
                if let Some(own) = command.get_env("ZDOTDIR").map(ToOwned::to_owned) {
                    command.env("KALIPSO_USER_ZDOTDIR", own);
                }
                command.env("ZDOTDIR", dir);
            }
        }
        Some("bash") => {
            let hook = r#"eval "$KALIPSO_PROMPT""#;
            let before = command
                .get_env("PROMPT_COMMAND")
                .and_then(|before| before.to_str());
            // Hooked already, as a kalipso-cli started from one of the window's shells is.
            if before.is_some_and(|before| before.contains(hook)) {
                return;
            }
            let hook = match before.filter(|before| !before.trim().is_empty()) {
                Some(before) => format!("{before}\n{hook}"),
                None => hook.to_owned(),
            };
            command.env("KALIPSO_PROMPT", BASH);
            command.env("PROMPT_COMMAND", hook);
        }
        _ => {}
    }
}

/// Makes this process the user's login shell, with the git branch in its prompt: the Kalipso
/// window's shells, through `kalipso-cli --shell`, and the welcome's Terminal. Returns only if
/// that fails.
pub fn login() -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut command = CommandBuilder::new_default_prog();
    hook(&mut command);
    let shell = command.get_shell();
    let name = shell.rsplit('/').next().unwrap_or(&shell);
    std::process::Command::new(&shell)
        .arg0(format!("-{name}")) // A login shell, as WezTerm starts one.
        .envs(command.iter_extra_env_as_str())
        .exec()
}

/// Where zsh's startup files go: by kalipso-cli's settings, the user's own.
fn zdotdir() -> PathBuf {
    let config = crate::project::lsp::default_config_path();
    let base = config.parent().unwrap_or(Path::new("."));
    base.join("shell").join("zsh")
}

/// Writes zsh's startup files into `dir`, where they aren't already.
fn write(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    for (name, text) in ZSH {
        let path = dir.join(name);
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            fs::write(path, text)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/shell.rs"]
mod tests;
