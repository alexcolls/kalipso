//! Read-only git information for the file tree and the editor's gutter.
//!
//! This runs in the background on whatever folder is open, which may not be trusted, so
//! it must never run anything that a repository's own config points at.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Line pairs the diff may compare. Past this, a changed region is marked as a whole.
const MAX_DIFF_CELLS: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Modified,
    Added,
}

pub struct Snapshot {
    pub head: Option<String>,
    /// Every branch, tag and remote ref with its commit, to notice when any moves, as when an
    /// agent commits in another worktree, makes a tag or fetches.
    pub refs: String,
    pub changes: HashMap<PathBuf, Change>,
    /// Requested files as they are at HEAD. `None` if a file isn't in HEAD or isn't text.
    pub bases: Vec<(PathBuf, Option<String>)>,
    /// Each changed path with its two status letters, as `git status --short` shows them.
    pub status: Vec<(String, PathBuf)>,
    /// Lines added and removed in each changed text file since HEAD.
    pub counts: HashMap<PathBuf, (usize, usize)>,
}

/// One commit of a branch comparison.
#[derive(Clone)]
pub struct LogLine {
    pub hash: String,
    pub subject: String,
    pub date: String,
}

fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    // core.fsmonitor in a repository's config names a program that `git status` would run.
    command
        .current_dir(dir)
        .args(["-c", "core.fsmonitor=false"])
        .env("GIT_OPTIONAL_LOCKS", "0") // Don't take locks that could block the user's own git.
        // A partial clone fetches missing objects on demand, using transport settings such as
        // core.sshCommand from its config. Older versions of git only obey the second of these.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// `-c` arguments that turn off the filters a repository sets up for itself, which `git status`
/// runs on any file whose contents it has to compare. Filters in the user's own config stay on.
/// `None` means they can't be turned off, so `git status` must not run.
fn filter_overrides(root: &Path) -> Option<Vec<String>> {
    let listing = git(root)
        .args([
            "config",
            "--show-scope",
            "--name-only",
            "-z",
            "--get-regexp",
            r"^filter\.",
        ])
        .output()
        .ok()?;
    // 1 means nothing matched. Anything else could be a git too old for --show-scope.
    if !matches!(listing.status.code(), Some(0 | 1)) {
        return None;
    }
    let mut overrides = Vec::new();
    let mut fields = listing.stdout.split(|byte| *byte == 0);
    while let (Some(scope), Some(name)) = (fields.next(), fields.next()) {
        if matches!(scope, b"global" | b"system") {
            continue;
        }
        let name = std::str::from_utf8(name).ok()?;
        let Some((driver, _)) = name
            .strip_prefix("filter.")
            .and_then(|rest| rest.rsplit_once('.'))
        else {
            continue;
        };
        // `-c` splits at the first =, so it has no way to name this driver.
        if driver.contains('=') {
            return None;
        }
        for setting in ["clean=", "process=", "required=false"] {
            overrides.push("-c".to_owned());
            overrides.push(format!("filter.{driver}.{setting}"));
        }
    }
    Some(overrides)
}

fn output(command: &mut Command) -> Option<Vec<u8>> {
    let result = command.output().ok()?;
    result.status.success().then_some(result.stdout)
}

fn text_line(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    Some(text.trim_end().to_owned())
}

/// What `git args` prints in `root`, or `None` if it fails.
pub fn query(root: &Path, args: &[&str]) -> Option<String> {
    text_line(output(git(root).args(args))?)
}

/// The state of the repository containing `root`, or `None` if there isn't one. `known` is
/// each open file with the HEAD its base text came from. Stale or missing ones get reloaded.
pub fn snapshot(root: &Path, known: &[(PathBuf, Option<String>)]) -> Option<Snapshot> {
    let top = text_line(output(git(root).args(["rev-parse", "--show-toplevel"]))?)?;
    let top = Path::new(&top).canonicalize().ok()?;
    let head = output(git(root).args(["rev-parse", "--verify", "-q", "HEAD"])).and_then(text_line);
    let refs = output(git(root).args(["for-each-ref", "--format=%(objectname) %(refname)"]))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let overrides = filter_overrides(root)?;
    let status = output(git(root).args(&overrides).args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=all",
    ]))?;
    let (changes, status) = parse_status(&status, &top);
    let counts = match &head {
        Some(_) => numstat(git(root).args(&overrides).args(["diff", "HEAD"])),
        None => Vec::new(),
    };
    let counts = (counts.into_iter())
        .map(|(path, count)| (top.join(path), count))
        .collect();
    let mut bases = Vec::new();
    if let Some(head) = &head {
        for (path, loaded_at) in known {
            if loaded_at.as_ref() != Some(head)
                && let Ok(relative) = path.strip_prefix(root)
            {
                // cat-file, because it never runs a repository's text conversion filters.
                let spec = format!("HEAD:./{}", relative.display());
                let text = output(git(root).args(["cat-file", "blob", &spec]))
                    .and_then(|bytes| String::from_utf8(bytes).ok());
                bases.push((path.clone(), text));
            }
        }
    }
    Some(Snapshot {
        head,
        refs,
        changes,
        bases,
        status,
        counts,
    })
}

