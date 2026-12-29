#![allow(clippy::arithmetic_side_effects, reason = "fixture counters")]
use super::{Cursor, CursorHost, CursorParams, Flick, snaps};

const SIZE: [f32; 2] = [1000.0, 800.0];
const STILL: [f32; 2] = [0.0, 0.0];

/// A host whose flicks land or not, whose snap goes to `snap_to`.
#[derive(Default)]
struct Host {
    lands: bool,
    flicks: Vec<Flick>,
    snap_to: Option<[f32; 2]>,
    snaps: u32,
}

impl CursorHost for Host {
    fn flick(&mut self, dir: Flick) -> bool {
        self.flicks.push(dir);
        self.lands
    }
    fn snap(&mut self) -> Option<[f32; 2]> {
        self.snaps += 1;
        self.snap_to
    }
}

fn cursor(accel: f32) -> Cursor {
    Cursor::new(
        [500.0, 400.0],
        CursorParams {
            max_speed: 1.0,
            accel,
            dead_zone: [0.1, 0.1],
        },
    )
}

/// Full deflection moves
/// `max·dt` px a frame, half deflection past the dead zone moves by the cube
/// of its scaled magnitude; inside the dead zone nothing; the cursor stops
/// at the root's edge; the right stick scrolls `1.2·dt·stick`. Fails on: A
/// linear speed, the dead zone not rescaled, or no clamp.
#[test]
fn the_cursor_moves_by_the_cube_of_the_stick() {
    let mut host = Host::default();
    let mut c = cursor(0.0);
    let step = c.update(10.0, [[1.0, 0.0], STILL], SIZE, None, &mut host);
    let moved = step.moved.expect("moved");
    assert!((moved[0] - 510.0).abs() < 1e-3, "{moved:?}");
    let mut c = cursor(0.0);
    let half = c.update(10.0, [[0.55, 0.0], STILL], SIZE, None, &mut host);
    // (0.55 − 0.1) / 0.9 = 0.5 → 0.125·dt px.
    assert!((half.moved.expect("moved")[0] - 501.25).abs() < 1e-3);
    let mut c = cursor(0.0);
    assert_eq!(
        c.update(10.0, [[0.05, 0.0], STILL], SIZE, None, &mut host)
            .moved,
        None
    );
    let mut c = cursor(0.0);
    let far = c.update(10_000.0, [[0.0, 1.0], STILL], SIZE, None, &mut host);
    assert_eq!(
        far.moved,
        Some([500.0, 0.0]),
        "stick up: clamped at the top"
    );
    let scroll = c.update(10.0, [STILL, [0.0, 0.5]], SIZE, None, &mut host);
    assert_eq!(scroll.scroll, Some([0.0, 6.0]));
}

/// With an acceleration the speed rises by at most `accel·dt` per frame
/// and drops at once when the stick lets go. Fails on: No ramp, or a ramp down.
#[test]
fn an_acceleration_ramps_the_speed_up_only() {
    let mut host = Host::default();
    let mut c = cursor(10.0);
    let first = c.update(10.0, [[1.0, 0.0], STILL], SIZE, None, &mut host);
    // 0 + 10·0.01 = 0.1 px/ms → 1 px.
    assert!((first.moved.expect("moved")[0] - 501.0).abs() < 1e-3);
    assert_eq!(
        c.update(10.0, [STILL, STILL], SIZE, None, &mut host).moved,
        None
    );
    let again = c.update(10.0, [[1.0, 0.0], STILL], SIZE, None, &mut host);
    assert!(
        (again.moved.expect("moved")[0] - 502.0).abs() < 1e-3,
        "restarts from 0"
    );
}

/// A quick push past 0.8 and release inside 0.3 s over the same frame is a
/// flick the stick's way (a landed flick ends the frame); a slow push is
/// not; a release over a new frame asks for a snap. Fails on: A slow push
/// flicking, the direction from the wrong axis, or no snap request.
#[test]
fn a_quick_push_flicks_and_a_new_hover_snaps() {
    let mut host = Host {
        lands: true,
        ..Host::default()
    };
    let mut c = cursor(0.0);
    for _ in 0..5 {
        let _ = c.update(16.0, [[-1.0, 0.2], STILL], SIZE, Some(7), &mut host);
    }
    let release = c.update(100.0, [STILL, STILL], SIZE, Some(7), &mut host);
    assert_eq!(host.flicks, [Flick::Left]);
    assert_eq!(release.moved, None, "a landed flick ends the frame");

    let mut host = Host::default();
    let mut c = cursor(0.0);
    for _ in 0..30 {
        let _ = c.update(16.0, [[0.0, 1.0], STILL], SIZE, Some(7), &mut host);
    }
    let _ = c.update(100.0, [STILL, STILL], SIZE, Some(7), &mut host);
    assert!(host.flicks.is_empty(), "0.48 s: too slow");

    let mut host = Host {
        snap_to: Some([10.0, 20.0]),
        ..Host::default()
    };
    let mut c = cursor(0.0);
    for _ in 0..30 {
        let _ = c.update(16.0, [[0.3, 0.0], STILL], SIZE, Some(1), &mut host);
    }
    let release = c.update(100.0, [STILL, STILL], SIZE, Some(2), &mut host);
    assert_eq!((host.snaps, release.moved), (1, Some([10.0, 20.0])));
    assert!(snaps(9_999.0, 0x10) && !snaps(10_001.0, 0x11) && !snaps(100.0, 0x2));
}
