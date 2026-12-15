//! Unit tests for `src/panes/editor.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn typed(buf: &mut Buffer, text: &str) {
    for c in text.chars() {
        buf.edit_key(plain(KeyCode::Char(c)), 10, "");
    }
}

#[test]
fn typing_undoes_by_word_and_redo_restores_it() {
    let mut buf = Buffer::from_text("");
    typed(&mut buf, "hello world");
    assert_eq!(buf.text(), "hello world");
    buf.undo();
    assert_eq!(buf.text(), "hello");
    buf.undo();
    assert_eq!(buf.text(), "");
    assert!(!buf.undo());
    buf.redo();
    buf.redo();
    assert_eq!(buf.text(), "hello world");
    assert_eq!(buf.cursor, Pos { line: 0, col: 11 });
}

#[test]
fn multiline_edits_round_trip_through_undo() {
    let mut buf = Buffer::from_text("one\ntwo\nthree");
    buf.set_cursor(Pos { line: 0, col: 1 }, false);
    buf.set_cursor(Pos { line: 2, col: 2 }, true);
    assert_eq!(buf.selected_text().unwrap(), "ne\ntwo\nth");
    buf.insert("X\nY");
    assert_eq!(buf.text(), "oX\nYree");
    assert_eq!(buf.cursor, Pos { line: 1, col: 1 });
    buf.undo();
    assert_eq!(buf.text(), "one\ntwo\nthree");
    buf.redo();
    assert_eq!(buf.text(), "oX\nYree");
}

#[test]
fn backspace_joins_lines_and_handles_graphemes() {
    let mut buf = Buffer::from_text("a\ne\u{301}");
    buf.set_cursor(
        Pos {
            line: 1,
            col: "e\u{301}".len(),
        },
        false,
    );
    buf.edit_key(plain(KeyCode::Backspace), 10, "");
    assert_eq!(buf.text(), "a\n");
    buf.edit_key(plain(KeyCode::Backspace), 10, "");
    assert_eq!(buf.text(), "a");
    buf.undo();
    assert_eq!(buf.text(), "a\ne\u{301}");
}

#[test]
fn dirty_tracks_the_save_point_through_undo() {
    let mut buf = Buffer::from_text("x");
    assert!(!buf.is_dirty());
    buf.insert("a");
    assert!(buf.is_dirty());
    buf.mark_saved();
    assert!(!buf.is_dirty());
    buf.insert("b");
    assert!(buf.is_dirty());
    buf.undo();
    assert!(!buf.is_dirty(), "back at the save point");
    buf.undo();
    assert!(buf.is_dirty(), "before the save point");
    buf.insert("c");
    buf.undo();
    assert!(buf.is_dirty(), "the old save point is unreachable now");
}

#[test]
fn typing_after_save_does_not_merge_into_saved_state() {
    let mut buf = Buffer::from_text("");
    typed(&mut buf, "ab");
    buf.mark_saved();
    typed(&mut buf, "cd");
    buf.undo();
    assert_eq!(buf.text(), "ab");
    assert!(!buf.is_dirty());
}

