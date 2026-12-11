//! Unit tests for `src/commands.rs`. Compiled as its `tests` module through the `#[path]` there, so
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
