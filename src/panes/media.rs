//! Pictures in the editor: image files, the preview of an SVG, a PDF's pages and videos.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Instant;

use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, RgbImage, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{CropOptions, FontSize, Resize, StatefulImage};

use crate::app::Event;
use crate::ui::theme;

/// The files opened as pictures rather than text.
pub const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];

static PICKER: OnceLock<Picker> = OnceLock::new();

/// Asks the terminal how it draws pictures: real pixels in WezTerm, kitty, iTerm2 and sixel
/// terminals, half blocks elsewhere. Must run before anything else reads stdin, which would take
/// the answer.
pub fn init() {
    let _ = PICKER.set(Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks()));
}

fn picker() -> &'static Picker {
    PICKER.get_or_init(Picker::halfblocks)
}

/// A cell's size in pixels, as the terminal says now. The answer asked for at startup can come
/// before the window has its font (WezTerm said 8×16 for 9×24), and a font size change makes it
/// stale.
pub fn cell_size() -> (u16, u16) {
    let asked = picker().font_size();
    if cfg!(test) {
        return (asked.width, asked.height);
    }
    // SAFETY: TIOCGWINSZ writes a winsize, which all zeros is a valid value of.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) } == 0;
    if ok && size.ws_col > 0 && size.ws_row > 0 && size.ws_xpixel >= size.ws_col {
        return (size.ws_xpixel / size.ws_col, size.ws_ypixel / size.ws_row);
    }
    (asked.width, asked.height)
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// A picture ready to draw, and the line under it.
pub struct Shown {
    protocol: StatefulProtocol,
    pub caption: String,
}

impl Shown {
    pub fn new(image: DynamicImage, caption: String) -> Shown {
        // How the terminal draws pictures, from the picker, with the cell size it has now.
        let kind =
            (picker().new_resize_protocol(DynamicImage::new_rgba8(1, 1))).protocol_type_owned();
        let (width, height) = cell_size();
        let cell = FontSize::new(width, height);
        Shown {
            protocol: StatefulProtocol::new(image, cell, None, kind),
            caption,
        }
    }
}

/// Decodes an image file. A GIF shows its first frame.
// ponytail: decodes on the UI thread; move it to a thread if big photos stall the editor.
pub fn load(path: &Path, max_bytes: u64) -> Result<Shown, String> {
    let (image, caption) = decode(path, max_bytes)?;
    Ok(Shown::new(image, caption))
}

/// The size of a file small enough to read. A pipe or a device would never end.
fn size_of(path: &Path, max_bytes: u64) -> Result<u64, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "too large to show ({} MB)",
            meta.len() / (1024 * 1024)
        ));
    }
    Ok(meta.len())
}

/// An image file's picture, and a line saying what it is.
fn decode(path: &Path, max_bytes: u64) -> Result<(DynamicImage, String), String> {
    let size = size_of(path, max_bytes)?;
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| e.to_string())?;
    let format = reader.format().map(|f| format!("{f:?}").to_uppercase());
    let image = reader.decode().map_err(|e| e.to_string())?;
    let caption = format!(
        "{} × {} · {} · {}",
        image.width(),
        image.height(),
        format.unwrap_or_else(|| "image".into()),
        human_size(size)
    );
    Ok((image, caption))
}

/// A picture in a Markdown page: `width` pixels wide or as wide as it is, but no wider than
/// `room` cells, scaled to its place once. With the cells it fills.
pub fn figure(
    path: &Path,
    width: Option<u32>,
    room: u16,
    max_bytes: u64,
) -> Result<(Shown, Size), String> {
    let image = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        size_of(path, max_bytes)?;
        let tree = parse_svg(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)?;
        rasterize(&tree, width.map_or(1.0, |w| w as f32 / tree.size().width()))?
    } else {
        decode(path, max_bytes)?.0
    };
    let (cell_width, cell_height) = cell_size();
    let (cell_width, cell_height) = (u32::from(cell_width.max(1)), u32::from(cell_height.max(1)));
    let wide = (width.unwrap_or(image.width())).min(u32::from(room) * cell_width);
    let image = image.resize(wide.max(1), u32::MAX, FilterType::Triangle);
    let cells = Size::new(
        image.width().div_ceil(cell_width) as u16,
        image.height().div_ceil(cell_height) as u16,
    );
    Ok((Shown::new(image, String::new()), cells))
}

