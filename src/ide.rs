//! Claude Code's IDE protocol, so Claude in the pane sees what's open and selected in the editor,
//! and shows its edits here for review. Claude finds the port and a token in a lock file, connects
//! over a local WebSocket, and speaks MCP (JSON-RPC 2.0). Tool calls go to the main loop as
//! `Event::Ide`, which answers through `Ide::reply`.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::Event;

const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 16 * 1024;
const WEBSOCKET_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Each connected Claude, by connection number, with the socket replies go to.
type Clients = Arc<Mutex<HashMap<u64, TcpStream>>>;

pub struct Ide {
    port: u16,
    lock: PathBuf,
    clients: Clients,
}

impl Drop for Ide {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock);
    }
}

/// Claude Code's own folder.
pub fn claude_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".claude")))
        .unwrap_or_else(|| PathBuf::from(".claude"))
}

/// Where Claude Code looks for lock files.
pub fn lock_dir() -> PathBuf {
    claude_dir().join("ide")
}

impl Ide {
    /// Listens on a free local port and writes the lock file into `lock_dir`.
    pub fn start(root: &Path, lock_dir: &Path, tx: SyncSender<Event>) -> io::Result<Ide> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let token = token()?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(lock_dir)?;
        remove_stale(lock_dir);
        let lock = lock_dir.join(format!("{port}.lock"));
        // Left by an editor that died. The port is this one's now.
        let _ = fs::remove_file(&lock);
        let info = json!({
            "pid": std::process::id(),
            "workspaceFolders": [root],
            "ideName": "Kalipso",
            "transport": "ws",
            "authToken": token,
        });
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&lock)?
            .write_all(info.to_string().as_bytes())?;
        let clients = Clients::default();
        let shared = clients.clone();
        thread::spawn(move || {
            for (client, stream) in (1..).zip(listener.incoming()) {
                let Ok(stream) = stream else {
                    // Out of file descriptors, say: accept would fail again at once.
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let (tx, clients, token) = (tx.clone(), shared.clone(), token.clone());
                thread::spawn(move || serve(client, stream, &token, &clients, &tx));
            }
        });
        Ok(Ide {
            port,
            lock,
            clients,
        })
    }

    /// What a claude it starts needs in its environment to connect here.
    pub fn env(&self) -> Vec<(String, String)> {
        vec![
            ("CLAUDE_CODE_SSE_PORT".to_owned(), self.port.to_string()),
            ("ENABLE_IDE_INTEGRATION".to_owned(), "true".to_owned()),
        ]
    }

    pub fn reply(&self, client: u64, id: Value, result: Value) {
        self.send(
            client,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}),
        );
    }

    pub fn reply_error(&self, client: u64, id: Value, code: i64, message: &str) {
        let error = json!({"code": code, "message": message});
        self.send(client, &json!({"jsonrpc": "2.0", "id": id, "error": error}));
    }

    /// Tells every connected Claude.
    pub fn notify(&self, method: &str, params: Value) {
        let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let clients: Vec<u64> = self.clients.lock().unwrap().keys().copied().collect();
        for client in clients {
            self.send(client, &message);
        }
    }

    fn send(&self, client: u64, message: &Value) {
        let mut clients = self.clients.lock().unwrap();
        if let Some(stream) = clients.get_mut(&client)
            && write_frame(stream, 0x1, message.to_string().as_bytes()).is_err()
        {
            clients.remove(&client);
        }
    }
}

/// A tool result: `texts` as the content items Claude reads.
pub fn texts(texts: &[&str]) -> Value {
    let content: Vec<Value> = texts
        .iter()
        .map(|text| json!({"type": "text", "text": text}))
        .collect();
    json!({ "content": content })
}

/// Removes the lock files of Kalipsos that didn't get to, like one whose window was closed.
fn remove_stale(lock_dir: &Path) {
    let Ok(entries) = fs::read_dir(lock_dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let Ok(info) = fs::read(&path).map(|bytes| serde_json::from_slice::<Value>(&bytes)) else {
            continue;
        };
        let Some(pid) = info
            .ok()
            .filter(|info| info["ideName"] == "Kalipso")
            .and_then(|info| info["pid"].as_i64())
        else {
            continue;
        };
        // Signal 0 only asks whether the process is there.
        let gone = unsafe { libc::kill(pid as libc::pid_t, 0) } != 0
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            let _ = fs::remove_file(path);
        }
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn serve(client: u64, stream: TcpStream, token: &str, clients: &Clients, tx: &SyncSender<Event>) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    // A local program that connects and says nothing would keep this thread and its socket.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream);
    let Some((key, protocol)) = handshake(&mut reader, token) else {
        let _ = writer.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let _ = reader.get_ref().set_read_timeout(None);
    let accept = base64(&sha1(format!("{key}{WEBSOCKET_GUID}").as_bytes()));
    let protocol = protocol.map_or(String::new(), |p| {
        format!("Sec-WebSocket-Protocol: {p}\r\n")
    });
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{protocol}\r\n"
    );
    if writer.write_all(response.as_bytes()).is_err() {
        return;
    }
    // A Claude that stops reading must not be able to stall the UI, which also writes here.
    let _ = writer.set_write_timeout(Some(Duration::from_secs(2)));
    clients.lock().unwrap().insert(client, writer);
    let mut message = Vec::new();
    while let Ok((fin, opcode, payload)) = read_frame(&mut reader) {
        match opcode {
            0x0..=0x2 => {
                message.extend(payload);
                if message.len() > MAX_MESSAGE_BYTES {
                    break;
                }
                if fin {
                    if let Ok(request) = serde_json::from_slice(&message) {
                        handle(client, request, clients, tx);
                    }
                    message.clear();
                }
            }
            0x8 => break,
            0x9 => {
                if let Some(stream) = clients.lock().unwrap().get_mut(&client) {
                    let _ = write_frame(stream, 0xA, &payload);
                }
            }
            _ => {}
        }
    }
    clients.lock().unwrap().remove(&client);
    let _ = tx.send(Event::IdeGone(client));
}

