//! What the Changes and History tabs do to a repository: commits whose messages Claude writes,
//! cherry-picks, files taken from another branch, pull requests, and checkouts, branches,
//! tags, reverts and resets.
//!
//! Unlike `git.rs`, these run the user's own git, hooks and all, as a terminal would, and only
//! after the user has confirmed. Claude only ever writes text here: it runs without tools or the
//! project's settings, and the user sees what it wrote before anything happens.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::git;

/// Writes the commit messages and pull requests: fast, and good at short text.
const MODEL: &str = "claude-sonnet-5-5";
/// Characters of diff Claude gets to read. Past this it gets the summary and a cut diff.
const MAX_DIFF: usize = 150_000;

/// The rules for every message Claude writes here, so they hold for anyone using Kalipso.
const NO_ATTRIBUTION: &str = "Never add Co-Authored-By, Signed-off-by or any other trailer, \
and never mention Claude, AI, an assistant or any tool as an author or helper.";

#[derive(Debug)]
pub struct Commit {
    pub message: String,
    /// Paths relative to the project.
    pub files: Vec<String>,
}

/// Commits to make, in order, and the chosen files Claude put in none of them.
#[derive(Debug)]
pub struct Plan {
    pub commits: Vec<Commit>,
    pub left_out: Vec<String>,
}

pub struct PrDraft {
    pub base: String,
    pub head: String,
    pub title: String,
    pub body: String,
}

impl Plan {
    /// The plan as the user reads it before confirming.
    pub fn preview(&self) -> String {
        let count = self.commits.len();
        let mut text = String::new();
        for (index, commit) in self.commits.iter().enumerate() {
            text += &format!(
                "─── Commit {} of {count} ───\n\n{}\n\n",
                index + 1,
                commit.message
            );
            for file in &commit.files {
                text += &format!("    {file}\n");
            }
            text += "\n";
        }
        if !self.left_out.is_empty() {
            text += "─── Left uncommitted ───\n\n";
            for file in &self.left_out {
                text += &format!("    {file}\n");
            }
        }
        text
    }
}

impl PrDraft {
    pub fn preview(&self) -> String {
        format!(
            "Pull request: {} → {}\n\n{}\n\n{}\n",
            self.head, self.base, self.title, self.body
        )
    }
}

/// Runs `program` in `root`. Never waits for a terminal: no prompts, no editor. Returns its
/// output, or what it said went wrong.
fn run(program: &str, root: &Path, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GH_PROMPT_DISABLED", "1")
        // A file named `*` or `:(top)` is just a name.
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Without a terminal, ssh's host-key and passphrase questions fail with an error, instead of
    // drawing over the screen and taking keys from it. ponytail: pinentry-curses still finds
    // the terminal through GPG_TTY, for a commit signed with a passphrase-protected key.
    // SAFETY: setsid is async-signal-safe, and nothing else runs between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if program == "claude" {
        // Where its installer puts it, even before the shell config says so, as for its tabs.
        // ponytail: misses a claude only on an interactive shell's PATH (nvm). Run it through
        // the user's shell, as `claude::LAUNCH` does, if that comes up.
        let path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        command.env("PATH", format!("{path}:{home}/.local/bin"));
        command.env_remove("CLAUDECODE");
    }
    let mut child = command.spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => format!("{program} isn't installed"),
        _ => format!("Can't run {program}: {err}"),
    })?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // From a thread, so a program that answers before reading everything can't stall it.
        let input = input.to_owned();
        std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let out = child.wait_with_output().map_err(|err| err.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let said = if stderr.trim().is_empty() {
        &stdout
    } else {
        &*stderr
    };
    let line = said
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("hint:"))
        .unwrap_or("it failed");
    Err(format!("{program}: {line}"))
}

fn git(root: &Path, args: &[&str], input: Option<&str>) -> Result<String, String> {
    run("git", root, args, input)
}