#[test]
fn word_motion_stops_at_class_changes() {
    let mut buf = Buffer::from_text("foo.bar  baz");
    let ctrl = KeyModifiers::CONTROL;
    buf.edit_key(with(KeyCode::Right, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 3);
    buf.edit_key(with(KeyCode::Right, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 4);
    buf.edit_key(with(KeyCode::Right, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 9);
    buf.edit_key(with(KeyCode::Right, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 12);
    buf.edit_key(with(KeyCode::Left, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 9);
    buf.edit_key(with(KeyCode::Left, ctrl), 10, "");
    assert_eq!(buf.cursor.col, 4);
}

#[test]
fn vertical_moves_keep_the_display_column_across_tabs_and_wide_chars() {
    let mut buf = Buffer::from_text("\tabc\n日本語x\nabcdefgh");
    buf.set_cursor(Pos { line: 0, col: 3 }, false); // display col 6
    buf.edit_key(plain(KeyCode::Down), 10, "");
    assert_eq!(
        buf.cursor,
        Pos {
            line: 1,
            col: "日本語".len()
        }
    );
    buf.edit_key(plain(KeyCode::Down), 10, "");
    assert_eq!(buf.cursor, Pos { line: 2, col: 6 });
}

#[test]
fn enter_keeps_indent_and_tab_indents_selection() {
    let mut buf = Buffer::from_text("    code");
    buf.set_cursor(Pos { line: 0, col: 8 }, false);
    buf.edit_key(plain(KeyCode::Enter), 10, "");
    assert_eq!(buf.text(), "    code\n    ");

    let mut buf = Buffer::from_text("a\nb");
    buf.edit_key(with(KeyCode::Char('a'), KeyModifiers::CONTROL), 10, "");
    buf.edit_key(plain(KeyCode::Tab), 10, "");
    assert_eq!(buf.text(), "    a\n    b");
    buf.edit_key(plain(KeyCode::BackTab), 10, "");
    assert_eq!(buf.text(), "a\nb");
}

#[test]
fn cut_without_selection_takes_the_line() {
    let mut buf = Buffer::from_text("one\ntwo\nthree");
    buf.set_cursor(Pos { line: 1, col: 1 }, false);
    let out = buf.edit_key(with(KeyCode::Char('x'), KeyModifiers::CONTROL), 10, "");
    assert_eq!(out, Outcome::Copied("two\n".to_owned()));
    assert_eq!(buf.text(), "one\nthree");
    buf.edit_key(
        with(KeyCode::Char('v'), KeyModifiers::CONTROL),
        10,
        "pasted",
    );
    assert_eq!(buf.text(), "one\npastedthree");
}

#[test]
fn find_wraps_and_uses_smart_case() {
    let mut buf = Buffer::from_text("Alpha beta\ngamma alpha");
    assert!(buf.find("alpha", true));
    assert_eq!(buf.selection().unwrap().0, Pos { line: 0, col: 0 });
    assert!(buf.find("alpha", true));
    assert_eq!(buf.selection().unwrap().0, Pos { line: 1, col: 6 });
    assert!(buf.find("alpha", true), "wraps to the top");
    assert_eq!(buf.selection().unwrap().0, Pos { line: 0, col: 0 });
    assert!(buf.find("alpha", false), "backwards wraps to the bottom");
    assert_eq!(buf.selection().unwrap().0, Pos { line: 1, col: 6 });
    buf.set_cursor(Pos { line: 1, col: 0 }, false);
    assert!(buf.find("Alpha", true), "uppercase query is case-sensitive");
    assert_eq!(buf.selection().unwrap().0, Pos { line: 0, col: 0 });
    assert!(!buf.find("zzz", true));
}

fn temp_dir(name: &str) -> PathBuf {
    crate::test_support::dir(&format!("editor-{name}"))
}

fn save_round_trip(dir: &Path, original: &[u8]) -> Vec<u8> {
    let path = dir.join("file.txt");
    fs::write(&path, original).unwrap();
    let (text, crlf) = load_text(&path).unwrap();
    let mut doc = Doc::new(Some(path.clone()), &text, crlf);
    doc.save_to(&path).unwrap();
    fs::read(&path).unwrap()
}

#[test]
fn saving_reproduces_line_endings_exactly() {
    let dir = temp_dir("endings");
    for original in [
        &b"a\nb\n"[..],
        b"a\nb",
        b"a\r\nb\r\n",
        b"a\r\nb",
        b"mixed\r\nendings\nhere\r\n",
        b"",
        b"\n\n",
    ] {
        assert_eq!(
            save_round_trip(&dir, original),
            original,
            "{:?}",
            String::from_utf8_lossy(original)
        );
    }
}

#[test]
fn save_keeps_permissions_and_follows_symlinks_and_leaves_no_temp_file() {
    use std::os::unix::fs::symlink;
    let dir = temp_dir("save");
    let real = dir.join("real.sh");
    fs::write(&real, "old").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o750)).unwrap();
    let link = dir.join("link.sh");
    symlink(&real, &link).unwrap();
    write_atomic(&link, b"new").unwrap();
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    assert_eq!(
        fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn binary_and_invalid_utf8_files_are_refused() {
    let dir = temp_dir("binary");
    let binary = dir.join("a.bin");
    fs::write(&binary, b"abc\0def").unwrap();
    assert!(load_text(&binary).unwrap_err().contains("binary"));
    let latin = dir.join("b.txt");
    fs::write(&latin, b"caf\xe9").unwrap();
    assert!(load_text(&latin).unwrap_err().contains("UTF-8"));
}

#[test]
fn disk_changes_reload_clean_buffers_and_never_touch_dirty_ones() {
    let dir = temp_dir("conflict");
    let path = dir.join("f.txt");
    fs::write(&path, "one").unwrap();
    let mut editor = Editor::default();
    editor.open(&path).unwrap();

    fs::write(&path, "two!").unwrap();
    assert!(editor.check_disk());
    assert_eq!(editor.docs[0].buf.text(), "two!");
    assert!(!editor.docs[0].buf.is_dirty());
    assert_eq!(editor.docs[0].conflict, None);
    editor.docs[0].buf.undo();
    assert_eq!(editor.docs[0].buf.text(), "one", "a reload can be undone");
    editor.docs[0].buf.redo();

    editor.docs[0].buf.insert("mine ");
    fs::write(&path, "three!!").unwrap();
    assert!(editor.check_disk());
    assert_eq!(editor.docs[0].conflict, Some(Conflict::Changed));
    assert!(
        editor.docs[0].buf.text().contains("mine"),
        "dirty buffer kept"
    );
    assert!(matches!(editor.save(), EditorCmd::ConfirmOverwrite));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "three!!",
        "not overwritten silently"
    );

    fs::remove_file(&path).unwrap();
    assert!(editor.check_disk());
    assert_eq!(editor.docs[0].conflict, Some(Conflict::Deleted));
    assert!(matches!(editor.save(), EditorCmd::None));
    assert!(path.exists(), "saving a deleted file recreates it");
}

#[test]
fn pipes_and_devices_are_refused_instead_of_hanging() {
    let dir = temp_dir("special");
    let pipe = dir.join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    let zero = dir.join("zero");
    std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
    for path in [pipe, zero, dir.clone()] {
        // On a thread, so getting this wrong fails the test instead of hanging the suite.
        let (done, result) = std::sync::mpsc::channel();
        let opened = path.clone();
        std::thread::spawn(move || done.send(load_text(&opened)));
        let answer = result.recv_timeout(std::time::Duration::from_secs(5));
        let error = answer
            .unwrap_or_else(|_| panic!("{path:?} hung"))
            .unwrap_err();
        assert_eq!(error, "not a regular file", "{path:?}");
    }
}

#[test]
fn the_temp_file_for_a_private_file_is_private_from_the_start() {
    let dir = temp_dir("tempmode");
    let secret = dir.join(".env");
    fs::write(&secret, "KEY=1").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let meta = fs::metadata(&secret).unwrap();
    let file = open_temp(&dir.join("tmp"), Some(&meta)).unwrap();
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    write_atomic(&secret, b"KEY=2").unwrap();
    assert_eq!(
        fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn a_jump_to_a_file_that_cannot_open_moves_nothing() {
    let dir = temp_dir("jump");
    let good = dir.join("good.txt");
    fs::write(&good, "one\ntwo\n").unwrap();
    fs::write(dir.join("binary.bin"), b"a\0b").unwrap();
    let mut editor = Editor::default();
    editor.open(&good).unwrap();
    editor.go_to(1, |_| 0);

    assert!(editor.jump_to(&dir.join("binary.bin"), 0, |_| 0).is_err());
    assert_eq!(editor.docs.len(), 1);
    assert_eq!(editor.docs[0].buf.cursor.line, 1, "the cursor stays put");
    assert!(
        matches!(editor.jump_back(), EditorCmd::Message(_)),
        "and it isn't a place to go back to"
    );

    // Past the end of the file stops at the last line rather than panicking.
    editor.jump_to(&good, 99, |_| 0).unwrap();
    assert_eq!(editor.docs[0].buf.cursor.line, 2);
    assert!(matches!(editor.jump_back(), EditorCmd::None));
    assert_eq!(editor.docs[0].buf.cursor.line, 1);
}

#[test]
fn highlighting_recovers_after_edits_past_a_checkpoint() {
    let mut lines: Vec<String> = (0..600).map(|i| format!("let x{i} = {i};")).collect();
    let syntax = syntax_for_token("rs");
    let mut hl = Highlight::new(syntax);
    for top in [0, 400, 550] {
        hl.prepare(&lines, top, top + 10);
    }
    assert!(hl.cache.contains_key(&555));
    assert!(hl.checkpoints.len() >= 3, "states saved on the way down");
    // Open a block comment above the viewport: everything below must be recoloured.
    let before = hl.cache[&555].clone();
    lines[300] = "/*".to_owned();
    hl.invalidate(300);
    assert!(!hl.cache.contains_key(&555));
    hl.prepare(&lines, 550, 560);
    assert_ne!(hl.cache[&555], before);

    // A long jump starts over a little above the screen, rather than parsing from the top.
    let lines: Vec<String> = (0..5000).map(|i| format!("let x{i} = {i};")).collect();
    let mut hl = Highlight::new(syntax);
    hl.prepare(&lines, 4900, 4910);
    assert!(hl.cache.contains_key(&4905));
    assert_eq!(
        hl.cache.len(),
        SYNC_LINES + 10,
        "only from {SYNC_LINES} lines above"
    );
}

#[test]
fn render_line_expands_tabs_and_hides_control_characters() {
    let line = render_line("a\tb\u{1b}[31m", &[], None, 0, 40);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "a   b·[31m");
    assert!(!text.contains('\u{1b}'));
    // Clipped on both sides without splitting a wide character.
    let line = render_line("日本語", &[], None, 1, 3);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, " 本");
}

#[test]
fn replace_range_selects_the_new_text_and_undoes_in_one_step() {
    let mut buf = Buffer::from_text("let x = 1;\nlet y = 2;");
    let (start, end) = (Pos { line: 0, col: 4 }, Pos { line: 0, col: 5 });
    buf.replace_range(start, end, "width");
    assert_eq!(buf.text(), "let width = 1;\nlet y = 2;");
    assert_eq!(buf.selected_text().as_deref(), Some("width"));
    buf.undo();
    assert_eq!(buf.text(), "let x = 1;\nlet y = 2;");
}

#[test]
fn a_suggestion_is_taken_with_tab_and_goes_away_with_any_other_key() {
    let mut editor = Editor::default();
    editor.new_untitled();
    editor.paste("fn ma");
    let suggest = |editor: &mut Editor| {
        let doc = &editor.docs[0];
        editor.ghost = Some(Ghost {
            doc: 0,
            revision: doc.buf.revision(),
            at: doc.buf.cursor,
            text: "in() {}".into(),
        });
    };
    suggest(&mut editor);
    assert_eq!(editor.hints(), Some(GHOST_HINTS));
    editor.on_key(plain(KeyCode::Tab), "");
    assert_eq!(editor.docs[0].buf.text(), "fn main() {}");
    assert!(editor.ghost.is_none());

    // Another key types as usual, and the suggestion is gone.
    suggest(&mut editor);
    editor.on_key(plain(KeyCode::Char(';')), "");
    assert_eq!(editor.docs[0].buf.text(), "fn main() {};");
    assert!(editor.ghost.is_none());
    editor.on_key(plain(KeyCode::Tab), "");
    assert_eq!(editor.docs[0].buf.text(), "fn main() {};   ");

    // Esc only puts it away, and a stale one never shows.
    suggest(&mut editor);
    editor.on_key(plain(KeyCode::Esc), "");
    assert_eq!(editor.docs[0].buf.text(), "fn main() {};   ");
    suggest(&mut editor);
    editor.docs[0].buf.insert("x");
    assert_eq!(editor.ghost_here(), None);
}

#[test]
fn bats_grammars_find_files_by_name_and_by_extension() {
    let name = |path: &str| syntax_for(Some(Path::new(path)), "").name.as_str();
    assert_eq!(name("src/app.ts"), "TypeScript");
    assert_eq!(name("Cargo.toml"), "TOML");
    assert_eq!(name("Dockerfile"), "Dockerfile");
    assert_eq!(name("build.gradle.kts"), "Kotlin");
    assert_eq!(name("App.svelte"), "Svelte");
    assert_eq!(name("main.zig"), "Zig");
    assert_eq!(name(".gitignore"), "Git Ignore");
    assert_eq!(name("main.rs"), "Rust");
    assert_eq!(syntax_for_token("jsonc").name, "JSON");
    // kalipso.sh says 180+: grammars that open files, Plain Text aside.
    let languages = (syntax().set.syntaxes().iter())
        .filter(|s| !s.file_extensions.is_empty() && s.name != "Plain Text")
        .count();
    assert!(languages >= 180, "{languages} languages");
}

fn screen(editor: &mut Editor, width: u16, height: u16) -> Vec<String> {
    use ratatui::{Terminal, backend::TestBackend};
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| editor.draw(frame, frame.area(), true))
        .unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn markdown_opens_as_a_preview_that_alt_v_and_the_switcher_flip() {
    let dir = temp_dir("preview");
    let path = dir.join("README.md");
    fs::write(&path, "# Title\n\nSome *text*.\n").unwrap();
    let mut editor = Editor::default();
    editor.open(&path).unwrap();
    assert!(editor.docs[0].previewing());
    assert_eq!(editor.hints(), Some(PREVIEW_HINTS));
    let rows = screen(&mut editor, 60, 8);
    assert!(rows[0].ends_with(" Preview  Code "), "{:?}", rows[0]);
    assert!(
        rows[1].starts_with(" Title "),
        "no # in a preview: {:?}",
        rows[1]
    );
    // Typing changes nothing in a preview.
    editor.on_key(plain(KeyCode::Char('x')), "");
    assert!(!editor.docs[0].buf.is_dirty());

    editor.on_key(with(KeyCode::Char('v'), KeyModifiers::ALT), "");
    assert_eq!(editor.docs[0].look, Look::Code);
    assert!(screen(&mut editor, 60, 8)[1].contains("# Title"));
    editor.on_key(plain(KeyCode::Char('x')), "");
    assert!(editor.docs[0].buf.is_dirty());

    let click = |column| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    editor.on_mouse(click(48)); // " Preview "
    assert_eq!(editor.docs[0].look, Look::Preview);
    editor.on_mouse(click(57)); // " Code "
    assert_eq!(editor.docs[0].look, Look::Code);
}

#[test]
fn a_markdown_preview_draws_its_pictures_in_place_of_their_alt_text() {
    let dir = temp_dir("figures");
    let path = dir.join("README.md");
    // Stripes, so each half-block cell has two colors and draws a block rather than a space.
    let stripes = |_, y| image::Rgba([255 * (y / 10 % 2) as u8, 0, 255, 255]);
    (image::RgbaImage::from_fn(40, 40, stripes))
        .save(dir.join("dot.png"))
        .unwrap();
    fs::write(
        &path,
        "Top\n\n![Dot](dot.png)\n\n![Gone](gone.png)\n\nEnd\n",
    )
    .unwrap();
    let mut editor = Editor::default();
    editor.open(&path).unwrap();
    let rows = screen(&mut editor, 40, 12);
    let text = rows.join("\n");
    assert!(
        !text.contains("Dot") && text.contains("▣ Gone"),
        "{rows:#?}"
    );
    // 40 pixels in cells of 10 × 20: two rows, between "Top" and the missing picture's alt.
    let at = |needle: &str| rows.iter().position(|row| row.contains(needle)).unwrap();
    assert_eq!(at("▣ Gone") - at("Top"), 5, "{rows:#?}");
    assert!(rows[at("Top") + 2].contains(['▀', '▄']), "{rows:#?}");
}

#[test]
fn a_pdf_opens_a_page_at_a_time() {
    if std::process::Command::new("pdftoppm")
        .arg("-v")
        .output()
        .is_err()
    {
        return eprintln!("skipped: no pdftoppm");
    }
    let path = temp_dir("pdf").join("two.pdf");
    crate::test_support::two_page_pdf(&path);
    let mut editor = Editor::default();
    editor.open(&path).unwrap();
    assert!(editor.docs[0].textless() && editor.read_only() && editor.shows_picture());
    assert_eq!(editor.hints(), Some(PDF_HINTS));
    let caption = |editor: &mut Editor| screen(editor, 30, 8)[7].clone();
    assert!(caption(&mut editor).contains("Page 1 / 2"));
    editor.on_key(with(KeyCode::PageDown, KeyModifiers::NONE), "");
    assert!(caption(&mut editor).contains("Page 2 / 2"));
    editor.on_key(with(KeyCode::Char('s'), KeyModifiers::CONTROL), "");
    assert!(editor.docs[0].save_to(&path).is_err());
}

#[test]
fn an_image_opens_as_a_picture_that_is_never_saved() {
    let dir = temp_dir("image");
    let path = dir.join("dot.png");
    image::RgbaImage::new(4, 2).save(&path).unwrap();
    let before = fs::read(&path).unwrap();
    let mut editor = Editor::default();
    editor.open(&path).unwrap();
    assert!(editor.docs[0].textless() && editor.read_only() && editor.shows_picture());
    let caption = match editor.docs[0].preview.as_ref().map(|p| &p.drawn) {
        Some(Drawn::Picture(shown)) => shown.caption.clone(),
        _ => panic!("no picture"),
    };
    assert_eq!(caption, format!("4 × 2 · PNG · {} B", before.len()));
    assert!(screen(&mut editor, 30, 8)[7].contains("4 × 2 · PNG"));
    editor.on_key(with(KeyCode::Char('s'), KeyModifiers::CONTROL), "");
    assert!(editor.docs[0].save_to(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_double_click_selects_the_word_under_it() {
    let dir = temp_dir("double-click");
    let path = dir.join("main.rs");
    fs::write(&path, "let foo_bar = a.b;\n\n").unwrap();
    let mut editor = Editor::default();
    editor.open(&path).unwrap();
    screen(&mut editor, 60, 8);
    let gutter = editor.gutter;
    let click = |col: u16| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: gutter + col,
        row: 1, // under the tab row
        modifiers: KeyModifiers::NONE,
    };
    let selected = |editor: &Editor| editor.docs[0].buf.selected_text();

    editor.on_mouse(click(6));
    assert_eq!(selected(&editor), None, "one click only moves the cursor");
    editor.on_mouse(click(6));
    assert_eq!(selected(&editor).as_deref(), Some("foo_bar"));
    editor.on_mouse(click(6));
    assert_eq!(selected(&editor), None, "a third click starts over");

    // Symbols select as runs of their own; past the end of a line, its last word.
    editor.on_mouse(click(12));
    editor.on_mouse(click(12));
    assert_eq!(selected(&editor).as_deref(), Some("="));
    editor.on_mouse(click(30));
    editor.on_mouse(click(30));
    assert_eq!(selected(&editor).as_deref(), Some(";"));

    // An empty line has nothing to select.
    let mut buf = Buffer::from_text("a\n\nb");
    buf.select_word(Pos { line: 1, col: 0 });
    assert_eq!(
        (buf.selection(), buf.cursor),
        (None, Pos { line: 1, col: 0 })
    );
}