/// Reads the upgrade request. Returns its key, and any subprotocol to echo, if it carries `token`.
fn handshake(reader: &mut impl BufRead, token: &str) -> Option<(String, Option<String>)> {
    let mut limited = reader.take(MAX_HEADER_BYTES);
    let (mut key, mut protocol, mut authorized) = (None, None, false);
    let mut line = String::new();
    loop {
        line.clear();
        if limited.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "sec-websocket-key" => key = Some(value.to_owned()),
            "sec-websocket-protocol" => protocol = Some(value.to_owned()),
            "x-claude-code-ide-authorization" => authorized = same(value, token),
            _ => {}
        }
    }
    if authorized {
        key.map(|key| (key, protocol))
    } else {
        None
    }
}

/// Compares in constant time, so the token can't be guessed a byte at a time.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Answers what doesn't need the editor here, and passes tool calls to the main loop.
fn handle(client: u64, request: Value, clients: &Clients, tx: &SyncSender<Event>) {
    let Some(id) = request.get("id").cloned() else {
        return; // A notification, like notifications/initialized: nothing to answer.
    };
    let result = match request["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {"tools": {"listChanged": true}},
            "serverInfo": {"name": "kalipso", "version": env!("CARGO_PKG_VERSION")},
        }),
        "tools/list" => json!({ "tools": tools() }),
        "prompts/list" => json!({ "prompts": [] }),
        "tools/call" => {
            let params = &request["params"];
            let call = Event::Ide {
                client,
                call: id,
                tool: params["name"].as_str().unwrap_or("").to_owned(),
                input: params["arguments"].clone(),
            };
            let _ = tx.send(call);
            return;
        }
        _ => {
            let error = json!({"code": -32601, "message": "Method not found"});
            let reply = json!({"jsonrpc": "2.0", "id": id, "error": error});
            if let Some(stream) = clients.lock().unwrap().get_mut(&client) {
                let _ = write_frame(stream, 0x1, reply.to_string().as_bytes());
            }
            return;
        }
    };
    let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
    if let Some(stream) = clients.lock().unwrap().get_mut(&client) {
        let _ = write_frame(stream, 0x1, reply.to_string().as_bytes());
    }
}

fn tool(name: &str, description: &str, required: &[&str]) -> Value {
    let properties: serde_json::Map<String, Value> = required
        .iter()
        .map(|field| (field.to_string(), json!({"type": "string"})))
        .collect();
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

/// close_tab works too, but stays out of the list, as in other editors.
fn tools() -> Vec<Value> {
    vec![
        tool("openFile", "Open a file in the editor", &["filePath"]),
        tool(
            "openDiff",
            "Show a proposed change in the editor for the user to accept or reject",
            &[
                "old_file_path",
                "new_file_path",
                "new_file_contents",
                "tab_name",
            ],
        ),
        tool(
            "getCurrentSelection",
            "The selection in the active editor tab",
            &[],
        ),
        tool(
            "getLatestSelection",
            "The most recent selection in the editor",
            &[],
        ),
        tool("getOpenEditors", "The files open in the editor", &[]),
        tool("getWorkspaceFolders", "The project folder", &[]),
        tool("getDiagnostics", "Problems the language servers found", &[]),
        tool(
            "checkDocumentDirty",
            "Whether a file has unsaved changes",
            &["filePath"],
        ),
        tool(
            "saveDocument",
            "Save a file open in the editor",
            &["filePath"],
        ),
        tool("closeAllDiffTabs", "Close every proposed change", &[]),
    ]
}

fn read_frame(reader: &mut impl Read) -> io::Result<(bool, u8, Vec<u8>)> {
    let mut head = [0; 2];
    reader.read_exact(&mut head)?;
    let fin = head[0] & 0x80 != 0;
    let opcode = head[0] & 0x0f;
    let len = match head[1] & 0x7f {
        126 => {
            let mut bytes = [0; 2];
            reader.read_exact(&mut bytes)?;
            u16::from_be_bytes(bytes) as u64
        }
        127 => {
            let mut bytes = [0; 8];
            reader.read_exact(&mut bytes)?;
            u64::from_be_bytes(bytes)
        }
        len => len as u64,
    };
    if len > MAX_MESSAGE_BYTES as u64 {
        return Err(io::Error::other("message too large"));
    }
    let mut mask = [0; 4];
    if head[1] & 0x80 != 0 {
        reader.read_exact(&mut mask)?;
    }
    let mut payload = vec![0; len as usize];
    reader.read_exact(&mut payload)?;
    for (i, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[i % 4];
    }
    Ok((fin, opcode, payload))
}

fn write_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = vec![0x80 | opcode];
    match payload.len() {
        len if len < 126 => frame.push(len as u8),
        len if len <= 0xffff => {
            frame.push(126);
            frame.extend((len as u16).to_be_bytes());
        }
        len => {
            frame.push(127);
            frame.extend((len as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    writer.write_all(&frame)
}

/// Only for the WebSocket handshake, which requires it.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend((data.len() as u64 * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..80 {
            w[i] = if i < 16 {
                u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap())
            } else {
                (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
            };
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| *chunk.get(i).unwrap_or(&0) as u32;
        let n = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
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
        let dir = std::env::temp_dir().join(format!("kalipso-ide-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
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
        fs::remove_dir_all(&dir).unwrap();
    }
}
