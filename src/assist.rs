//! Claude in the editor: Ctrl+K's popover, which answers questions about the open file or
//! rewrites the selection, and suggestions as you type. Claude runs headless, without tools or
//! the project's settings, so it only ever writes text. An edit lands in the buffer as one
//! undoable step, and nothing reaches the disk until the user saves.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use serde_json::{Value, json};

use crate::app::Event;
use crate::changes;
use crate::editor::{Buffer, Pos, render_line};
use crate::modal::{beside, popup_block};
use crate::theme;

/// Quick answers matter more here than deep thought.
const EFFORT: &str = "low";
/// Characters of the file Claude reads. Past this it gets the lines around the cursor.
const MAX_FILE: usize = 60_000;
/// Characters before and after the cursor that a suggestion is written from.
const BEFORE: usize = 4_000;
const AFTER: usize = 1_500;
/// How long typing pauses before a suggestion is asked for.
const COMPLETE_DELAY: Duration = Duration::from_millis(700);
/// The popover's widest, which Claude is told so it writes to fit.
const WIDTH: u16 = 80;
/// Where the cursor is, in what Claude reads.
const CURSOR: &str = "<CURSOR>";

/// The popover's request whose replies count. A stream that sees it change stops its Claude.
static CURRENT: AtomicU64 = AtomicU64::new(0);
/// The latest suggestion asked for, and whether one is being written.
static COMPLETE_ID: AtomicU64 = AtomicU64::new(0);
static COMPLETING: AtomicBool = AtomicBool::new(false);

/// What a request sends back, as `Event::Assist`.
#[derive(Debug)]
pub enum Reply {
    /// More of an answer as it's written.
    Chunk(String),
    /// The whole answer.
    Done(Result<String, String>),
    /// The text that replaces the edited range.
    Edit(Result<String, String>),
    /// A suggestion to show at the cursor.
    Complete(Result<String, String>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Ask,
    Edit,
}

pub struct Turn {
    pub question: String,
    pub answer: String,
    pub failed: bool,
}

/// Ctrl+K's popover: a thread about one place in one file.
pub struct Ask {
    pub mode: Mode,
    pub input: Buffer,
    pub turns: Vec<Turn>,
    /// The request under way, and when it started.
    pub busy: Option<(u64, Instant)>,
    /// Rows scrolled up from the end of the thread.
    scroll: u16,
    /// The tab, its text's revision when this opened, and the range an edit replaces (empty
    /// for the cursor).
    pub doc: usize,
    pub revision: u64,
    pub start: Pos,
    pub end: Pos,
    /// The file and lines, for the title.
    pub place: String,
    /// Whether the tab can be changed, so Edit is offered.
    pub editable: bool,
}

pub enum AskCmd {
    None,
    Send,
    Close,
    /// Move the thread to a Claude Code tab.
    Handoff,
}

impl Ask {
    pub fn new(doc: usize, revision: u64, (start, end): (Pos, Pos), place: String) -> Ask {
        Ask {
            mode: Mode::Ask,
            input: Buffer::from_text(""),
            turns: Vec::new(),
            busy: None,
            scroll: 0,
            doc,
            revision,
            start,
            end,
            place,
            editable: true,
        }
    }

    /// Starts in Edit mode with `request` typed, ready to send or add to.
    pub fn with_request(mut self, request: &str) -> Ask {
        self.mode = Mode::Edit;
        self.input = Buffer::from_text(request);
        let col = request.len();
        self.input.set_cursor(Pos { line: 0, col }, false);
        self
    }

    pub fn on_key(&mut self, key: KeyEvent, clipboard: &str) -> AskCmd {
        match key.code {
            KeyCode::Esc => return AskCmd::Close,
            KeyCode::Char('k') if key.modifiers == KeyModifiers::ALT => return AskCmd::Handoff,
            KeyCode::Enter => return AskCmd::Send,
            KeyCode::Tab | KeyCode::BackTab if self.editable => {
                self.mode = match self.mode {
                    Mode::Ask => Mode::Edit,
                    Mode::Edit => Mode::Ask,
                };
            }
            KeyCode::Tab | KeyCode::BackTab => {}
            KeyCode::Up => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Down => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_add(8),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(8),
            _ => {
                self.input
                    .edit_key(key, 1, &clipboard.replace(['\r', '\n'], " "));
            }
        }
        AskCmd::None
    }

