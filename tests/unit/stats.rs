//! Unit tests for `src/footer/stats.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use crate::repo::git::tests::{repo, run};

#[test]
fn counts_the_code_and_reads_the_history() {
    let dir = repo("stats");
    fs::write(dir.join("main.rs"), "fn main() {}\n// TODO: more\n").unwrap();
    fs::write(dir.join("notes.md"), "# notes\n").unwrap();
    fs::write(dir.join(".hidden"), "left out\n").unwrap();
    fs::write(dir.join("image.png"), b"\x89PNG\0\0").unwrap();
    fs::write(dir.join("Cargo.lock"), "generated\n".repeat(50)).unwrap();
    assert!(
        collect(&dir).contains(&row("Lines", 3)),
        "counts before the first commit too"
    );
    run(&dir, &["add", "."]);
    run(&dir, &["commit", "-qm", "first"]);
    run(&dir, &["tag", "v1"]);
    run(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            "https://me:secret@example.com/x.git",
        ],
    );

    run(&dir, &["commit", "-qm", "second", "--allow-empty"]);
    let rows = collect(&dir);
    assert!(rows.contains(&row("Latest tag", "v1, 1 commit since")));
    run(&dir, &["tag", "v2"]);
    let rows = collect(&dir);
    for wanted in [
        row("Files", 3),
        row("Lines", 3),
        row("Languages", "rs 66% · md 33%"),
        row("TODO/FIXME", 1),
        row("Commits", 2),
        row("Latest tag", "v2"),
        row("Contributors", 1),
        row("Branches", "1 local, 0 remote"),
        row("Stashes", 0),
        row("Remote", "https://example.com/x.git"),
    ] {
        assert!(rows.contains(&wanted), "{wanted} in {rows:#?}");
    }
    assert!(
        rows.iter()
            .any(|row| row.starts_with("Last commit") && row.contains("second"))
    );
    assert_eq!(
        without_credentials("git@github.com:a/b.git"),
        "git@github.com:a/b.git"
    );
}

#[test]
fn sizes_fit_in_four_columns() {
    for (bytes, shown) in [
        (0, "0B"),
        (999, "999B"),
        (1000, "1.0K"),
        (1536, "1.5K"),
        (420 * 1024 * 1024, "420M"),
        (16 * 1024 * 1024 * 1024, "16G"),
    ] {
        assert_eq!(size(bytes), shown);
    }
    assert_eq!(cut("rust-analyzer", 8), "rust-an…");
}

#[test]
fn reads_nvidia_smi_lines() {
    let mib = 1024 * 1024;
    assert_eq!(
        nvidia_line("23, 512, 4096"),
        Some(Gpu::Busy {
            percent: 23,
            used: 512 * mib,
            total: 4096 * mib
        })
    );
    assert_eq!(nvidia_line("[N/A], 512, 4096"), None);
}

#[test]
fn samples_this_process_and_the_machine() {
    let mut sampler = Sampler::new(false);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    let usage = sampler.sample(KALIPSO);
    let titles = |tiles: &[Tile]| tiles.iter().map(|tile| tile.title).collect::<Vec<_>>();
    assert_eq!(
        titles(&usage.machine),
        ["CPU", "RAM", "GPU", "Disk", "Download", "Upload"]
    );
    assert_eq!(
        titles(&usage.kalipso),
        [
            "CPU",
            "RAM",
            "Disk",
            "Processes",
            "Project tabs",
            "Programs"
        ]
    );
    assert_eq!(usage.machine[2].value, "n/a", "the GPU only on its tab");
    assert!(usage.kalipso[3].value.parse::<usize>().unwrap() >= 1);
    assert!(!usage.kalipso[5].lines.is_empty(), "this test is a program");
    assert_eq!(usage.machine[0].history.len(), 1);
    assert_eq!(sampler.sample(KALIPSO).machine[0].history.len(), 2);
}