/// Lines added and removed per text file, from a `git diff` command that gets the rest of the
/// arguments here. Paths are as git prints them.
fn numstat(command: &mut Command) -> Vec<(String, (usize, usize))> {
    let args = [
        "--numstat",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=all",
    ];
    // The arguments so far end in the revisions, so the options go after them, then `--`.
    let Some(bytes) = output(command.args(args).arg("--")) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&bytes)
        .split('\0')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(3, '\t');
            let added = fields.next()?.parse().ok()?; // `-` for a binary file.
            let removed = fields.next()?.parse().ok()?;
            Some((fields.next()?.to_owned(), (added, removed)))
        })
        .collect()
}

/// `--format` for [`LogLine`]s: hash, subject and age, NUL between them.
const LOG_FORMAT: &str = "--format=%h%x00%s%x00%ar";

fn log_lines(bytes: &[u8]) -> Vec<LogLine> {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .map(|line| {
            let mut fields = line.split('\0').map(str::to_owned);
            let mut next = || fields.next().unwrap_or_default();
            LogLine {
                hash: next(),
                subject: next(),
                date: next(),
            }
        })
        .collect()
}

/// One commit of the History tab.
#[derive(Clone, Default)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub parents: Vec<String>,
    pub refs: Vec<Ref>,
    pub author: String,
    pub email: String,
    /// `YYYY-MM-DD HH:MM`, in the author's time zone.
    pub date: String,
    /// How long ago, as `3 hours ago`.
    pub age: String,
    pub subject: String,
    pub body: String,
}

/// A name on a commit.
#[derive(Clone, PartialEq, Debug)]
pub enum Ref {
    /// HEAD, on the named branch or on none.
    Head(Option<String>),
    Branch(String),
    /// A remote branch, as `origin/main`.
    Remote(String),
    Tag(String),
}

impl Ref {
    /// The name, as `git log` shows it.
    pub fn label(&self) -> String {
        match self {
            Ref::Head(Some(branch)) => format!("HEAD -> {branch}"),
            Ref::Head(None) => "HEAD".to_owned(),
            Ref::Branch(name) | Ref::Remote(name) => name.clone(),
            Ref::Tag(name) => format!("tag: {name}"),
        }
    }
}

/// `%D` with `--decorate=full`: `HEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v1`.
/// Other refs, such as the stash and `origin/HEAD`, stay out.
fn parse_refs(decoration: &str) -> Vec<Ref> {
    let decoration = decoration.split(", ").filter(|name| !name.is_empty());
    (decoration.filter_map(|name| {
        let local = |name: &str| name.strip_prefix("refs/heads/").map(str::to_owned);
        if let Some(branch) = name.strip_prefix("HEAD -> ") {
            Some(Ref::Head(Some(
                local(branch).unwrap_or_else(|| branch.to_owned()),
            )))
        } else if name == "HEAD" {
            Some(Ref::Head(None))
        } else if let Some(tag) = name.strip_prefix("tag: refs/tags/") {
            Some(Ref::Tag(tag.to_owned()))
        } else if let Some(remote) = name.strip_prefix("refs/remotes/") {
            (!remote.ends_with("/HEAD")).then(|| Ref::Remote(remote.to_owned()))
        } else {
            local(name).map(Ref::Branch)
        }
    }))
    .collect()
}

