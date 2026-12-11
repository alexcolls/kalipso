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

#[test]
fn every_kind_of_secret_is_skipped_but_its_templates_and_negated_ignores_are_not() {
    for secret in [
        ".env.local",
        ".ENV",
        "id_ed25519.pub",
        "id_ecdsa",
        "server.PEM",
        "tls.key",
        "cert.p12",
        "cert.pfx",
        ".netrc",
        ".npmrc",
        ".pypirc",
        "credentials",
    ] {
        assert!(is_secret_name(secret), "{secret}");
    }
    for plain in [".env.sample", ".env.template", "keys.rs", "environment.md"] {
        assert!(!is_secret_name(plain), "{plain}");
    }

    let root = std::env::temp_dir().join(format!("kalipso-search-more-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("logs/.ssh")).unwrap();
    let root = root.canonicalize().unwrap();
    fs::write(root.join(".gitignore"), "logs/*\n!logs/keep.log\n").unwrap();
    fs::write(root.join("logs/drop.log"), "needle").unwrap();
    fs::write(root.join("logs/keep.log"), "needle").unwrap();
    fs::write(root.join("logs/.ssh/config"), "needle").unwrap();
    fs::write(root.join("long.txt"), format!("needle{}", "x".repeat(1000))).unwrap();
    let huge = "needle\n".repeat(SEARCH_MAX_FILE_BYTES as usize / 7 + 1);
    fs::write(root.join("huge.txt"), huge).unwrap();

    let pattern = regex::Regex::new("needle").unwrap();
    let (mut hits, _) = search_files(&root, &root, &pattern, 10);
    hits.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<&str> = hits.iter().map(|hit| hit.path.as_str()).collect();
    assert_eq!(
        paths,
        ["logs/keep.log", "long.txt"],
        "ignored, over 2 MiB, or in an ignored folder"
    );
    assert_eq!(hits[1].text.chars().count(), SEARCH_MAX_LINE_CHARS);
    let (hits, _) = search_files(&root, &root.join("logs"), &pattern, 10);
    assert_eq!(
        hits.len(),
        1,
        "a subfolder search still names paths from the root"
    );
    assert_eq!(hits[0].path, "logs/keep.log");
    fs::remove_dir_all(&root).unwrap();
}