/// Commits each group of files with its message, in order, leaving anything else that is
/// staged as it was. Stops at the first failure, such as a hook saying no.
pub fn commit(root: &Path, plan: &Plan) -> Result<String, String> {
    let origins = rename_origins(root);
    let total = plan.commits.len();
    for (done, commit) in plan.commits.iter().enumerate() {
        let result = (|| {
            let on_disk: Vec<&str> = (commit.files.iter())
                .filter(|file| root.join(file).symlink_metadata().is_ok())
                .map(String::as_str)
                .collect();
            if !on_disk.is_empty() {
                git(root, &[&["add", "--"], &on_disk[..]].concat(), None)?;
            }
            // A deleted file needs no adding: naming it commits the deletion. So does naming
            // the old name of a rename that's staged.
            let mut paths: Vec<&str> = commit.files.iter().map(String::as_str).collect();
            paths.extend(
                commit
                    .files
                    .iter()
                    .filter_map(|file| origins.get(file.as_str()).map(String::as_str)),
            );
            let args = [&["commit", "--quiet", "-F", "-", "--"], &paths[..]].concat();
            git(root, &args, Some(&commit.message))
        })();
        if let Err(err) = result {
            return Err(match done {
                0 => err,
                _ => format!("Made {done} of {total} commits, then {err}"),
            });
        }
    }
    Ok(match total {
        1 => "Made 1 commit.".to_owned(),
        _ => format!("Made {total} commits."),
    })
}

/// The staged renames, as new path → old path relative to `root`.
fn rename_origins(root: &Path) -> HashMap<String, String> {
    let Ok(status) = git(root, &["status", "--porcelain=v1", "-z", "--", "."], None) else {
        return HashMap::new();
    };
    let prefix = git(root, &["rev-parse", "--show-prefix"], None).unwrap_or_default();
    let prefix = prefix.trim_end_matches('\n');
    let mut origins = HashMap::new();
    let mut fields = status.split('\0');
    while let Some(field) = fields.next() {
        if field.len() > 3 && matches!(field.as_bytes()[0], b'R' | b'C') {
            let (Some(old), Some(new)) = (fields.next(), field[3..].strip_prefix(prefix)) else {
                continue;
            };
            if let Some(old) = old.strip_prefix(prefix) {
                origins.insert(new.to_owned(), old.to_owned());
            }
        }
    }
    origins
}

/// Applies `hash` on top of the current branch.
pub fn cherry_pick(root: &Path, hash: &str) -> Result<String, String> {
    is_hash(hash)?;
    if git::applied(root, hash) {
        return Err(format!("{hash} is already on this branch."));
    }
    match git(root, &["cherry-pick", hash], None) {
        Ok(_) => Ok(format!("Cherry-picked {hash}.")),
        Err(_)
            if git(
                root,
                &["rev-parse", "-q", "--verify", "CHERRY_PICK_HEAD"],
                None,
            )
            .is_ok() =>
        {
            Err(format!(
                "{hash} conflicts. Fix the files marked UU, then run git cherry-pick --continue (or --abort) in a terminal tab."
            ))
        }
        Err(err) => Err(err),
    }
}

/// Makes `path` what it is on `branch`, in the working tree and the index. `deleted` says it
/// doesn't exist there.
pub fn take_file(root: &Path, branch: &str, path: &str, deleted: bool) -> Result<String, String> {
    if !git::is_ref(branch) {
        return Err(format!("Not a branch: {branch}"));
    }
    if deleted {
        git(
            root,
            &["rm", "-q", "-f", "--ignore-unmatch", "--", path],
            None,
        )?;
        Ok(format!("Deleted {path}, as on {branch}."))
    } else {
        git(root, &["checkout", branch, "--", path], None)?;
        Ok(format!("{path} is now as on {branch}."))
    }
}

/// `Err` unless `text` is a commit's hash, so it can't reach git as an option or a range.
fn is_hash(text: &str) -> Result<(), String> {
    match !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        true => Ok(()),
        false => Err(format!("Not a commit: {text}")),
    }
}

