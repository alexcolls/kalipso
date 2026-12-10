//! Every command with its keys, for the F1 list and the footer's buttons. Running one presses
//! its keys where they belong, so the list can't drift from what the keys do.

use crossterm::event::{KeyCode, KeyModifiers};

use crate::app::{CHANGES, Focus, HISTORY};

/// Where a command's keys go.
#[derive(Clone, Copy)]
pub enum Place {
    /// Wherever the focus is.
    Here,
    Pane(Focus),
    /// A tab of the Files pane.
    Left(usize),
}

#[derive(Clone, Copy)]
pub enum Action {
    Keys(&'static [(KeyCode, KeyModifiers)]),
    /// The theme and accent menu, which has no key.
    Appearance,
}

pub struct Command {
    pub name: &'static str,
    pub keys: &'static str,
    pub place: Place,
    pub action: Action,
}

impl Command {
    /// The command as the F1 list shows it.
    pub fn item(&self) -> String {
        format!("{:<46}{}", self.name, self.keys)
    }
}

const NONE: KeyModifiers = KeyModifiers::NONE;
const ALT: KeyModifiers = KeyModifiers::ALT;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

const fn keys(
    name: &'static str,
    keys: &'static str,
    place: Place,
    press: &'static [(KeyCode, KeyModifiers)],
) -> Command {
    Command {
        name,
        keys,
        place,
        action: Action::Keys(press),
    }
}

use KeyCode::{Char, F};
use Place::{Here, Left, Pane};

pub const COMMANDS: &[Command] = &[
    keys("Show every command", "F1", Here, &[(F(1), NONE)]),
    Command {
        name: "Change the theme or the accent color",
        keys: "",
        place: Here,
        action: Action::Appearance,
    },
    keys("Go to the Files pane", "Alt+1", Here, &[(Char('1'), ALT)]),
    keys("Go to the editor", "Alt+2", Here, &[(Char('2'), ALT)]),
    keys("Go to the Claude pane", "Alt+3", Here, &[(Char('3'), ALT)]),
    keys("Zoom the focused pane", "Alt+Z", Here, &[(Char('z'), ALT)]),
    keys(
        "Hide or show the Files pane",
        "Ctrl+B",
        Pane(Focus::Editor),
        &[(Char('b'), CTRL)],
    ),
    keys(
        "Find a file by name",
        "Ctrl+P",
        Pane(Focus::Editor),
        &[(Char('p'), CTRL)],
    ),
    keys(
        "Search the project's text",
        "Alt+F",
        Pane(Focus::Editor),
        &[(Char('f'), ALT)],
    ),
    keys(
        "New tab in the focused pane",
        "Alt+T",
        Here,
        &[(Char('t'), ALT)],
    ),
    keys("Close the focused tab", "Alt+W", Here, &[(Char('w'), ALT)]),
    keys(
        "Previous tab in the focused pane",
        "Alt+PgUp",
        Here,
        &[(KeyCode::PageUp, ALT)],
    ),
    keys(
        "Next tab in the focused pane",
        "Alt+PgDn",
        Here,
        &[(KeyCode::PageDown, ALT)],
    ),
    keys("Quit", "Ctrl+Q", Here, &[(Char('q'), CTRL)]),
    keys(
        "New terminal tab",
        "Alt+T 1",
        Pane(Focus::Claude),
        &[(Char('t'), ALT), (Char('1'), NONE)],
    ),
    keys(
        "New Claude Code tab",
        "Alt+T 2",
        Pane(Focus::Claude),
        &[(Char('t'), ALT), (Char('2'), NONE)],
    ),
    keys(
        "New Codex tab",
        "Alt+T 3",
        Pane(Focus::Claude),
        &[(Char('t'), ALT), (Char('3'), NONE)],
    ),
    keys(
        "Claude pane: scroll back (Esc leaves)",
        "Alt+S",
        Pane(Focus::Claude),
        &[(Char('s'), ALT)],
    ),
    keys(
        "Claude pane: next tab",
        "Shift+→",
        Pane(Focus::Claude),
        &[(KeyCode::Right, SHIFT)],
    ),
    keys(
        "Editor: save",
        "Ctrl+S",
        Pane(Focus::Editor),
        &[(Char('s'), CTRL)],
    ),
    keys(
        "Editor: new untitled file",
        "Alt+T",
        Pane(Focus::Editor),
        &[(Char('t'), ALT)],
    ),
    keys(
        "Editor: undo",
        "Ctrl+Z",
        Pane(Focus::Editor),
        &[(Char('z'), CTRL)],
    ),
    keys(
        "Editor: redo",
        "Ctrl+Y",
        Pane(Focus::Editor),
        &[(Char('y'), CTRL)],
    ),
    keys(
        "Editor: find in the file",
        "Ctrl+F",
        Pane(Focus::Editor),
        &[(Char('f'), CTRL)],
    ),
    keys(
        "Editor: go to line",
        "Ctrl+G",
        Pane(Focus::Editor),
        &[(Char('g'), CTRL)],
    ),
    keys(
        "Editor: reload the file from disk",
        "Ctrl+R",
        Pane(Focus::Editor),
        &[(Char('r'), CTRL)],
    ),
    keys(
        "Editor: go to definition",
        "F12",
        Pane(Focus::Editor),
        &[(F(12), NONE)],
    ),
    keys(
        "Editor: back from a definition",
        "Shift+F12",
        Pane(Focus::Editor),
        &[(F(12), SHIFT)],
    ),
    keys(
        "Editor: next problem",
        "F8",
        Pane(Focus::Editor),
        &[(F(8), NONE)],
    ),
    keys(
        "Editor: mention the file in Claude's prompt",
        "Alt+K",
        Pane(Focus::Editor),
        &[(Char('k'), ALT)],
    ),
    keys("Files: new file", "n", Left(0), &[(Char('n'), NONE)]),
    keys("Files: new folder", "N", Left(0), &[(Char('N'), NONE)]),
    keys("Files: rename", "r", Left(0), &[(Char('r'), NONE)]),
    keys("Files: delete", "d", Left(0), &[(Char('d'), NONE)]),
    keys(
        "Files: show or hide dotfiles and ignored files",
        ".",
        Left(0),
        &[(Char('.'), NONE)],
    ),
    keys("Files: refresh", "R", Left(0), &[(Char('R'), NONE)]),
    keys(
        "Changes: commit, with messages Claude writes",
        "c",
        Left(CHANGES),
        &[(Char('c'), NONE)],
    ),
    keys(
        "Changes: compare two branches",
        "b",
        Left(CHANGES),
        &[(Char('b'), NONE)],
    ),
    keys(
        "Changes: open a pull request",
        "P",
        Left(CHANGES),
        &[(Char('P'), NONE)],
    ),
    keys(
        "Changes: review the changes with Claude",
        "r",
        Left(CHANGES),
        &[(Char('r'), NONE)],
    ),
    keys(
        "Changes: choose all files, or none",
        "a",
        Left(CHANGES),
        &[(Char('a'), NONE)],
    ),
    keys("Changes: reload", "R", Left(CHANGES), &[(Char('R'), NONE)]),
    keys(
        "History: cherry-pick the selected commit",
        "p",
        Left(HISTORY),
        &[(Char('p'), NONE)],
    ),
    keys("History: reload", "R", Left(HISTORY), &[(Char('R'), NONE)]),
];

/// The footer's buttons, each with the command it runs.
pub const FOOTER: [(&str, &str); 8] = [
    ("F1 Commands", "Show every command"),
    ("Find", "Find a file by name"),
    ("Search", "Search the project's text"),
    ("Terminal", "New terminal tab"),
    ("Commit", "Changes: commit, with messages Claude writes"),
    ("PR", "Changes: open a pull request"),
    ("Review", "Changes: review the changes with Claude"),
    ("Theme", "Change the theme or the accent color"),
];

pub fn named(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

#[cfg(test)]
mod tests {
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
}
