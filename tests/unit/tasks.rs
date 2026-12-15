//! Unit tests for `src/project/tasks.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn it_finds_scripts_with_the_lockfile_runner_cargo_and_make_targets() {
    let dir = crate::test_support::dir("tasks");
    assert!(find(&dir).is_empty());

    let package = r#"{"scripts": {"dev": "vite", "build": "vite build"}}"#;
    fs::write(dir.join("package.json"), package).unwrap();
    fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();
    fs::write(dir.join("Cargo.toml"), "").unwrap();
    let makefile = ".PHONY: all\nCC := gcc\nall: app\n\tgcc -o app\n%.o: %.c\napp-test:\n";
    fs::write(dir.join("Makefile"), makefile).unwrap();
    assert_eq!(
        find(&dir),
        [
            "pnpm run dev",
            "pnpm run build",
            "cargo build",
            "cargo test",
            "cargo run",
            "cargo clippy",
            "make all",
            "make app-test",
        ]
    );
}
