//! Colors: a theme for the terminal kalipso-cli runs in, and the accent it highlights with.
//!
//! A theme changes the terminal's own colors with escape sequences most terminals understand
//! (OSC 4, 10, 11 and 12), so everything on screen follows it, Claude Code and shells included.
//! They are the ten themes of the Kalipso window (Alt+1 to 0 there, from wezterm-config).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ratatui::style::Color;
use serde_json::Value;

/// Each theme's name, background, foreground and cursor.
pub const THEMES: [(&str, &str, &str, &str); 10] = [
    ("Cyberpunk Base", "#090B10", "#AEE2FF", "#F70A8D"),
    ("Mainframe Matrix", "#050A05", "#00FF41", "#00FF41"),
    ("Miami Synthwave", "#262335", "#36F9F6", "#FF7EDB"),
    ("Old School CRT", "#1A0B00", "#FFB000", "#FFB000"),
    ("Blood Ice", "#0A0000", "#FF2A2A", "#00FFFF"),
    ("Corpo Gold", "#111111", "#D4AF37", "#FFFFFF"),
    ("Netrunner", "#001A22", "#00FFCC", "#FF0055"),
    ("Toxic Waste", "#0D0D0D", "#BFFF00", "#8A2BE2"),
    ("Ghost Ops", "#1E2127", "#ABB2BF", "#56B6C2"),
    ("Neon Pastel", "#1E1E2E", "#D9E0EE", "#F5C2E7"),
];

/// The sixteen ANSI colors all the themes share.
const PALETTE: [&str; 16] = [
    "#1B1D27", "#FF2E63", "#08F7BE", "#F9ED69", "#05D9E8", "#F70A8D", "#01FFC3", "#E0E5EC",
    "#31354A", "#FF4A7A", "#2EFC8F", "#FCE588", "#4BEAFA", "#FA4DB1", "#4AFADD", "#FFFFFF",
];

/// The choice that gives the terminal back its own colors.
pub const OWN: &str = "Terminal's own";

/// Puts back the terminal's own palette, foreground, background and cursor.
pub const RESET: &str = "\x1b]104\x07\x1b]110\x07\x1b]111\x07\x1b]112\x07";

/// Whether a theme's colors are on the terminal, for `main` to put its own back on the way out.
pub static THEMED: AtomicBool = AtomicBool::new(false);

/// The accents, in the terminal's own colors so they suit any theme. The first is the default.
/// Magenta and red are the light ones, which read on every theme's background.
pub const ACCENTS: [(&str, Color); 6] = [
    ("Cyan", Color::Cyan),
    ("Magenta", Color::LightMagenta),
    ("Green", Color::Green),
    ("Yellow", Color::Yellow),
    ("Blue", Color::Blue),
    ("Red", Color::LightRed),
];

// The footer's colors, which read on every theme's background (see the test). The palette's
// dark gray doesn't: it is barely lighter than most backgrounds.
/// Text that matters less, like labels. A mid gray, so it reads on a light terminal too.
pub const MUTED: Color = Color::Rgb(0x8A, 0x90, 0xA2);
/// A price that went up today, or down.
pub const RISE: Color = Color::Green;
pub const FALL: Color = Color::LightRed;
/// The branch.
pub const BRANCH: Color = Color::LightMagenta;
/// Changes not committed yet, an update and messages.
pub const NOTE: Color = Color::Yellow;

static ACCENT: AtomicUsize = AtomicUsize::new(0);

/// The color kalipso-cli highlights the focused pane and the selection with.
pub fn accent() -> Color {
    ACCENTS[ACCENT.load(Ordering::Relaxed)].1
}

/// Makes `name` the accent. Returns whether it is one.
pub fn set_accent(name: &str) -> bool {
    let found = ACCENTS.iter().position(|(accent, _)| *accent == name);
    if let Some(index) = found {
        ACCENT.store(index, Ordering::Relaxed);
    }
    found.is_some()
}

/// `#AEE2FF` as `rgb:ae/e2/ff`, the form every terminal that takes colors reads.
fn rgb(hex: &str) -> String {
    let hex = hex.trim_start_matches('#').to_lowercase();
    format!("rgb:{}/{}/{}", &hex[0..2], &hex[2..4], &hex[4..6])
}

/// What to write to the terminal for theme `name`, or `None` if there's no such theme.
pub fn sequence(name: &str) -> Option<String> {
    if name == OWN {
        return Some(RESET.to_owned());
    }
    let (_, background, foreground, cursor) = THEMES.iter().find(|theme| theme.0 == name)?;
    let mut out = String::new();
    for (index, color) in PALETTE.iter().enumerate() {
        out += &format!("\x1b]4;{index};{}\x07", rgb(color));
    }
    for (code, color) in [(10, foreground), (11, background), (12, cursor)] {
        out += &format!("\x1b]{code};{}\x07", rgb(color));
    }
    Some(out)
}

/// The window opacity saved in `config`, in percent. Not under 10%, where the window would all
/// but vanish.
pub fn saved_opacity(config: &Value) -> Option<u8> {
    (config["opacity"].as_u64()).map(|percent| percent.clamp(10, 100) as u8)
}

/// Asks the Kalipso window for `percent` opacity, through a user variable its `kalipso.lua`
/// watches. Other terminals ignore it.
pub fn opacity(percent: u8) -> String {
    let value = crate::ide::base64(percent.to_string().as_bytes());
    format!("\x1b]1337;SetUserVar=KALIPSO_OPACITY={value}\x07")
}

#[cfg(test)]
#[path = "../tests/unit/theme.rs"]
mod tests;
