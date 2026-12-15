//! Unit tests for `src/ui/commands.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn every_button_runs_a_command_and_names_are_unique() {
    for (label, name) in FOOTER {
        assert!(named(name).is_some(), "{label}: {name}");
    }
    let mut names: Vec<&str> = COMMANDS.iter().map(|command| command.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), COMMANDS.len());
}

#[test]
fn the_keys_page_has_every_command_s_keys() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/keys.md");
    let page = std::fs::read_to_string(path).unwrap();
    // Sequences like "Alt+T 1" are written out in words there.
    for command in COMMANDS
        .iter()
        .filter(|c| !c.keys.is_empty() && !c.keys.contains(' '))
    {
        let keys = match command.keys.chars().count() {
            1 => format!("`{}`", command.keys),
            _ => command.keys.to_owned(),
        };
        assert!(
            page.contains(&keys),
            "docs/keys.md lacks {keys}: {}",
            command.name
        );
    }
}