fn is_branch(name: &str) -> Result<(), String> {
    match git::is_ref(name) {
        true => Ok(()),
        false => Err(format!("Not a branch name: {name}")),
    }
}

/// Checks out `target`: a local branch, `remote/branch (track)` for a new local branch that
/// follows a remote one, or `hash (detached)` for the commit on no branch.
pub fn switch(root: &Path, target: &str) -> Result<String, String> {
    if let Some(hash) = target.strip_suffix(" (detached)") {
        is_hash(hash)?;
        git(root, &["switch", "--detach", hash], None)?;
        return Ok(format!("At {hash}, on no branch."));
    }
    if let Some(remote) = target.strip_suffix(" (track)") {
        is_branch(remote)?;
        git(root, &["switch", "--track", remote], None)?;
        let local = remote.split_once('/').map_or(remote, |(_, branch)| branch);
        return Ok(format!("On {local}, which follows {remote}."));
    }
    is_branch(target)?;
    git(root, &["switch", target], None)?;
    Ok(format!("On {target}."))
}

/// Makes the branch `name` at `hash` and switches to it.
pub fn branch_at(root: &Path, name: &str, hash: &str) -> Result<String, String> {
    is_branch(name)?;
    is_hash(hash)?;
    git(root, &["switch", "-c", name, hash], None)?;
    Ok(format!("On the new branch {name}, at {hash}."))
}

pub fn tag(root: &Path, name: &str, hash: &str) -> Result<String, String> {
    is_branch(name)?;
    is_hash(hash)?;
    git(root, &["tag", name, hash], None)?;
    Ok(format!("Tagged {hash} as {name}."))
}

/// Adds a commit that undoes `hash`. A merge is undone against its first parent.
pub fn revert(root: &Path, hash: &str, merge: bool) -> Result<String, String> {
    is_hash(hash)?;
    let args: &[&str] = match merge {
        true => &["revert", "--no-edit", "-m", "1", hash],
        false => &["revert", "--no-edit", hash],
    };
    match git(root, args, None) {
        Ok(_) => Ok(format!("Reverted {hash}.")),
        Err(_) if git(root, &["rev-parse", "-q", "--verify", "REVERT_HEAD"], None).is_ok() => {
            Err(format!(
                "Reverting {hash} conflicts. Fix the files marked UU, then run git revert --continue (or --abort) in a terminal tab."
            ))
        }
        Err(err) => Err(err),
    }
}

/// Moves the current branch to `hash`. `mode` is `soft` (the changes since stay staged),
/// `mixed` (they stay in the files) or `hard` (they and every uncommitted change are lost).
pub fn reset(root: &Path, hash: &str, mode: &str) -> Result<String, String> {
    is_hash(hash)?;
    let flag = match mode {
        "soft" => "--soft",
        "mixed" => "--mixed",
        "hard" => "--hard",
        _ => return Err(format!("Not a reset mode: {mode}")),
    };
    git(root, &["reset", "-q", flag, hash], None)?;
    Ok(format!("Reset to {hash} ({mode})."))
}

/// A remote branch's name on its remote: `origin/dev` is `dev`. Local names stay.
fn on_remote<'a>(name: &'a str, remotes: &[String]) -> &'a str {
    match name.split_once('/') {
        Some((_, branch)) if remotes.iter().any(|remote| remote == name) => branch,
        _ => name,
    }
}

