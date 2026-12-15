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
    /// A tab of the Explorer.
    Left(usize),
}

#[derive(Clone, Copy)]
pub enum Action {
    Keys(&'static [(KeyCode, KeyModifiers)]),
    /// A footer button's popover, which has no key.
    Popover(Popover),
    /// Asks the Kalipso window to do it, through its `kalipso.lua`: the keys are the window's.
    Window(&'static str),
}

/// The footer's popovers: a button's commands and settings, in a list above it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Popover {
    /// Switching, opening, making and cloning projects, and the project's tasks.
    Project,
    Keys,
    Claude,
    /// Every coding agent's skills.
    Skills,
    Git,
    Layout,
    Theme,
    Stats,
    /// The footer's market quotes.
    Markets,
    Kalipso,
    /// The Files tab's right-click menu.
    Files,
    /// The actions of the Explorer's tab that don't fit its row, behind its ….
    Actions,
    /// The right-click menu of an editor or Terminal tab, and of a project's tab.
    Tab,
    ProjectTab,
}

impl Popover {
    /// Whether its rows end in the keys that do the same, drawn as keycaps.
    pub fn shows_keys(self) -> bool {
        use Popover::*;
        matches!(
            self,
            Project | Keys | Claude | Git | Layout | Files | Actions | Tab | ProjectTab
        )
    }
}

pub struct Command {
    pub name: &'static str,
    pub keys: &'static str,
    pub place: Place,
    pub action: Action,
}

impl Command {
    /// The command as the F1 list and the popovers show it.
    pub fn item(&self) -> String {
        row(self.name, self.keys)
    }
}

/// A list's row for what some keys do: its label, then the keys after two spaces, which the
/// lists draw as keycaps on the right. With no keys, the label.
pub fn row(label: &str, keys: &str) -> String {
    match keys {
        "" => label.to_owned(),
        keys => format!("{label}  {keys}"),
    }
}

/// A list row's label and its keys, as [`row`] made it, or `None` for a row with no keys.
pub fn split_row(item: &str) -> Option<(&str, &str)> {
    let (label, keys) = item.rsplit_once("  ")?;
    (!keys.is_empty() && !keys.starts_with(' ')).then(|| (label.trim_end(), keys))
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

const fn popover(name: &'static str, kind: Popover) -> Command {
    Command {
        name,
        keys: "",
        place: Place::Here,
        action: Action::Popover(kind),
    }
}

const fn window(name: &'static str, keys: &'static str, what: &'static str) -> Command {
    Command {
        name,
        keys,
        place: Place::Here,
        action: Action::Window(what),
    }
}

use KeyCode::{Char, F};
use Place::{Here, Left, Pane};

pub const COMMANDS: &[Command] = &[
    keys("Show every command", "F1", Here, &[(F(1), NONE)]),
    popover(
        "Project: switch, open, new, clone, run a task",
        Popover::Project,
    ),
    popover("Show the keys for the focused pane", Popover::Keys),
    popover("Claude: new tabs, model and effort", Popover::Claude),
    popover(
        "Skills: every agent's, on or off, into a tab",
        Popover::Skills,
    ),
    popover("Git: commit, compare, pull request, review", Popover::Git),
    popover("Layout: panes, zoom and hidden files", Popover::Layout),
    popover("Change the theme or the accent color", Popover::Theme),
    popover("Show the project's stats", Popover::Stats),
    popover("Markets: prices and today's change", Popover::Markets),
    popover("Kalipso: version and updates", Popover::Kalipso),
    keys(
        "Next tab, on into the next pane",
        "Alt+→",
        Here,
        &[(KeyCode::Right, ALT)],
    ),
    keys(
        "Previous tab, back into the previous pane",
        "Alt+←",
        Here,
        &[(KeyCode::Left, ALT)],
    ),
    keys(
        "Go to a tab of the focused pane, by number",
        "Alt+1…9",
        Here,
        &[(Char('1'), ALT)],
    ),
    keys("Zoom the focused pane", "Alt+Z", Here, &[(Char('z'), ALT)]),
    keys(
        "Hide or show the Explorer",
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
    keys(
        "Reopen the tab closed last",
        "Alt+Shift+T",
        Here,
        &[(Char('T'), ALT.union(SHIFT))],
    ),
    keys(
        "Duplicate the focused tab",
        "Alt+Shift+D",
        Here,
        &[(Char('D'), ALT.union(SHIFT))],
    ),
    keys(
        "Rename the focused tab",
        "Alt+Shift+R",
        Here,
        &[(Char('R'), ALT.union(SHIFT))],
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
    keys(
        "Open another folder: the welcome",
        "Alt+O",
        Here,
        &[(Char('o'), ALT)],
    ),
    window("New project tab: the welcome", "Ctrl+Shift+T", "tab"),
    window(
        "Reopen the project tab closed last",
        "Ctrl+Shift+R",
        "reopen",
    ),
    window("Duplicate the project tab", "Ctrl+Shift+D", "duplicate"),
    window("Rename the project tab", "Alt+R", "rename"),
    window("Close the project tab", "Ctrl+Shift+W", "close"),
    window("New window: the welcome", "", "window"),
    window("Next project tab", "Ctrl+Tab", "next"),
    window("Previous project tab", "Ctrl+Shift+Tab", "previous"),
    window(
        "Full screen, and back to the small window",
        "Alt+Enter",
        "fullscreen",
    ),
    window("Split: a terminal above", "Alt+Shift+↑", "split Up"),
    window("Split: a terminal below", "Alt+Shift+↓", "split Down"),
    window("Split: a terminal on the left", "Alt+Shift+←", "split Left"),
    window(
        "Split: a terminal on the right",
        "Alt+Shift+→",
        "split Right",
    ),
    keys(
        "First tab, in the Explorer",
        "Alt+Home",
        Here,
        &[(KeyCode::Home, ALT)],
    ),
    keys(
        "Last tab, in the Terminal pane",
        "Alt+End",
        Here,
        &[(KeyCode::End, ALT)],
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
        "New tab: pick a coding agent",
        "Alt+T",
        Pane(Focus::Claude),
        &[(Char('t'), ALT)],
    ),
    keys(
        "Terminal pane: scroll back (Esc leaves)",
        "Alt+S",
        Pane(Focus::Claude),
        &[(Char('s'), ALT)],
    ),
    keys(
        "Terminal pane: next tab",
        "Shift+→",
        Pane(Focus::Claude),
        &[(KeyCode::Right, SHIFT)],
    ),
    keys(
        "Terminal pane: split in two, one tab above the other",
        "Alt+-",
        Pane(Focus::Claude),
        &[(Char('-'), ALT)],
    ),
    keys(
        "Terminal pane: the half above, when split",
        "Alt+↑",
        Pane(Focus::Claude),
        &[(KeyCode::Up, ALT)],
    ),
    keys(
        "Terminal pane: the half below, when split",
        "Alt+↓",
        Pane(Focus::Claude),
        &[(KeyCode::Down, ALT)],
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
        "Editor: ask Claude, or have it edit (Tab) or fix",
        "Ctrl+K",
        Pane(Focus::Editor),
        &[(Char('k'), CTRL)],
    ),
    keys(
        "Editor: mention the file in Claude's prompt",
        "Alt+K",
        Pane(Focus::Editor),
        &[(Char('k'), ALT)],
    ),
    keys(
        "Editor: Markdown or SVG preview, or its code",
        "Alt+V",
        Pane(Focus::Editor),
        &[(Char('v'), ALT)],
    ),
    keys("Files: new file", "n", Left(0), &[(Char('n'), NONE)]),
    keys("Files: new folder", "N", Left(0), &[(Char('N'), NONE)]),
    keys(
        "Files: open the folder in the file manager",
        "O",
        Left(0),
        &[(Char('O'), NONE)],
    ),
    keys(
        "Files: open a terminal in the folder",
        "t",
        Left(0),
        &[(Char('t'), NONE)],
    ),
    keys(
        "Files: mention in Claude's prompt",
        "Alt+K",
        Left(0),
        &[(Char('k'), ALT)],
    ),
    keys("Files: cut", "Ctrl+X", Left(0), &[(Char('x'), CTRL)]),
    keys("Files: copy", "Ctrl+C", Left(0), &[(Char('c'), CTRL)]),
    keys("Files: paste", "Ctrl+V", Left(0), &[(Char('v'), CTRL)]),
    keys("Files: duplicate", "D", Left(0), &[(Char('D'), NONE)]),
    keys("Files: copy the path", "Y", Left(0), &[(Char('Y'), NONE)]),
    keys(
        "Files: copy the relative path",
        "y",
        Left(0),
        &[(Char('y'), NONE)],
    ),
    keys("Files: rename", "F2", Left(0), &[(F(2), NONE)]),
    keys(
        "Files: move to the Trash",
        "Delete",
        Left(0),
        &[(KeyCode::Delete, NONE)],
    ),
    keys(
        "Files: delete for good",
        "Shift+Delete",
        Left(0),
        &[(KeyCode::Delete, SHIFT)],
    ),
    keys(
        "Files: pick or unpick the row",
        "Space",
        Left(0),
        &[(Char(' '), NONE)],
    ),
    keys(
        "Files: pick every row",
        "Ctrl+A",
        Left(0),
        &[(Char('a'), CTRL)],
    ),
    keys(
        "Files: collapse all folders",
        "C",
        Left(0),
        &[(Char('C'), NONE)],
    ),
    keys(
        "Files: show or hide dotfiles and ignored files",
        ".",
        Left(0),
        &[(Char('.'), NONE)],
    ),
    keys("Files: refresh", "R", Left(0), &[(Char('R'), NONE)]),
    keys(
        "Explorer: next tab",
        "Shift+→",
        Pane(Focus::Files),
        &[(KeyCode::Right, SHIFT)],
    ),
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
        "History: check out the selected commit or a branch on it",
        "c",
        Left(HISTORY),
        &[(Char('c'), NONE)],
    ),
    keys(
        "History: new branch at the selected commit",
        "b",
        Left(HISTORY),
        &[(Char('b'), NONE)],
    ),
    keys(
        "History: tag the selected commit",
        "t",
        Left(HISTORY),
        &[(Char('t'), NONE)],
    ),
    keys(
        "History: cherry-pick the selected commit",
        "p",
        Left(HISTORY),
        &[(Char('p'), NONE)],
    ),
    keys(
        "History: revert the selected commit",
        "v",
        Left(HISTORY),
        &[(Char('v'), NONE)],
    ),
    keys(
        "History: reset the branch to the selected commit",
        "x",
        Left(HISTORY),
        &[(Char('x'), NONE)],
    ),
    keys(
        "History: copy the selected commit's hash",
        "y",
        Left(HISTORY),
        &[(Char('y'), NONE)],
    ),
    keys(
        "History: find a commit",
        "/",
        Left(HISTORY),
        &[(Char('/'), NONE)],
    ),
    keys(
        "History: next commit found",
        "n",
        Left(HISTORY),
        &[(Char('n'), NONE)],
    ),
    keys(
        "History: all branches, or only the current one",
        "a",
        Left(HISTORY),
        &[(Char('a'), NONE)],
    ),
    keys(
        "History: review the selected commit with Claude",
        "r",
        Left(HISTORY),
        &[(Char('r'), NONE)],
    ),
    keys("History: reload", "R", Left(HISTORY), &[(Char('R'), NONE)]),
];

/// The footer's buttons, each with the command it runs. Those that open a popover get a ▴.
pub const FOOTER: [(&str, &str); 10] = [
    ("Project", "Project: switch, open, new, clone, run a task"),
    ("Keys", "Show the keys for the focused pane"),
    ("Find", "Find a file by name"),
    ("Search", "Search the project's text"),
    ("Claude", "Claude: new tabs, model and effort"),
    ("Skills", "Skills: every agent's, on or off, into a tab"),
    ("Git", "Git: commit, compare, pull request, review"),
    ("Layout", "Layout: panes, zoom and hidden files"),
    ("Theme", "Change the theme or the accent color"),
    ("Stats", "Show the project's stats"),
];

/// The command that opens `kind`'s popover.
pub fn popover_command(kind: Popover) -> &'static Command {
    (COMMANDS.iter())
        .find(|command| matches!(command.action, Action::Popover(k) if k == kind))
        .expect("every popover has a command")
}

pub fn named(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

#[cfg(test)]
#[path = "../../tests/unit/commands.rs"]
mod tests;
