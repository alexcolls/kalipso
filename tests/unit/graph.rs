//! Unit tests for `src/repo/graph.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn commit(hash: &str, parents: &[&str]) -> Commit {
    Commit {
        hash: hash.to_owned(),
        parents: parents.iter().map(|p| p.to_string()).collect(),
        ..Commit::default()
    }
}

fn text(commits: &[Commit]) -> Vec<String> {
    rows(commits, usize::MAX)
        .iter()
        .map(|row| {
            let line: String = row.iter().map(|span| span.content.as_ref()).collect();
            line.trim_end().to_owned()
        })
        .collect()
}

#[test]
fn branches_fork_merge_and_cross() {
    let merge = [
        commit("m", &["a", "s"]),
        commit("s", &["a"]),
        commit("a", &["r"]),
        commit("r", &[]),
    ];
    assert_eq!(text(&merge), ["●─╮", "│ ●", "●─╯", "●"]);

    // Two tips, then a merge whose second line crosses the other branch.
    let crossing = [
        commit("t1", &["p"]),
        commit("t2", &["q"]),
        commit("p", &["z", "w"]),
        commit("q", &["z"]),
        commit("w", &["z"]),
        commit("z", &[]),
    ];
    assert_eq!(
        text(&crossing),
        ["●", "│ ●", "●─┼─╮", "│ ● │", "│ │ ●", "●─┴─╯"]
    );

    // A second parent that another lane already waits for joins it.
    let joining = [
        commit("x", &["b"]),
        commit("y", &["c", "b"]),
        commit("c", &["b"]),
        commit("b", &[]),
    ];
    assert_eq!(text(&joining), ["●", "├─●", "│ ●", "●─╯"]);

    let mut head = commit("h", &[]);
    head.refs = vec![Ref::Head(Some("main".to_owned()))];
    assert_eq!(text(&[head]), ["◉"]);

    let cut: Vec<String> = (rows(&crossing, 4).iter())
        .map(|row| row.iter().map(|span| span.content.as_ref()).collect())
        .collect();
    assert_eq!(cut, ["● ", "│ ● ", "●─… ", "│ … ", "│ … ", "●─… "]);
}

#[test]
fn lanes_free_up_and_get_reused() {
    let commits = [
        commit("a", &["b", "c"]),
        commit("c", &["d"]),
        commit("b", &["d"]),
        commit("d", &[]),
        commit("e", &[]),
    ];
    let rows = text(&commits);
    assert_eq!(rows, ["●─╮", "│ ●", "● │", "●─╯", "●"]);
}