/// Pushes the head branch, unless it's a remote one, and opens the pull request. Returns its
/// address.
// ponytail: pushes to `origin`. Use the branch's upstream remote if anyone works with others.
pub fn open_pr(root: &Path, draft: &PrDraft) -> Result<String, String> {
    if !git::is_ref(&draft.base) || !git::is_ref(&draft.head) {
        return Err("Not a branch".to_owned());
    }
    let (_, remotes) = git::branches(root);
    let (base, head) = (
        on_remote(&draft.base, &remotes),
        on_remote(&draft.head, &remotes),
    );
    if head == draft.head {
        git(root, &["push", "-u", "origin", head], None)?;
    }
    let args = [
        "pr",
        "create",
        "--base",
        base,
        "--head",
        head,
        // Joined, so a title that starts with `-` can't be taken for a flag.
        &format!("--title={}", draft.title),
        "--body-file",
        "-",
    ];
    let out = run("gh", root, &args, Some(&draft.body))?;
    let url = out.lines().rev().find(|line| line.starts_with("http"));
    Ok(format!("Opened {}", url.unwrap_or("the pull request")))
}

/// Asks Claude for JSON matching `schema`, with no tools, no project settings and nothing saved.
fn ask_claude(root: &Path, prompt: &str, schema: &Value) -> Result<Value, String> {
    if cfg!(test) {
        return Err("Tests never ask the real Claude".to_owned());
    }
    let schema = schema.to_string();
    let args = [
        "-p",
        "--model",
        MODEL,
        "--tools",
        "",
        "--output-format",
        "json",
        "--json-schema",
        &schema,
        "--no-session-persistence",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
    ];
    match run("claude", root, &args, Some(prompt)) {
        Ok(out) => parse_reply(&out),
        // It reports errors, such as being signed out, as JSON too.
        Err(err) => Err(err
            .strip_prefix("claude: ")
            .and_then(|out| parse_reply(out).err())
            .unwrap_or(err)),
    }
}

/// The JSON Claude answered with, from `claude -p --output-format json`.
pub fn parse_reply(out: &str) -> Result<Value, String> {
    let reply: Value =
        serde_json::from_str(out.trim()).map_err(|_| format!("Claude said: {}", out.trim()))?;
    let text = reply["result"].as_str().unwrap_or_default();
    if reply["is_error"] == true {
        return Err(format!("Claude failed: {text}"));
    }
    if let Some(output) = reply.get("structured_output").filter(|v| v.is_object()) {
        return Ok(output.clone());
    }
    let text = text.trim();
    let text = text
        .strip_prefix("```json")
        .or(text.strip_prefix("```"))
        .unwrap_or(text);
    let text = text.strip_suffix("```").unwrap_or(text);
    serde_json::from_str(text.trim()).map_err(|_| "Claude didn't answer with JSON".to_owned())
}

/// Drops co-author trailers and "Generated with Claude Code" lines.
pub fn strip_attribution(text: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let lower = line.trim().to_lowercase();
            !(lower.starts_with("co-authored-by:")
                || line.contains('🤖')
                || (lower.contains("generated") && lower.contains("claude")))
        })
        .collect();
    kept.join("\n").trim().to_owned()
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_DIFF {
        let mut end = MAX_DIFF;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text += "\n[The rest of the diff is cut. Judge it from the summary above.]\n";
    }
    text
}

/// How the chosen uncommitted files differ from HEAD. New files are given whole.
fn uncommitted_diff(root: &Path, files: &[String]) -> String {
    let mut text = String::new();
    for file in files {
        let path = root.join(file);
        match git::diff(root, &path) {
            Some(diff) if !diff.is_empty() => text += &diff,
            _ => match std::fs::read(&path) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(content) => text += &format!("New file {file}:\n{content}\n"),
                    Err(_) => text += &format!("New binary file {file}\n"),
                },
                Err(_) => text += &format!("{file} was deleted\n"),
            },
        }
        if text.len() > MAX_DIFF {
            break;
        }
    }
    cut(text)
}

