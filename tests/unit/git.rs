//! Unit tests for `src/git.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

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