fn parse_svg(text: &str) -> Result<resvg::usvg::Tree, String> {
    static FONTS: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();
    let resolvers = resvg::usvg::Resolvers {
        font: FONTS.get_or_init(resvg::usvg::FontdbResolver::system),
        ..Default::default()
    };
    resvg::usvg::Tree::from_str(text, &resvg::usvg::Options::default(), &resolvers)
        .map_err(|e| e.to_string())
}

/// An SVG drawn `scale` times its own size, transparent where it is.
fn rasterize(tree: &resvg::usvg::Tree, scale: f32) -> Result<DynamicImage, String> {
    let size = tree.size();
    let (width, height) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(width, height).ok_or("the SVG has no size".to_owned())?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let image = RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
        .ok_or("the SVG didn't draw".to_owned())?;
    Ok(DynamicImage::ImageRgba8(image))
}

/// Draws an SVG document's text to fit `area` (in cells) as sharply as the terminal shows it,
/// transparent where it is.
pub fn svg(text: &str, area: Size) -> Result<Shown, String> {
    let tree = parse_svg(text)?;
    let size = tree.size();
    let cell = cell_size();
    let room = (
        f32::from(area.width.max(1)) * f32::from(cell.0),
        f32::from(area.height.saturating_sub(1).max(1)) * f32::from(cell.1),
    );
    let scale = (room.0 / size.width()).min(room.1 / size.height());
    let image = rasterize(&tree, scale)?;
    let caption = format!("{} × {} · SVG", size.width().round(), size.height().round());
    Ok(Shown::new(image, caption))
}

fn human_size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} kB", bytes / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// The picture fitted and centered in `area`, with its caption on the last row.
pub fn draw(frame: &mut Frame, area: Rect, shown: &mut Shown) {
    if area.height < 2 {
        return;
    }
    let room = Rect {
        height: area.height - 1,
        ..area
    };
    let fits = shown
        .protocol
        .size_for(Resize::Fit(None), Size::new(room.width, room.height));
    let at = Rect {
        x: room.x + (room.width.saturating_sub(fits.width)) / 2,
        y: room.y + (room.height.saturating_sub(fits.height)) / 2,
        width: fits.width.min(room.width),
        height: fits.height.min(room.height),
    };
    frame.render_stateful_widget(StatefulImage::default(), at, &mut shown.protocol);
    let caption = Paragraph::new(shown.caption.as_str())
        .style(Style::new().fg(theme::MUTED))
        .centered();
    frame.render_widget(caption, Rect::new(area.x, area.bottom() - 1, area.width, 1));
}

/// The rows of a figure that are in `area`: its bottom when its top is scrolled away.
pub fn draw_rows(frame: &mut Frame, area: Rect, shown: &mut Shown, clip_top: bool) {
    let options = CropOptions {
        clip_top,
        clip_left: false,
    };
    let image = StatefulImage::default().resize(Resize::Crop(Some(options)));
    frame.render_stateful_widget(image, area, &mut shown.protocol);
}

/// Why there is no picture, in its place.
pub fn failed(frame: &mut Frame, area: Rect, err: &str) {
    let text = Paragraph::new(format!("Can't draw this: {err}"))
        .style(Style::new().fg(theme::MUTED))
        .centered();
    frame.render_widget(text, area);
}

/// The room in `area` for a picture with its caption under it, in pixels.
fn room(area: Rect) -> (u32, u32) {
    let (width, height) = cell_size();
    (
        u32::from(area.width) * u32::from(width.max(1)),
        u32::from(area.height.saturating_sub(1)) * u32::from(height.max(1)),
    )
}

/// `size` scaled to fit `room`, and no wider than `widest`, in whole pixels.
fn fit((width, height): (f64, f64), room: (u32, u32), widest: f64) -> (u32, u32) {
    let scale = (f64::from(room.0) / width)
        .min(f64::from(room.1) / height)
        .min(widest / width);
    let pixels = |side: f64| (side * scale).round().max(1.0) as u32;
    (pixels(width), pixels(height))
}

