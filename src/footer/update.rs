//! Updates: a look at the latest release every hour, and the official installer when the user
//! takes it.

use std::env;
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::app::Event;

/// GitHub redirects this to the latest release's tag. Unlike the API, it has no rate limit.
const LATEST: &str = "https://github.com/nexow-ai/kalipso/releases/latest";
const INSTALLERS: &str = "https://raw.githubusercontent.com/nexow-ai/kalipso/main";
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

/// The tag of the last update the user said yes or no to in the Kalipso window, next to
/// Kalipso's settings file `config`, so its other tabs stop asking too.
fn answer_file(config: &Path) -> PathBuf {
    config.with_file_name("update-answered")
}

/// Notes that the user answered the offer of release `tag`, for the window's other tabs.
pub fn answer(config: &Path, tag: &str) {
    let _ = fs::write(answer_file(config), tag);
}

/// The release the user last answered in the Kalipso window, and when by the file's time, which
/// is a few milliseconds coarser than the clock: so a tab tells a new answer by the file changing.
pub fn last_answer(config: &Path) -> Option<(String, SystemTime)> {
    let file = answer_file(config);
    let at = fs::metadata(&file).and_then(|meta| meta.modified()).ok()?;
    Some((fs::read_to_string(&file).ok()?, at))
}

/// Whether an answer to release `tag` still stands for a new offer: a "no" lasts until the next
/// hourly check.
pub fn still_answered(answer: &(String, SystemTime), tag: &str) -> bool {
    answer.0 == tag && answer.1.elapsed().is_ok_and(|age| age < EVERY)
}

fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Runs the latest installer in the background and sends `Event::Installed`. The Kalipso
/// program's installer if it's installed, as it brings kalipso-cli too.
pub fn install(tx: SyncSender<Event>) {
    if cfg!(test) {
        return; // Tests mustn't install over the user's Kalipso.
    }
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

/// Opens the updated kalipso-cli in `root`, in this terminal. With `resume`, Claude continues its
/// conversation. Returns only if it couldn't.
pub fn reopen(root: &Path, resume: bool) -> io::Error {
    let mut command = Command::new(home().join(".local/bin/kalipso-cli"));
    command.arg(root);
    if resume {
        command.env(CONTINUE_VAR, "1");
    }
    command.exec()
}

/// Opens the updated Kalipso window once this one's program has quit, as a new one started
/// meanwhile would open in it. Started from home, it reopens the tabs this one had, each with its
/// session: see `gui-startup` in `desktop/kalipso.lua`.
// ponytail: waits on kalipso-cli's parent, the window's program for every tab it opens; one
// typed in a shell there waits on that shell. WEZTERM_UNIX_SOCKET ends in the program's pid if
// that ever matters.
pub fn relaunch() -> io::Result<()> {
    if cfg!(test) {
        return Ok(()); // Tests may run in the window, and mustn't open another.
    }
    let app = env::var_os(APP_VAR).ok_or_else(|| io::Error::other("not in the Kalipso window"))?;
    Command::new("sh")
        .args([
            "-c",
            r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2""#,
            "sh",
        ])
        .arg(std::os::unix::process::parent_id().to_string())
        .arg(app)
        .current_dir(home())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0) // So it outlives this window.
        .spawn()
        .map(drop)
}

#[cfg(test)]
#[path = "../../tests/unit/update.rs"]
mod tests;
