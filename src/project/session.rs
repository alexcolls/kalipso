//! What was open in a project, saved as it changes and reopened next time: the editor's files at
//! their cursors, and the Terminal pane's tabs, Claude's with their conversations.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Value, json};

use crate::panes::editor::{Editor, Pos};
use crate::panes::term::{Kind, Terminals};

/// Where `root`'s session is saved: in a folder next to Kalipso's settings file, `config`.
pub fn file(config: &Path, root: &Path) -> PathBuf {
    let name = format!("{}.json", crate::agents::claude::folder_name(root));
    config.with_file_name("sessions").join(name)
}

/// Whether `dir` is the home folder or `/`: where the app's icon starts, and no project.
pub fn nowhere(dir: &Path) -> bool {
    let home = std::env::var_os("HOME").and_then(|home| Path::new(&home).canonicalize().ok());
    dir.parent().is_none() || Some(dir) == home.as_deref()
}

/// The projects with a saved session, last worked in first: the saved roots that are still
/// folders, but not `nowhere`. A session is saved whenever its files, cursors or tabs change.
pub fn recent(config: &Path) -> Vec<PathBuf> {
    let dir = config.with_file_name("sessions");
    let mut found: Vec<(SystemTime, PathBuf)> = (fs::read_dir(dir).into_iter().flatten())
        .flatten()
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            let saved: Value = serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
            let root = PathBuf::from(saved["root"].as_str()?);
            (root.is_dir() && !nowhere(&root)).then_some((modified, root))
        })
        .collect();
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found.into_iter().map(|(_, root)| root).collect()
}

/// Where the Kalipso window keeps its tabs, next to Kalipso's settings file, `config`. Its
/// `desktop/kalipso.lua` writes it as they change and reopens them from it. A list of windows,
/// each `{"active": index, "tabs": [{"pane": id, "root": folder, "unsaved": bool, "agents":
/// "0 1 0 0"} or {"pane": id, "cwd": folder} or {"pane": id, "welcome": true}]}`: a project
/// tab, a shell's and one on the welcome, each also with the `"title"` its tab shows.
pub fn window_file(config: &Path) -> PathBuf {
    config.with_file_name("window.json")
}

/// The Kalipso window's record: its windows, each with its tabs. Empty without one.
fn windows(config: &Path) -> Vec<Value> {
    let saved: Option<Value> =
        (fs::read(window_file(config)).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok());
    match saved {
        Some(Value::Array(windows)) => windows,
        _ => Vec::new(),
    }
}

fn tabs_of(window: &Value) -> &[Value] {
    window["tabs"].as_array().map_or(&[][..], Vec::as_slice)
}

/// The Kalipso window's tabs but the one whose pane is `pane`, as it saved them: each one's
/// project, `None` for a shell, and whether it has unsaved files. Empty without a record.
pub fn other_tabs(config: &Path, pane: u64) -> Vec<(Option<PathBuf>, bool)> {
    (windows(config).iter())
        .flat_map(tabs_of)
        .filter(|tab| tab["pane"].as_u64() != Some(pane))
        .map(|tab| {
            let root = tab["root"].as_str().map(PathBuf::from);
            (root, tab["unsaved"] == true)
        })
        .collect()
}

/// A tab of the Kalipso window, as its record has it.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowTab {
    pub pane: u64,
    /// As its tab shows it: the name Alt+R gave it, or else its project's, or its program's.
    pub title: String,
    /// What a project's agents are doing: how many wait on an answer, work, are done and failed.
    pub agents: [usize; 4],
}

/// The tabs of the Kalipso window that holds the tab whose pane is `pane`, in order, from its
/// record. Empty without one.
pub fn window_tabs(config: &Path, pane: u64) -> Vec<WindowTab> {
    let windows = windows(config);
    let Some(tabs) = (windows.iter())
        .map(tabs_of)
        .find(|tabs| tabs.iter().any(|tab| tab["pane"].as_u64() == Some(pane)))
    else {
        return Vec::new();
    };
    (tabs.iter())
        .filter_map(|tab| {
            let pane = tab["pane"].as_u64()?;
            let folder = (tab["root"].as_str().or(tab["cwd"].as_str()))
                .and_then(|dir| Path::new(dir).file_name())
                .map(|name| name.to_string_lossy().into_owned());
            let title = (tab["title"].as_str().map(str::to_owned))
                .filter(|title| !title.is_empty())
                .or(folder)
                .unwrap_or_else(|| "Kalipso".to_owned());
            let mut agents = [0; 4];
            let counts = tab["agents"].as_str().unwrap_or_default().split(' ');
            for (count, text) in agents.iter_mut().zip(counts) {
                *count = text.parse().unwrap_or(0);
            }
            Some(WindowTab {
                pane,
                title,
                agents,
            })
        })
        .collect()
}

/// What's open now in `root`.
pub fn save(root: &Path, editor: &Editor, terms: &Terminals) -> Value {
    let (files, file) = editor.saved();
    let (tabs, tab) = terms.saved();
    let files: Vec<Value> = (files.iter())
        .map(
            |(path, at)| json!({"path": path.to_string_lossy(), "line": at.line, "column": at.col}),
        )
        .collect();
    let tabs: Vec<Value> = (tabs.iter())
        .map(|(kind, session, name)| {
            let mut tab = json!({"kind": kind.name(), "session": session});
            if let Some(name) = name {
                tab["name"] = json!(name);
            }
            tab
        })
        .collect();
    json!({"root": root.to_string_lossy(), "files": files, "file": file, "tabs": tabs, "tab": tab})
}

/// Reopens what `saved` says was open in `root`. Returns why a tab couldn't start.
pub fn restore(
    saved: &Value,
    root: &Path,
    editor: &mut Editor,
    terms: &mut Terminals,
) -> Option<String> {
    if saved["root"].as_str() != Some(&root.to_string_lossy()) {
        return None; // Another folder's, whose name came out the same.
    }
    let list = |key: &str| saved[key].as_array().map_or(&[][..], Vec::as_slice);
    let index = |key: &str| saved[key].as_u64().unwrap_or(0) as usize;
    let files: Vec<(PathBuf, Pos)> = (list("files").iter())
        .filter_map(|file| {
            let line = file["line"].as_u64()? as usize;
            let col = file["column"].as_u64()? as usize;
            Some((PathBuf::from(file["path"].as_str()?), Pos { line, col }))
        })
        .collect();
    editor.restore(&files, index("file"));
    let tabs = (list("tabs").iter())
        .filter_map(|tab| {
            let kind = Kind::all().find(|kind| tab["kind"] == kind.name())?;
            let text = |key: &str| tab[key].as_str().map(str::to_owned);
            Some((kind, text("session"), text("name")))
        })
        .collect();
    terms.restore(tabs, index("tab"))
}

#[cfg(test)]
#[path = "../../tests/unit/session.rs"]
mod tests;