/// The newest `limit` commits, children before their parents: on every branch, remote branch
/// and tag, or only HEAD's unless `all`.
pub fn history(root: &Path, all: bool, limit: usize) -> Option<Vec<Commit>> {
    let mut command = git(root);
    command.args([
        "log",
        "--topo-order",
        &format!("--max-count={limit}"),
        "--color=never",
        // Checking a signature runs gpg.program, which the repository's config can name.
        "--no-show-signature",
        "--date=format:%Y-%m-%d %H:%M",
        "--decorate=full",
        // A record separator first, because bodies span lines.
        "--format=%x1e%H%x00%h%x00%P%x00%D%x00%an%x00%ae%x00%ad%x00%ar%x00%s%x00%b",
    ]);
    if all {
        command.args(["--branches", "--remotes", "--tags"]);
    }
    let bytes = output(command.args(["HEAD", "--"]))?;
    let text = String::from_utf8_lossy(&bytes);
    let commits = text.split('\x1e').skip(1).map(|record| {
        let mut fields = record.split('\0');
        let mut next = || fields.next().unwrap_or_default().to_owned();
        let (hash, short, parents, refs) = (next(), next(), next(), next());
        let (author, email, date, age, subject, body) =
            (next(), next(), next(), next(), next(), next());
        Commit {
            hash,
            short,
            parents: parents.split_whitespace().map(str::to_owned).collect(),
            refs: parse_refs(&refs),
            author,
            email,
            date,
            age,
            subject,
            body: body.trim().to_owned(),
        }
    });
    Some(commits.collect())
}

/// Whether `name` can go to git as a branch: never an option, a range or a revision expression.
pub fn is_ref(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || ":^~?*[\\".contains(c))
}

/// The local branches, then the remote ones as `remote/branch`.
pub fn branches(root: &Path) -> (Vec<String>, Vec<String>) {
    let bytes = output(git(root).args([
        "for-each-ref",
        "--format=%(refname)",
        "refs/heads",
        "refs/remotes",
    ]))
    .unwrap_or_default();
    let (mut local, mut remote) = (Vec::new(), Vec::new());
    for name in String::from_utf8_lossy(&bytes).lines() {
        if let Some(name) = name.strip_prefix("refs/heads/") {
            local.push(name.to_owned());
        } else if let Some(name) = name.strip_prefix("refs/remotes/")
            && !name.ends_with("/HEAD")
        {
            remote.push(name.to_owned());
        }
    }
    local.retain(|name| is_ref(name));
    remote.retain(|name| is_ref(name));
    (local, remote)
}

/// What `head` has that `base` doesn't, as a pull request from `head` into `base` would show it.
pub struct Comparison {
    pub base: String,
    pub head: String,
    /// The commits on `head` that aren't on `base`, newest first.
    pub commits: Vec<LogLine>,
    /// Each file changed since the two branches split, with its status letter, relative to
    /// the project.
    pub files: Vec<(String, String)>,
    /// Lines added and removed in each of `files` that is text.
    pub counts: HashMap<String, (usize, usize)>,
}

pub fn compare(root: &Path, base: &str, head: &str) -> Option<Comparison> {
    if !is_ref(base) || !is_ref(head) {
        return None;
    }
    let commits = output(git(root).args([
        "log",
        "--max-count=1000",
        "--color=never",
        "--no-show-signature",
        LOG_FORMAT,
        &format!("{base}..{head}"),
        "--",
    ]))?;
    let names = output(git(root).args([
        "diff",
        "--name-status",
        "-z",
        "--no-renames",
        "--relative",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=all",
        &format!("{base}...{head}"),
        "--",
    ]))?;
    let names = String::from_utf8_lossy(&names);
    let mut fields = names.split('\0');
    let mut files = Vec::new();
    while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
        files.push((code.to_owned(), path.to_owned()));
    }
    let range = format!("{base}...{head}");
    let counts = numstat(git(root).args(["diff", "--relative", &range]));
    Some(Comparison {
        base: base.to_owned(),
        head: head.to_owned(),
        commits: log_lines(&commits),
        files,
        counts: counts.into_iter().collect(),
    })
}

