//! The compass rotation tests: assertion and adversarial input.

#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "tests: exact f32 results are the assertion"
)]

use super::*;
use crate::maps::transform::CAMERA_MIN_LEN_SQ;
use eden_compat::table_math::table_inv_sqrt;

fn pos(x: f32, y: f32) -> GamePos {
    GamePos { x, y }
}

fn input(camera: [f32; 2], locked: bool) -> CompassInput {
    CompassInput {
        dt: 0.016,
        camera,
        viewpoint_agent: Some(pos(10.0, 20.0)),
        viewpoint_marker: None,
        rotation_locked: locked,
        observer: false,
    }
}

const X_FIXED: f32 = 0.01;

fn len_sq(y: f32) -> f32 {
    y * y + X_FIXED * X_FIXED
}

/// A camera `y` (with `x = X_FIXED`) whose client `len²` is exactly
/// `0.001f32`, found by walking the ulps of `y` around the real root.
fn exact_threshold_y() -> f32 {
    let start = (CAMERA_MIN_LEN_SQ - X_FIXED * X_FIXED).sqrt().to_bits();
    (start - 4096..start + 4096)
        .map(f32::from_bits)
        .find(|y| len_sq(*y) == CAMERA_MIN_LEN_SQ)
        .expect("some y gives len² == 0.001f32 exactly")
}

#[test]
fn basis_follows_pref() {
    let mut s = CompassState::default();
    let unlocked = s.update(&input([3.0, 4.0], false));
    let k = table_inv_sqrt(25.0);
    assert_eq!((unlocked.x, unlocked.y), (3.0 * k, k * 4.0));
    let locked = s.update(&input([3.0, 4.0], true));
    assert_eq!((locked.x, locked.y), (0.0, 1.0));
    // Locking does not clobber the kept facing.
    assert_eq!((s.facing.x, s.facing.y), (3.0 * k, k * 4.0));
}

#[test]
fn threshold_is_strictly_greater() {
    let y = exact_threshold_y();
    let mut s = CompassState::default();
    let before = s.update(&input([0.0, 3.0], false));
    // len² == 0.001 exactly: rejected (`>`, not `>=`).
    assert_eq!(len_sq(y), CAMERA_MIN_LEN_SQ);
    assert_eq!(
        s.update(&input([X_FIXED, y], false)),
        before,
        "len² == 0.001 must keep the last facing"
    );
    // Just below: rejected.
    let mut below = y;
    while len_sq(below) >= CAMERA_MIN_LEN_SQ {
        below = f32::from_bits(below.to_bits() - 1);
    }
    assert!(len_sq(below) < CAMERA_MIN_LEN_SQ);
    assert_eq!(s.update(&input([X_FIXED, below], false)), before);
    // Just above: accepted.
    let mut above = y;
    while len_sq(above) <= CAMERA_MIN_LEN_SQ {
        above = f32::from_bits(above.to_bits() + 1);
    }
    assert!(len_sq(above) > CAMERA_MIN_LEN_SQ);
    let moved = s.update(&input([X_FIXED, above], false));
    assert_ne!(moved, before);
    assert!(moved.y > 0.9);
}

#[test]
fn origin_prefers_agent_then_marker_then_previous() {
    let mut s = CompassState::default();
    let mut i = input([0.0, 1.0], false);
    i.viewpoint_marker = Some(pos(5.0, 5.0));
    s.update(&i);
    assert_eq!(s.origin, pos(10.0, 20.0), "agent wins over marker");
    i.viewpoint_agent = None;
    s.update(&i);
    assert_eq!(s.origin, pos(5.0, 5.0), "marker when no agent");
    i.viewpoint_marker = None;
    s.update(&i);
    assert_eq!(s.origin, pos(5.0, 5.0), "previous when neither");
}

#[test]
fn non_observer_snaps_observer_springs() {
    let mut snap = CompassState::default();
    snap.update(&input([0.0, 1.0], false));
    assert_eq!(snap.origin, pos(10.0, 20.0));

    let mut obs = CompassState::default();
    let mut i = input([0.0, 1.0], false);
    i.observer = true;
    obs.update(&i);
    assert_ne!(obs.origin, pos(10.0, 20.0), "one frame does not arrive");
    assert!(obs.origin.x > 0.0 && obs.origin.x < 10.0);
    assert!(obs.origin.y > 0.0 && obs.origin.y < 20.0);
    for _ in 0..2000 {
        obs.update(&i);
    }
    assert!((obs.origin.x - 10.0).abs() < 1e-3);
    assert!((obs.origin.y - 20.0).abs() < 1e-3);
}

