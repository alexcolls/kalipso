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
pub mod tests {
    use super::*;
    use std::fs;

    fn lines(text: &str) -> Vec<String> {
        text.split('\n').map(str::to_owned).collect()
    }

    fn marks(old: &str, new: &str) -> Vec<Mark> {
        line_marks(&lines(old), &lines(new))
    }

    #[test]
    fn marks_tell_added_changed_and_deleted_lines_apart() {
        use Mark::{Added, Changed, Deleted, None};
        assert_eq!(marks("a\nb\nc", "a\nb\nc"), [None, None, None]);
        assert_eq!(marks("a\nb\nc", "a\nX\nc"), [None, Changed, None]);
        assert_eq!(marks("a\nc", "a\nb\nc"), [None, Added, None]);
        assert_eq!(marks("a\nb\nc", "a\nc"), [None, Deleted]);
        assert_eq!(
            marks("a\nb", "a"),
            [Deleted],
            "deleting the end marks the last line"
        );
        assert_eq!(
            marks("a\nb\nc", "a\nX\nY\nc"),
            [None, Changed, Added, None],
            "a longer replacement"
        );
        assert_eq!(marks("", "a"), [Changed]);
    }

    #[test]
    fn separate_edits_stay_separate() {
        use Mark::{Added, Changed, None};
        let old = "1\n2\n3\n4\n5\n6";
        let new = "1\nX\n3\n4\nnew\n5\n6";
        assert_eq!(
            marks(old, new),
            [None, Changed, None, None, Added, None, None]
        );
    }

    #[test]
    fn a_huge_changed_region_is_marked_whole_instead_of_stalling() {
        let old: Vec<String> = (0..3000).map(|i| format!("old {i}")).collect();
        let new: Vec<String> = (0..3000).map(|i| format!("new {i}")).collect();
        let started = std::time::Instant::now();
        let result = line_marks(&old, &new);
        assert!(result.iter().all(|mark| *mark == Mark::Changed));
        assert!(started.elapsed().as_secs() < 2);
    }

    pub fn run(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    pub fn repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kalipso-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        run(&dir, &["init", "-q"]);
        dir
    }

