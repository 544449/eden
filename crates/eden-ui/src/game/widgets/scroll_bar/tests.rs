use super::*;
use crate::game::test_support::unit_scale as scale;
use crate::game::tree::{control::Control, control::FrameView, input::FrameEvent};
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::{FrameId, UiScale};

const VIEW: Rect = Rect {
    x: 100.0,
    y: 50.0,
    w: 300.0,
    h: 200.0,
};

/// The scroll view is set as the frame's view frame, so it clips its
/// client content to itself.
#[test]
fn the_view_clips_to_itself() {
    assert!(Control::clips_self(&ScrollView::new(1000.0)));
}

/// The guild tabard emblem's view (`0xa000`): the bar 16 tall along the
/// bottom, the content above it less the gap, scrolled sideways by the
/// wheel (no vertical bar) and the right arrow.
#[test]
fn a_horizontal_view_scrolls_sideways() {
    let s = scale();
    let mut v = ScrollView::horizontal(1000.0);
    v.set_content_width(1000.0);
    let view = FrameView::new(FrameId(1), VIEW, &s);
    assert_eq!(
        ScrollView::hbar_rect(VIEW),
        Rect::new(100.0, 234.0, 300.0, 16.0)
    );
    assert_eq!(v.content_rect(VIEW), Rect::new(100.0, 50.0, 300.0, 180.0));
    assert!(v.on_wheel(&view, -1.0));
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), DEFAULT_INCREMENT);
    assert_eq!(v.content_offset(), [-32.0, 0.0]);
    // The right arrow: the bar's last 16 units.
    v.event(&view, FrameEvent::Press([295.0, 195.0]));
    v.event(&view, FrameEvent::Release { inside: true });
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 2 * DEFAULT_INCREMENT);
    // Above the bar: nothing.
    v.event(&view, FrameEvent::Press([295.0, 100.0]));
    v.event(&view, FrameEvent::Release { inside: true });
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 2 * DEFAULT_INCREMENT);
}

fn advance_for(v: &mut ScrollView, s: &UiScale, secs: f32) {
    let view = FrameView::new(FrameId(1), VIEW, s);
    let mut t = 0.0;
    while t < secs - 1e-4 {
        v.on_advance(&view, 0.01);
        t += 0.01;
    }
}

#[test]
fn thumb_length_and_step() {
    // 100 positions, 25 visible, 200-unit track: 50 long, 150 / 75 = 2 per position.
    let r = ScrollRange::new(0, 99, 25);
    assert_eq!(
        thumb_metrics(200.0, r),
        ThumbMetrics {
            len: 50.0,
            step: 2.0
        }
    );
    // A short thumb is raised to 32, or half the track when that is less.
    let long = ScrollRange::new(0, 999, 10);
    assert_eq!(thumb_metrics(200.0, long).len, 32.0);
    assert_eq!(thumb_metrics(40.0, long).len, 20.0);
    // Nothing to scroll: the thumb fills the track and does not move.
    assert_eq!(
        thumb_metrics(200.0, ScrollRange::new(0, 9, 10)),
        ThumbMetrics {
            len: 200.0,
            step: 0.0
        }
    );
}

#[test]
fn position_clamps_to_max_minus_page_plus_one() {
    let r = ScrollRange::new(0, 100, 40);
    assert_eq!(r.max_pos(), 61);
    assert_eq!(r.clamp(500), 61);
    assert_eq!(r.clamp(-3), 0);
    assert_eq!(ScrollRange::new(0, 9, 0).page, 1, "page floor 1");
    let fits = ScrollRange::new(0, 10, 40);
    assert_eq!(fits.clamp(7), 7, "not clamped when nothing scrolls");
}

#[test]
fn thumb_position_and_parts() {
    let r = ScrollRange::new(0, 99, 25);
    // 232 tall: 16 arrows, a 200 track, thumb 50 long, step 2.
    let l = BarLayout::new(232.0, r);
    assert_eq!(l.arrow, 16.0);
    assert_eq!(l.thumb_top(r, 10), 36.0);
    assert_eq!(l.hit(r, 10, 5.0), Some(Part::LineUp));
    assert_eq!(l.hit(r, 10, 220.0), Some(Part::LineDown));
    assert_eq!(l.hit(r, 10, 30.0), Some(Part::PageUp));
    assert_eq!(l.hit(r, 10, 36.0), Some(Part::Thumb));
    assert_eq!(l.hit(r, 10, 86.0), Some(Part::PageDown));
    assert_eq!(l.hit(r, 10, 232.0), None);
    // A bar shorter than two arrows splits them.
    assert_eq!(BarLayout::new(20.0, r).arrow, 10.0);
}

