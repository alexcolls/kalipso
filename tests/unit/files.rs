//! Unit tests for `src/files.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kalipso-files-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(tree: &FileTree) -> Vec<&str> {
    tree.rows.iter().map(|row| row.name.as_str()).collect()
}

fn press(tree: &mut FileTree, code: KeyCode) -> FilesCmd {
    tree.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

#[test]
fn tree_lists_folders_first_and_dims_ignored_files_until_hidden() {
    let dir = temp_dir("list");
    fs::create_dir(dir.join("src")).unwrap();
    fs::create_dir(dir.join("target")).unwrap();
    fs::write(dir.join("src/main.rs"), "").unwrap();
    fs::write(dir.join("zeta.txt"), "").unwrap();
    fs::write(dir.join(".gitignore"), "target\n").unwrap();
    fs::write(dir.join("Alpha.txt"), "").unwrap();

    fs::create_dir(dir.join(".git")).unwrap();
    fs::create_dir(dir.join("target/debug")).unwrap();

    let mut tree = FileTree::new(dir.clone());
    assert_eq!(
        names(&tree),
        ["src", "target", ".gitignore", "Alpha.txt", "zeta.txt"],
        ".git stays out"
    );
    let ignored: Vec<bool> = tree.rows.iter().map(|row| row.ignored).collect();
    assert_eq!(ignored, [false, true, false, false, false]);

    press(&mut tree, KeyCode::Down);
    press(&mut tree, KeyCode::Char('l'));
    assert_eq!(names(&tree)[2], "debug");
    assert!(tree.rows[2].ignored, "inside an ignored folder");
    press(&mut tree, KeyCode::Char('h'));
    press(&mut tree, KeyCode::Char('k'));

    press(&mut tree, KeyCode::Right);
    assert_eq!(names(&tree)[..3], ["src", "main.rs", "target"]);
    press(&mut tree, KeyCode::Char('j'));
    assert!(
        matches!(press(&mut tree, KeyCode::Enter), FilesCmd::Open(p) if p.ends_with("src/main.rs"))
    );
    press(&mut tree, KeyCode::Left);
    assert_eq!(tree.selected, 0, "Left jumps to the parent folder");
    press(&mut tree, KeyCode::Left);
    assert_eq!(names(&tree)[..2], ["src", "target"]);

    press(&mut tree, KeyCode::Char('.'));
    assert_eq!(names(&tree), ["src", "Alpha.txt", "zeta.txt"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_disk_notices_new_files_in_expanded_folders_and_keeps_selection() {
    let dir = temp_dir("watch");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("b.txt"), "").unwrap();
    let mut tree = FileTree::new(dir.clone());
    press(&mut tree, KeyCode::Down);
    assert_eq!(tree.rows[tree.selected].name, "b.txt");
    assert!(!tree.check_disk());

    // Directory mtimes can have coarse resolution, so age the recorded time first.
    tree.seen.insert(dir.clone(), Some(SystemTime::UNIX_EPOCH));
    fs::write(dir.join("a.txt"), "").unwrap();
    assert!(tree.check_disk());
    assert_eq!(names(&tree), ["sub", "a.txt", "b.txt"]);
    assert_eq!(
        tree.rows[tree.selected].name, "b.txt",
        "selection follows the path"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_wheel_scrolls_past_the_selection_and_keys_bring_it_back() {
    use ratatui::{Terminal, backend::TestBackend};
    let dir = temp_dir("wheel");
    for i in 0..20 {
        fs::write(dir.join(format!("file-with-a-long-name-{i:02}.txt")), "").unwrap();
    }
    let mut tree = FileTree::new(dir.clone());
    let mut terminal = Terminal::new(TestBackend::new(16, 6)).unwrap();
    let mut draw = |tree: &mut FileTree| {
        let area = Rect::new(0, 0, 15, 5);
        terminal.draw(|frame| tree.draw(frame, area, true)).unwrap();
        let buffer = terminal.backend().buffer();
        let row = |y| (0..16).map(|x| buffer[(x, y)].symbol()).collect::<String>();
        (row(0), row(4))
    };
    draw(&mut tree);
    let wheel = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    for _ in 0..10 {
        tree.on_mouse(wheel);
    }
    let (top, bottom) = draw(&mut tree);
    assert_eq!(top, "  file-with-a…  ", "names are cut to fit");
    assert_eq!(bottom, "  file-with-a… ┃", "the thumb reaches the bottom");
    assert_eq!(tree.top, 15, "stops at the end");
    press(&mut tree, KeyCode::Down);
    draw(&mut tree);
    assert_eq!(tree.top, 1, "a key scrolls back to the selection");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn all_files_finds_nested_and_dot_files_but_not_ignored_ones() {
    let dir = temp_dir("all");
    fs::create_dir_all(dir.join("src/deep")).unwrap();
    fs::create_dir_all(dir.join(".github")).unwrap();
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::write(dir.join(".gitignore"), "target\n").unwrap();
    fs::write(dir.join("src/deep/a.rs"), "").unwrap();
    fs::write(dir.join(".github/ci.yml"), "").unwrap();
    fs::write(dir.join(".git/config"), "").unwrap();
    fs::write(dir.join("target/out"), "").unwrap();
    assert_eq!(
        all_files(&dir),
        [".github/ci.yml", ".gitignore", "src/deep/a.rs"]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn safe_join_refuses_paths_that_leave_the_base() {
    let base = Path::new("/project");
    assert_eq!(
        safe_join(base, "a/b.txt").unwrap(),
        Path::new("/project/a/b.txt")
    );
    for bad in ["", "  ", "/etc/passwd", "../x", "a/../../x", "a/./b/.."] {
        assert!(safe_join(base, bad).is_err(), "{bad}");
    }
}

#[test]
fn deleting_a_symlink_keeps_its_target() {
    let dir = temp_dir("delete");
    let target = dir.join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep.txt"), "").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    delete(&link).unwrap();
    assert!(!link.exists());
    assert!(target.join("keep.txt").exists());
    assert_eq!(count_inside(&target), 1);
    delete(&target).unwrap();
    assert!(!target.exists());
    fs::remove_dir_all(&dir).unwrap();
}
