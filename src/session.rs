//! What was open in a project, saved as it changes and reopened next time: the editor's files at
//! their cursors, and the Terminal pane's tabs, Claude's with their conversations.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Value, json};

use crate::editor::{Editor, Pos};
use crate::term::{Kind, Terminals};

/// Where `root`'s session is saved: in a folder next to Kalipso's settings file, `config`.
pub fn file(config: &Path, root: &Path) -> PathBuf {
    let name = format!("{}.json", crate::claude::folder_name(root));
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
        .map(|(kind, session)| json!({"kind": kind.name(), "session": session}))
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
            Some((kind, tab["session"].as_str().map(str::to_owned)))
        })
        .collect();
    terms.restore(tabs, index("tab"))
}

#[cfg(test)]
#[path = "../tests/unit/session.rs"]
mod tests;
