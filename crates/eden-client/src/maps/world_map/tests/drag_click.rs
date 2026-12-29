//! **Drag sign** and **Click-to-zoom-out**.

use crate::maps::transform::Rect4u;

use super::super::ViewState;
use super::{FRAME, Fixture};

/// Seed the last mouse position, then start a drag with button 2.
fn start_drag(view: &mut super::WorldMapView, fx: &Fixture, at: [f32; 2]) {
    view.mouse_move(at, 0, &fx.inputs());
    view.mouse_down(2, at, true);
    assert_eq!(view.state(), ViewState::DragScrolling);
}

/// At `t = 1` a cursor move of `+d` frame units in `x` moves `focus.x` by
/// `−d`; `+d` in frame `y` (up) moves `focus.y` by `+d` (world-map `y`
/// points down). **The map follows the cursor.**
/// Fails when `cur` and `last` are swapped in the drag.
#[test]
fn drag_moves_the_focus_against_the_cursor() {
    let fx = Fixture::new();
    let mut view = fx.open();
    assert_eq!(view.state(), ViewState::ZoomedIn);
    assert_eq!(view.blend(), 1.0);
    let before = view.focus();

    start_drag(&mut view, &fx, [400.0, 200.0]);
    let d = 16.0;
    view.mouse_move([400.0 + d, 200.0], 4, &fx.inputs());
    let after_x = view.focus();
    assert!(
        (after_x.x - (before.x - d)).abs() < 1e-3,
        "x: {} → {}",
        before.x,
        after_x.x
    );
    assert!((after_x.y - before.y).abs() < 1e-3);

    view.mouse_move([400.0 + d, 200.0 + d], 4, &fx.inputs());
    let after_y = view.focus();
    assert!(
        (after_y.y - (before.y + d)).abs() < 1e-3,
        "y: {} → {}",
        before.y,
        after_y.y
    );
}

/// The gamepad stick to the right moves the view right (`focus.x` up), up
/// moves it up (`focus.y` down, world-map `y` points down), and without the
/// gamepad cursor's bit neither does anything. Fails if one axis is swapped
/// or loses its gate.
#[test]
fn the_stick_moves_the_focus_with_it() {
    let fx = Fixture::new();
    let mut view = fx.open();
    let before = view.focus();
    view.wheel(16.0, 0, &fx.inputs());
    view.wheel_horizontal(16.0, 0, &fx.inputs());
    assert_eq!(view.focus(), before);
    view.wheel_horizontal(16.0, 2, &fx.inputs());
    let right = view.focus();
    assert!((right.x - (before.x + 16.0)).abs() < 1e-3, "{right:?}");
    assert!((right.y - before.y).abs() < 1e-3, "{right:?}");
    view.wheel(16.0, 2, &fx.inputs());
    let up = view.focus();
    assert!((up.x - right.x).abs() < 1e-3, "{up:?}");
    assert!((up.y - (right.y - 16.0)).abs() < 1e-3, "{up:?}");
}

/// The move that starts a button-0 drag already scrolls, and the drag ends in `ZoomedIn` only
/// when neither button 0 nor 2 is held.
#[test]
fn the_move_that_starts_a_drag_also_scrolls() {
    let fx = Fixture::new();
    let mut view = fx.open();
    let before = view.focus();
    view.mouse_move([400.0, 200.0], 0, &fx.inputs());
    view.mouse_down(0, [400.0, 200.0], true);
    view.mouse_move([410.0, 200.0], 1, &fx.inputs());
    assert_eq!(view.state(), ViewState::DragScrolling);
    assert!((view.focus().x - (before.x - 10.0)).abs() < 1e-3);
    view.mouse_up(4);
    assert_eq!(
        view.state(),
        ViewState::DragScrolling,
        "button 2 still held"
    );
    view.mouse_up(2);
    assert_eq!(
        view.state(),
        ViewState::ZoomedIn,
        "button 1 is not in 0b101"
    );
}

