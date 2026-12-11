//! Runs the built kalipso-cli in a pseudo-terminal, with a fake HOME, config and `claude`, and
//! talks to it like Claude Code does over the IDE socket.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};

pub const ROWS: u16 = 45;
pub const COLS: u16 = 160;
const WAIT: Duration = Duration::from_secs(10);

/// A project, a HOME and a config folder of its own, removed on drop.
pub struct Sandbox {
    pub dir: PathBuf,
    pub project: PathBuf,
    pub home: PathBuf,
}

impl Sandbox {
    pub fn new(name: &str) -> Sandbox {
        let dir = std::env::temp_dir().join(format!("kalipso-it-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["project", "home", "config/kalipso", "bin"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        // macOS's temp folder is behind a symlink, and kalipso-cli resolves its root.
        let dir = dir.canonicalize().unwrap();
        // Nothing reaches the network: no release check, no market quotes.
        fs::write(
            dir.join("config/kalipso/config.json"),
            json!({"auto_update": false, "market_quotes": false}).to_string(),
        )
        .unwrap();
        // A fake Claude Code that logs and shows how it was started, then waits like a prompt
        // would. The pane wraps long lines, so tests read the arguments from the log.
        let claude = dir.join("bin/claude");
        let log = dir.join("claude.log");
        fs::write(
            &claude,
            format!(
                "#!/bin/sh\n\
                 echo \"$*\" >> '{}'\n\
                 echo \"claude args: $*\"\n\
                 echo \"ide port: $CLAUDE_CODE_SSE_PORT $ENABLE_IDE_INTEGRATION\"\n\
                 echo \"continue var: ${{KALIPSO_CONTINUE-unset}}\"\n\
                 exec sh\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
        Sandbox {
            project: dir.join("project"),
            home: dir.join("home"),
            dir,
        }
    }

    pub fn lock_dir(&self) -> PathBuf {
        self.home.join(".claude/ide")
    }

    /// The arguments of each `claude` started so far, in order.
    pub fn claude_runs(&self) -> Vec<String> {
        let log = fs::read_to_string(self.dir.join("claude.log")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// Where Claude Code would save the project's conversation `id`.
    pub fn conversation(&self, id: &str) -> PathBuf {
        let name: String = (self.project.to_str().unwrap().chars())
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let folder = self.home.join(".claude/projects").join(name);
        fs::create_dir_all(&folder).unwrap();
        folder.join(format!("{id}.jsonl"))
    }

    /// The folder Kalipso saves each project's open files and tabs in.
    pub fn sessions(&self) -> PathBuf {
        self.dir.join("config/kalipso/sessions")
    }

    /// Starts kalipso-cli on the project, with `env` on top of a clean environment.
    pub fn start(&self, env: &[(&str, &str)]) -> Kalipso {
        self.start_in(&self.project, Some(&self.project), env)
    }

    /// Starts kalipso-cli in `cwd`, given `folder` if there is one, with `env` on top of a clean
    /// environment.
    pub fn start_in(&self, cwd: &Path, folder: Option<&Path>, env: &[(&str, &str)]) -> Kalipso {
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_kalipso-cli"));
        if let Some(folder) = folder {
            command.arg(folder);
        }
        command.cwd(cwd);
        command.env_clear();
        let path = format!(
            "{}:/usr/local/bin:/usr/bin:/bin",
            self.dir.join("bin").display()
        );
        for (key, value) in [
            ("PATH", path.as_str()),
            ("HOME", self.home.to_str().unwrap()),
            ("XDG_CONFIG_HOME", self.dir.join("config").to_str().unwrap()),
            ("XDG_DATA_HOME", self.dir.join("data").to_str().unwrap()),
            ("SHELL", "/bin/sh"),
            ("TERM", "xterm-256color"),
            ("LANG", "C.UTF-8"),
        ]
        .into_iter()
        .chain(env.iter().copied())
        {
            command.env(key, value);
        }
        Kalipso::spawn(command)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Output {
    raw: Vec<u8>,
    parser: vt100::Parser,
}

/// kalipso-cli running in a pseudo-terminal, killed on drop.
pub struct Kalipso {
    child: Box<dyn Child + Send + Sync>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    output: Arc<Mutex<Output>>,
    _master: Box<dyn MasterPty + Send>,
}

impl Kalipso {
    fn spawn(command: CommandBuilder) -> Kalipso {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: ROWS,
                cols: COLS,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let output = Arc::new(Mutex::new(Output {
            raw: Vec::new(),
            parser: vt100::Parser::new(ROWS, COLS, 0),
        }));
        let (answer, shared) = (writer.clone(), output.clone());
        thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                let chunk = &buf[..n];
                // kalipso-cli asks whether the terminal tells Shift+Enter apart. Saying no right
                // away saves waiting for its timeout.
                if chunk.windows(3).any(|w| w == b"\x1b[c") {
                    let _ = answer.lock().unwrap().write_all(b"\x1b[?62c");
                }
                let mut output = shared.lock().unwrap();
                output.raw.extend_from_slice(chunk);
                output.parser.process(chunk);
            }
        });
        Kalipso {
            child,
            writer,
            output,
            _master: pair.master,
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.process_id().unwrap()
    }

    /// What the terminal shows.
    pub fn screen(&self) -> String {
        self.output.lock().unwrap().parser.screen().contents()
    }

    /// Every byte kalipso-cli wrote.
    pub fn raw(&self) -> Vec<u8> {
        self.output.lock().unwrap().raw.clone()
    }

    pub fn keys(&self, bytes: &str) {
        let mut writer = self.writer.lock().unwrap();
        writer.write_all(bytes.as_bytes()).unwrap();
        writer.flush().unwrap();
    }

    /// Waits for `text` on screen, and panics with the screen if it doesn't come.
    pub fn wait_for(&self, text: &str) {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if self.screen().contains(text) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("never showed {text:?}. The screen:\n{}", self.screen());
    }

    /// Waits for kalipso-cli to exit, and returns its exit code.
    pub fn wait_exit(&mut self) -> u32 {
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.exit_code();
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("didn't exit. The screen:\n{}", self.screen());
    }
}

impl Drop for Kalipso {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits until `done`, and panics naming `what` if it never is.
pub fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "never {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The only lock file in `dir`, once it's there: its port and what it says.
pub fn lock_file(dir: &Path) -> (u16, Value, PathBuf) {
    let deadline = Instant::now() + WAIT;
    loop {
        let locks: Vec<PathBuf> = fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        if let [lock] = locks.as_slice() {
            let info = serde_json::from_str(&fs::read_to_string(lock).unwrap()).unwrap();
            let port = lock.file_stem().unwrap().to_str().unwrap().parse().unwrap();
            return (port, info, lock.clone());
        }
        assert!(Instant::now() < deadline, "lock files: {locks:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// A WebSocket client like Claude Code's: masked text frames, JSON-RPC inside.
pub struct Claude {
    stream: TcpStream,
    next_id: u64,
}

impl Claude {
    /// Connects with `token`, and returns the HTTP answer if the editor refuses.
    pub fn connect(port: u16, token: &str) -> Result<Claude, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Protocol: mcp\r\nx-claude-code-ide-authorization: {token}\r\n\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        // The RFC 6455 answer to the key above.
        if head.starts_with("HTTP/1.1 101") && head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=") {
            Ok(Claude { stream, next_id: 1 })
        } else {
            Err(head)
        }
    }

    pub fn send(&mut self, message: &Value) {
        let payload = message.to_string().into_bytes();
        let mask = [7, 1, 9, 3];
        let mut frame = vec![0x81];
        match payload.len() {
            len if len < 126 => frame.push(0x80 | len as u8),
            len => {
                frame.push(0x80 | 126);
                frame.extend((len as u16).to_be_bytes());
            }
        }
        frame.extend(mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame).unwrap();
    }

    /// The next text message from the editor.
    pub fn receive(&mut self) -> Value {
        let mut head = [0; 2];
        self.stream.read_exact(&mut head).unwrap();
        assert_eq!(head[0], 0x81, "a whole text frame");
        let len = match head[1] {
            126 => {
                let mut len = [0; 2];
                self.stream.read_exact(&mut len).unwrap();
                u16::from_be_bytes(len) as usize
            }
            127 => {
                let mut len = [0; 8];
                self.stream.read_exact(&mut len).unwrap();
                u64::from_be_bytes(len) as usize
            }
            len => len as usize,
        };
        let mut payload = vec![0; len];
        self.stream.read_exact(&mut payload).unwrap();
        serde_json::from_slice(&payload).unwrap()
    }

    /// Sends a request and returns the answer to it, skipping notifications.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.answer(id)
    }

    /// The answer to request `id`, skipping notifications.
    pub fn answer(&mut self, id: u64) -> Value {
        loop {
            let message = self.receive();
            if message["id"] == id {
                return message;
            }
        }
    }

    /// Calls a tool and returns the text of its result's first item.
    pub fn call(&mut self, tool: &str, arguments: Value) -> String {
        let reply = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool}: {reply}"))
            .to_owned()
    }
}
