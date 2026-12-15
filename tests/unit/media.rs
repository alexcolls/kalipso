//! Unit tests for `src/panes/media.rs`.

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

#[test]
fn a_figure_is_as_wide_as_asked_or_as_it_is_but_fits_its_room() {
    let dir = crate::test_support::dir("figure");
    let png = dir.join("wide.png");
    RgbaImage::new(400, 100).save(&png).unwrap();
    let svg = dir.join("logo.svg");
    std::fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
    )
    .unwrap();
    // The half-block picker's cells are 10 × 20 pixels.
    let cells = |path: &Path, width, room| figure(path, width, room, 1 << 20).unwrap().1;
    assert_eq!(cells(&png, None, 100), Size::new(40, 5));
    assert_eq!(cells(&png, None, 20), Size::new(20, 3));
    assert_eq!(cells(&png, Some(200), 100), Size::new(20, 3));
    assert_eq!(cells(&svg, Some(80), 100), Size::new(8, 4));
    assert!(
        figure(&dir, None, 10, 1 << 20).is_err(),
        "a folder isn't a picture"
    );
}

/// Whether `program` runs here; the tests that need it skip without it.
fn installed(program: &str) -> bool {
    let found = std::process::Command::new(program)
        .arg("-version")
        .output()
        .is_ok();
    if !found {
        eprintln!("skipped: no {program}");
    }
    found
}

#[test]
fn pdfinfo_gives_each_page_its_size_paper_and_turn() {
    let pages = parse_pdfinfo(
        "Pages:           2\nPage    1 size:  612 x 792 pts (letter)\nPage    1 rot:   0\n\
         Page    2 size:  595.276 x 841.89 pts\nPage    2 rot:   270\nFile size:       3170 bytes\n",
    );
    let page = |width, height, turned, paper: &str| Page {
        width,
        height,
        turned,
        paper: paper.into(),
    };
    assert_eq!(
        pages,
        [
            page(612.0, 792.0, false, "letter"),
            page(595.276, 841.89, true, "595 × 842 pt"),
        ]
    );
    assert!(parse_pdfinfo("Syntax Error: not a PDF\n").is_empty());
    let missing = output(&mut Command::new("kalipso-no-such-program"), "poppler");
    assert_eq!(
        missing.unwrap_err(),
        "needs kalipso-no-such-program, from poppler"
    );
}

#[test]
fn a_pdf_page_fills_its_room_and_turns_no_further_than_the_ends() {
    if !installed("pdftoppm") {
        return;
    }
    let path = crate::test_support::dir("pdf").join("two.pdf");
    crate::test_support::two_page_pdf(&path);
    let mut pdf = Pdf::open(&path).unwrap();
    assert_eq!(pdf.pages.len(), 2);
    pdf.turn(-1);
    assert_eq!(pdf.page, 0);
    let room = (100, 100);
    let fits = |shown: &Shown| {
        let cells = (shown.protocol).size_for(Resize::Fit(None), Size::new(100, 100));
        (cells.width, cells.height)
    };
    // The half-block picker's cells are 10 × 20 pixels: 100 × 50 pixels fill 10 × 3.
    let wide = pdf.render(room).unwrap();
    assert_eq!(fits(&wide), (10, 3));
    assert!(wide.caption.starts_with("Page 1 / 2 · 200 × 100 pt · "));
    pdf.turn(isize::MAX);
    // Turned, it is 50 × 100.
    let turned = pdf.render(room).unwrap();
    assert_eq!(fits(&turned), (5, 5));
    assert!(turned.caption.starts_with("Page 2 / 2"));
    assert!(Pdf::open(&path.with_extension("missing")).is_err());
}

#[test]
fn ffprobe_gives_the_picture_upright_its_length_and_whether_it_has_sound() {
    let probe = parse_probe(
        r#"{"streams": [
            {"codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080,
             "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}]},
            {"codec_type": "audio", "codec_name": "aac"}],
          "format": {"duration": "12.500000"}}"#,
    );
    let expected = Probe {
        width: 1080.0,
        height: 1920.0,
        seconds: 12.5,
        codec: "H264".into(),
        sound: true,
    };
    assert_eq!(probe, Some(expected));
    let silent = parse_probe(
        r#"{"streams": [{"codec_type": "video", "codec_name": "vp9", "width": 64, "height": 48}],
            "format": {}}"#,
    )
    .unwrap();
    assert_eq!(
        (silent.width, silent.seconds, silent.sound),
        (64.0, 0.0, false)
    );
    assert_eq!(
        parse_probe(r#"{"streams": [{"codec_type": "audio"}]}"#),
        None
    );
    assert_eq!(
        (clock(187.9), clock(3723.0)),
        ("3:07".into(), "1:02:03".into())
    );
}

#[test]
fn a_video_shows_a_still_and_plays_until_paused() {
    if !installed("ffmpeg") || !installed("ffprobe") {
        return;
    }
    let path = crate::test_support::dir("video").join("clip.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc=duration=2:size=64x48:rate=10")
        .args(["-f", "lavfi", "-i", "sine=duration=2", "-shortest"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let mut video = Video::open(&path).unwrap();
    assert_eq!((video.probe.width, video.probe.height), (64.0, 48.0));
    assert!(video.probe.sound && (video.probe.seconds - 2.0).abs() < 0.2);
    // A room smaller than the video: its frames are made to fit, and no larger than it is.
    video.room = (32, 100);
    assert_eq!(video.frame_size(), (32, 24));
    video.room = (1000, 1000);
    assert_eq!(video.grab().unwrap().dimensions(), (64, 48));
    video.seek(1.0, None);
    assert_eq!(video.at, 1.0);
    video.seek(9.0, None);
    assert!((video.at - 1.5).abs() < 0.2, "not past its last frame");
    video.seek(0.0, None);
    video.toggle(None);
    assert!(video.playing());
    let start = Instant::now();
    while video.latest.lock().unwrap().is_none() && start.elapsed().as_secs() < 5 {
        thread::sleep(std::time::Duration::from_millis(20));
    }
    let frame = video.latest.lock().unwrap().take().expect("a frame");
    assert_eq!(frame.dimensions(), (64, 48));
    video.toggle(None);
    assert!(!video.playing() && video.children.is_empty() && video.at > 0.0);
}
