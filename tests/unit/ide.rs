//! Unit tests for `src/agents/ide.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;
use std::sync::mpsc;

#[test]
fn the_handshake_answer_matches_rfc_6455() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let accept = base64(&sha1(format!("{key}{WEBSOCKET_GUID}").as_bytes()));
    assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(base64(b"ab"), "YWI=");
    assert_eq!(base64(b"a"), "YQ==");
}

/// Connects like Claude does: the token from the lock file, masked frames.
pub(crate) fn connect(port: u16, token: &str) -> (TcpStream, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nx-claude-code-ide-authorization: {token}\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    while !response.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            break;
        }
        response.push(byte[0]);
    }
    (stream, String::from_utf8_lossy(&response).into_owned())
}

pub(crate) fn send(stream: &mut TcpStream, message: Value) {
    let payload = message.to_string().into_bytes();
    let mask = [1, 2, 3, 4];
    let mut frame = vec![0x81, 0x80 | 126];
    frame.extend((payload.len() as u16).to_be_bytes());
    frame.extend(mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    stream.write_all(&frame).unwrap();
}

pub(crate) fn receive(stream: &mut TcpStream) -> Value {
    let (_, opcode, payload) = read_frame(stream).unwrap();
    assert_eq!(opcode, 1);
    serde_json::from_slice(&payload).unwrap()
}

/// Connects like Claude, to the only editor whose lock file is in `lock_dir`.
pub(crate) fn client(lock_dir: &Path) -> TcpStream {
    let lock = fs::read_dir(lock_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let info: Value = serde_json::from_str(&fs::read_to_string(&lock).unwrap()).unwrap();
    let port = lock.file_stem().unwrap().to_str().unwrap().parse().unwrap();
    connect(port, info["authToken"].as_str().unwrap()).0
}

#[test]
fn claude_connects_with_the_token_and_tool_calls_reach_the_app() {
    let dir = crate::test_support::dir("ide");
    let mut exited = std::process::Command::new("true").spawn().unwrap();
    exited.wait().unwrap();
    let dead = |name| json!({"pid": exited.id(), "ideName": name}).to_string();
    fs::write(dir.join("1.lock"), dead("Kalipso")).unwrap();
    fs::write(dir.join("2.lock"), dead("VS Code")).unwrap();
    let (tx, rx) = mpsc::sync_channel(8);
    let ide = Ide::start(Path::new("/project"), &dir, tx).unwrap();
    assert!(!dir.join("1.lock").exists(), "a dead Kalipso's lock goes");
    assert!(dir.join("2.lock").exists(), "other editors' locks stay");
    fs::remove_file(dir.join("2.lock")).unwrap();
    let lock = dir.join(format!("{}.lock", ide.port));
    let left: Vec<PathBuf> = (fs::read_dir(&dir).unwrap())
        .map(|entry| entry.unwrap().path())
        .collect();
    let only_the_lock = std::slice::from_ref(&lock);
    assert_eq!(
        left, only_the_lock,
        "it's renamed into place, leaving nothing else"
    );
    let info: Value = serde_json::from_str(&fs::read_to_string(&lock).unwrap()).unwrap();
    assert_eq!(info["workspaceFolders"], json!(["/project"]));
    assert_eq!(info["transport"], "ws");
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(&lock).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "only the user may read the token");
    let token = info["authToken"].as_str().unwrap();
    assert_eq!(token.len(), 32);

    let (_, refused) = connect(ide.port, "wrong-token-of-32-characters-xxx");
    assert!(refused.starts_with("HTTP/1.1 400"), "{refused}");

    let (mut stream, response) = connect(ide.port, token);
    assert!(
        response.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "{response}"
    );
    send(
        &mut stream,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
    );
    assert_eq!(
        receive(&mut stream)["result"]["protocolVersion"],
        PROTOCOL_VERSION
    );
    send(
        &mut stream,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    send(
        &mut stream,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let tools = receive(&mut stream)["result"]["tools"].clone();
    assert!(
        tools
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "openDiff")
    );

    let call = json!({"name": "getOpenEditors", "arguments": {}});
    send(
        &mut stream,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": call}),
    );
    let Ok(Event::Ide {
        client,
        call: id,
        tool,
        ..
    }) = rx.recv_timeout(Duration::from_secs(5))
    else {
        panic!("the call should reach the app");
    };
    assert_eq!((tool.as_str(), &id), ("getOpenEditors", &json!(3)));
    ide.reply(client, id, texts(&["done"]));
    assert_eq!(receive(&mut stream)["result"]["content"][0]["text"], "done");

    ide.notify("selection_changed", json!({"text": "x"}));
    assert_eq!(receive(&mut stream)["method"], "selection_changed");

    drop(ide);
    assert!(!lock.exists(), "the lock file goes with the app");
}
