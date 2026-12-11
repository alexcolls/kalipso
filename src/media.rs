//! Pictures in the editor: image files, and the preview of an SVG.

use std::path::Path;
use std::sync::OnceLock;

use image::{DynamicImage, ImageReader, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{FontSize, Resize, StatefulImage};

use crate::theme;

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
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > max_bytes {
        return Err(format!("too large to show ({} MB)", size / (1024 * 1024)));
    }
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
    Ok(Shown::new(image, caption))
}

/// Draws an SVG document's text to fit `area` (in cells) as sharply as the terminal shows it,
/// transparent where it is.
pub fn svg(text: &str, area: Size) -> Result<Shown, String> {
    static FONTS: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();
    let resolvers = resvg::usvg::Resolvers {
        font: FONTS.get_or_init(resvg::usvg::FontdbResolver::system),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(text, &resvg::usvg::Options::default(), &resolvers)
        .map_err(|e| e.to_string())?;
    let size = tree.size();
    let cell = cell_size();
    let room = (
        f32::from(area.width.max(1)) * f32::from(cell.0),
        f32::from(area.height.saturating_sub(1).max(1)) * f32::from(cell.1),
    );
    let scale = (room.0 / size.width()).min(room.1 / size.height());
    let (width, height) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(width, height).ok_or("the SVG has no size".to_owned())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let image = RgbaImage::from_raw(width, height, pixmap.take_demultiplied())
        .ok_or("the SVG didn't draw".to_owned())?;
    let caption = format!("{} × {} · SVG", size.width().round(), size.height().round());
    Ok(Shown::new(DynamicImage::ImageRgba8(image), caption))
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

#[cfg(test)]
#[path = "../tests/unit/media.rs"]
mod tests;
