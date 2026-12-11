//! Unit tests for `src/media.rs`.

use super::*;

#[test]
fn an_svg_is_drawn_in_its_own_shape() {
    let shown = svg(r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="red"/></svg>"#, Size::new(100, 101)).unwrap();
    assert_eq!(shown.caption, "200 × 100 · SVG");
    // Twice as wide as tall, in cells twice as tall as wide (the half-block picker's).
    let fits = shown
        .protocol
        .size_for(Resize::Fit(None), Size::new(100, 100));
    assert_eq!((fits.width, fits.height), (100, 25));
    assert!(svg("<svg", Size::new(10, 10)).is_err());
}