/// Adversarial: a drag into the clamp on a degenerate (inverted) rect —
/// the upper bound wins (the focus clamp). Synthetic bounds
/// whose `x1 < x0`, so the `u32` span wraps and the clamp runs with
/// `lo + W/2 > hi − W/2`.
#[test]
fn a_drag_into_the_clamp_on_a_degenerate_rect_keeps_the_upper_bound() {
    let mut fx = Fixture::new();
    fx.bounds = Rect4u {
        x0: 5000,
        y0: 0,
        x1: 1000,
        y1: 9216,
    };
    let mut view = fx.open();
    let upper = 1000.0 - FRAME[0] * 0.5;
    assert_eq!(view.focus().x, upper);
    start_drag(&mut view, &fx, [400.0, 200.0]);
    for x in [300.0, 600.0, 100.0] {
        view.mouse_move([x, 200.0], 4, &fx.inputs());
        assert_eq!(view.focus().x, upper, "the upper bound wins");
        assert_ne!(view.focus().x, 5000.0 + FRAME[0] * 0.5);
    }
}

/// A press then a release without a 3-unit move still zooms out, 0.2 s after the press.
/// Fails when a release cancels the timer.
#[test]
fn a_click_zooms_out_after_the_timer_even_when_released() {
    let fx = Fixture::new();
    let mut view = fx.open();
    view.mouse_move([100.0, 100.0], 0, &fx.inputs());
    view.mouse_down(0, [100.0, 100.0], true);
    view.mouse_up(0);
    view.advance(0.1, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomedIn, "0.1 s: not yet");
    view.advance(0.1, &fx.inputs());
    assert_eq!(
        view.state(),
        ViewState::ZoomingOut,
        "0.2 s: elapsed >= interval"
    );
    for _ in 0..10 {
        view.advance(0.05, &fx.inputs());
    }
    assert_eq!(view.state(), ViewState::ZoomedOut);
    assert_eq!(view.blend(), 0.0);
}

/// Boundary: a move of exactly 3 units cancels, 2.9 does not; the diagonal
/// move adds `dy² + dx²`, so `(2.1, 2.2)` is `9.25 >= 9`.
#[test]
fn the_drag_threshold_is_three_units_by_the_squared_distance() {
    for (dx, dy, state) in [
        (3.0_f32, 0.0_f32, ViewState::DragScrolling),
        (2.9, 0.0, ViewState::ZoomingOut),
        (2.1, 2.2, ViewState::DragScrolling),
    ] {
        let fx = Fixture::new();
        let mut view = fx.open();
        view.mouse_move([100.0, 100.0], 0, &fx.inputs());
        view.mouse_down(0, [100.0, 100.0], true);
        view.mouse_move([100.0 + dx, 100.0 + dy], 1, &fx.inputs());
        view.advance(0.3, &fx.inputs());
        assert_eq!(view.state(), state, "({dx}, {dy})");
    }
}

/// Adversarial: no timer when the click gate is set, or on a
/// continent that does not zoom (world 1, bounds
/// `286, 190, 1536, 1440`).
#[test]
fn no_click_zoom_out_when_gated_or_not_zoomable() {
    let fx = Fixture::new();
    let mut view = fx.open();
    view.mouse_down(0, [100.0, 100.0], false);
    view.advance(0.5, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomedIn);

    let mut fx = Fixture::new();
    fx.world = 1;
    fx.bounds = Rect4u {
        x0: 286,
        y0: 190,
        x1: 1536,
        y1: 1440,
    };
    let mut view = fx.open();
    assert!(!view.zoomable());
    view.mouse_down(0, [100.0, 100.0], true);
    view.advance(0.5, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomedIn);
}

/// Two presses arm two timers; the second fires in `ZoomingOut` and does nothing.
#[test]
fn a_second_press_is_a_second_timer() {
    let fx = Fixture::new();
    let mut view = fx.open();
    view.mouse_down(0, [100.0, 100.0], true);
    view.advance(0.1, &fx.inputs());
    view.mouse_down(0, [100.0, 100.0], true);
    view.advance(0.1, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingOut);
    let p = view.progress();
    view.advance(0.1, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingOut);
    assert!(view.progress() > p);
    assert_eq!(view.timers, []);
}