/// The client's series written out for one axis from rest, independently
/// of `ObserverSpring::step`'s loop.
fn series_one_axis(dt: f32, cur: f32, target: f32) -> (f32, f32) {
    let k = 2.0_f32 / 0.5;
    let x = dt * k;
    let d = 1.0_f32 / (1.0 + x * (1.0 + x * (0.5 + x * 0.166_666_67)));
    let delta = cur - target;
    let tmp = dt * (0.0 + k * delta);
    (d * (delta + tmp) + target, d * (0.0 - k * tmp))
}

#[test]
fn spring_uses_the_series_not_expf() {
    let (dt, target) = (0.1_f32, 100.0_f32);
    let mut sp = ObserverSpring::new(pos(0.0, 0.0));
    sp.step(dt, pos(target, target));
    let (cur, vel) = series_one_axis(dt, 0.0, target);
    assert_eq!(sp.cur, [cur, cur]);
    assert_eq!(sp.vel, [vel, vel]);

    // Guard: expf gives different bits, so the equality above discriminates.
    let x = dt * 4.0;
    let d_exp = (-x).exp();
    let delta = -target;
    let tmp = dt * (4.0 * delta);
    let cur_exp = d_exp * (delta + tmp) + target;
    assert_ne!(cur_exp.to_bits(), cur.to_bits());
}

#[test]
fn spring_is_stable_at_rest_on_target() {
    let mut sp = ObserverSpring::new(pos(7.0, -3.0));
    sp.step(0.016, pos(7.0, -3.0));
    assert_eq!(sp.cur, [7.0, -3.0]);
    assert_eq!(sp.vel, [0.0, 0.0]);
}

#[test]
fn arrow_iff_locked_and_agent() {
    assert!(arrow_shown(true, true));
    assert!(!arrow_shown(false, true));
    assert!(!arrow_shown(true, false));
    assert!(!arrow_shown(false, false));
    // The viewpoint is dropped from the dots iff the arrow is shown.
    for locked in [false, true] {
        for exists in [false, true] {
            assert_eq!(
                viewpoint_in_dots(locked, exists),
                !(locked && exists),
                "locked={locked} exists={exists}"
            );
        }
    }
    let f = CompassFacing { x: 0.6, y: 0.8 };
    let o = pos(0.0, 0.0);
    let args = |locked, agent| {
        facing_arrow(
            locked,
            agent,
            o,
            CompassBasis::LOCKED,
            f,
            [245.0, 269.5],
            false,
        )
    };
    assert!(args(true, Some(o)).is_some());
    assert!(args(false, Some(o)).is_none(), "unlocked: hidden");
    assert!(args(true, None).is_none());
}

#[test]
fn arrow_orientation_uses_raw_facing_and_scale() {
    let f = CompassFacing { x: 0.6, y: 0.8 };
    // Locked basis is (0,1) but the arrow must carry the raw facing.
    let a = facing_arrow(
        true,
        Some(pos(0.0, 0.0)),
        pos(0.0, 0.0),
        CompassBasis::LOCKED,
        f,
        [245.0, 269.5],
        false,
    )
    .expect("shown");
    assert_eq!(a.u, [0.8, 0.6]);
    assert_eq!(a.v, [-0.6, 0.8]);
    assert_eq!(a.scale, 245.0_f32 * 0.6 / 256.0);
    assert_eq!(a.texture, 23_867);
    assert_eq!(a.position, Some(CompassCanvas { u: 0.5, v: 0.5 }));
    let obs = facing_arrow(
        true,
        Some(pos(0.0, 0.0)),
        pos(0.0, 0.0),
        CompassBasis::LOCKED,
        f,
        [300.0, 245.0],
        true,
    )
    .expect("shown");
    assert_eq!(obs.texture, 158_487);
    assert_eq!(obs.scale, 245.0_f32 * 0.6 / 256.0, "min(w, h)");
}

#[test]
fn rose_transform_matrices() {
    let b = CompassBasis { x: 0.6, y: 0.8 };
    let r = rose_transform(b);
    assert_eq!(r.u, [0.8, 0.6, 0.0, 0.5]);
    assert_eq!(r.v, [0.6, -0.8, 0.0, 0.5]);
    assert_eq!(r.scale, 0.5);
    // The north-up constant is the same function at (0, 1).
    assert_eq!(rose_transform(CompassBasis::LOCKED), ROSE_NORTH_UP);
}