    /// What's typed, once the question goes: it leaves the input.
    pub fn take_question(&mut self) -> String {
        let question = self.input.text().trim().to_owned();
        self.input = Buffer::from_text("");
        self.scroll = 0;
        question
    }

    /// The thread as text, for a Claude Code tab to carry on from.
    pub fn transcript(&self) -> String {
        let mut text = String::new();
        for turn in self.turns.iter().filter(|turn| !turn.failed) {
            text += &format!("Q: {}\nA: {}\n\n", turn.question, turn.answer.trim());
        }
        text
    }
}

/// Where the user is: the file's name and language, its lines, and the range they chose
/// (empty at the cursor).
pub struct Place<'a> {
    pub path: &'a str,
    pub language: &'a str,
    pub lines: &'a [String],
    pub start: Pos,
    pub end: Pos,
}

impl Place<'_> {
    fn selected(&self) -> Option<String> {
        if self.start == self.end {
            return None;
        }
        let (start, end) = (self.start, self.end);
        if start.line == end.line {
            return Some(self.lines[start.line][start.col..end.col].to_owned());
        }
        let mut text = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.col]);
        Some(text)
    }

    /// The file, with [`CURSOR`] at the cursor when `mark` is set: whole if it's short, or
    /// else the lines around the cursor that fit in [`MAX_FILE`].
    fn excerpt(&self, mark: bool) -> String {
        let lines = self.lines;
        let around = self.start.line;
        let (mut first, mut last) = (around, around);
        let mut size = lines[around].len() + 1;
        loop {
            let mut grew = false;
            if first > 0 && size + lines[first - 1].len() < MAX_FILE {
                first -= 1;
                size += lines[first].len() + 1;
                grew = true;
            }
            if last + 1 < lines.len() && size + lines[last + 1].len() < MAX_FILE {
                last += 1;
                size += lines[last].len() + 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
        let mut text = String::with_capacity(size + CURSOR.len());
        for (number, line) in lines.iter().enumerate().take(last + 1).skip(first) {
            if mark && number == self.start.line {
                let (head, tail) = line.split_at(self.start.col);
                text += &format!("{head}{CURSOR}{tail}");
            } else {
                text += line;
            }
            text.push('\n');
        }
        let whole = first == 0 && last + 1 == lines.len();
        let shown = match whole {
            true => String::new(),
            false => format!(", lines {}-{} of {}", first + 1, last + 1, lines.len()),
        };
        format!(
            "The user has `{}` ({}) open{shown}:\n```\n{text}```\n",
            self.path, self.language
        )
    }

    /// The file and what the user chose in it.
    fn context(&self, mark: bool) -> String {
        let mut text = self.excerpt(mark);
        match self.selected() {
            Some(selected) => {
                text += &format!(
                    "\nThey selected lines {}-{}:\n```\n{selected}\n```\n",
                    self.start.line + 1,
                    self.end.line + 1
                );
            }
            None if mark => text += &format!("\n{CURSOR} marks the cursor.\n"),
            None => text += &format!("\nThe cursor is on line {}.\n", self.start.line + 1),
        }
        text
    }
}

fn earlier(turns: &[Turn]) -> String {
    let mut text = String::new();
    for turn in turns
        .iter()
        .filter(|turn| !turn.failed && !turn.answer.is_empty())
    {
        text += &format!(
            "\nEarlier they asked: {}\nYou answered: {}\n",
            turn.question,
            turn.answer.trim()
        );
    }
    text
}

/// A question about the file, with the thread so far.
pub fn ask_prompt(place: &Place, turns: &[Turn], question: &str) -> String {
    format!(
        "You answer questions about code in a small popover of a terminal code editor, about \
{WIDTH} columns wide. Be brief and direct: a few sentences, with short code in ``` fences when \
it helps. No headings or tables. You can't run tools or change files.\n\n{}{}\nQuestion: \
{question}\n",
        place.context(false),
        earlier(turns)
    )
}

/// A change to the selection, or code to insert at the cursor.
pub fn edit_prompt(place: &Place, turns: &[Turn], request: &str) -> String {
    let task = match place.start == place.end {
        true => format!(
            "Write what the request asks for, to insert at {CURSOR}. Answer with only the text \
to insert, indented to fit there"
        ),
        false => "Rewrite the selected text as the request says. Answer with only the text \
that replaces the selection, indented as it is"
            .to_owned(),
    };
    format!(
        "You edit code in a terminal code editor. {task}, with no explanation and no ``` \
fences. Keep everything the request doesn't ask to change.\n\n{}{}\nRequest: {request}\n",
        place.context(place.start == place.end),
        earlier(turns)
    )
}

/// What comes right before and after `cursor`, cut to [`BEFORE`] and [`AFTER`] characters.
fn around(lines: &[String], cursor: Pos) -> (String, String) {
    let mut before = lines[cursor.line][..cursor.col].to_owned();
    for line in lines[..cursor.line].iter().rev() {
        if before.len() >= BEFORE {
            break;
        }
        before = format!("{line}\n{before}");
    }
    let mut after = lines[cursor.line][cursor.col..].to_owned();
    for line in &lines[cursor.line + 1..] {
        if after.len() >= AFTER {
            break;
        }
        after = format!("{after}\n{line}");
    }
    (before, after)
}

/// A suggestion at `cursor`, from the code around it.
pub fn complete_prompt(path: &str, language: &str, lines: &[String], cursor: Pos) -> String {
    let (before, after) = around(lines, cursor);
    format!(
        "You complete code as it's typed. Write what most likely comes next at {CURSOR} in \
`{path}` ({language}): the rest of the line, or a few lines that finish the statement or \
block. Answer with only the text to insert, which may start mid-word, and nothing when unsure. \
Don't repeat what already follows {CURSOR}.\n\n```\n{before}{CURSOR}{after}\n```\n"
    )
}

/// Makes `id` the request whose replies count, and returns it.
pub fn next_id() -> u64 {
    CURRENT.fetch_add(1, Ordering::Relaxed) + 1
}

/// Makes every request under way stale, which stops a streaming one.
pub fn cancel() {
    CURRENT.fetch_add(1, Ordering::Relaxed);
}

/// A line of `claude -p --output-format stream-json --include-partial-messages`.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Done(Result<String, String>),
}

