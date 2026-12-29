use super::*;

fn near(got: [f32; 2], want: [f32; 2]) {
    let off = (got[0] - want[0]).abs().max((got[1] - want[1]).abs());
    assert!(off < 1e-3, "{got:?}, not {want:?}");
}

const THUMB: Finger = Finger::Touch(1);

/// The walk vector by the thumb's way from where it came down: nothing at
/// rest, a curve up to the edge, full beyond it with the direction kept, up
/// on the screen is forward, and nothing once it is up.
///
/// Fails without the clamp to the radius (past the edge), without the power
/// (half way) or without the dead zone (still).
#[test]
fn the_stick_tilts_to_its_edge_and_no_further() {
    let mut s = Stick::default();
    assert!(s.press(THUMB, [200.0, 600.0], 100.0, 0.0));
    near(s.walk(), [0.0, 0.0]);
    for (at, want) in [
        // Still: a third of a hundredth of the radius.
        ([200.3, 600.0], [0.0, 0.0]),
        ([200.0, 550.0], [0.0, 0.125 * 0.5]),
        ([300.0, 600.0], [1.0, 0.0]),
        ([200.0, 700.0], [0.0, -1.0]),
        ([500.0, 200.0], [0.6, 0.8]),
    ] {
        s.moved(THUMB, at);
        near(s.walk(), want);
        // A still finger is no direction at all, not a small one.
        let still = |v: [f32; 2]| v.iter().all(|&c| c == 0.0);
        assert_eq!(still(s.walk()), still(want), "{at:?}");
    }
    s.release(THUMB, true, 1000.0);
    near(s.walk(), [0.0, 0.0]);
    assert!(s.shown().is_none());
}

/// Only the finger that came down first moves and lets go; the next one is
/// refused until then.
#[test]
fn a_second_finger_leaves_the_stick_alone() {
    let mut s = Stick::default();
    assert!(s.press(THUMB, [100.0, 100.0], 50.0, 0.0));
    let other = Finger::Touch(2);
    assert!(!s.press(other, [10.0, 10.0], 50.0, 10.0));
    s.moved(other, [0.0, 0.0]);
    near(s.walk(), [0.0, 0.0]);
    s.moved(THUMB, [150.0, 100.0]);
    assert!(!s.release(other, true, 20.0));
    near(s.walk(), [1.0, 0.0]);
    s.release(THUMB, true, 30.0);
    assert!(s.press(other, [10.0, 10.0], 50.0, 1000.0));
}

/// Pulled back past 45 degrees' worth ends autorun; less, sideways and
/// forward do not.
#[test]
fn pulling_back_ends_autorun() {
    let mut s = Stick::default();
    s.press(THUMB, [0.0, 0.0], 100.0, 0.0);
    for (at, want) in [
        ([0.0, 85.0], false),
        ([0.0, 95.0], true),
        ([100.0, 60.0], false),
        ([0.0, -100.0], false),
    ] {
        s.moved(THUMB, at);
        assert_eq!(s.cancels_autorun(), want, "{at:?}");
    }
}

/// Two quick touches, the second let go as quickly, make autorun: not one,
/// not a slow second, not one held on, not a lost one, not the mouse's.
#[test]
fn a_double_tap_is_autorun() {
    let tap = |finger, second: f64, up: f64, lifted| {
        let mut s = Stick::default();
        s.press(finger, [0.0; 2], 50.0, 1000.0);
        assert!(!s.release(finger, true, 1050.0), "one is none");
        s.press(finger, [0.0; 2], 50.0, second);
        s.release(finger, lifted, up)
    };
    assert!(tap(THUMB, 1200.0, 1300.0, true));
    assert!(!tap(THUMB, 1300.0, 1350.0, true), "late");
    assert!(!tap(THUMB, 1200.0, 1500.0, true), "held");
    assert!(!tap(THUMB, 1200.0, 1300.0, false), "lost");
    assert!(!tap(Finger::Mouse(0), 1200.0, 1300.0, true));
}

/// The swipe zone: a short still touch clicks where it came down, a moved one
/// turns the camera and clicks nothing, a still one held past the hold leaves
/// the zone as the held button (moved within the slop meanwhile), and the
/// second finger is refused.
///
/// Fails without the hold's test (held still).
#[test]
fn a_touch_is_a_click_until_it_moves_or_stays() {
    let mut s = Swipe::default();
    assert!(s.press(1, [500.0, 300.0]));
    assert!(!s.press(2, [600.0, 300.0]));
    assert_eq!(s.advance(0.1), None);
    near(s.moved(1, [502.0, 300.0], 3.0, 100.0), [0.0, 0.0]);
    near(s.moved(2, [900.0, 300.0], 3.0, 100.0), [0.0, 0.0]);
    assert_eq!(s.release(2, true), None);
    assert_eq!(s.release(1, true), Some([500.0, 300.0]));

    s.press(1, [500.0, 300.0]);
    near(s.moved(1, [510.0, 300.0], 3.0, 100.0), [0.0, 0.0]);
    // A tenth of a length right and up.
    near(s.moved(1, [520.0, 290.0], 3.0, 100.0), [100.0, 50.0]);
    assert_eq!(s.advance(0.5), None, "a swipe is never the hold");
    assert_eq!(s.release(1, true), None, "a swipe");

    s.press(1, [500.0, 300.0]);
    assert_eq!(s.advance(0.15), None);
    near(s.moved(1, [502.0, 300.0], 3.0, 100.0), [0.0, 0.0]);
    assert_eq!(s.advance(0.1), Some((1, [502.0, 300.0])), "held still");
    assert!(!s.holds(1));
    near(s.moved(1, [520.0, 300.0], 3.0, 100.0), [0.0, 0.0]);
    assert_eq!(s.release(1, true), None, "the zone's no more");

    s.press(1, [500.0, 300.0]);
    assert_eq!(s.release(1, false), None, "lost");
}

/// A swipe's length on a phone, a tablet and between.
#[test]
fn a_swipe_is_longer_on_a_larger_screen() {
    for (side, want) in [
        (2.0, 0.75),
        (3.0, 0.75),
        (4.5, 1.0),
        (6.0, 1.25),
        (20.0, 1.25),
    ] {
        assert!((swipe_length(side) - want).abs() < 1e-5, "{side}");
    }
}

/// A tap is short and still: not one held on, not one that went away and
/// came back, and no other finger's.
///
/// Fails without the time (held on), or with the distance of now in place of
/// the furthest (came back).
#[test]
fn a_tap_is_short_and_still() {
    let at = [200.0, 600.0];
    for (furthest, held_ms, want) in [
        (0.0, 50.0, Some(at)),
        (5.0, 199.0, Some(at)),
        (6.0, 50.0, None),
        (80.0, 50.0, None),
        (0.0, 201.0, None),
    ] {
        let mut s = Stick::default();
        s.press(THUMB, at, 100.0, 1000.0);
        s.moved(THUMB, [at[0] + furthest, at[1]]);
        s.moved(THUMB, at);
        let now = 1000.0 + held_ms;
        assert_eq!(s.tap(THUMB, 2.0, now), want, "{furthest} {held_ms}");
        assert_eq!(s.tap(Finger::Touch(2), 2.0, now), None);
        s.release(THUMB, true, now);
        assert_eq!(s.tap(THUMB, 2.0, now), None);
    }
}