/// What a program prints. One that isn't installed says what it comes `from`.
fn output(command: &mut Command, from: &str) -> Result<Vec<u8>, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let out = (command.stdin(Stdio::null()).output()).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => format!("needs {program}, from {from}"),
        _ => err.to_string(),
    })?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let last = said.lines().map(str::trim).rfind(|line| !line.is_empty());
        return Err(last.map_or_else(|| format!("{program} failed"), str::to_owned));
    }
    Ok(out.stdout)
}

/// A PDF page's size in points, whether it is turned a quarter, and its paper's name.
#[derive(Debug, PartialEq)]
struct Page {
    width: f64,
    height: f64,
    turned: bool,
    paper: String,
}

/// The pages `pdfinfo -f 1 -l N` lists, from lines such as `Page    1 size:  612 x 792 pts
/// (letter)` and `Page    1 rot:   90`.
fn parse_pdfinfo(text: &str) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    for line in text.lines() {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if !head.starts_with("Page ") {
            continue;
        }
        if head.ends_with(" size") {
            let words: Vec<&str> = value.split_whitespace().collect();
            let (Some(Ok(width)), Some(Ok(height))) = (
                words.first().map(|w| w.parse::<f64>()),
                words.get(2).map(|h| h.parse::<f64>()),
            ) else {
                continue;
            };
            let paper = match value.split_once('(') {
                Some((_, name)) => name.trim_end_matches(')').to_owned(),
                None => format!("{} × {} pt", width.round(), height.round()),
            };
            if width > 0.0 && height > 0.0 {
                let turned = false; // Until its `rot` line says.
                pages.push(Page {
                    width,
                    height,
                    turned,
                    paper,
                });
            }
        } else if head.ends_with(" rot")
            && let (Some(page), Ok(rot)) = (pages.last_mut(), value.parse::<i64>())
        {
            page.turned = rot.rem_euclid(180) == 90;
        }
    }
    pages
}

/// A PDF, a page at a time, drawn by poppler's pdftoppm.
pub struct Pdf {
    path: PathBuf,
    pages: Vec<Page>,
    bytes: u64,
    page: usize,
    /// The page drawn and the room it was drawn for.
    drawn: Option<(usize, (u32, u32))>,
    /// Its picture, or why there is none.
    shown: Result<Shown, String>,
}

impl Pdf {
    pub fn open(path: &Path) -> Result<Pdf, String> {
        // Not limited in size as text is: pdftoppm reads only the page it draws.
        let bytes = size_of(path, u64::MAX)?;
        let mut pdfinfo = Command::new("pdfinfo");
        let info = output(
            pdfinfo.args(["-f", "1", "-l", "1000000"]).arg(path),
            "poppler",
        )?;
        let pages = parse_pdfinfo(&String::from_utf8_lossy(&info));
        if pages.is_empty() {
            return Err("it has no pages".into());
        }
        Ok(Pdf {
            path: path.to_owned(),
            pages,
            bytes,
            page: 0,
            drawn: None,
            shown: Err(String::new()),
        })
    }

    /// Moves `delta` pages, no further than the first or the last.
    fn turn(&mut self, delta: isize) {
        self.page = (self.page.saturating_add_signed(delta)).min(self.pages.len() - 1);
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }
        let key = (self.page, room(area));
        if self.drawn != Some(key) {
            self.drawn = Some(key);
            self.shown = self.render(key.1);
        }
        match &mut self.shown {
            Ok(shown) => draw(frame, area, shown),
            Err(err) => failed(frame, area, err),
        }
    }

    /// The page as large as fits `room` pixels, with a line saying which it is.
    // ponytail: pdftoppm runs on the UI thread (~0.1 s a page), and again on every resize; draw
    // pages on a thread if big ones make turning or dragging a border stutter.
    fn render(&self, room: (u32, u32)) -> Result<Shown, String> {
        let page = &self.pages[self.page];
        // pdftoppm scales the page before it turns it.
        let (width, height) = if page.turned {
            let (height, width) = fit((page.height, page.width), room, f64::INFINITY);
            (width, height)
        } else {
            fit((page.width, page.height), room, f64::INFINITY)
        };
        let number = (self.page + 1).to_string();
        let (width, height) = (width.to_string(), height.to_string());
        let mut pdftoppm = Command::new("pdftoppm");
        pdftoppm
            .args(["-png", "-singlefile", "-f", &number, "-l", &number])
            .args(["-scale-to-x", &width, "-scale-to-y", &height])
            .arg(&self.path);
        let png = output(&mut pdftoppm, "poppler")?;
        let image = image::load_from_memory(&png).map_err(|e| e.to_string())?;
        let caption = format!(
            "Page {number} / {} · {} · {}",
            self.pages.len(),
            page.paper,
            human_size(self.bytes)
        );
        Ok(Shown::new(image, caption))
    }
}