pub fn parse_stream_line(line: &str) -> Option<Piece> {
    let value: Value = serde_json::from_str(line).ok()?;
    match value["type"].as_str()? {
        "stream_event" => {
            let delta = &value["event"]["delta"];
            let text = delta["text"]
                .as_str()
                .filter(|_| delta["type"] == "text_delta")?;
            Some(Piece::Text(text.to_owned()))
        }
        "result" => {
            let text = value["result"].as_str().unwrap_or_default().to_owned();
            Some(Piece::Done(match value["is_error"] == true {
                true => Err(format!("Claude failed: {text}")),
                false => Ok(text),
            }))
        }
        _ => None,
    }
}

/// Asks Claude `prompt` and sends the answer as it's written: chunks, then all of it.
pub fn stream(id: u64, root: PathBuf, prompt: String, tx: SyncSender<Event>) {
    thread::spawn(move || {
        let answer = stream_answer(id, &root, &prompt, &tx);
        let _ = tx.send(Event::Assist(id, Reply::Done(answer)));
    });
}

fn stream_answer(
    id: u64,
    root: &Path,
    prompt: &str,
    tx: &SyncSender<Event>,
) -> Result<String, String> {
    if cfg!(test) {
        return Err("Tests never ask the real Claude".to_owned());
    }
    let mut child = changes::command("claude", root)
        .args([
            "-p",
            "--model",
            changes::MODEL,
            "--effort",
            EFFORT,
            "--tools",
            "",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--no-session-persistence",
            "--setting-sources",
            "user",
            "--strict-mcp-config",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => "Claude Code isn't installed".to_owned(),
            _ => format!("Can't run claude: {err}"),
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        thread::spawn(move || stdin.write_all(prompt.as_bytes()));
    }
    let mut answer = None;
    let stdout = child.stdout.take().expect("stdout is piped");
    // ponytail: notices it's stale at its next line, which comes often while it writes.
    for line in BufReader::new(stdout).lines() {
        if CURRENT.load(Ordering::Relaxed) != id {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Stopped".to_owned());
        }
        let Ok(line) = line else { break };
        match parse_stream_line(&line) {
            Some(Piece::Text(text)) => {
                let _ = tx.send(Event::Assist(id, Reply::Chunk(text)));
            }
            Some(Piece::Done(result)) => answer = Some(result),
            None => {}
        }
    }
    let mut said = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut said);
    }
    let _ = child.wait();
    answer.unwrap_or_else(|| {
        Err(
            match said.lines().map(str::trim).find(|line| !line.is_empty()) {
                Some(line) => format!("claude: {line}"),
                None => "Claude stopped without answering".to_owned(),
            },
        )
    })
}

