//! Unit tests for `src/repo/changes.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use std::fs;
use std::path::PathBuf;

fn repo(name: &str) -> PathBuf {
    let dir = crate::test_support::dir(&format!("changes-{name}"));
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
    let fenced = r#"{"type":"result","is_error":false,"result":"```json\n{\"title\":\"y\"}\n```"}"#;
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
}

#[test]
fn a_huge_diff_is_cut_between_characters_and_says_so() {
    assert_eq!(cut("small\n".to_owned()), "small\n");
    // Two-byte characters after one byte, so MAX_DIFF falls inside one.
    let text = format!("a{}", "é".repeat(MAX_DIFF));
    let cut = cut(text);
    let (kept, note) = cut.split_once('\n').unwrap();
    assert_eq!(kept.len(), MAX_DIFF - 1);
    assert!(kept.ends_with('é'));
    assert!(note.starts_with("[The rest of the diff is cut."), "{note}");
}
