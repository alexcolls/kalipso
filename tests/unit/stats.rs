//! Unit tests for `src/stats.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use crate::git::tests::{repo, run};

#[test]
fn counts_the_code_and_reads_the_history() {
    let dir = repo("stats");
    fs::write(dir.join("main.rs"), "fn main() {}\n// TODO: more\n").unwrap();
    fs::write(dir.join("notes.md"), "# notes\n").unwrap();
    fs::write(dir.join(".hidden"), "left out\n").unwrap();
    fs::write(dir.join("image.png"), b"\x89PNG\0\0").unwrap();
    fs::write(dir.join("Cargo.lock"), "generated\n".repeat(50)).unwrap();
    assert!(
        collect(&dir).contains(&row("Lines", 3)),
        "counts before the first commit too"
    );
    run(&dir, &["add", "."]);
    run(&dir, &["commit", "-qm", "first"]);
    run(&dir, &["tag", "v1"]);
    run(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            "https://me:secret@example.com/x.git",
        ],
    );

    run(&dir, &["commit", "-qm", "second", "--allow-empty"]);
    let rows = collect(&dir);
    assert!(rows.contains(&row("Latest tag", "v1, 1 commit since")));
    run(&dir, &["tag", "v2"]);
    let rows = collect(&dir);
    for wanted in [
        row("Files", 3),
        row("Lines", 3),
        row("Languages", "rs 66% · md 33%"),
        row("TODO/FIXME", 1),
        row("Commits", 2),
        row("Latest tag", "v2"),
        row("Contributors", 1),
        row("Branches", "1 local, 0 remote"),
        row("Stashes", 0),
        row("Remote", "https://example.com/x.git"),
    ] {
        assert!(rows.contains(&wanted), "{wanted} in {rows:#?}");
    }
    assert!(
        rows.iter()
            .any(|row| row.starts_with("Last commit") && row.contains("second"))
    );
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        without_credentials("git@github.com:a/b.git"),
        "git@github.com:a/b.git"
    );
}