#[test]
fn thumb_drag_rounds_and_clamps() {
    let r = ScrollRange::new(0, 99, 25);
    let l = BarLayout::new(232.0, r);
    assert_eq!(l.pos_at(r, 36.0), 10);
    assert_eq!(l.pos_at(r, 36.9), 10);
    assert_eq!(l.pos_at(r, 37.1), 11, "roundf");
    assert_eq!(l.pos_at(r, -50.0), 0);
    assert_eq!(l.pos_at(r, 999.0), 75);
    let mut bar = ScrollBar::new(r);
    bar.set_pos(10);
    assert_eq!(
        bar.press(&l, 40.0),
        None,
        "the thumb is grabbed 4 below its top"
    );
    assert_eq!(bar.drag(&l, 60.0), Some(BarAction::SetPos(20)));
}

#[test]
fn wheel_detents_keep_the_remainder() {
    let mut acc = 0.0;
    assert_eq!(detent(&mut acc, 60.0), 0.0);
    assert_eq!(detent(&mut acc, 60.0), 120.0);
    assert_eq!(acc, 0.0);
    assert_eq!(detent(&mut acc, 100.0), 0.0);
    assert_eq!(
        detent(&mut acc, -120.0),
        0.0,
        "a reversal cancels, no reset"
    );
    assert_eq!(acc, -20.0);
    assert_eq!(detent(&mut acc, -380.0), -360.0);
    assert_eq!(acc, -40.0);
    let mut acc = 0.0;
    assert_eq!(detent(&mut acc, 200.0), 120.0);
    assert_eq!(acc, 80.0, "a positive remainder stays too");
    assert_eq!(detent(&mut acc, 40.0), 120.0);
}

#[test]
fn wheel_steps_one_increment_per_event() {
    let s = scale();
    let view = FrameView::new(FrameId(1), VIEW, &s);
    let mut v = ScrollView::new(1000.0);
    v.set_pos(300);
    assert!(v.on_wheel(&view, 3.0), "three notches in one event");
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 268, "one increment up, not three");
    assert!(v.on_wheel(&view, -0.5));
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 268, "half a notch waits");
    assert!(v.on_wheel(&view, -0.5));
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 300);
    let mut short = ScrollView::new(100.0);
    assert!(!short.on_wheel(&view, 1.0), "no bar: the wheel goes on up");
}

#[test]
fn glide_is_damped_and_lands_exactly() {
    let mut g = Glide {
        current: 0.0,
        target: 32.0,
        velocity: 0.0,
    };
    g.step(0.016);
    let first = g.current;
    assert!(first > 0.0 && first < 16.0, "{first}");
    for _ in 0..60 {
        g.step(0.016);
        assert!(g.current <= 32.0 + 1e-3, "critically damped: no overshoot");
    }
    assert!((g.current - 32.0).abs() < 0.5);
    let r = ScrollRange::new(0, 999, 100);
    let l = BarLayout::new(232.0, r);
    let mut bar = ScrollBar::new(r);
    bar.inc_pos(32);
    bar.advance(&l, 0.016);
    assert!(bar.pos() > 0 && bar.pos() < 32 && bar.gliding());
    for _ in 0..100 {
        bar.advance(&l, 0.016);
    }
    assert_eq!((bar.pos(), bar.gliding()), (32, false));
    bar.inc_pos(32);
    bar.inc_pos(32);
    for _ in 0..100 {
        bar.advance(&l, 0.016);
    }
    assert_eq!(bar.pos(), 96, "a second move adds to the glide's target");
}

#[test]
fn held_arrow_repeats_after_half_a_second_then_every_tenth() {
    let r = ScrollRange::new(0, 999, 100);
    let l = BarLayout::new(232.0, r);
    let mut bar = ScrollBar::new(r);
    assert_eq!(bar.press(&l, 225.0), Some(BarAction::LineDown), "at once");
    assert_eq!(bar.advance(&l, 0.49), []);
    assert_eq!(bar.advance(&l, 0.02), vec![BarAction::LineDown], "0.5 s");
    assert_eq!(bar.advance(&l, 0.08), []);
    assert_eq!(bar.advance(&l, 0.02), vec![BarAction::LineDown], "0.6 s");
    assert_eq!(bar.advance(&l, 0.2).len(), 2, "0.7 and 0.8 s");
    // Off the arrow: the timer runs but nothing repeats.
    assert_eq!(bar.drag(&l, 100.0), None);
    assert!(!bar.shows_pressed(Part::LineDown));
    assert_eq!(bar.advance(&l, 0.5), []);
    assert!(bar.drag(&l, 225.0).is_none());
    assert!(bar.shows_pressed(Part::LineDown));
    assert_eq!(bar.advance(&l, 0.1).len(), 1, "back on it: repeats again");
    bar.release();
    assert_eq!(bar.advance(&l, 1.0), []);
}

