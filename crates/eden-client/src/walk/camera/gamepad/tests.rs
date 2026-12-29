use super::{
    DISTANCE_DEFAULT, DISTANCE_MODE4, GamepadWalkInput, RATE_BLEND_IN, RATE_FOLLOW, RATE_TRACK,
    gamepad_walk_goal, look_delta, stick_direction,
};

fn input() -> GamepadWalkInput {
    GamepadWalkInput {
        position: [100.0, 200.0, -50.0],
        facing: [0.0, 1.0],
        height: 100.0,
        tracked: None,
        mode_ahead: false,
        mode_raised: false,
        blending: false,
        camera_yaw: 0.25,
        current_yaw: 0.0,
        latched: false,
        special: false,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// The right stick looks by
/// `dt·axis·1600`, y negated unless the invert pref; centred, nothing. The
/// left stick's direction is its unit vector.
#[test]
fn the_right_stick_looks_like_the_mouse() {
    assert_eq!(look_delta([0.0, 0.0], 0.016, false), None);
    let d = look_delta([0.5, 0.25], 0.01, false).expect("moved");
    assert!(close(d[0], 8.0) && close(d[1], -4.0), "{d:?}");
    let d = look_delta([0.5, 0.25], 0.01, true).expect("moved");
    assert!(close(d[1], 4.0), "inverted: {d:?}");
    let u = stick_direction([3.0, 4.0]).expect("non-zero");
    assert!(close(u[0], 0.6) && close(u[1], 0.8));
    assert_eq!(stick_direction([0.0, 0.0]), None);
}

/// The walk camera: by default the pivot is 0.92 of the height up (−Z) and
/// the yaw follows the facing at 0.7; a tracked agent turns it to face that
/// agent at 3.0; the ahead mode puts the pivot 150 ahead and 180 up with the
/// `{550, 400}` pair; blending in takes the camera's own yaw once at 8.0 and
/// then keeps it; the current yaw is unwrapped toward a far goal.
#[test]
fn the_walk_camera_follows_tracks_and_blends_in() {
    let g = gamepad_walk_goal(&input());
    assert!(close(g.pivot[2], -50.0 - 92.0), "{g:?}");
    assert!(close(g.yaw.expect("goal"), std::f32::consts::FRAC_PI_2));
    assert!(close(g.rate, RATE_FOLLOW) && g.distance == DISTANCE_DEFAULT && !g.latched);

    let tracked = gamepad_walk_goal(&GamepadWalkInput {
        tracked: Some([200.0, 200.0, 0.0]),
        ..input()
    });
    assert!(close(tracked.yaw.expect("goal"), 0.0) && close(tracked.rate, RATE_TRACK));

    let ahead = gamepad_walk_goal(&GamepadWalkInput {
        mode_ahead: true,
        ..input()
    });
    assert!(close(ahead.pivot[1], 350.0) && close(ahead.pivot[2], -230.0));
    assert_eq!(ahead.distance, DISTANCE_MODE4);

    let first = gamepad_walk_goal(&GamepadWalkInput {
        blending: true,
        ..input()
    });
    assert_eq!((first.yaw, first.current_yaw), (Some(0.25), 0.25));
    assert!(first.latched && close(first.rate, RATE_BLEND_IN));
    let next = gamepad_walk_goal(&GamepadWalkInput {
        blending: true,
        latched: true,
        current_yaw: 0.3,
        ..input()
    });
    assert_eq!((next.yaw, next.current_yaw), (None, 0.3));

    let far = gamepad_walk_goal(&GamepadWalkInput {
        current_yaw: -3.0,
        ..input()
    });
    assert!(
        close(far.current_yaw, -3.0 + std::f32::consts::TAU),
        "{far:?}"
    );
}