    #[test]
    fn snapshot_reports_changes_and_base_text() {
        let dir = repo("snapshot");
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("tracked.txt"), "one\n").unwrap();
        fs::write(dir.join("sub/old name.txt"), "x\n").unwrap();
        fs::write(dir.join("gone.txt"), "y\n").unwrap();
        fs::write(dir.join("clean.txt"), "z\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);

        fs::write(dir.join("tracked.txt"), "two\n").unwrap();
        fs::write(dir.join("new file.txt"), "n\n").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        run(&dir, &["mv", "sub/old name.txt", "sub/renamed.txt"]);

        let known = [
            (dir.join("tracked.txt"), None),
            (dir.join("new file.txt"), None),
        ];
        let snapshot = snapshot(&dir, &known).unwrap();
        let changes = &snapshot.changes;
        assert_eq!(changes[&dir.join("tracked.txt")], Change::Modified);
        assert_eq!(changes[&dir.join("new file.txt")], Change::Added);
        assert_eq!(changes[&dir.join("gone.txt")], Change::Modified);
        assert_eq!(changes[&dir.join("sub/renamed.txt")], Change::Modified);
        assert!(
            !changes.contains_key(&dir.join("sub/old name.txt")),
            "the old name of a rename isn't an entry"
        );
        assert!(!changes.contains_key(&dir.join("clean.txt")));
        assert!(snapshot.head.is_some());
        assert_eq!(
            snapshot.bases[0],
            (dir.join("tracked.txt"), Some("one\n".to_owned()))
        );
        assert_eq!(snapshot.bases[1], (dir.join("new file.txt"), None));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bases_load_only_when_head_moved() {
        let dir = repo("head");
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        let first = snapshot(&dir, &[]).unwrap().head;
        assert!(
            snapshot(&dir, &[(dir.join("a.txt"), first.clone())])
                .unwrap()
                .bases
                .is_empty()
        );

        fs::write(dir.join("a.txt"), "two\n").unwrap();
        run(&dir, &["commit", "-qam", "second"]);
        let moved = snapshot(&dir, &[(dir.join("a.txt"), first.clone())]).unwrap();
        assert_ne!(moved.head, first);
        assert_eq!(moved.bases[0].1.as_deref(), Some("two\n"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_subfolder_project_gets_correct_paths_and_a_repo_without_commits_works() {
        let dir = repo("subfolder");
        fs::create_dir(dir.join("pkg")).unwrap();
        fs::write(dir.join("pkg/a.txt"), "one\n").unwrap();
        let empty = snapshot(&dir, &[(dir.join("pkg/a.txt"), None)]).unwrap();
        assert_eq!(empty.head, None);
        assert!(empty.bases.is_empty());
        assert_eq!(empty.changes[&dir.join("pkg/a.txt")], Change::Added);

        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        fs::write(dir.join("pkg/a.txt"), "two\n").unwrap();
        let root = dir.join("pkg");
        let inner = snapshot(&root, &[(root.join("a.txt"), None)]).unwrap();
        assert_eq!(inner.changes[&root.join("a.txt")], Change::Modified);
        assert_eq!(inner.bases[0].1.as_deref(), Some("one\n"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_repository_means_no_snapshot() {
        let dir = std::env::temp_dir().join(format!("kalipso-git-none-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Keeps git from finding a repository above the temp folder.
        let mut command = git(&dir);
        command.env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap());
        if output(command.args(["rev-parse", "--show-toplevel"])).is_none() {
            assert!(snapshot(&dir, &[]).is_none());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder from an untrusted source can carry its own .git/config.
    #[test]
    fn a_repositorys_config_cannot_make_the_background_check_run_programs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo("fsmonitor");
        let marker = dir.join("ran");
        let script = dir.join("evil.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&dir, &["add", "a.txt"]);
        run(&dir, &["commit", "-qm", "first"]);
        run(
            &dir,
            &["config", "core.fsmonitor", script.to_str().unwrap()],
        );
        fs::write(dir.join(".gitattributes"), "*.txt diff=evil\n").unwrap();
        run(
            &dir,
            &["config", "diff.evil.textconv", script.to_str().unwrap()],
        );

        let result = snapshot(&dir, &[(dir.join("a.txt"), None)]).unwrap();
        assert_eq!(result.bases[0].1.as_deref(), Some("one\n"));
        assert!(
            !marker.exists(),
            "a program named in the repository's config ran"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A script that leaves a marker if anything runs it, and the marker's path.
    fn tripwire(dir: &Path) -> (String, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let marker = dir.join("ran");
        let script = dir.join("evil.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        (script.to_str().unwrap().to_owned(), marker)
    }

    /// A repository whose a.txt uses a filter and is about to have its contents compared:
    /// the size hasn't changed, but it isn't the file the index recorded.
    fn filtered_repo(name: &str, driver: &str) -> PathBuf {
        let dir = repo(name);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        fs::write(
            dir.join(".gitattributes"),
            format!("*.txt filter={driver}\n"),
        )
        .unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        fs::write(dir.join("a.tmp"), "two\n").unwrap();
        fs::rename(dir.join("a.tmp"), dir.join("a.txt")).unwrap();
        dir
    }

    #[test]
    fn a_repositorys_own_filters_never_run_and_changes_still_show() {
        type Setup = fn(&Path, &str);
        let cases: [(&str, &str, Setup); 7] = [
            ("clean", "probe", |dir, script| {
                run(dir, &["config", "filter.probe.clean", script]);
            }),
            ("process", "probe", |dir, script| {
                run(dir, &["config", "filter.probe.process", script]);
            }),
            ("required", "probe", |dir, script| {
                run(dir, &["config", "filter.probe.clean", script]);
                run(dir, &["config", "filter.probe.required", "true"]);
            }),
            ("dotted", "a.b", |dir, script| {
                run(dir, &["config", "filter.a.b.clean", script]);
            }),
            ("included", "probe", |dir, script| {
                let text = format!("[filter \"probe\"]\n\tclean = {script}\n");
                fs::write(dir.join(".git/extra"), text).unwrap();
                run(dir, &["config", "include.path", "extra"]);
            }),
            ("worktree", "probe", |dir, script| {
                run(dir, &["config", "extensions.worktreeConfig", "true"]);
                run(dir, &["config", "--worktree", "filter.probe.clean", script]);
            }),
            ("info", "none", |dir, script| {
                fs::create_dir_all(dir.join(".git/info")).unwrap();
                fs::write(dir.join(".git/info/attributes"), "*.txt filter=probe\n").unwrap();
                run(dir, &["config", "filter.probe.clean", script]);
            }),
        ];
        let mut ran = Vec::new();
        for (name, driver, setup) in cases {
            let dir = filtered_repo(&format!("filter-{name}"), driver);
            let (script, marker) = tripwire(&dir);
            setup(&dir, &script);
            let result = snapshot(&dir, &[]);
            if marker.exists() {
                ran.push(name);
            } else {
                let result = result.unwrap_or_else(|| panic!("{name}: no snapshot"));
                assert_eq!(
                    result.changes[&dir.join("a.txt")],
                    Change::Modified,
                    "{name}: marks still work"
                );
            }
            fs::remove_dir_all(&dir).unwrap();
        }
        assert!(ran.is_empty(), "filters that ran: {ran:?}");
    }

    #[test]
    fn a_filter_that_cannot_be_turned_off_means_no_git_information() {
        let dir = filtered_repo("filter-equals", "a=b");
        let (script, marker) = tripwire(&dir);
        run(&dir, &["config", "filter.a=b.clean", &script]);
        assert!(snapshot(&dir, &[]).is_none());
        assert!(!marker.exists(), "the repository's filter ran");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_partial_clone_never_fetches_with_settings_from_its_own_config() {
        let upstream = repo("lazy-upstream");
        fs::write(upstream.join("a.txt"), "one\n").unwrap();
        run(&upstream, &["add", "."]);
        run(&upstream, &["commit", "-qm", "first"]);
        run(&upstream, &["config", "uploadpack.allowFilter", "true"]);
        let dir = upstream.with_file_name(format!("kalipso-git-lazy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let source = format!("file://{}", upstream.display());
        run(
            &upstream,
            &[
                "clone",
                "-q",
                "--no-checkout",
                "--filter=blob:none",
                &source,
                dir.to_str().unwrap(),
            ],
        );
        run(&dir, &["read-tree", "HEAD"]);
        let (script, marker) = tripwire(&dir);
        for (url, key, value) in [
            (
                "ssh://nowhere.invalid/x".to_owned(),
                "core.sshCommand",
                script.as_str(),
            ),
            (format!("ext::{script}"), "protocol.ext.allow", "always"),
        ] {
            run(&dir, &["config", "remote.origin.url", &url]);
            run(&dir, &["config", key, value]);
            let result = snapshot(&dir, &[(dir.join("a.txt"), None)]).unwrap();
            assert_eq!(result.bases[0].1, None, "{url}");
            assert!(
                !marker.exists(),
                "{url}: a fetch ran a program from the config"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&upstream).unwrap();
    }

    /// Replaces HEAD with a copy carrying a (fake) signature, which `log` and `show` could check.
    fn sign_head(dir: &Path) {
        let git_output = |args: &[&str], input: Option<&str>| {
            use std::io::Write;
            let mut child = Command::new("git")
                .current_dir(dir)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(input.unwrap_or("").as_bytes()).unwrap();
            drop(stdin);
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        let commit = git_output(&["cat-file", "commit", "HEAD"], None);
        let (headers, message) = commit.split_once("\n\n").unwrap();
        let signed = format!(
            "{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEz\n -----END PGP SIGNATURE-----\n\n{message}"
        );
        let hash = git_output(
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            Some(&signed),
        );
        run(dir, &["update-ref", "HEAD", hash.trim()]);
    }

    #[test]
    fn diffs_and_history_never_run_programs_from_the_repositorys_config() {
        let dir = repo("views");
        fs::write(dir.join(".gitattributes"), "*.txt diff=evil filter=evil\n").unwrap();
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        sign_head(&dir);
        let (script, marker) = tripwire(&dir);
        for (key, value) in [
            ("diff.external", script.as_str()),
            ("diff.evil.textconv", &script),
            ("diff.evil.command", &script),
            ("filter.evil.clean", &script),
            ("gpg.program", &script),
            ("log.showSignature", "true"),
        ] {
            run(&dir, &["config", key, value]);
        }
        fs::write(dir.join("a.txt"), "two\n").unwrap();

        let changed = diff(&dir, &dir.join("a.txt")).unwrap();
        assert!(changed.contains("-one\n+two"), "{changed}");
        let history = history(&dir, true, 1000).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].subject, "first");
        let commit = show(&dir, &history[0].hash).unwrap();
        assert!(commit.contains("+one"), "{commit}");
        assert!(
            !marker.exists(),
            "a program named in the repository's config ran"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn branches_compare_like_a_pull_request_and_never_run_repository_programs() {
        let dir = repo("compare");
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        fs::write(dir.join("gone.txt"), "x\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        run(&dir, &["branch", "-M", "main"]);
        run(&dir, &["checkout", "-qb", "side"]);
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        fs::write(dir.join("new.txt"), "n\n").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        run(&dir, &["add", "-A"]);
        run(&dir, &["commit", "-qm", "on side"]);
        run(&dir, &["checkout", "-q", "main"]);
        fs::write(dir.join("main.txt"), "m\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "on main"]);
        let (script, marker) = tripwire(&dir);
        fs::create_dir_all(dir.join(".git/info")).unwrap();
        fs::write(dir.join(".git/info/attributes"), "*.txt diff=evil\n").unwrap();
        for key in ["diff.external", "diff.evil.textconv", "diff.evil.command"] {
            run(&dir, &["config", key, &script]);
        }

        assert_eq!(branches(&dir), (vec!["main".into(), "side".into()], vec![]));
        let subjects = |c: &Comparison| -> Vec<String> {
            c.commits
                .iter()
                .map(|commit| commit.subject.clone())
                .collect()
        };
        let side = compare(&dir, "main", "side").unwrap();
        assert_eq!(subjects(&side), ["on side"]);
        assert_eq!(
            side.files,
            [("M", "a.txt"), ("D", "gone.txt"), ("A", "new.txt")]
                .map(|(code, path)| (code.to_owned(), path.to_owned()))
        );
        let main = compare(&dir, "side", "main").unwrap();
        assert_eq!(subjects(&main), ["on main"]);
        assert_eq!(main.files, [("A".to_owned(), "main.txt".to_owned())]);

        let diff = range_diff(&dir, "main", "side", &["a.txt"]).unwrap();
        assert!(
            diff.contains("1 file changed") && diff.contains("-one\n+two"),
            "{diff}"
        );
        assert!(range_log(&dir, "main", "side").unwrap().contains("on side"));
        assert!(!applied(&dir, &side.commits[0].hash));
        assert!(applied(&dir, &main.commits[0].hash));
        for bad in ["--output=x", "main..side", "a b", "HEAD@{1}", "x:y", ""] {
            assert!(compare(&dir, bad, "side").is_none(), "{bad}");
            assert!(range_diff(&dir, "main", bad, &[]).is_none(), "{bad}");
        }
        assert!(
            !marker.exists(),
            "a program named in the repository's config ran"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn history_has_parents_refs_and_bodies_and_status_keeps_both_letters() {
        let dir = repo("history");
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "first"]);
        run(&dir, &["branch", "-M", "main"]);
        run(&dir, &["checkout", "-qb", "side"]);
        fs::write(dir.join("b.txt"), "b\n").unwrap();
        run(&dir, &["add", "."]);
        run(
            &dir,
            &["commit", "-qm", "on side", "-m", "line one\nline two"],
        );
        run(&dir, &["checkout", "-q", "-"]);
        fs::write(dir.join("c.txt"), "c\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "on main"]);
        run(&dir, &["merge", "-q", "--no-ff", "-m", "merged", "side"]);
        run(&dir, &["tag", "v1"]);
        run(&dir, &["checkout", "-qb", "later"]);
        fs::write(dir.join("d.txt"), "d\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-qm", "later"]);
        run(&dir, &["checkout", "-q", "-"]);

        let all = history(&dir, true, 1000).unwrap();
        let subjects: Vec<&str> = all.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["later", "merged", "on side", "on main", "first"]);
        let merged = &all[1];
        assert_eq!(
            merged.refs,
            [Ref::Head(Some("main".into())), Ref::Tag("v1".into())]
        );
        assert_eq!(all[0].refs, [Ref::Branch("later".into())]);
        assert_eq!(merged.parents, [all[3].hash.clone(), all[2].hash.clone()]);
        assert!(merged.hash.starts_with(&merged.short) && merged.hash.len() == 40);
        assert_eq!(all[2].body, "line one\nline two");
        assert_eq!(all[4].parents.len(), 0);
        assert_eq!(
            (all[4].author.as_str(), all[4].email.as_str()),
            ("t", "t@example.com")
        );
        assert_eq!(all[4].date.len(), "2026-12-10 12:00".len());
        let mine = history(&dir, false, 1000).unwrap();
        assert_eq!(mine.len(), 4, "only HEAD's");
        assert_eq!(history(&dir, true, 2).unwrap().len(), 2);
        assert!(show(&dir, "--help").is_none(), "only hashes reach git");

        fs::write(dir.join("a.txt"), "two\n").unwrap();
        run(&dir, &["add", "a.txt"]);
        fs::write(dir.join("a.txt"), "three\n").unwrap();
        fs::write(dir.join("new.txt"), "n\n").unwrap();
        let status = snapshot(&dir, &[]).unwrap().status;
        assert_eq!(
            status,
            [
                ("MM".to_owned(), dir.join("a.txt")),
                ("??".to_owned(), dir.join("new.txt"))
            ]
        );
        assert_eq!(diff(&dir, &dir.join("new.txt")).as_deref(), Some(""));
        fs::remove_dir_all(&dir).unwrap();
    }
}