#[test]
fn page_repeat_stops_when_the_thumb_reaches_the_pointer() {
    let s = scale();
    let view = FrameView::new(FrameId(1), VIEW, &s);
    let mut v = ScrollView::new(1000.0);
    // Bar at x 384..400; press the track at mid-track (the thumb covers y 100 at pos 300..500).
    let _ = v.event(&view, FrameEvent::Press([290.0, 100.0]));
    advance_for(&mut v, &s, 3.0);
    let range = v.range(VIEW.h);
    let l = BarLayout::new(VIEW.h, range);
    let top = l.thumb_top(range, v.pos());
    // The glide lags the repeat, so the last page may land the thumb past
    // the pointer; it still stops well short of the end.
    assert!(
        top + l.thumb.len > 100.0,
        "the thumb reached the pointer: top {top}, pos {}",
        v.pos()
    );
    assert!(v.pos() < range.max_pos(), "stopped: pos {}", v.pos());
    let _ = v.event(&view, FrameEvent::Release { inside: true });
}

#[test]
fn line_and_page_moves() {
    let s = scale();
    let view = FrameView::new(FrameId(1), VIEW, &s);
    let mut v = ScrollView::new(1000.0);
    // Bottom arrow: +32.
    let _ = v.event(&view, FrameEvent::Press([295.0, 195.0]));
    let _ = v.event(&view, FrameEvent::Release { inside: true });
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 32);
    // Track below the thumb: + (page − increment) = 200 − 32.
    let _ = v.event(&view, FrameEvent::Press([295.0, 180.0]));
    let _ = v.event(&view, FrameEvent::Release { inside: true });
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 200);
    // A press left of the bar is the content's, not the bar's.
    let _ = v.event(&view, FrameEvent::Press([10.0, 5.0]));
    let _ = v.event(&view, FrameEvent::Release { inside: true });
    advance_for(&mut v, &s, 1.0);
    assert_eq!(v.pos(), 200);
}

#[test]
fn bar_hides_while_the_content_fits() {
    let s = scale();
    let view = FrameView::new(FrameId(1), VIEW, &s);
    let mut v = ScrollView::new(200.1);
    assert!(!v.shows_bar(200.0), "within 0.1: hidden");
    assert_eq!(
        v.content_rect(VIEW),
        VIEW,
        "the content takes the bar's room"
    );
    v.on_advance(&view, 0.0);
    assert_eq!(v.content_offset(), [0.0, 0.0]);
    v.set_content_height(200.2);
    assert!(v.shows_bar(200.0));
    assert_eq!(v.content_rect(VIEW).w, 280.0, "16 bar + 4 gap");
    v.set_content_height(50.0);
    v.set_always_show(true);
    assert!(v.shows_bar(200.0), "style 0x80000 keeps it");
}

#[test]
fn content_offset_follows_the_position() {
    let s = scale();
    let view = FrameView::new(FrameId(1), VIEW, &s);
    let mut v = ScrollView::new(1000.0);
    v.on_advance(&view, 0.0);
    v.set_pos(123);
    assert_eq!(v.content_offset(), [0.0, -123.0]);
    v.set_pos(5000);
    v.on_advance(&view, 0.0);
    assert_eq!(v.pos(), 801, "1000 − 200 + 1");
    assert_eq!(v.content_clip(VIEW), Rect { w: 280.0, ..VIEW });
}

/// A fitted horizontal bar (a toolbox window's) runs
/// its shaft under the arrows' notches, draws the arrows one row shorter and
/// the thumb one row higher; unfitted (the client's own bars) it keeps the
/// client's rects. Fails when `bar_parts` ignores `fit`.
#[test]
fn a_toolbox_horizontal_bar_lines_its_art_up() {
    let bar = Rect::new(10.0, 100.0, 200.0, BAR_WIDTH);
    let range = ScrollRange::new(0, 399, 200);
    let client = bar_parts(bar, true, range, 0, false);
    let fitted = bar_parts(bar, true, range, 0, true);
    assert_eq!(client.track, Rect::new(26.0, 100.0, 168.0, 16.0));
    assert_eq!(fitted.track, Rect::new(22.0, 100.0, 176.0, 16.0));
    for (c, f) in client.arrows.iter().zip(&fitted.arrows) {
        assert_eq!((f.x, f.y, f.w), (c.x, c.y, c.w));
        assert_eq!(f.h, c.h - 1.0);
    }
    let (c, f) = (
        client.thumb.expect("scrolls"),
        fitted.thumb.expect("scrolls"),
    );
    assert_eq!(f, Rect { y: c.y - 1.0, ..c });
}
