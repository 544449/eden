#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use eden_client::ui_art::RichText;

use super::*;
use crate::game::test_support;

fn text(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

/// A short line shows 4 s (the floor), a long one its reading time + 1;
/// the next line waits for the one shown and shows when it fades out.
/// Fails when `shown_secs` has no floor (the short line goes at 2.15 s) or no
/// `+ 1` (the long line goes at 5.5 s).
#[test]
fn lines_show_in_turn_for_their_reading_time_or_four_seconds() {
    assert!((shown_secs(1.15) - MIN_SHOWN).abs() < 1e-6);
    assert!((shown_secs(5.5) - 6.5).abs() < 1e-6);
    let mut res = test_support::resources();
    let mut t = test_support::tree([1280, 800]);
    let mut w = NotifyTextWindow::open(&mut t);
    let a = w.add(&mut t, text("ab"));
    // 60 units: 60 · 0.075 + 1 = 5.5 s of reading.
    let b = w.add(&mut t, text(&"x".repeat(60)));
    assert_eq!(w.current(), Some(a));
    assert_eq!(
        w.advance(&mut t, &mut res, 0.0),
        [NotifyTextEvent::Shown(a)]
    );
    let (_, fa) = w.frames()[0];
    let (_, fb) = w.frames()[1];
    assert!(t.is_fading(fa) && !t.is_fading(fb), "the second waits");
    assert_eq!(
        w.advance(&mut t, &mut res, 3.9),
        Vec::<NotifyTextEvent>::new()
    );
    assert_eq!(w.current(), Some(a), "4 s at least");
    let events = w.advance(&mut t, &mut res, 0.2);
    assert_eq!(
        events,
        [NotifyTextEvent::Shown(b)],
        "the next shows at timer 0"
    );
    assert_eq!(w.current(), Some(b));
    w.advance(&mut t, &mut res, 6.4);
    assert_eq!(w.current(), Some(b), "5.5 s of reading + 1");
    w.advance(&mut t, &mut res, 0.2);
    assert_eq!(w.current(), None);
}

/// The window sits centred across the screen at its default top; a line
/// spans its width at its top, as tall as its wrapped text.
#[test]
fn the_window_is_centred_and_a_line_fills_its_width() {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let mut w = NotifyTextWindow::open(&mut t);
    let r = t.rect(w.window).expect("window");
    assert!((r.x + r.w * 0.5 - 640.0).abs() <= 1.0, "{r:?}");
    w.add(&mut t, text("Find the lost scrolls."));
    w.layout(&mut t, &mut res);
    let line = t.rect(w.frames()[0].1).expect("line");
    assert_eq!((line.x, line.y, line.w), (0.0, 0.0, r.w));
    assert!(line.h > 0.0, "{line:?}");
}
