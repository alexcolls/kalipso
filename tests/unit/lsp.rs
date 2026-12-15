//! Unit tests for `src/project/lsp.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn uris_round_trip_with_spaces_and_unicode() {
    let path = Path::new("/tmp/no such dir/kalipso é 日本/a b.rs");
    let uri = path_to_uri(path);
    assert_eq!(
        uri,
        "file:///tmp/no%20such%20dir/kalipso%20%C3%A9%20%E6%97%A5%E6%9C%AC/a%20b.rs"
    );
    assert_eq!(uri_to_path(&uri).unwrap(), path);
    assert_eq!(
        uri_to_path("file:///tmp/nope/a%2eb.rs").unwrap(),
        Path::new("/tmp/nope/a.b.rs"),
        "lowercase and needless escapes"
    );
    assert_eq!(
        uri_to_path("file:///tmp/nope/100%").unwrap(),
        Path::new("/tmp/nope/100%"),
        "a stray % is left alone"
    );
    assert_eq!(uri_to_path("https://example.com/a.rs"), None);
}

#[test]
fn columns_convert_between_bytes_and_each_encoding() {
    let line = "é😀x"; // Bytes: 2 + 4 + 1. UTF-16 units: 1 + 2 + 1.
    assert_eq!(to_server_column(line, 2, false), 1);
    assert_eq!(to_server_column(line, 6, false), 3);
    assert_eq!(to_server_column(line, 6, true), 6);
    assert_eq!(to_byte_column(line, 1, false), 2);
    assert_eq!(to_byte_column(line, 3, false), 6);
    assert_eq!(
        to_byte_column(line, 2, false),
        6,
        "inside a surrogate pair moves past it, not into it"
    );
    assert_eq!(
        to_byte_column(line, 99, false),
        line.len(),
        "past the end stops at the end"
    );
    assert_eq!(to_byte_column(line, 6, true), 6);
    assert_eq!(
        to_byte_column(line, 3, true),
        2,
        "inside a character moves back to its start"
    );
    assert_eq!(to_byte_column(line, 99, true), line.len());
}

#[test]
fn definition_responses_are_understood_in_every_shape() {
    let location = json!({"uri": "file:///nope/a.rs", "range": {"start": {"line": 3, "character": 7}, "end": {"line": 3, "character": 9}}});
    let expected = Some((PathBuf::from("/nope/a.rs"), 3, 7));
    assert_eq!(first_location(&location), expected);
    assert_eq!(
        first_location(&json!([location, {"uri": "file:///other"}])),
        expected
    );
    let link = json!([{
        "targetUri": "file:///nope/a.rs",
        "targetRange": {"start": {"line": 0, "character": 0}},
        "targetSelectionRange": {"start": {"line": 3, "character": 7}},
    }]);
    assert_eq!(
        first_location(&link),
        expected,
        "the name's position, not the whole item"
    );
    assert_eq!(first_location(&json!(null)), None);
    assert_eq!(first_location(&json!([])), None);
    assert_eq!(
        first_location(&json!({"uri": 5})),
        None,
        "malformed answers are ignored"
    );
}

#[test]
fn diagnostics_are_sorted_and_keep_only_the_first_line_of_a_message() {
    let params = json!({"uri": "file:///nope/a.rs", "diagnostics": [
        {"range": {"start": {"line": 9, "character": 0}}, "severity": 2, "message": "later"},
        {"range": {"start": {"line": 1, "character": 0}}, "message": "first\nmore detail"},
        {"range": {}, "message": "no position"},
    ]});
    let Some(LspEvent::Diagnostics { path, diagnostics }) = parse_diagnostics(&params) else {
        panic!()
    };
    assert_eq!(path, Path::new("/nope/a.rs"));
    assert_eq!(
        diagnostics,
        [
            Diagnostic {
                line: 1,
                severity: 1,
                message: "first".to_owned()
            },
            Diagnostic {
                line: 9,
                severity: 2,
                message: "later".to_owned()
            },
        ]
    );
}

fn frames(input: &[u8]) -> Vec<Value> {
    let mut seen = Vec::new();
    read_frames(input, |message| {
        seen.push(message);
        true
    });
    seen
}

#[test]
fn frames_are_parsed_and_bad_streams_stop_cleanly() {
    let body = r#"{"a":1}"#;
    let good = format!(
        "Content-Length: {}\r\nContent-Type: x\r\n\r\n{body}content-length:{}\r\n\r\n{body}",
        body.len(),
        body.len()
    );
    assert_eq!(
        frames(good.as_bytes()).len(),
        2,
        "two messages, either header case"
    );
    assert!(
        frames(b"Content-Length: 99\r\n\r\nshort").is_empty(),
        "a truncated body yields nothing"
    );
    assert!(
        frames(b"X-Other: 1\r\n\r\n{}").is_empty(),
        "no length means stop"
    );
    let huge = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_BYTES + 1);
    assert!(
        frames(huge.as_bytes()).is_empty(),
        "an absurd length isn't allocated"
    );
    let bad_json = "Content-Length: 3\r\n\r\nnopContent-Length: 2\r\n\r\n{}";
    assert_eq!(
        frames(bad_json.as_bytes()).len(),
        1,
        "one unparseable message doesn't end the stream"
    );
}

#[test]
fn server_lookup_goes_by_extension() {
    assert_eq!(server_names_for(Path::new("a.rs")), ["rust-analyzer"]);
    assert_eq!(server_names_for(Path::new("a.py")), ["pyright", "pylsp"]);
    assert!(server_names_for(Path::new("a.txt")).is_empty());
    assert!(server_names_for(Path::new("Makefile")).is_empty());
}

#[test]
fn the_language_servers_page_names_every_server_and_its_files() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language-servers.md");
    let page = fs::read_to_string(path).unwrap();
    for spec in &SERVERS {
        let program = format!("`{}`", spec.command[0]);
        assert!(page.contains(&program), "{path} lacks {program}");
        for (extension, _) in spec.languages {
            let files = format!("`.{extension}`");
            assert!(page.contains(&files), "{path} lacks {files}");
        }
    }
}