/// How many frames a second a video plays at, at most: each is a whole picture sent to the
/// terminal.
const FPS: u32 = 15;
/// The widest a video plays, in pixels, for the same reason.
const WIDEST: f64 = 960.0;
/// How far ← and → wind a video, in seconds.
const WIND: f64 = 5.0;

/// What ffprobe says of a video: its picture's size as it shows, how long it is (0 if it
/// doesn't say), its codec, and whether it has sound.
#[derive(Debug, PartialEq)]
struct Probe {
    width: f64,
    height: f64,
    seconds: f64,
    codec: String,
    sound: bool,
}

/// The video in what `ffprobe -show_streams -show_format -of json` says.
fn parse_probe(json: &str) -> Option<Probe> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let streams = value["streams"].as_array()?;
    let video = streams.iter().find(|s| s["codec_type"] == "video")?;
    let (mut width, mut height) = (video["width"].as_f64()?, video["height"].as_f64()?);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    // A phone's video is stored on its side, and ffmpeg turns its frames upright.
    let side_data = video["side_data_list"].as_array().into_iter().flatten();
    let rotation = (side_data
        .filter_map(|data| data["rotation"].as_i64())
        .next())
    .or_else(|| video["tags"]["rotate"].as_str()?.parse().ok());
    if rotation.is_some_and(|degrees| degrees.rem_euclid(180) == 90) {
        (width, height) = (height, width);
    }
    let seconds = [&value["format"]["duration"], &video["duration"]]
        .into_iter()
        .find_map(|duration| duration.as_str()?.parse::<f64>().ok())
        .unwrap_or(0.0);
    Some(Probe {
        width,
        height,
        seconds,
        codec: video["codec_name"]
            .as_str()
            .unwrap_or("video")
            .to_uppercase(),
        sound: streams.iter().any(|s| s["codec_type"] == "audio"),
    })
}

/// `seconds` as a clock: `3:07`, or `1:02:03`.
fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A video, its frames made by ffmpeg and drawn as pictures, its sound played by ffplay.
pub struct Video {
    path: PathBuf,
    probe: Probe,
    bytes: u64,
    /// Where it is, in seconds, or while it plays, where it started.
    at: f64,
    started: Option<Instant>,
    /// ffmpeg making the frames, and ffplay playing the sound.
    children: Vec<Child>,
    /// The newest frame ffmpeg made, for the next draw to show.
    latest: Arc<Mutex<Option<RgbImage>>>,
    /// The room the last draw had, in pixels, which the frames are made to fit.
    room: (u32, u32),
    /// What the still frame shown was grabbed for: the room, and the time in milliseconds.
    still: Option<((u32, u32), u64)>,
    shown: Option<Shown>,
    error: Option<String>,
}

impl Video {
    pub fn open(path: &Path) -> Result<Video, String> {
        let bytes = size_of(path, u64::MAX)?;
        let mut ffprobe = Command::new("ffprobe");
        let args = [
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ];
        let json = output(ffprobe.args(args).arg(path), "ffmpeg")?;
        let probe = parse_probe(&String::from_utf8_lossy(&json)).ok_or("it has no picture")?;
        Ok(Video {
            path: path.to_owned(),
            probe,
            bytes,
            at: 0.0,
            started: None,
            children: Vec::new(),
            latest: Arc::default(),
            room: (0, 0),
            still: None,
            shown: None,
            error: None,
        })
    }

