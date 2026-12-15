//! Unit tests for `src/panes/files.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    crate::test_support::dir(&format!("files-{name}"))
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
}

fn names_of(paths: &[PathBuf]) -> Vec<String> {
    let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
    paths.iter().map(name).collect()
}

#[test]
fn space_shift_and_ctrl_a_pick_the_rows_commands_act_on() {
    let dir = temp_dir("pick");
    for name in ["a", "b", "c", "d"] {
        fs::write(dir.join(name), "").unwrap();
    }
    let mut tree = FileTree::new(dir.clone());
    assert_eq!(
        names_of(&tree.targets()),
        ["a"],
        "the cursor's row by default"
    );
    press(&mut tree, KeyCode::Char(' '));
    assert_eq!(tree.selected, 1, "Space moves on");
    press(&mut tree, KeyCode::Char(' '));
    press(&mut tree, KeyCode::Up);
    assert_eq!(
        names_of(&tree.targets()),
        ["a", "b"],
        "moving keeps the picks"
    );
    tree.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
    tree.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
    assert_eq!(names_of(&tree.targets()), ["a", "b", "c", "d"]);
    press(&mut tree, KeyCode::Esc);
    assert_eq!(names_of(&tree.targets()), ["d"]);
    tree.on_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(matches!(
        tree.on_key(KeyEvent::new(KeyCode::Delete, KeyModifiers::SHIFT)),
        FilesCmd::Delete { paths, trash: false } if paths.len() == 4
    ));
    assert!(matches!(
        press(&mut tree, KeyCode::Char('d')),
        FilesCmd::Delete { trash: true, .. }
    ));
}

#[test]
fn a_click_opens_on_release_a_drag_moves_onto_a_folder_and_a_right_click_asks_for_the_menu() {
    use MouseButton::{Left, Right};
    use MouseEventKind::{Down, Drag, Up};
    let dir = temp_dir("drag");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/inner.txt"), "").unwrap();
    fs::write(dir.join("a.txt"), "").unwrap();
    fs::write(dir.join("b.txt"), "").unwrap();
    let mut tree = FileTree::new(dir.clone());
    tree.area = Rect::new(0, 0, 20, 10);
    let mouse = |tree: &mut FileTree, kind, row, modifiers| {
        tree.on_mouse(MouseEvent {
            kind,
            column: 3,
            row,
            modifiers,
        })
    };
    let plain = KeyModifiers::NONE;
    assert!(matches!(
        mouse(&mut tree, Down(Left), 1, plain),
        FilesCmd::None
    ));
    assert!(
        matches!(mouse(&mut tree, Up(Left), 1, plain), FilesCmd::Open(p) if p.ends_with("a.txt"))
    );

    mouse(&mut tree, Down(Left), 1, plain);
    mouse(&mut tree, Drag(Left), 0, plain);
    assert_eq!(tree.drop.as_deref(), Some(dir.join("sub").as_path()));
    let FilesCmd::Move(paths, to) = mouse(&mut tree, Up(Left), 0, plain) else {
        panic!("a drop onto a folder moves into it");
    };
    assert_eq!(
        (names_of(&paths), to),
        (vec!["a.txt".to_owned()], dir.join("sub"))
    );

    mouse(&mut tree, Down(Left), 1, plain);
    mouse(&mut tree, Drag(Left), 2, plain);
    assert!(
        matches!(mouse(&mut tree, Up(Left), 2, plain), FilesCmd::None),
        "dropped where it already is"
    );

    mouse(&mut tree, Down(Left), 0, plain);
    mouse(&mut tree, Drag(Left), 1, plain);
    assert!(
        matches!(mouse(&mut tree, Up(Left), 0, plain), FilesCmd::None),
        "not into itself"
    );

    mouse(&mut tree, Down(Left), 1, plain);
    mouse(&mut tree, Up(Left), 1, plain);
    mouse(&mut tree, Down(Left), 2, KeyModifiers::CONTROL);
    assert_eq!(names_of(&tree.targets()), ["a.txt", "b.txt"]);
    mouse(&mut tree, Down(Left), 1, plain);
    mouse(&mut tree, Drag(Left), 0, plain);
    let FilesCmd::Move(paths, _) = mouse(&mut tree, Up(Left), 0, plain) else {
        panic!("dragging a picked row takes them all");
    };
    assert_eq!(names_of(&paths), ["a.txt", "b.txt"]);

    assert!(matches!(
        mouse(&mut tree, Down(Right), 6, plain),
        FilesCmd::Menu(3, 6)
    ));
    assert!(
        tree.targets().is_empty(),
        "below the rows, nothing is selected"
    );
    assert_eq!(tree.target_dir(), dir, "so new files go to the root");

    press(&mut tree, KeyCode::Home);
    press(&mut tree, KeyCode::Right);
    press(&mut tree, KeyCode::Down);
    assert_eq!(names(&tree), ["sub", "inner.txt", "a.txt", "b.txt"]);
    press(&mut tree, KeyCode::Char('C'));
    assert_eq!(names(&tree), ["sub", "a.txt", "b.txt"]);
    assert_eq!(tree.selected, 0, "the cursor goes to the folder it was in");
}

