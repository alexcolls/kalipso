//! The footer's Stats popover: what the project holds and its history, at a glance.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use ignore::WalkBuilder;

use crate::git;

/// Bigger files aren't read, as in the search.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
// ponytail: stops counting at this many files so huge trees stay quick; drop the cap if exact
// numbers there matter more than the wait.
const MAX_FILES: usize = 20_000;

/// A row of the popover: a label, then its value.
pub fn row(label: &str, value: impl std::fmt::Display) -> String {
    format!("{label:<13}{value}")
}

/// The project's files and lines, by kind, then its git history. Slow on big trees, so it runs
/// in the background.
pub fn collect(root: &Path) -> Vec<String> {
    let code = count(root);
    let more = if code.capped { "+" } else { "" };
    let mut rows = vec![
        row("Files", format!("{}{more}", code.files)),
        row("Lines", format!("{}{more}", code.lines)),
    ];
    let mut kinds: Vec<(String, usize)> = code.kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let shares: Vec<String> = (kinds.iter().take(4))
        .map(|(kind, lines)| format!("{kind} {}%", lines * 100 / code.lines.max(1)))
        .collect();
    if !shares.is_empty() {
        rows.push(row("Languages", shares.join(" · ")));
    }
    rows.push(row("TODO/FIXME", code.todos));

    let git = |args: &[&str]| git::query(root, args).filter(|text| !text.is_empty());
    let Some(commits) = git(&["rev-list", "--count", "HEAD"]) else {
        return rows; // Not a repository, or nothing committed yet.
    };
    rows.push(row("Commits", commits));
    // The newest tag, even on another branch, as releases often are.
    let newest = [
        "for-each-ref",
        "--sort=-v:refname", // Breaks ties: the last --sort comes first.
        "--sort=-creatordate",
        "--count=1",
        "--format=%(refname:short)",
    ];
    // A tag named like `-x` would reach git as an option.
    let tag = git(&[&newest[..], &["refs/tags"]].concat()).filter(|tag| git::is_ref(tag));
    if let Some(tag) = tag {
        // Commits here that it doesn't have.
        let since = git(&["rev-list", "--count", &format!("{tag}..HEAD")]);
        let at = match since.as_deref() {
            Some("0") | None => String::new(),
            Some("1") => ", 1 commit since".to_owned(),
            Some(count) => format!(", {count} commits since"),
        };
        rows.push(row("Latest tag", format!("{tag}{at}")));
    }
    if let Some(people) = git(&["shortlog", "-sn", "HEAD"]) {
        rows.push(row("Contributors", people.lines().count()));
    }
    if let Some(first) = git(&["log", "--max-parents=0", "--format=%cs (%cr)", "HEAD"]) {
        rows.push(row("Started", first.lines().last().unwrap_or_default()));
    }
    if let Some(last) = git(&["log", "-1", "--format=%h %s (%cr)"]) {
        rows.push(row("Last commit", last));
    }
    let (local, remote) = git::branches(root);
    rows.push(row(
        "Branches",
        format!("{} local, {} remote", local.len(), remote.len()),
    ));
    let stashes = git(&["stash", "list"]).map_or(0, |list| list.lines().count());
    rows.push(row("Stashes", stashes));
    if let Some(url) = git(&["remote", "get-url", "origin"]) {
        rows.push(row("Remote", without_credentials(&url)));
    }
    rows
}

#[derive(Default)]
struct Code {
    files: usize,
    lines: usize,
    todos: usize,
    /// Lines by file extension, or by name for files without one.
    kinds: HashMap<String, usize>,
    capped: bool,
}

/// Counts what git doesn't ignore, leaving out dotfiles, lock files, binary files and big ones.
fn count(root: &Path) -> Code {
    let mut code = Code::default();
    for entry in WalkBuilder::new(root).build().flatten() {
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.ends_with(".lock") || name.contains("-lock.") {
            continue; // Written by package managers, not people.
        }
        if code.files == MAX_FILES {
            code.capped = true;
            break;
        }
        code.files += 1;
        if entry
            .metadata()
            .map_or(true, |meta| meta.len() > MAX_FILE_BYTES)
        {
            continue;
        }
        let Ok(bytes) = fs::read(entry.path()) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines = text.lines().count();
        code.lines += lines;
        code.todos += (text.lines())
            .filter(|line| line.contains("TODO") || line.contains("FIXME"))
            .count();
        let path = entry.path();
        let kind = (path.extension().or(path.file_name()))
            .map_or_else(String::new, |kind| kind.to_string_lossy().into_owned());
        *code.kinds.entry(kind).or_default() += lines;
    }
    code
}

/// `url` without a user name or token, so the popover never shows a secret.
fn without_credentials(url: &str) -> String {
    if let Some((scheme, rest)) = url.split_once("://")
        && let Some((user, host)) = rest.split_once('@')
        && !user.contains('/')
    {
        return format!("{scheme}://{host}");
    }
    url.to_owned()
}

#[cfg(test)]
#[path = "../tests/unit/stats.rs"]
mod tests;