    fn playing(&self) -> bool {
        self.started.is_some()
    }

    /// Where it is now, in seconds.
    fn position(&self) -> f64 {
        let at = self.at + self.started.map_or(0.0, |s| s.elapsed().as_secs_f64());
        if self.probe.seconds > 0.0 {
            at.min(self.probe.seconds)
        } else {
            at
        }
    }

    /// The size of its frames: as large as fit the room, but no larger than it is.
    fn frame_size(&self) -> (u32, u32) {
        let widest = self.probe.width.min(WIDEST);
        fit((self.probe.width, self.probe.height), self.room, widest)
    }

    fn toggle(&mut self, tx: Option<&SyncSender<Event>>) {
        if self.playing() {
            self.pause();
        } else {
            self.play(tx);
        }
    }

    /// Plays from where it is, or from the start once it has ended. Each frame wakes `tx`.
    fn play(&mut self, tx: Option<&SyncSender<Event>>) {
        if self.probe.seconds > 0.0 && self.at >= self.probe.seconds - 0.1 {
            self.at = 0.0;
        }
        let (width, height) = self.frame_size();
        let at = format!("{:.3}", self.at);
        let filter = format!("fps={FPS},scale={width}:{height}");
        let frames = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-re", "-ss", &at, "-i"])
            .arg(&self.path)
            .args(["-an", "-sn", "-vf", &filter])
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut frames = match frames {
            Ok(child) => child,
            Err(err) => {
                self.error = Some(format!("ffmpeg: {err}"));
                return;
            }
        };
        let Some(mut out) = frames.stdout.take() else {
            return;
        };
        // A new place for frames: the reader of an ffmpeg stopped before can't show one late.
        self.latest = Arc::default();
        let (latest, tx) = (Arc::clone(&self.latest), tx.cloned());
        thread::spawn(move || {
            let mut frame = vec![0; width as usize * height as usize * 3];
            while out.read_exact(&mut frame).is_ok() {
                *latest.lock().unwrap() = RgbImage::from_raw(width, height, frame.clone());
                // A screen that is behind skips frames.
                if let Some(tx) = &tx {
                    let _ = tx.try_send(Event::Frame);
                }
            }
            // But the draw must see that it ended, by this reader letting go of its frames.
            drop(latest);
            if let Some(tx) = &tx {
                let _ = tx.send(Event::Frame);
            }
        });
        self.children.push(frames);
        // ponytail: picture and sound are two programs started together, which can drift a few
        // frames apart; play both from one ffmpeg if that shows. Without ffplay it plays silent.
        if self.probe.sound
            && !cfg!(test) // Tests play no sound on the machine's speakers.
            && let Ok(sound) = Command::new("ffplay")
                .args(["-v", "quiet", "-nodisp", "-autoexit", "-vn", "-ss", &at])
                .arg(&self.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        {
            self.children.push(sound);
        }
        self.started = Some(Instant::now());
        self.error = None;
    }

    pub fn pause(&mut self) {
        self.at = self.position();
        self.started = None;
        for mut child in self.children.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Goes to `to` seconds, and goes on playing if it was.
    fn seek(&mut self, to: f64, tx: Option<&SyncSender<Event>>) {
        let playing = self.playing();
        self.pause();
        // Not to the very end, which has no frame to show.
        let last = if self.probe.seconds > 0.0 {
            (self.probe.seconds - 0.5).max(0.0)
        } else {
            f64::INFINITY
        };
        self.at = to.clamp(0.0, last);
        if playing {
            self.play(tx);
        }
    }

    /// The frame where it is, fitted to the room.
    fn grab(&self) -> Result<RgbImage, String> {
        let (width, height) = self.frame_size();
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg
            .args([
                "-v",
                "error",
                "-nostdin",
                "-ss",
                &format!("{:.3}", self.at),
                "-i",
            ])
            .arg(&self.path)
            .args(["-an", "-sn", "-frames:v", "1"])
            .args(["-vf", &format!("scale={width}:{height}")])
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        let raw = output(&mut ffmpeg, "ffmpeg")?;
        RgbImage::from_raw(width, height, raw).ok_or_else(|| "no frame there".to_owned())
    }

    // ponytail: frames are made for the room playing started in, so a pane made larger shows them
    // small until the next pause or wind; start again at the new size if that matters.
    fn draw(&mut self, frame: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }
        if self.playing() {
            if let Some(image) = self.latest.lock().unwrap().take() {
                let image = DynamicImage::ImageRgb8(image);
                self.shown = Some(Shown::new(image, String::new()));
            }
            // The reader lets go of the frames when ffmpeg stops, at the end, which it can reach
            // before the clock does: the next play starts again.
            if Arc::strong_count(&self.latest) == 1 {
                self.pause();
                self.at = self.at.max(self.probe.seconds);
            }
        } else {
            self.room = room(area);
            let key = (self.room, (self.at * 1000.0) as u64);
            if self.still != Some(key) {
                self.still = Some(key);
                match self.grab() {
                    Ok(image) => {
                        let image = DynamicImage::ImageRgb8(image);
                        self.shown = Some(Shown::new(image, String::new()));
                    }
                    // At the very end there is no frame: the last one shown stays.
                    Err(err) if self.shown.is_none() => self.error = Some(err),
                    Err(_) => {}
                }
            }
        }
        // Not ▶ and ⏸, which terminals can draw as wide emoji.
        let mark = if self.playing() { "▸" } else { "‖" };
        let mut time = clock(self.position());
        if self.probe.seconds > 0.0 {
            time = format!("{time} / {}", clock(self.probe.seconds));
        }
        let caption = match &self.error {
            Some(err) => format!("Can't play this: {err}"),
            None => format!(
                "{mark} {time} · {} × {} · {} · {}",
                self.probe.width,
                self.probe.height,
                self.probe.codec,
                human_size(self.bytes)
            ),
        };
        let Some(shown) = &mut self.shown else {
            return failed(frame, area, self.error.as_deref().unwrap_or("no picture"));
        };
        shown.caption = caption;
        draw(frame, area, shown);
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.pause();
    }
}

/// A file another program shows: a PDF's pages, or a video.
pub enum Viewer {
    Pdf(Pdf),
    Video(Video),
}

impl Viewer {
    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        match self {
            Viewer::Pdf(pdf) => pdf.draw(frame, area),
            Viewer::Video(video) => video.draw(frame, area),
        }
    }