/// The commits on `head` that aren't on `base`, oldest first, with their whole messages.
pub fn range_log(root: &Path, base: &str, head: &str) -> Option<String> {
    if !is_ref(base) || !is_ref(head) {
        return None;
    }
    let bytes = output(git(root).args([
        "log",
        "--reverse",
        "--no-show-signature",
        "--format=%h %B",
        &format!("{base}..{head}"),
        "--",
    ]))?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// How `head` changed since it split from `base`, with a summary of the files first. Only
/// `paths` (relative to the project) if any are given.
pub fn range_diff(root: &Path, base: &str, head: &str, paths: &[&str]) -> Option<String> {
    if !is_ref(base) || !is_ref(head) {
        return None;
    }
    let bytes = output(
        git(root)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args([
                "diff",
                "--stat",
                "--patch",
                "--relative",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--ignore-submodules=all",
                &format!("{base}...{head}"),
                "--",
            ])
            .args(paths),
    )?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// How many commits HEAD is ahead of its upstream branch and behind it, if it has one.
pub fn upstream(root: &Path) -> Option<(usize, usize)> {
    let out =
        output(git(root).args(["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]))?;
    let text = String::from_utf8(out).ok()?;
    let (ahead, behind) = text.trim().split_once('\t')?;
    Some((ahead.parse().ok()?, behind.parse().ok()?))
}

/// Whether HEAD already has `commit`, or a copy of its changes, as from an earlier cherry-pick.
pub fn applied(root: &Path, commit: &str) -> bool {
    if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return false;
    }
    let parent = format!("{commit}~1");
    output(git(root).args(["merge-base", "--is-ancestor", commit, "HEAD"])).is_some()
        || output(git(root).args(["cherry", "HEAD", commit, &parent]))
            .is_some_and(|out| out.starts_with(b"- "))
}

/// How a file differs from HEAD, as a unified diff. Empty if it doesn't, or isn't tracked.
pub fn diff(root: &Path, path: &Path) -> Option<String> {
    let bytes = output(
        git(root)
            .env("GIT_LITERAL_PATHSPECS", "1") // A file named `*` or `:(top)` is just a name.
            .args(filter_overrides(root)?)
            .args([
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--ignore-submodules=all",
                "HEAD",
                "--",
            ])
            .arg(path),
    )?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A commit's message, the files it changed, and its diff.
pub fn show(root: &Path, hash: &str) -> Option<String> {
    if hash.is_empty() || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = output(git(root).args([
        "show",
        "--no-ext-diff",
        // Unlike `git diff`, `git show` runs textconv filters unless told not to.
        "--no-textconv",
        "--no-color",
        "--no-show-signature",
        "--submodule=short",
        "--stat",
        "--patch",
        hash,
        "--",
    ]))?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_status(output: &[u8], top: &Path) -> (HashMap<PathBuf, Change>, Vec<(String, PathBuf)>) {
    let mut changes = HashMap::new();
    let mut status = Vec::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(field) = fields.next() {
        if field.len() < 4 {
            continue;
        }
        let index_state = field[0];
        if matches!(index_state, b'R' | b'C') {
            fields.next(); // The original path follows a rename or copy.
        }
        let change = if matches!(index_state, b'?' | b'A') {
            Change::Added
        } else {
            Change::Modified
        };
        let path = top.join(OsStr::from_bytes(&field[3..]));
        status.push((
            String::from_utf8_lossy(&field[..2]).into_owned(),
            path.clone(),
        ));
        changes.insert(path, change);
    }
    status.sort_by(|a, b| a.1.cmp(&b.1));
    (changes, status)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mark {
    #[default]
    None,
    Added,
    Changed,
    /// Lines were removed just before this one.
    Deleted,
}

/// What each line of `new` looks like compared with `old`.
pub fn line_marks(old: &[String], new: &[String]) -> Vec<Mark> {
    let mut marks = vec![Mark::None; new.len()];
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[start..old.len() - tail];
    let b = &new[start..new.len() - tail];
    for (a_from, a_count, b_from, b_count) in hunks(a, b) {
        for offset in 0..b_count {
            marks[start + b_from + offset] = if offset < a_count {
                Mark::Changed
            } else {
                Mark::Added
            };
        }
        if b_count == 0 && a_count > 0 && a_from <= a.len() && !new.is_empty() {
            let line = (start + b_from).min(new.len() - 1);
            if marks[line] == Mark::None {
                marks[line] = Mark::Deleted;
            }
        }
    }
    marks
}

/// Regions that differ, as (a start, a count, b start, b count), using a longest common subsequence.
fn hunks(a: &[String], b: &[String]) -> Vec<(usize, usize, usize, usize)> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let cells = (a.len() + 1).saturating_mul(b.len() + 1);
    if cells > MAX_DIFF_CELLS {
        return vec![(0, a.len(), 0, b.len())];
    }
    let width = b.len() + 1;
    let mut table = vec![0u32; cells];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] = if a[i] == b[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut result = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut open: Option<(usize, usize)> = None;
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            if let Some((from_a, from_b)) = open.take() {
                result.push((from_a, i - from_a, from_b, j - from_b));
            }
            i += 1;
            j += 1;
            continue;
        }
        open.get_or_insert((i, j));
        if j == b.len() || (i < a.len() && table[(i + 1) * width + j] >= table[i * width + j + 1]) {
            i += 1;
        } else {
            j += 1;
        }
    }
    if let Some((from_a, from_b)) = open {
        result.push((from_a, i - from_a, from_b, j - from_b));
    }
    result
}

#[cfg(test)]
#[path = "../../tests/unit/git.rs"]
pub mod tests;
