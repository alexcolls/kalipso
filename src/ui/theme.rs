//! Colors: a theme for the terminal kalipso-cli runs in, and the accent it highlights with.
//!
//! A theme changes the terminal's own colors with escape sequences most terminals understand
//! (OSC 4, 10, 11 and 12), so everything on screen follows it, Claude Code and shells included.
//! The first ten are the Kalipso window's (Alt+1 to 0 there, from wezterm-config). The window
//! gets the others' colors from kalipso-cli, and draws a gradient theme's gradient behind the text.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ratatui::style::Color;
use serde_json::Value;

/// Each theme's name, background, foreground and cursor. A gradient theme's background is its
/// gradient's middle, which terminals that can't draw a gradient get.
pub const THEMES: [(&str, &str, &str, &str); 20] = [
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
    ("Blacklight", "#0F0019", "#D7B4FF", "#00F0FF"),
    ("Sakura Circuit", "#1C1117", "#FFC8DD", "#FF5D8F"),
    ("Carbon Fiber", "#161616", "#D4D4D4", "#FFCC00"),
    ("Deep Reef", "#001219", "#94D2BD", "#EE9B00"),
    ("Arctic Signal", "#0B1622", "#DFF6FF", "#7FFFD4"),
    ("Northern Lights", "#0A1430", "#C8FFF0", "#5CFFB0"),
    ("Sunset Drive", "#3A0C2C", "#FFD6A5", "#FF6AD5"),
    ("Deep Space", "#080B22", "#E2E8FF", "#9D7BFF"),
    ("Ocean Abyss", "#00131F", "#7FE7FF", "#FFB347"),
    ("Jungle Canopy", "#06180D", "#C9F2C7", "#FFD23F"),
];

/// How many of the themes the Kalipso window has itself, as base.lua's Alt+1 to 0.
const WINDOW_THEMES: usize = 10;

/// The gradient themes: each one's name and its gradient's top and bottom colors. Its middle is
/// the theme's background.
const GRADIENTS: [(&str, &str, &str); 5] = [
    ("Northern Lights", "#04211F", "#1E0B33"),
    ("Sunset Drive", "#2A0B3D", "#3B1808"),
    ("Deep Space", "#000000", "#170A2C"),
    ("Ocean Abyss", "#00283A", "#00050A"),
    ("Jungle Canopy", "#0E2A10", "#020A06"),
];

/// Theme `name`'s gradient from the top, if it has one.
fn gradient(name: &str) -> Option<[&'static str; 3]> {
    let (_, background, _, _) = THEMES.iter().find(|theme| theme.0 == name)?;
    let (_, top, bottom) = GRADIENTS.iter().find(|gradient| gradient.0 == name)?;
    Some([top, background, bottom])
}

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

/// What to write to the terminal for theme `name`, or `None` if there's no such theme. The
/// Kalipso window is told the theme too, 0 for none, to give its other panes the same colors and
/// draw a gradient.
pub fn sequence(name: &str) -> Option<String> {
    if name == OWN {
        return Some(format!("{RESET}{}", user_var("KALIPSO_THEME", "0")));
    }
    let index = THEMES.iter().position(|theme| theme.0 == name)?;
    let (_, background, foreground, cursor) = THEMES[index];
    let mut out = user_var("KALIPSO_THEME", &window_theme(index));
    for (index, color) in PALETTE.iter().enumerate() {
        out += &format!("\x1b]4;{index};{}\x07", rgb(color));
    }
    for (code, color) in [(10, foreground), (11, background), (12, cursor)] {
        out += &format!("\x1b]{code};{}\x07", rgb(color));
    }
    Some(out)
}

/// What the Kalipso window is told for theme `index`: its number for one of the window's own, or
/// else the colors to make it from, background, foreground and cursor, then a gradient's from the
/// top. A window from before a theme was added ignores what it doesn't know.
fn window_theme(index: usize) -> String {
    if index < WINDOW_THEMES {
        return (index + 1).to_string();
    }
    let (name, background, foreground, cursor) = THEMES[index];
    let mut colors = vec![background, foreground, cursor];
    colors.extend(gradient(name).into_iter().flatten());
    colors.join(" ")
}

/// The window opacity saved in `config`, in percent. Not under 10%, where the window would all
/// but vanish.
pub fn saved_opacity(config: &Value) -> Option<u8> {
    (config["opacity"].as_u64()).map(|percent| percent.clamp(10, 100) as u8)
}

/// Asks the Kalipso window for `percent` opacity.
pub fn opacity(percent: u8) -> String {
    user_var("KALIPSO_OPACITY", &percent.to_string())
}

/// Sets user variable `name` to `value`, which the Kalipso window's `kalipso.lua` watches to
/// do what kalipso-cli asks of it. Other terminals ignore it.
pub fn user_var(name: &str, value: &str) -> String {
    let value = crate::agents::ide::base64(value.as_bytes());
    format!("\x1b]1337;SetUserVar={name}={value}\x07")
}

#[cfg(test)]
#[path = "../../tests/unit/theme.rs"]
mod tests;
