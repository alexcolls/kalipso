//! The project's tasks, for the Project popover's "Run a task": the commands its package.json,
//! Cargo.toml, Makefile and justfile define, ready to type into a shell.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

/// The commands `root` defines, in the order above. Each file's own order is kept.
// ponytail: npm, cargo, make and just only. Add Go, Deno or Python runners when asked.
pub fn find(root: &Path) -> Vec<String> {
    let mut tasks = Vec::new();
    let read = |name: &str| fs::read_to_string(root.join(name)).ok();
    if let Some(package) =
        read("package.json").and_then(|text| serde_json::from_str::<Value>(&text).ok())
        && let Some(scripts) = package["scripts"].as_object()
    {
        let runner = [
            ("pnpm-lock.yaml", "pnpm"),
            ("yarn.lock", "yarn"),
            ("bun.lock", "bun"),
            ("bun.lockb", "bun"),
        ]
        .into_iter()
        .find(|(lock, _)| root.join(lock).exists())
        .map_or("npm", |(_, runner)| runner);
        tasks.extend(scripts.keys().map(|name| format!("{runner} run {name}")));
    }
    if root.join("Cargo.toml").exists() {
        tasks.extend(["build", "test", "run", "clippy"].map(|task| format!("cargo {task}")));
    }
    if let Some(makefile) = read("Makefile").or_else(|| read("makefile")) {
        tasks.extend(make_targets(&makefile).map(|target| format!("make {target}")));
    }
    if ["justfile", "Justfile", ".justfile"]
        .iter()
        .any(|name| root.join(name).exists())
        && let Ok(out) = Command::new("just")
            .arg("--summary")
            .current_dir(root)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
    {
        let summary = String::from_utf8_lossy(&out.stdout);
        tasks.extend(
            summary
                .split_whitespace()
                .map(|recipe| format!("just {recipe}")),
        );
    }
    tasks
}

/// A Makefile's targets: `name:` at the start of a line, but not special ones like `.PHONY`,
/// patterns, or variables (`name := value`).
fn make_targets(makefile: &str) -> impl Iterator<Item = &str> {
    makefile.lines().filter_map(|line| {
        let (name, rest) = line.split_once(':')?;
        let plain = |c: char| c.is_alphanumeric() || "_-./".contains(c);
        let target = !name.is_empty() && !name.starts_with('.') && name.chars().all(plain);
        (target && !rest.starts_with('=')).then_some(name)
    })
}

#[cfg(test)]
#[path = "../../tests/unit/tasks.rs"]
mod tests;
