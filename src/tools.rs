//! Project-wide text search, and process helpers for language servers.

use std::fs;
use std::path::{Component, Path};

use ignore::WalkBuilder;
use ignore::gitignore::Gitignore;

const SEARCH_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const SEARCH_MAX_LINE_CHARS: usize = 300;

/// Removed from language servers' environment: they run code from the project.
pub const SECRET_VARS: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "XAI_API_KEY",
    "OPENROUTER_API_KEY",
];

fn is_secret_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    if matches!(
        lower.as_str(),
        ".env.example" | ".env.sample" | ".env.template"
    ) {
        return false;
    }
    lower.starts_with(".env")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.starts_with("id_ecdsa")
        || [".pem", ".key", ".p12", ".pfx"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        || matches!(
            lower.as_str(),
            ".netrc" | ".npmrc" | ".pypirc" | "credentials"
        )
}

fn is_gitignored(root: &Path, path: &Path) -> bool {
    let is_dir = path.is_dir();
    for dir in path.ancestors().skip(1) {
        if !dir.starts_with(root) {
            break;
        }
        let (rules, _) = Gitignore::new(dir.join(".gitignore"));
        let matched = rules.matched_path_or_any_parents(path, is_dir);
        if matched.is_ignore() {
            return true;
        }
        if matched.is_whitelist() {
            return false;
        }
    }
    false
}

/// Files that may hold credentials or that git is told to keep out.
fn is_sensitive(root: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(root).unwrap_or(path);
    let secret = inside.components().any(|part| match part {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            name == ".git" || is_secret_name(&name)
        }
        _ => false,
    });
    secret || is_gitignored(root, path)
}

fn walker(path: &Path) -> WalkBuilder {
    let mut walk = WalkBuilder::new(path);
    walk.hidden(false).require_git(false);
    walk.filter_entry(|entry| entry.file_name() != ".git");
    walk
}

pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// Matches in text files under `base`, up to `limit`. Gitignored and private files are
/// skipped. The bool says whether there were more.
pub fn search_files(
    root: &Path,
    base: &Path,
    pattern: &regex::Regex,
    limit: usize,
) -> (Vec<SearchHit>, bool) {
    let mut hits = Vec::new();
    for entry in walker(base).build().flatten() {
        let path = entry.path();
        if !entry.file_type().is_some_and(|kind| kind.is_file()) || is_sensitive(root, path) {
            continue;
        }
        if entry
            .metadata()
            .map_or(true, |meta| meta.len() > SEARCH_MAX_FILE_BYTES)
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let shown = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();
        for (index, line) in text.lines().enumerate() {
            if pattern.is_match(line) {
                if hits.len() == limit {
                    return (hits, true);
                }
                let text = line.chars().take(SEARCH_MAX_LINE_CHARS).collect();
                hits.push(SearchHit {
                    path: shown.clone(),
                    line: index + 1,
                    text,
                });
            }
        }
    }
    (hits, false)
}

pub fn kill_group(pid: u32) {
    // SAFETY: kill has no memory effects. The child leads its own group (process_group(0)),
    // so the negative pid only reaches that command and anything it started.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_skips_ignored_and_secret_files() {
        let root = std::env::temp_dir().join(format!("kalipso-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".git")).unwrap();
        let root = root.canonicalize().unwrap();
        fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
        fs::write(root.join(".git/config"), "needle").unwrap();
        fs::write(root.join("ignored.txt"), "needle").unwrap();
        fs::write(root.join(".env"), "needle=secret").unwrap();
        fs::write(root.join("id_rsa"), "needle").unwrap();
        fs::write(root.join(".env.example"), "needle=placeholder").unwrap();
        fs::write(root.join("plain.txt"), "first\nthe needle here\n").unwrap();
        fs::write(root.join("binary.bin"), b"needle\xff\xfe").unwrap();

        let pattern = regex::Regex::new("need.e").unwrap();
        let (hits, more) = search_files(&root, &root, &pattern, 10);
        let mut found: Vec<String> = hits
            .iter()
            .map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ".env.example:1: needle=placeholder",
                "plain.txt:2: the needle here"
            ]
        );
        assert!(!more);
        let (hits, more) = search_files(&root, &root, &pattern, 1);
        assert_eq!((hits.len(), more), (1, true));
        fs::remove_dir_all(&root).unwrap();
    }
}