    /// Turns a PDF's pages, or plays, pauses and winds a video. Says whether `code` did.
    pub fn key(&mut self, code: KeyCode, tx: Option<&SyncSender<Event>>) -> bool {
        match self {
            Viewer::Pdf(pdf) => pdf.turn(match code {
                KeyCode::Left | KeyCode::Up | KeyCode::PageUp => -1,
                KeyCode::Right | KeyCode::Down | KeyCode::PageDown | KeyCode::Char(' ') => 1,
                KeyCode::Home => isize::MIN,
                KeyCode::End => isize::MAX,
                _ => return false,
            }),
            Viewer::Video(video) => match code {
                KeyCode::Char(' ') => video.toggle(tx),
                KeyCode::Left => video.seek(video.position() - WIND, tx),
                KeyCode::Right => video.seek(video.position() + WIND, tx),
                KeyCode::Home => video.seek(0.0, tx),
                KeyCode::End => video.seek(video.probe.seconds, tx),
                _ => return false,
            },
        }
        true
    }

    /// The wheel turns a PDF's pages, and a click plays or pauses a video.
    pub fn mouse(&mut self, kind: MouseEventKind, tx: Option<&SyncSender<Event>>) {
        match (self, kind) {
            (Viewer::Pdf(pdf), MouseEventKind::ScrollUp) => pdf.turn(-1),
            (Viewer::Pdf(pdf), MouseEventKind::ScrollDown) => pdf.turn(1),
            (Viewer::Video(video), MouseEventKind::Down(MouseButton::Left)) => video.toggle(tx),
            _ => {}
        }
    }

    /// Stops a video playing.
    pub fn pause(&mut self) {
        if let Viewer::Video(video) = self
            && video.playing()
        {
            video.pause();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/media.rs"]
mod tests;