/// Asks Claude for the one string field `key`, as JSON.
fn ask_for(root: &Path, prompt: &str, key: &str) -> Result<String, String> {
    let schema = json!({
        "type": "object",
        "properties": {key: {"type": "string"}},
        "required": [key]
    });
    let reply = changes::ask_claude(root, prompt, &schema, &["--effort", EFFORT])?;
    (reply[key].as_str().map(str::to_owned)).ok_or_else(|| format!("Claude wrote no {key}"))
}

/// Asks Claude for the text of an edit.
pub fn edit(id: u64, root: PathBuf, prompt: String, tx: SyncSender<Event>) {
    thread::spawn(move || {
        let code = ask_for(&root, &prompt, "code").map(|code| unfence(&code));
        let _ = tx.send(Event::Assist(id, Reply::Edit(code)));
    });
}

/// Asks for a suggestion once typing has paused for [`COMPLETE_DELAY`], unless more typing
/// came first, and only one at a time. Returns its id.
pub fn complete_later(root: PathBuf, prompt: String, tx: SyncSender<Event>) -> u64 {
    let id = COMPLETE_ID.fetch_add(1, Ordering::Relaxed) + 1;
    thread::spawn(move || {
        thread::sleep(COMPLETE_DELAY);
        if COMPLETE_ID.load(Ordering::Relaxed) != id || COMPLETING.swap(true, Ordering::Relaxed) {
            return;
        }
        let insert = ask_for(&root, &prompt, "insert").map(|text| unfence(&text));
        COMPLETING.store(false, Ordering::Relaxed);
        let _ = tx.send(Event::Assist(id, Reply::Complete(insert)));
    });
    id
}

/// Whether `id` is the latest suggestion asked for.
pub fn is_latest_completion(id: u64) -> bool {
    COMPLETE_ID.load(Ordering::Relaxed) == id
}

/// Code without the ``` fence Claude sometimes wraps it in anyway.
pub fn unfence(code: &str) -> String {
    let trimmed = code.trim_end();
    match (trimmed.strip_prefix("```"), trimmed.strip_suffix("```")) {
        (Some(_), Some(body)) => {
            let body = body.split_once('\n').map_or("", |(_, rest)| rest);
            body.strip_suffix('\n').unwrap_or(body).to_owned()
        }
        _ => code.to_owned(),
    }
}

/// `code` to replace `start..end` with, keeping the line break the range ends with, which
/// Claude tends to leave off.
pub fn fit(start: Pos, end: Pos, code: String) -> String {
    let ends_a_line = end.col == 0 && end.line > start.line;
    match ends_a_line && !code.ends_with('\n') {
        true => code + "\n",
        false => code,
    }
}

/// The thread's lines: each question, then its answer with code in another color.
fn thread_lines(ask: &Ask) -> Vec<Line<'static>> {
    let accent = Style::new().fg(theme::accent());
    let mut lines = Vec::new();
    if ask.turns.is_empty() {
        let hint = match (ask.mode, ask.editable) {
            (Mode::Ask, true) => "Ask about this code. Tab switches to Edit.",
            (Mode::Ask, false) => "Ask about this code.",
            (Mode::Edit, _) => "Say how to change it. Tab switches to Ask.",
        };
        lines.push(Line::styled(hint, Style::new().fg(theme::MUTED)));
    }
    for (index, turn) in ask.turns.iter().enumerate() {
        if index > 0 {
            lines.push(Line::default());
        }
        lines.push(Line::from(vec![
            Span::styled("› ", accent),
            Span::styled(turn.question.clone(), accent.add_modifier(Modifier::BOLD)),
        ]));
        let mut code = false;
        for text in turn.answer.lines() {
            if text.trim_start().starts_with("```") {
                code = !code;
                continue;
            }
            let style = match (turn.failed, code) {
                (true, _) => Style::new().fg(theme::FALL),
                (false, true) => Style::new().fg(Color::Cyan),
                (false, false) => Style::new(),
            };
            lines.push(Line::styled(text.replace('\t', "    "), style));
        }
    }
    lines
}

