//! Unit tests for `src/agents/assist.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

#[test]
fn stream_lines_give_text_then_the_answer() {
    let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}}"#;
    assert_eq!(parse_stream_line(delta), Some(Piece::Text("Hel".into())));
    let thinking = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}}"#;
    assert_eq!(parse_stream_line(thinking), None);
    let done = r#"{"type":"result","subtype":"success","is_error":false,"result":"Hello"}"#;
    assert_eq!(
        parse_stream_line(done),
        Some(Piece::Done(Ok("Hello".into())))
    );
    let failed = r#"{"type":"result","is_error":true,"result":"Not logged in"}"#;
    assert_eq!(
        parse_stream_line(failed),
        Some(Piece::Done(Err("Claude failed: Not logged in".into())))
    );
    assert_eq!(
        parse_stream_line(r#"{"type":"system","subtype":"init"}"#),
        None
    );
    assert_eq!(parse_stream_line("not json"), None);
}

#[test]
fn prompts_carry_the_selection_the_thread_and_the_cursor() {
    let text = lines("fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}");
    let place = Place {
        path: "src/main.rs",
        language: "Rust",
        lines: &text,
        start: Pos { line: 1, col: 4 },
        end: Pos { line: 1, col: 14 },
    };
    let turns = [Turn {
        question: "what is x?".into(),
        answer: "One.".into(),
        failed: false,
    }];
    let ask = ask_prompt(&place, &turns, "why?");
    assert!(ask.contains("`src/main.rs` (Rust) open:"));
    assert!(ask.contains("selected lines 2-2:\n```\nlet x = 1;\n```"));
    assert!(ask.contains("Earlier they asked: what is x?\nYou answered: One."));
    assert!(ask.ends_with("Question: why?\n"));
    assert!(!ask.contains(CURSOR));

    let insert = Place {
        start: Pos { line: 2, col: 4 },
        end: Pos { line: 2, col: 4 },
        ..place
    };
    let edit = edit_prompt(&insert, &[], "log it");
    assert!(edit.contains(&format!("    {CURSOR}println!")));
    assert!(edit.contains("to insert at"));
}

#[test]
fn a_long_file_is_cut_to_the_lines_around_the_cursor() {
    let text: Vec<String> = (0..20_000).map(|n| format!("line {n}")).collect();
    let place = Place {
        path: "big.txt",
        language: "Plain Text",
        lines: &text,
        start: Pos {
            line: 10_000,
            col: 0,
        },
        end: Pos {
            line: 10_000,
            col: 0,
        },
    };
    let excerpt = place.excerpt(true);
    assert!(excerpt.len() < MAX_FILE + 200);
    assert!(excerpt.contains(&format!("{CURSOR}line 10000\n")));
    assert!(excerpt.contains("line 9000\n") && excerpt.contains("line 11000\n"));
    assert!(!excerpt.contains("line 1\n"));
    assert!(excerpt.contains(", lines "));
}

#[test]
fn suggestions_see_what_is_around_the_cursor() {
    let text = lines("a\nbc\nde");
    let (before, after) = around(&text, Pos { line: 1, col: 1 });
    assert_eq!((before.as_str(), after.as_str()), ("a\nb", "c\nde"));
    let prompt = complete_prompt("x.rs", "Rust", &text, Pos { line: 1, col: 1 });
    assert!(prompt.contains(&format!("a\nb{CURSOR}c\nde")));
}

#[test]
fn edits_lose_fences_and_keep_the_selection_s_line_break() {
    assert_eq!(unfence("```rust\nlet y = 2;\n```"), "let y = 2;");
    assert_eq!(unfence("```\na\nb\n```\n"), "a\nb");
    assert_eq!(unfence("let y = 2;"), "let y = 2;");
    let line = |line| Pos { line, col: 0 };
    assert_eq!(fit(line(1), line(2), "let y = 2;".into()), "let y = 2;\n");
    assert_eq!(fit(line(1), line(2), "let y = 2;\n".into()), "let y = 2;\n");
    let end = Pos { line: 1, col: 3 };
    assert_eq!(fit(line(1), end, "y".into()), "y");
}

#[test]
fn tab_switches_mode_only_where_edits_are_allowed() {
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let mut ask = Ask::new(0, 0, (Pos::default(), Pos::default()), "a.rs:1".into());
    ask.on_key(key(KeyCode::Tab), "");
    assert_eq!(ask.mode, Mode::Edit);
    ask.editable = false;
    ask.mode = Mode::Ask;
    ask.on_key(key(KeyCode::Tab), "");
    assert_eq!(ask.mode, Mode::Ask);
    assert_eq!(ask.input.text(), "", "and it types nothing");
    ask.on_key(key(KeyCode::Char('h')), "");
    ask.on_key(key(KeyCode::Char('i')), "");
    assert!(matches!(ask.on_key(key(KeyCode::Enter), ""), AskCmd::Send));
    assert_eq!(ask.take_question(), "hi");
    assert_eq!(ask.input.text(), "");
}
