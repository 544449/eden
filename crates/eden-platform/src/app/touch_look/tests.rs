use super::{Step, TOUCH_HOLD, TOUCH_SLOP_DP, TouchLook, sooner};
use std::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, Touch, TouchPhase};
use winit::event_loop::ControlFlow;

fn touch(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
    Touch {
        device_id: DeviceId::dummy(),
        phase,
        location: PhysicalPosition::new(x, y),
        force: None,
        id,
    }
}

/// A phone's scale factor (pixels per dp).
const SCALE: f64 = 3.0;
/// [`TOUCH_SLOP_DP`] at [`SCALE`], pixels.
const TOUCH_SLOP: f64 = TOUCH_SLOP_DP * SCALE;

fn held(at: Instant) -> (TouchLook, Touch) {
    let start = touch(0, TouchPhase::Started, 1500.0, 600.0);
    let mut look = TouchLook::default();
    look.claim(start, at, SCALE);
    (look, start)
}

/// A resting finger drifts: moves within 8 dp (24 pixels at 3 pixels per
/// dp) for longer than a click are still the held left button, not the
/// look; the hold's press goes to egui and the drift follows it there (the
/// pointer the click-hold walk steers by).
///
/// Fails with a slop of 16 pixels (the 20-pixel drift looks).
#[test]
fn a_finger_drifting_within_8_dp_past_the_click_time_is_the_held_button() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    let ms = Duration::from_millis;
    for (x, when) in [(1506.0, 60), (1513.0, 120), (1520.0, 180)] {
        let drift = touch(0, TouchPhase::Moved, x, 604.0);
        assert_eq!(look.feed(drift, t0 + ms(when)), Step::Taken, "drift {x}");
    }
    assert!(TOUCH_SLOP > 20.0_f64.hypot(4.0));
    let drift = touch(0, TouchPhase::Moved, 1518.0, 602.0);
    assert_eq!(
        look.feed(drift, t0 + TOUCH_HOLD + ms(10)),
        Step::ReplayThenPass(start),
        "the held left button, the move passed on"
    );
    let later = touch(0, TouchPhase::Moved, 1700.0, 650.0);
    assert_eq!(look.feed(later, t0 + TOUCH_HOLD * 3), Step::Pass);
}

/// A finger held still on the open world is the left button held down
/// (a mouse's click-and-hold): its press goes to egui once the hold is up,
/// and the finger is egui's from then on.
#[test]
fn a_still_finger_becomes_the_held_left_button() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    assert_eq!(look.due(), Some(t0 + TOUCH_HOLD));
    assert_eq!(
        look.poll(t0 + TOUCH_HOLD.saturating_sub(Duration::from_millis(1))),
        None
    );
    assert_eq!(look.poll(t0 + TOUCH_HOLD), Some(start));
    assert!(!look.holds(), "egui's finger now");
    assert_eq!(look.due(), None);
    // Its later moves and lift are egui's (not taken here).
    let lift = touch(0, TouchPhase::Ended, 1500.0, 600.0);
    assert_eq!(look.feed(lift, t0 + TOUCH_HOLD * 4), Step::Pass);
}

/// A move inside the slop after the hold is up gives egui the press even
/// when the timer has not run yet; the move follows it there.
#[test]
fn a_move_after_the_hold_gives_egui_the_press_first() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    let wobble = touch(0, TouchPhase::Moved, 1503.0, 601.0);
    assert_eq!(look.feed(wobble, t0 + TOUCH_HOLD / 2), Step::Taken);
    assert_eq!(
        look.feed(wobble, t0 + TOUCH_HOLD),
        Step::ReplayThenPass(start)
    );
    assert!(!look.holds());
}

/// A quick lift is a tap: the press and the lift, replayed together.
#[test]
fn a_quick_lift_is_a_tap() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    let lift = touch(0, TouchPhase::Ended, 1502.0, 600.0);
    assert_eq!(
        look.feed(lift, t0 + Duration::from_millis(80)),
        Step::Replay(start, Some(lift))
    );
    assert!(!look.holds());
}

/// A drag past the slop before the hold is the right-button look, and no
/// hold follows it.
#[test]
fn a_drag_before_the_hold_is_the_look() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    let ms = Duration::from_millis;
    let far = 1500.0 + TOUCH_SLOP + 1.0;
    let step = look.feed(touch(0, TouchPhase::Moved, far, 600.0), t0 + ms(50));
    assert_eq!(step, Step::Anchor(start.location));
    let next = look.feed(touch(0, TouchPhase::Moved, far + 4.0, 600.0), t0 + ms(60));
    assert_eq!(next, Step::LookPress);
    assert_eq!(look.due(), None, "no hold once dragging");
    assert_eq!(look.poll(t0 + TOUCH_HOLD * 2), None);
    let more = touch(0, TouchPhase::Moved, far + 10.0, 603.0);
    assert_eq!(look.feed(more, t0 + ms(400)), Step::LookMove((6.0, 3.0)));
    let lift = touch(0, TouchPhase::Ended, far + 10.0, 603.0);
    assert_eq!(look.feed(lift, t0 + ms(500)), Step::LookRelease);
}

/// A second finger before anything began is a pinch: the first finger's
/// press goes to egui, then the second finger's touch.
#[test]
fn a_second_finger_is_a_pinch() {
    let t0 = Instant::now();
    let (mut look, start) = held(t0);
    let second = touch(1, TouchPhase::Started, 900.0, 600.0);
    assert_eq!(look.feed(second, t0), Step::ReplayThenPass(start));
    assert!(!look.holds());
}

#[test]
fn the_wait_takes_the_sooner_deadline() {
    let t0 = Instant::now();
    let due = Some(t0 + TOUCH_HOLD);
    assert_eq!(
        sooner(ControlFlow::Wait, due),
        ControlFlow::WaitUntil(t0 + TOUCH_HOLD)
    );
    let later = ControlFlow::WaitUntil(t0 + TOUCH_HOLD * 2);
    assert_eq!(sooner(later, due), ControlFlow::WaitUntil(t0 + TOUCH_HOLD));
    let earlier = ControlFlow::WaitUntil(t0);
    assert_eq!(sooner(earlier, due), earlier);
    assert_eq!(sooner(ControlFlow::Poll, due), ControlFlow::Poll);
    assert_eq!(sooner(ControlFlow::Wait, None), ControlFlow::Wait);
}