/// Draws the popover by the cursor at `anchor`. Returns where it is.
pub fn draw(frame: &mut Frame, ask: &mut Ask, anchor: Rect) -> Rect {
    let screen = frame.area();
    let width = WIDTH.min(screen.width);
    let inner_width = width.saturating_sub(2);
    let thread = Paragraph::new(thread_lines(ask)).wrap(Wrap { trim: false });
    let total = thread.line_count(inner_width) as u16;
    let status = ask.busy.map(|(_, since)| {
        let doing = match ask.mode {
            Mode::Ask => "thinking",
            Mode::Edit => "editing",
        };
        format!("Claude is {doing}… {}s", since.elapsed().as_secs())
    });
    let below = 1 + u16::from(status.is_some());
    let most = (screen.height * 6 / 10).max(8);
    let height = (total + below + 2).min(most).min(screen.height);
    let area = beside(anchor, width, height, screen);

    let chip = Style::new().fg(Color::Black).bg(theme::accent());
    let mode = |which: Mode, label: &'static str| match ask.mode == which {
        true => Span::styled(label, chip),
        false => Span::styled(label, Style::new().fg(theme::MUTED)),
    };
    let mut modes = vec![mode(Mode::Ask, " Ask ")];
    if ask.editable {
        modes.push(mode(Mode::Edit, " Edit "));
    }
    modes.push(Span::raw(" "));
    let keys: &[(&str, &str)] = &[
        ("Enter", "send"),
        ("Tab", "mode"),
        ("Alt+K", "Claude tab"),
        ("Esc", "close"),
    ];
    let mut hints = vec![Span::raw(" ")];
    for (key, what) in keys {
        let style = Style::new()
            .fg(theme::accent())
            .add_modifier(Modifier::BOLD);
        hints.push(Span::styled(*key, style));
        hints.push(Span::raw(format!(" {what}  ")));
    }
    let block = popup_block(&format!("Ask Claude · {}", ask.place))
        .title_top(Line::from(modes).right_aligned())
        .title_bottom(Line::from(hints).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    if inner.height == 0 {
        return area;
    }

    let rows = inner.height.saturating_sub(below);
    ask.scroll = ask.scroll.min(total.saturating_sub(rows));
    let top = total.saturating_sub(rows).saturating_sub(ask.scroll);
    let thread_area = Rect {
        height: rows,
        ..inner
    };
    frame.render_widget(thread.scroll((top, 0)), thread_area);
    let mut y = inner.y + rows;
    if let Some(status) = status {
        let line = Line::styled(status, Style::new().fg(theme::MUTED));
        frame.render_widget(
            Paragraph::new(line),
            Rect {
                y,
                height: 1,
                ..inner
            },
        );
        y += 1;
    }
    let prompt_width = 2;
    let input_area = Rect {
        x: inner.x + prompt_width,
        y,
        width: inner.width.saturating_sub(prompt_width),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Span::styled("› ", Style::new().fg(theme::accent()))),
        Rect {
            y,
            height: 1,
            ..inner
        },
    );
    let line = &ask.input.lines()[0];
    let cursor = crate::editor::col_to_display(line, ask.input.cursor.col);
    let left = (cursor + 1).saturating_sub(input_area.width as usize);
    let selected = ask
        .input
        .selection()
        .map(|(start, end)| (start.col, end.col));
    let text = render_line(line, &[], selected, left, input_area.width as usize);
    frame.render_widget(Paragraph::new(text), input_area);
    frame.set_cursor_position((input_area.x + (cursor - left) as u16, y));
    area
}

#[cfg(test)]
#[path = "../tests/unit/assist.rs"]
mod tests;
