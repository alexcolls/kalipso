//! Colors: a theme for the terminal kalipso-cli runs in, and the accent it highlights with.
//!
//! A theme changes the terminal's own colors with escape sequences most terminals understand
//! (OSC 4, 10, 11 and 12), so everything on screen follows it, Claude Code and shells included.
//! They are the ten themes of the Kalipso window (Alt+1 to 0 there, from wezterm-config).

use std::sync::atomic::{AtomicUsize, Ordering};

use ratatui::style::Color;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_become_terminal_colors_and_accents_switch() {
        let netrunner = sequence("Netrunner").unwrap();
        assert!(netrunner.starts_with("\x1b]4;0;rgb:1b/1d/27\x07"));
        assert!(netrunner.contains("\x1b]4;15;rgb:ff/ff/ff\x07"));
        assert!(
            netrunner.ends_with(
                "\x1b]10;rgb:00/ff/cc\x07\x1b]11;rgb:00/1a/22\x07\x1b]12;rgb:ff/00/55\x07"
            )
        );
        assert_eq!(sequence(OWN).as_deref(), Some(RESET));
        assert!(sequence("Nope").is_none());

        assert!(!set_accent("Purple"));
        assert!(set_accent("Magenta"));
        assert_eq!(accent(), Color::LightMagenta);
        set_accent("Cyan");
    }

    /// `color` as the themes' palette has it.
    fn hex(color: Color) -> String {
        let index = match color {
            Color::Rgb(r, g, b) => return format!("#{r:02X}{g:02X}{b:02X}"),
            Color::Black => 0,
            Color::Red => 1,
            Color::Green => 2,
            Color::Yellow => 3,
            Color::Blue => 4,
            Color::Magenta => 5,
            Color::Cyan => 6,
            Color::Gray => 7,
            Color::DarkGray => 8,
            Color::LightRed => 9,
            Color::LightGreen => 10,
            Color::LightYellow => 11,
            Color::LightBlue => 12,
            Color::LightMagenta => 13,
            Color::LightCyan => 14,
            Color::White => 15,
            other => panic!("{other:?} isn't in the palette"),
        };
        PALETTE[index].to_owned()
    }

    /// WCAG's contrast ratio, from 1 (none) to 21 (black on white).
    fn contrast(a: &str, b: &str) -> f64 {
        let luminance = |hex: &str| {
            let channel = |i: usize| {
                let c = u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f64 / 255.0;
                if c <= 0.03928 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn footer_colors_read_on_every_themes_background() {
        // 4.5 is WCAG's minimum for text. Popovers are on the palette's black.
        let backgrounds =
            (THEMES.iter().map(|theme| (theme.0, theme.1))).chain([("popover", PALETTE[0])]);
        let text = [MUTED, RISE, FALL, BRANCH, NOTE].into_iter();
        let accents = ACCENTS.iter().map(|&(_, accent)| accent);
        for (theme, background) in backgrounds {
            for color in text.clone().chain(accents.clone()) {
                let ratio = contrast(&hex(color), background);
                assert!(ratio >= 4.5, "{color:?} on {theme}: {ratio:.2}");
            }
        }
        for (name, foreground) in THEMES.iter().map(|theme| (theme.0, theme.2)) {
            let ratio = contrast(foreground, THEMES.iter().find(|t| t.0 == name).unwrap().1);
            assert!(ratio >= 4.5, "{name}'s own text: {ratio:.2}");
        }
        // Chips: black text on the accent, and the palette's black.
        for (name, accent) in ACCENTS {
            let ratio = contrast(&hex(Color::Black), &hex(accent));
            assert!(ratio >= 4.5, "black on {name}: {ratio:.2}");
        }
        assert!(
            contrast(&hex(MUTED), "#FFFFFF") >= 3.0,
            "muted reads on a light terminal"
        );
        assert!(
            contrast(&hex(Color::DarkGray), THEMES[0].1) < 2.0,
            "why MUTED exists"
        );
    }
}
