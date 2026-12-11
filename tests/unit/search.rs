//! Unit tests for `src/search.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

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
