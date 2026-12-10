//! Updates: a look at the latest release every hour, and the official installer when the user
//! takes it.

use std::env;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::Duration;

use crate::app::Event;

/// GitHub redirects this to the latest release's tag. Unlike the API, it has no rate limit.
const LATEST: &str = "https://github.com/alexcolls/kalipso/releases/latest";
const INSTALLERS: &str = "https://raw.githubusercontent.com/alexcolls/kalipso/main";
const EVERY: Duration = Duration::from_secs(60 * 60);
/// Set by the Kalipso program to its own path, so kalipso-cli knows it runs in its window.
const APP_VAR: &str = "KALIPSO_APP";
/// Set on a reopened Kalipso whose Claude had a conversation open, to continue it.
pub const CONTINUE_VAR: &str = "KALIPSO_CONTINUE";

/// Whether to look for updates, a setting in the footer's Kalipso popover.
pub static ENABLED: AtomicBool = AtomicBool::new(true);

/// Sends `Event::Update` with the latest release's tag while it's newer than this build: now,
/// then every hour, unless [`ENABLED`] is off.
pub fn watch(tx: SyncSender<Event>) {
    thread::spawn(move || {
        loop {
            if ENABLED.load(Ordering::Relaxed)
                && let Some(tag) = latest().filter(|tag| newer(tag, env!("CARGO_PKG_VERSION")))
            {
                let _ = tx.send(Event::Update(tag));
            }
            thread::sleep(EVERY);
        }
    });
}

fn latest() -> Option<String> {
    let out = Command::new("curl")
        .args([
            "-fsSLI",
            "-m",
            "30", // A stalled request would end the checks for the session.
            "-o",
            "/dev/null",
            "-w",
            "%{url_effective}",
            LATEST,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let url = String::from_utf8(out.stdout).ok()?;
    out.status
        .success()
        .then(|| url.rsplit('/').next().unwrap_or_default().to_owned())
}

fn version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || parts.next()?.parse().ok();
    Some([next()?, next()?, next()?])
}

/// Whether release `tag` is newer than `current`. Tags that aren't plain versions never are.
pub fn newer(tag: &str, current: &str) -> bool {
    matches!((version(tag), version(current)), (Some(tag), Some(current)) if tag > current)
}

fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Runs the latest installer in the background and sends `Event::Installed`. The Kalipso
/// program's installer if it's installed, as it brings kalipso-cli too.
pub fn install(tx: SyncSender<Event>) {
    thread::spawn(move || {
        let script = if home().join(".local/bin/kalipso").is_symlink() {
            "install.sh"
        } else {
            "install-cli.sh"
        };
        // Not `curl | sh`, which runs an empty script, and succeeds, when the download fails.
        let out = Command::new("sh")
            .args([
                "-c",
                r#"script=$(curl -fsSL "$1") && sh -c "$script""#,
                "sh",
            ])
            .arg(format!("{INSTALLERS}/{script}"))
            .stdin(Stdio::null())
            .output();
        let result = match out {
            Ok(out) if out.status.success() => Ok(()),
            // The installers explain what went wrong in their last line.
            Ok(out) => Err(String::from_utf8_lossy(&out.stderr)
                .lines()
                .rfind(|line| !line.trim().is_empty())
                .unwrap_or("the installer failed")
                .to_owned()),
            Err(err) => Err(err.to_string()),
        };
        let _ = tx.send(Event::Installed(result));
    });
}

/// Opens the updated Kalipso in `root`: a new window when this runs in one, as this one closes
/// when kalipso-cli exits, or else kalipso-cli again in this terminal. With `resume`, Claude
/// continues its conversation.
pub fn reopen(root: &Path, resume: bool) -> io::Result<()> {
    let program = |path| {
        let mut command = Command::new(path);
        command.arg(root);
        if resume {
            command.env(CONTINUE_VAR, "1");
        }
        command
    };
    match env::var_os(APP_VAR) {
        // In its own process group, so it outlives this window.
        Some(app) => program(app)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(drop),
        None => Err(program(home().join(".local/bin/kalipso-cli").into()).exec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_plain_version_is_newer() {
        assert!(newer("v0.6.0", "0.5.0"));
        assert!(newer("v0.5.10", "0.5.9"), "numbers, not text");
        assert!(newer("v1.0.0", "0.99.99"));
        assert!(!newer("v0.5.0", "0.5.0"));
        assert!(!newer("v0.4.9", "0.5.0"));
        assert!(!newer("v0.6.0-rc1", "0.5.0"), "pre-releases aren't offered");
        assert!(!newer("releases", "0.5.0"), "no release yet");
        assert!(!newer("", "0.5.0"));
    }
}
