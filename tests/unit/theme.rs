//! Unit tests for `src/theme.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn themes_become_terminal_colors_and_accents_switch() {
    let netrunner = sequence("Netrunner").unwrap();
    assert!(netrunner.starts_with("\x1b]4;0;rgb:1b/1d/27\x07"));
    assert!(netrunner.contains("\x1b]4;15;rgb:ff/ff/ff\x07"));
    assert!(
        netrunner
            .ends_with("\x1b]10;rgb:00/ff/cc\x07\x1b]11;rgb:00/1a/22\x07\x1b]12;rgb:ff/00/55\x07")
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