#[test]
fn paste_copies_beside_or_into_folders_and_moves_without_replacing_anything() {
    let dir = temp_dir("paste");
    fs::create_dir_all(dir.join("src/deep")).unwrap();
    fs::write(dir.join("src/deep/x.rs"), "x").unwrap();
    fs::write(dir.join("a.txt"), "a").unwrap();
    let mut done = Vec::new();
    paste(&[dir.join("a.txt")], &dir, false, &mut done).unwrap();
    paste(&[dir.join("a.txt")], &dir, false, &mut done).unwrap();
    let made: Vec<PathBuf> = done.iter().map(|(_, new)| new.clone()).collect();
    assert_eq!(made, [dir.join("a copy.txt"), dir.join("a copy 2.txt")]);

    paste(&[dir.join("src")], &dir.join("src"), false, &mut done).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("src copy/deep/x.rs")).unwrap(),
        "x",
        "onto itself, a folder is copied beside it, with everything inside"
    );
    let inside = paste(&[dir.join("src")], &dir.join("src/deep"), false, &mut done);
    assert!(inside.unwrap_err().contains("inside itself"));

    done.clear();
    paste(&[dir.join("a.txt")], &dir.join("src"), true, &mut done).unwrap();
    assert_eq!(done, [(dir.join("a.txt"), dir.join("src/a.txt"))]);
    fs::write(dir.join("a.txt"), "new").unwrap();
    let taken = paste(&[dir.join("a.txt")], &dir.join("src"), true, &mut done);
    assert!(taken.unwrap_err().contains("already there"));
    assert_eq!(fs::read_to_string(dir.join("src/a.txt")).unwrap(), "a");
    assert!(dir.join("a.txt").exists());

    fs::create_dir(dir.join("v1.2")).unwrap();
    fs::write(dir.join(".env"), "").unwrap();
    assert_eq!(
        free_name(&dir, OsStr::new("v1.2"), true),
        dir.join("v1.2 copy")
    );
    assert_eq!(
        free_name(&dir, OsStr::new(".env"), false),
        dir.join(".env copy")
    );
}

#[test]
fn dragging_at_or_past_the_edge_scrolls_the_rows() {
    use MouseButton::Left;
    use MouseEventKind::{Down, Drag, Up};
    fn mouse(tree: &mut FileTree, kind: MouseEventKind, row: u16) -> FilesCmd {
        let modifiers = KeyModifiers::NONE;
        let column = 3;
        tree.on_mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers,
        })
    }
    let dir = temp_dir("edge");
    fs::create_dir(dir.join("sub")).unwrap();
    for i in 0..20 {
        fs::write(dir.join(format!("f{i:02}")), "").unwrap();
    }
    let mut tree = FileTree::new(dir.clone());
    tree.area = Rect::new(0, 2, 20, 5);
    mouse(&mut tree, Down(Left), 3);
    mouse(&mut tree, Drag(Left), 4);
    assert_eq!(tree.top, 0, "the middle doesn't scroll");
    mouse(&mut tree, Drag(Left), 6);
    mouse(&mut tree, Drag(Left), 7);
    assert_eq!(tree.top, 2, "the bottom row and below it scroll down");
    mouse(&mut tree, Drag(Left), 1);
    assert_eq!(tree.top, 1, "above the rows scrolls up");
    mouse(&mut tree, Drag(Left), 2);
    assert_eq!(tree.top, 0);
    let FilesCmd::Move(paths, to) = mouse(&mut tree, Up(Left), 2) else {
        panic!("scrolled back to the top, the drop lands on sub");
    };
    assert_eq!(
        (names_of(&paths), to),
        (vec!["f00".to_owned()], dir.join("sub"))
    );
}

#[test]
fn a_double_click_on_a_file_renames_it_and_on_a_folder_opens_and_closes_it() {
    use MouseButton::Left;
    use MouseEventKind::{Down, Up};
    let dir = temp_dir("double");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/inner.txt"), "").unwrap();
    fs::write(dir.join("a.txt"), "").unwrap();
    let mut tree = FileTree::new(dir.clone());
    tree.area = Rect::new(0, 0, 20, 10);
    let click = |tree: &mut FileTree, row| {
        let at = |kind| MouseEvent {
            kind,
            column: 3,
            row,
            modifiers: KeyModifiers::NONE,
        };
        tree.on_mouse(at(Down(Left)));
        tree.on_mouse(at(Up(Left)))
    };
    assert!(matches!(click(&mut tree, 1), FilesCmd::Open(p) if p.ends_with("a.txt")));
    assert!(matches!(click(&mut tree, 1), FilesCmd::Rename(p) if p.ends_with("a.txt")));
    assert!(
        matches!(click(&mut tree, 1), FilesCmd::Open(_)),
        "a third click starts over"
    );
    click(&mut tree, 0);
    click(&mut tree, 0);
    assert_eq!(tree.rows.len(), 2, "sub opened and closed again");
}