/// Claude groups `files`' uncommitted changes into Conventional Commits.
pub fn plan_commits(root: &Path, files: &[String]) -> Result<Plan, String> {
    let prompt = format!(
        "You write git commits. Group the changes below into one or more commits, one per \
logical change (a feature, a fix, a refactor, docs, tests, build or CI), following \
Conventional Commits 1.0.0:\n\
- The header is `type(scope): description` with a type among feat, fix, refactor, perf, docs, \
style, test, build, ci, chore and revert. The scope is optional: a noun for the part of the code. \
The description is in the imperative mood, lowercase, without a final period, and the header \
is at most 72 characters.\n\
- Breaking changes put `!` before the colon and add a `BREAKING CHANGE: ` footer.\n\
- Add a body after a blank line when the header doesn't say why: what changed and why, \
wrapped at 72 columns.\n\
- {NO_ATTRIBUTION}\n\
- Every file goes in exactly one commit, named exactly as listed.\n\
- Order the commits so that each one builds on the ones before.\n\n\
Files:\n{}\n\nChanges:\n{}",
        files.join("\n"),
        uncommitted_diff(root, files)
    );
    let schema = json!({
        "type": "object",
        "properties": {"commits": {"type": "array", "items": {
            "type": "object",
            "properties": {
                "message": {"type": "string"},
                "files": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["message", "files"]
        }}},
        "required": ["commits"]
    });
    clean_plan(&ask_claude(root, &prompt, &schema)?, files)
}

/// Checks Claude's plan, which is untrusted: each message is a Conventional Commit without
/// attribution, and each file is one that was chosen, in one commit at most.
pub fn clean_plan(raw: &Value, chosen: &[String]) -> Result<Plan, String> {
    let header = regex::Regex::new(r"^[A-Za-z]+(\([^()\n]+\))?!?: \S").expect("valid pattern");
    let mut taken = HashSet::new();
    let mut commits = Vec::new();
    for item in raw["commits"]
        .as_array()
        .ok_or("Claude planned no commits")?
    {
        let message = strip_attribution(item["message"].as_str().unwrap_or_default());
        let first = message.lines().next().unwrap_or_default();
        if !header.is_match(first) {
            return Err(format!("Not a Conventional Commit: {first}"));
        }
        let files: Vec<String> = (item["files"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .filter(|file| {
                chosen.iter().any(|c| c.as_str() == *file) && taken.insert(file.to_string())
            })
            .map(str::to_owned)
            .collect();
        if !files.is_empty() {
            commits.push(Commit { message, files });
        }
    }
    if commits.is_empty() {
        return Err("Claude put none of the files in a commit".to_owned());
    }
    let left_out = chosen
        .iter()
        .filter(|f| !taken.contains(*f))
        .cloned()
        .collect();
    Ok(Plan { commits, left_out })
}

/// Claude writes a pull request for merging `head` into `base`.
pub fn draft_pr(root: &Path, base: &str, head: &str) -> Result<PrDraft, String> {
    let log = git::range_log(root, base, head).ok_or("Can't read the commits")?;
    if log.trim().is_empty() {
        return Err(format!("{head} has no commits that {base} doesn't."));
    }
    let diff = cut(git::range_diff(root, base, head, &[]).unwrap_or_default());
    let prompt = format!(
        "You write a GitHub pull request that merges `{head}` into `{base}`.\n\
- The title is a Conventional Commits header for the whole change: `type(scope): description`, \
imperative, lowercase, no final period, at most 72 characters.\n\
- The body is GitHub Markdown, professional and to the point, with these sections: \
`## Summary` (what changes and why, in one to three sentences), `## Changes` (bullets of the \
notable changes, grouped logically) and `## Testing` (how it was or can be checked, from the \
tests and the diff). Add `## Breaking changes` only if there are some.\n\
- {NO_ATTRIBUTION} Add no \"Generated with\" line.\n\n\
Commits, oldest first:\n{log}\n\nDiff:\n{diff}"
    );
    let schema = json!({
        "type": "object",
        "properties": {"title": {"type": "string"}, "body": {"type": "string"}},
        "required": ["title", "body"]
    });
    let raw = ask_claude(root, &prompt, &schema)?;
    let title = strip_attribution(raw["title"].as_str().unwrap_or_default());
    let title = title.lines().next().unwrap_or_default().to_owned();
    if title.is_empty() {
        return Err("Claude wrote no title".to_owned());
    }
    Ok(PrDraft {
        base: base.to_owned(),
        head: head.to_owned(),
        title,
        body: strip_attribution(raw["body"].as_str().unwrap_or_default()),
    })
}

/// What the review agent is asked, for the chosen uncommitted files or a branch comparison.
pub fn review_prompt(files: &[String], compare: Option<(&str, &str)>) -> String {
    let scope = match compare {
        Some((base, head)) => {
            let (b, h) = (shell_word(base), shell_word(head));
            format!(
                "the changes on `{head}` that aren't on `{base}`: read them with `git log {b}..{h}` \
and `git diff {b}...{h}`"
            )
        }
        None if files.is_empty() => {
            "all the uncommitted changes: read them with `git status` and `git diff HEAD`"
                .to_owned()
        }
        None => {
            let quoted: Vec<String> = files.iter().map(|f| shell_word(f)).collect();
            format!(
                "the uncommitted changes in {}: read them with `git diff HEAD -- {}`, and read \
untracked files whole",
                files.join(", "),
                quoted.join(" ")
            )
        }
    };
    format!(
        "Review {scope}. Read the code around them as needed. Look for bugs, unhandled edge \
cases, security problems, and improvements or simplifications. Report each finding with its \
file:line, what is wrong, why it matters and a suggested fix, most severe first, and say so if \
you find nothing worth changing. Don't change any files until I ask."
    )
}

/// `text` as one shell word for a command Claude runs, in single quotes unless it's plainly safe.
/// Branch and file names can hold `$(...)`, `;` or quotes.
fn shell_word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._/-".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn repo(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kalipso-changes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        sh(&dir, &["init", "-q", "-b", "main"]);
        sh(&dir, &["config", "user.name", "t"]);
        sh(&dir, &["config", "user.email", "t@example.com"]);
        sh(&dir, &["config", "commit.gpgsign", "false"]);
        dir
    }

    fn sh(dir: &Path, args: &[&str]) -> String {
        git(dir, args, None).unwrap_or_else(|err| panic!("git {args:?}: {err}"))
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plans_from_claude_are_checked_and_lose_their_attribution() {
        let chosen = strings(&["a.rs", "b.rs", "c.md"]);
        let raw = json!({"commits": [
            {"message": "feat(app): add a thing\n\nWhy it helps.\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n🤖 Generated with [Claude Code](https://claude.com/claude-code)",
             "files": ["a.rs", "../etc/passwd"]},
            {"message": "fix: handle the edge", "files": ["a.rs", "b.rs"]},
            {"message": "docs: nothing chosen", "files": ["other.md"]}
        ]});
        let plan = clean_plan(&raw, &chosen).unwrap();
        assert_eq!(
            plan.commits.len(),
            2,
            "a commit with no chosen files is dropped"
        );
        assert_eq!(
            plan.commits[0].message,
            "feat(app): add a thing\n\nWhy it helps."
        );
        assert_eq!(
            plan.commits[0].files,
            ["a.rs"],
            "unchosen files never get in"
        );
        assert_eq!(plan.commits[1].files, ["b.rs"], "a file goes in one commit");
        assert_eq!(plan.left_out, ["c.md"]);
        assert!(plan.preview().contains("Left uncommitted"));

        let bad = json!({"commits": [{"message": "Added stuff", "files": ["a.rs"]}]});
        assert!(
            clean_plan(&bad, &chosen)
                .unwrap_err()
                .contains("Added stuff")
        );
        let breaking = json!({"commits": [{"message": "feat(api)!: drop v1", "files": ["a.rs"]}]});
        assert!(clean_plan(&breaking, &chosen).is_ok());
        assert!(clean_plan(&json!({"commits": []}), &chosen).is_err());
    }

    #[test]
    fn replies_from_claude_print_mode_are_read() {
        let structured =
            r#"{"type":"result","is_error":false,"result":"","structured_output":{"title":"x"}}"#;
        assert_eq!(parse_reply(structured).unwrap()["title"], "x");
        let fenced =
            r#"{"type":"result","is_error":false,"result":"```json\n{\"title\":\"y\"}\n```"}"#;
        assert_eq!(parse_reply(fenced).unwrap()["title"], "y");
        let failed = r#"{"type":"result","is_error":true,"result":"Not logged in"}"#;
        assert!(parse_reply(failed).unwrap_err().contains("Not logged in"));
        assert!(parse_reply("oops").is_err());
    }

    #[test]
    fn commits_take_only_their_files_and_keep_renames_whole() {
        let dir = repo("commit");
        for name in ["a.txt", "b.txt", "old.txt", "staged.txt", "gone.txt"] {
            fs::write(dir.join(name), format!("{name}\n")).unwrap();
        }
        sh(&dir, &["add", "."]);
        sh(&dir, &["commit", "-qm", "first"]);
        fs::write(dir.join("a.txt"), "2\n").unwrap();
        fs::write(dir.join("new file.txt"), "n\n").unwrap();
        fs::write(dir.join("staged.txt"), "2\n").unwrap();
        sh(&dir, &["add", "staged.txt"]);
        sh(&dir, &["mv", "old.txt", "renamed.txt"]);
        fs::remove_file(dir.join("gone.txt")).unwrap();

        let plan = Plan {
            commits: vec![
                Commit {
                    message: "feat: add a file\n\nBody line.".into(),
                    files: strings(&["a.txt", "new file.txt"]),
                },
                Commit {
                    message: "refactor: rename and delete".into(),
                    files: strings(&["renamed.txt", "gone.txt"]),
                },
            ],
            left_out: vec![],
        };
        assert_eq!(commit(&dir, &plan).unwrap(), "Made 2 commits.");
        let log = sh(&dir, &["log", "--format=%B%x00", "-2"]);
        assert_eq!(
            log,
            "refactor: rename and delete\n\0\nfeat: add a file\n\nBody line.\n\0\n"
        );
        let first = sh(&dir, &["show", "--name-status", "--format=", "HEAD~1"]);
        assert_eq!(first, "M\ta.txt\nA\tnew file.txt\n");
        let second = sh(&dir, &["show", "--name-status", "--format=", "-M", "HEAD"]);
        assert_eq!(second, "D\tgone.txt\nR100\told.txt\trenamed.txt\n");
        let status = sh(&dir, &["status", "--porcelain"]);
        assert_eq!(
            status, "M  staged.txt\n",
            "what else was staged stays staged"
        );

        let bad = Plan {
            commits: vec![Commit {
                message: "fix: nothing".into(),
                files: strings(&["missing.txt"]),
            }],
            left_out: vec![],
        };
        assert!(commit(&dir, &bad).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cherry_picks_and_files_come_from_another_branch() {
        let dir = repo("pick");
        fs::write(dir.join("a.txt"), "1\n").unwrap();
        fs::write(dir.join("b.txt"), "1\n").unwrap();
        sh(&dir, &["add", "."]);
        sh(&dir, &["commit", "-qm", "first"]);
        sh(&dir, &["checkout", "-qb", "side"]);
        fs::write(dir.join("a.txt"), "side\n").unwrap();
        sh(&dir, &["commit", "-qam", "change a"]);
        let hash = sh(&dir, &["rev-parse", "--short", "HEAD"])
            .trim()
            .to_owned();
        fs::write(dir.join("b.txt"), "side\n").unwrap();
        sh(&dir, &["rm", "-q", "a.txt"]);
        sh(&dir, &["commit", "-qam", "change b, drop a"]);
        sh(&dir, &["checkout", "-q", "main"]);

        assert!(cherry_pick(&dir, "--help").is_err());
        assert_eq!(
            cherry_pick(&dir, &hash).unwrap(),
            format!("Cherry-picked {hash}.")
        );
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "side\n");
        assert!(cherry_pick(&dir, &hash).unwrap_err().contains("already"));

        take_file(&dir, "side", "b.txt", false).unwrap();
        assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "side\n");
        take_file(&dir, "side", "a.txt", true).unwrap();
        assert!(!dir.join("a.txt").exists());
        assert!(take_file(&dir, "-f", "b.txt", false).is_err());

        sh(&dir, &["reset", "-q", "--hard"]);
        fs::write(dir.join("b.txt"), "main\n").unwrap();
        sh(&dir, &["commit", "-qam", "b on main"]);
        let conflict = sh(&dir, &["rev-parse", "--short", "side"])
            .trim()
            .to_owned();
        assert!(
            cherry_pick(&dir, &conflict)
                .unwrap_err()
                .contains("conflicts")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remote_branch_names_lose_the_remote() {
        let remotes = strings(&["origin/dev", "upstream/main"]);
        assert_eq!(on_remote("origin/dev", &remotes), "dev");
        assert_eq!(on_remote("feat/x", &remotes), "feat/x");
        assert!(review_prompt(&strings(&["a b.rs"]), None).contains("git diff HEAD -- 'a b.rs'"));
        assert!(review_prompt(&[], Some(("dev", "feat"))).contains("git diff dev...feat"));
        // Names are shell words, whatever they hold.
        let prompt = review_prompt(&[], Some(("dev", "x$(rm -rf ~)")));
        assert!(prompt.contains("`git log dev..'x$(rm -rf ~)'`"), "{prompt}");
        assert!(review_prompt(&[], Some(("abc^", "abc"))).contains("git diff 'abc^'...abc"));
        let prompt = review_prompt(&strings(&["it's.rs"]), None);
        assert!(
            prompt.contains(r"git diff HEAD -- 'it'\''s.rs'"),
            "{prompt}"
        );
    }

    #[test]
    fn history_actions_tag_revert_reset_branch_and_switch() {
        let dir = repo("history-actions");
        let commit = |text: &str| {
            fs::write(dir.join("a.txt"), text).unwrap();
            sh(&dir, &["commit", "-qam", text]);
            sh(&dir, &["rev-parse", "--short", "HEAD"])
                .trim()
                .to_owned()
        };
        fs::write(dir.join("a.txt"), "").unwrap();
        sh(&dir, &["add", "."]);
        let one = commit("one");
        let two = commit("two");
        let read = || fs::read_to_string(dir.join("a.txt")).unwrap();
        let head = || {
            sh(&dir, &["rev-parse", "--short", "HEAD"])
                .trim()
                .to_owned()
        };

        tag(&dir, "v1", &one).unwrap();
        assert_eq!(
            sh(&dir, &["rev-parse", "--short", "v1^{commit}"]).trim(),
            one
        );
        revert(&dir, &two, false).unwrap();
        assert_eq!(read(), "one");
        reset(&dir, &two, "soft").unwrap();
        assert_eq!(
            (head(), read()),
            (two.clone(), "one".to_owned()),
            "soft keeps the files"
        );
        reset(&dir, &two, "hard").unwrap();
        assert_eq!(read(), "two");

        branch_at(&dir, "side", &one).unwrap();
        assert_eq!(sh(&dir, &["branch", "--show-current"]).trim(), "side");
        assert_eq!(read(), "one");
        switch(&dir, "main").unwrap();
        assert_eq!(read(), "two");
        switch(&dir, &format!("{one} (detached)")).unwrap();
        assert_eq!(sh(&dir, &["branch", "--show-current"]).trim(), "");
        assert_eq!(head(), one);

        assert!(branch_at(&dir, "-x", &one).is_err());
        assert!(tag(&dir, "a b", &one).is_err());
        assert!(reset(&dir, "HEAD~1", "hard").is_err(), "only hashes");
        assert!(reset(&dir, &one, "--keep").is_err());
        assert!(switch(&dir, "--orphan").is_err());
        assert!(switch(&dir, "HEAD@{1} (detached)").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
