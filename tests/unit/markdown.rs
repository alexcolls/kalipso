//! Unit tests for `src/panes/markdown.rs`.

use super::*;

/// The lines alone.
fn render(text: &str, width: u16) -> Vec<Line<'static>> {
    super::render(text, width).0
}

fn text(lines: &[Line]) -> Vec<String> {
    (lines.iter())
        .map(|line| {
            line.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .map(|line| line.trim_end().to_owned())
        .collect()
}

#[test]
fn headings_lose_their_hashes_and_the_top_two_get_a_rule() {
    let lines = text(&render("# Title\n\nBody\n\n### Small\n", 20));
    assert_eq!(lines, ["Title", &"─".repeat(20), "", "Body", "", "Small"]);
}

#[test]
fn list_items_wrap_under_their_text_and_tasks_show_a_box() {
    let lines = text(&render(
        "- one two three four\n  - nested\n- [x] done\n",
        12,
    ));
    assert_eq!(lines, ["• one two", "  three four", "  • nested", "☑ done"]);
    assert_eq!(
        text(&render("3. three\n4. four\n", 20)),
        ["3. three", "4. four"]
    );
}

#[test]
fn table_columns_line_up_and_keep_their_alignment() {
    let lines = text(&render(
        "| Name | N |\n|---|--:|\n| a | 10 |\n| bbb | 2 |\n",
        40,
    ));
    assert_eq!(
        lines,
        [" Name │  N", "──────┼────", " a    │ 10", " bbb  │  2"]
    );
}

#[test]
fn code_blocks_are_highlighted_and_never_wrapped() {
    let long = "x".repeat(50);
    let lines = render(
        &format!("```rust\nfn main() {{ let {long} = 1; }}\n```\n"),
        20,
    );
    assert_eq!(lines.len(), 1);
    assert!(text(&lines)[0].starts_with("│ fn main()"));
    let colors: std::collections::HashSet<_> = lines[0].spans.iter().map(|s| s.style.fg).collect();
    assert!(colors.len() > 2, "highlighted: {colors:?}");
}

#[test]
fn quotes_get_a_bar_and_alerts_their_label() {
    assert_eq!(text(&render("> said\n", 20)), ["▎ said"]);
    assert_eq!(
        text(&render("> [!WARNING]\n> Hot\n", 20)),
        ["▎ ⚠ Warning", "▎ Hot"]
    );
}

#[test]
fn html_shows_its_text_and_images_their_alt() {
    let lines = text(&render(
        "<div align=\"center\">\n\n<img src=\"a.svg\" alt=\"Logo\">\n\n</div>\n\nHi <b>there</b>\n",
        30,
    ));
    assert_eq!(lines, ["▣ Logo", "", "Hi there"]);
}

#[test]
fn a_word_longer_than_a_line_is_split() {
    assert_eq!(
        text(&render(&"a".repeat(15), 10)),
        ["a".repeat(10), "a".repeat(5)]
    );
}

#[test]
fn pictures_from_the_project_get_lines_of_their_own_and_web_images_stay_text() {
    let (lines, images) = super::render(
        "Hi ![Shot](docs/a.png?raw=1) there\n\n<a href=\"x\"><img src=\"logo.svg\" width=\"72\" alt=\"Logo\"></a>\n\n[![CI](https://x/b.svg)](https://x) <img src=\"/abs.png\" alt=\"Abs\">\n",
        30,
    );
    assert_eq!(
        text(&lines),
        ["Hi", "▣ Shot", "there", "", "▣ Logo", "", "▣ CI ▣ Abs"]
    );
    let image = |lines, src: &str, width| Image {
        lines,
        src: src.to_owned(),
        width,
    };
    assert_eq!(
        images,
        [
            image(1..2, "docs/a.png?raw=1", None),
            image(4..5, "logo.svg", Some(72)),
        ]
    );
}
