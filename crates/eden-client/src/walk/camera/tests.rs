//! The follow camera.

#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "tests; exact where the client is exact"
)]

use std::f32::consts::FRAC_PI_2;

use super::{
    DesiredDirection, FollowCamera, FollowTarget, LOOK_RAD_PER_UNIT, MAX_DISTANCE, MIN_DISTANCE,
    START_DISTANCE, WHEEL_STEP,
};
use crate::world::agent::cos_sin;

/// 60 frames per second.
const DT: f32 = 1.0 / 60.0;
/// The client's fov, unused by the rig's pose.
const FOV: f32 = 0.862_931_4;
/// How close an angle must be, rad.
const CLOSE: f32 = 1e-4;
/// Frames enough for every ease here to settle.
const SETTLE: usize = 600;
const EAST: [f32; 2] = [1.0, 0.0];

/// The player's desired direction, standing in for the walk.
#[derive(Default)]
pub(super) struct Player(pub(super) Option<[f32; 2]>);

impl DesiredDirection for Player {
    fn desired(&self) -> Option<[f32; 2]> {
        self.0
    }
    fn set_desired(&mut self, dir: [f32; 2]) {
        self.0 = Some(dir);
    }
}

fn agent(facing: [f32; 2]) -> FollowTarget {
    FollowTarget {
        position: [1000.0, 2000.0, -100.0],
        facing,
        height: 100.0,
        low: false,
        dead: false,
    }
}

fn angle([x, y]: [f32; 2]) -> f32 {
    y.atan2(x)
}

fn settle(camera: &mut FollowCamera, facing: [f32; 2], player: &mut Player) {
    for _ in 0..SETTLE {
        camera.advance(DT, Some(&agent(facing)), player);
    }
}

/// The first frame takes the agent's facing: the camera sits behind it and the
/// camera vector points the way it faces, so the walk seeds east.
#[test]
fn the_camera_starts_behind_the_agent() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player::default();
    assert!(!camera.advance(DT, None, &mut player), "no agent: no pose");
    settle(&mut camera, EAST, &mut player);
    let [x, y] = camera.walk_seed();
    assert!(angle([x, y]).abs() < CLOSE, "{x} {y}");
    let (eye, look, _) = camera.get();
    assert!(eye[0] < look[0], "the eye is west of the target");
    assert!(eye[2] < look[2], "and above it (-Z up)");
    assert!(look[2] <= super::FLOOR_Z);
}

/// A mouse look before the camera's first frame has no yaw to turn: the
/// first frame still seeds it from the agent's facing, and neither the yaw,
/// the eye nor the player's desired direction is ever NaN. **Fails if** a
/// look before the first frame turns the unset yaw again.
#[test]
fn a_mouse_look_before_the_first_frame_leaves_the_yaw_finite() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player::default();
    camera.on_mouse_look([100.0, 0.0], &mut player);
    assert!(
        player
            .desired()
            .is_none_or(|d| d.iter().all(|c| c.is_finite())),
        "desired {:?}",
        player.desired()
    );
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert!(camera.yaw().is_finite(), "yaw {}", camera.yaw());
    assert!(camera.get().0.iter().all(|c| c.is_finite()), "eye");
    settle(&mut camera, EAST, &mut player);
    assert!(angle(camera.walk_seed()).abs() < CLOSE, "seeded east");
}

/// Walking, the yaw follows the desired direction; when the
/// walk stops the standing camera keeps it, so the next walk seeds the way
/// the player last went — not back east.
#[test]
fn the_walk_turns_the_camera_and_it_stays_when_the_walk_stops() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    camera.set_walking(true, player.desired());
    assert!(camera.walking());
    let north = cos_sin(FRAC_PI_2);
    player.set_desired(north);
    settle(&mut camera, north, &mut player);
    let walking = camera.walk_seed();
    assert!(
        (angle(walking) - FRAC_PI_2).abs() < CLOSE,
        "walking: {walking:?}"
    );
    camera.set_walking(false, player.desired());
    assert!(!camera.walking());
    settle(&mut camera, north, &mut player);
    let seed = camera.walk_seed();
    assert!((angle(seed) - FRAC_PI_2).abs() < CLOSE, "{seed:?}");
}

/// Walking eases the yaw at rate 8: one frame closes `8/60` of the turn.
#[test]
fn the_walking_yaw_eases_at_rate_eight() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    camera.set_walking(true, player.desired());
    player.set_desired(cos_sin(FRAC_PI_2));
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    let want = FRAC_PI_2 * (super::WALKING_RATE * DT);
    assert!((camera.yaw() - want).abs() < CLOSE, "{}", camera.yaw());
}

/// Mouse look turns the camera AT ONCE and makes its yaw the player's
/// desired direction; a later keyboard walk seeds from it.
#[test]
fn mouse_look_turns_at_once_and_sets_the_desired_direction() {
    const DX: f32 = 100.0;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    camera.on_mouse_look([DX, 0.0], &mut player);
    let want = -DX * LOOK_RAD_PER_UNIT;
    assert!(
        (camera.yaw() - want).abs() < CLOSE,
        "instant: {}",
        camera.yaw()
    );
    let desired = player.desired().expect("set");
    assert!((angle(desired) - want).abs() < CLOSE);
}

/// The wheel moves the distance at once, clamped to `[25, 900]`.
#[test]
fn the_wheel_zooms_at_once_within_the_limits() {
    const NOTCHES_IN: f32 = 1.0;
    const MANY: f32 = 100.0;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    camera.on_mouse_wheel(NOTCHES_IN, &mut player);
    assert_eq!(camera.distance(), START_DISTANCE - WHEEL_STEP);
    camera.on_mouse_wheel(MANY, &mut player);
    assert_eq!(camera.distance(), MIN_DISTANCE);
    // A target of exactly 25 enters first person
    // (the standing controller's wheel), where a wheel-out only
    // counts toward leaving it; the distance does not move.
    assert!(camera.first_person());
    camera.on_mouse_wheel(-MANY, &mut player);
    assert_eq!(camera.distance(), MIN_DISTANCE);
    let mut far = FollowCamera::new(FOV);
    far.on_mouse_wheel(-MANY, &mut player);
    assert_eq!(far.distance(), MAX_DISTANCE);
}

/// OURS: the middle-button zoom drag counts `dy` in window heights, so a small
/// drag is a small change (the client's per-pixel 750 would jump to a limit):
/// from 400, a 10-pixel drag down in a 1000-pixel window zooms out `0.01 · 750
/// = 7.5`; up, in by `7.5 · s`, `s = (400
/// − 25) / 375 = 1`; a whole-height drag clamps at either limit; near the
/// near limit the zoom in slows to `0.2` of its rate.
#[test]
fn a_middle_drag_zooms_smoothly_within_the_limits() {
    use super::{ZOOM_DRAG_SCALE, ZOOM_DRAG_SLOW_MIN};
    /// The window height and a small drag, device pixels.
    const HEIGHT: f32 = 1000.0;
    const SMALL: f32 = 10.0;
    let step = SMALL / HEIGHT * ZOOM_DRAG_SCALE;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    // Frame space is y up: a drag down is a negative `dy`, zooming out.
    camera.on_mouse_zoom(-SMALL, HEIGHT, &mut player);
    assert_eq!(camera.distance(), START_DISTANCE + step);
    camera.on_mouse_zoom(SMALL, HEIGHT, &mut player);
    assert_eq!(camera.distance(), START_DISTANCE + step - step);
    camera.on_mouse_zoom(-2.0 * HEIGHT, HEIGHT, &mut player);
    assert_eq!(camera.distance(), MAX_DISTANCE);
    camera.on_mouse_zoom(2.0 * HEIGHT, HEIGHT, &mut player);
    assert_eq!(camera.distance(), MIN_DISTANCE);
    // At the near limit `s` is its floor: in by a fifth of the step (none
    // left to go: clamped), out by the whole step.
    camera.on_mouse_zoom(-SMALL, HEIGHT, &mut player);
    assert_eq!(camera.distance(), MIN_DISTANCE + step);
    let near = camera.distance();
    camera.on_mouse_zoom(SMALL, HEIGHT, &mut player);
    let slowed = near - camera.distance();
    assert!(
        (slowed - step * ZOOM_DRAG_SLOW_MIN).abs() < 1e-4,
        "slowed to {slowed}"
    );
}

/// The zoom drag's `dy` is the look's: inverted under the camera's invert
/// (the mouse look negates it first), and it sets the desired
/// direction to the yaw as the look does.
#[test]
fn the_zoom_drag_follows_the_inversion_and_sets_the_desired_direction() {
    const HEIGHT: f32 = 1000.0;
    const SMALL: f32 = 10.0;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    let before = camera.distance();
    player.0 = None;
    camera.set_invert(true);
    camera.on_mouse_zoom(-SMALL, HEIGHT, &mut player);
    assert!(camera.distance() < before, "inverted: a drag down zooms in");
    let desired = player.desired().expect("the yaw is the desired direction");
    assert!(angle(desired).abs() < CLOSE, "east: {desired:?}");
}

/// The client's `min`/`max`
/// with NaN: `min(a, b)` is `b` unless `b > a`, so a NaN
/// `b` is NaN and a NaN `a` gives `b`; `max(a, b)` is `a` only when `b < a`,
/// the same arms.
#[test]
fn the_clients_min_and_max_take_b_when_unordered() {
    use super::{client_max, client_min};
    assert_eq!(client_min(1.0, 2.0), 1.0);
    assert_eq!(client_min(2.0, 1.0), 1.0);
    assert!(client_min(1.0, f32::NAN).is_nan(), "NaN b");
    assert_eq!(client_min(f32::NAN, 1.0), 1.0, "NaN a");
    assert_eq!(client_max(1.0, 2.0), 2.0);
    assert_eq!(client_max(2.0, 1.0), 2.0);
    assert!(client_max(1.0, f32::NAN).is_nan(), "NaN b");
    assert_eq!(client_max(f32::NAN, 1.0), 1.0, "NaN a");
}

/// Add distance clamps `<= max` else max, so a NaN
/// target is the max; and the zoom drag treats only
/// an exact zero `dy` as no drag, so a NaN
/// `dy` goes on (`s = 1`, unordered) and ends at the max distance.
#[test]
fn a_nan_zoom_ends_at_the_max_distance() {
    let mut camera = FollowCamera::new(FOV);
    camera.add_distance(f32::NAN);
    assert_eq!(camera.distance(), MAX_DISTANCE, "AddDistance(NaN)");

    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    assert_eq!(camera.distance(), START_DISTANCE);
    camera.on_mouse_zoom(f32::NAN, 1000.0, &mut player);
    assert_eq!(camera.distance(), MAX_DISTANCE, "a NaN dy");
    assert_eq!(camera.since_zoom, 0.0, "a zoom");
}

/// The zoom drag restarts the zoom clock (which the never-zoomed walking creep
/// reads), and as the mouse look the standing controller first takes the yaw
/// target as the yaw at the mouse.
#[test]
fn the_zoom_drag_resets_the_zoom_clock_and_takes_the_yaw() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    assert_eq!(camera.since_zoom, f32::INFINITY, "never zoomed");
    assert_eq!(camera.yaw_at_mouse, f32::INFINITY, "no mouse yet");
    assert!(camera.yaw_target.is_finite());
    camera.on_mouse_zoom(-10.0, 1000.0, &mut player);
    assert_eq!(camera.since_zoom, 0.0);
    assert_eq!(camera.yaw_at_mouse, camera.yaw_target);
}

/// Standing after a keyboard turn (the keyboard look most recent), the
/// standing controller hands the eased body facing to the desired direction
/// once the camera is aligned.
#[test]
fn standing_after_a_keyboard_turn_the_body_facing_becomes_the_desired_direction() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    camera.on_keyboard_look();
    let body = cos_sin(0.3);
    camera.advance(DT, Some(&agent(body)), &mut player);
    assert_eq!(player.desired(), Some(body));
}

/// Eden-only: with smoothing off one frame lands every value on its
/// target.
#[test]
fn smoothing_off_lands_on_the_targets_at_once() {
    let mut camera = FollowCamera::new(FOV);
    camera.set_smoothing(false);
    let mut player = Player(Some(EAST));
    // Past the first 0.25 s in the map, when the walk may turn it.
    settle(&mut camera, EAST, &mut player);
    camera.set_walking(true, player.desired());
    player.set_desired(cos_sin(FRAC_PI_2));
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert!((camera.yaw() - FRAC_PI_2).abs() < CLOSE, "{}", camera.yaw());
}

/// The debug controller's speed rule: up by
/// `dt·1750·k` to `5000·k` while held, down by `dt·3500·k` to `50·k`, and a
/// NaN speed stays NaN (one ordered compare each).
#[test]
fn the_debug_speed_rule() {
    use super::{DEBUG_MAX_SPEED, DEBUG_MIN_SPEED, debug_speed};
    const SECOND: f32 = 1.0;
    const HALF: f32 = 0.5;
    assert_eq!(
        debug_speed(DEBUG_MIN_SPEED, true, DT, 1.0),
        DT * 1750.0 + 50.0
    );
    assert_eq!(debug_speed(4_990.0, true, SECOND, 1.0), DEBUG_MAX_SPEED);
    assert_eq!(
        debug_speed(4_990.0, true, SECOND, HALF),
        DEBUG_MAX_SPEED * HALF
    );
    assert_eq!(debug_speed(100.0, false, SECOND, 1.0), DEBUG_MIN_SPEED);
    assert!(debug_speed(f32::NAN, true, DT, 1.0).is_nan());
    assert!(debug_speed(f32::NAN, false, DT, 1.0).is_nan());
}

/// The debug camera (mode 2) outranks the walk; its keys turn the view at
/// once and fly the look-at point along the view; leaving it returns to the
/// controller the walk picks, with its flags cleared.
#[test]
fn the_debug_camera_flies_the_point_and_outranks_the_walk() {
    use crate::keybinds::game_keys::debug_bits as bit;
    const FLY_FRAMES: usize = 60;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    let (eye0, look0, _) = camera.get();
    camera.set_debug(true, player.desired());
    camera.set_walking(true, player.desired());
    assert!(!camera.walking(), "mode 2 outranks the walk");
    assert_eq!(
        camera.flags & (super::FLAG_NO_PULL_IN | super::FLAG_NO_SLOPE),
        0x14
    );

    let yaw0 = camera.yaw();
    camera.set_debug_keys(bit::YAW_LEFT, 1.0);
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    let turned = super::DEBUG_START_SPEED * super::DEBUG_TURN_RAD * DT;
    assert!(
        (camera.yaw() - (yaw0 + turned)).abs() < CLOSE,
        "instant turn"
    );

    camera.set_debug_keys(bit::FORWARD, 1.0);
    for _ in 0..FLY_FRAMES {
        camera.advance(DT, Some(&agent(EAST)), &mut player);
    }
    let (_, look, _) = camera.get();
    // Flown forward (east, and down toward the target's height).
    assert!(look[0] > look0[0], "{look:?} vs {look0:?}");
    assert!(eye0[0] < look0[0]);

    camera.set_debug(false, player.desired());
    assert!(camera.walking(), "back to the walk's controller");
    assert_eq!(
        camera.flags & (super::FLAG_NO_PULL_IN | super::FLAG_NO_SLOPE),
        0
    );
}

/// The debug camera switched on and flown forward for `frames`, then, with
/// `release`, one frame with no key held: the point it flew from and to.
fn fly(
    camera: &mut FollowCamera,
    player: &mut Player,
    frames: usize,
    release: bool,
) -> ([f32; 3], [f32; 3]) {
    use crate::keybinds::game_keys::debug_bits as bit;
    let point = |camera: &FollowCamera| {
        let super::Controller::Debug { point, .. } = camera.controller else {
            panic!("the debug controller")
        };
        point
    };
    camera.set_debug(true, player.desired());
    let start = point(camera);
    camera.set_debug_keys(bit::FORWARD, 1.0);
    for _ in 0..frames {
        camera.advance(DT, Some(&agent(EAST)), player);
    }
    if release {
        camera.set_debug_keys(0, 1.0);
        camera.advance(DT, Some(&agent(EAST)), player);
    }
    (start, point(camera))
}

/// GWToolbox's `forward_fix_z` (default on): the debug camera's W flies
/// the point level along the heading; off, along the view, so a camera
/// looking down sinks. **Fails if** the switch is not read.
#[test]
fn the_debug_camera_keeps_its_height_moving_forward() {
    const FLY_FRAMES: usize = 30;
    let flown = |keep: Option<bool>| {
        let mut camera = FollowCamera::new(FOV);
        let mut player = Player(Some(EAST));
        settle(&mut camera, EAST, &mut player);
        if let Some(keep) = keep {
            camera.set_debug_keep_height(keep);
        }
        fly(&mut camera, &mut player, FLY_FRAMES, false)
    };
    let (start, end) = flown(None);
    assert!(end[0] > start[0], "flown east: {end:?}");
    assert_eq!(end[2], start[2], "the default keeps the height");
    let (start, end) = flown(Some(false));
    assert!(end[0] > start[0]);
    assert!(
        (end[2] - start[2]).abs() > 1.0,
        "off: along the view {end:?}"
    );
}

/// GWToolbox's "Camera speed" scales the debug camera's speed rule (a
/// doubled speed flies farther in the same frames) and "Camera max distance"
/// moves the standing controller's far limit from its next advance, within
/// 25-5000. **Fails if** either setter is not read.
#[test]
fn the_free_camera_speed_and_the_max_distance_rows_apply() {
    const FLY_FRAMES: usize = 30;
    const MANY: f32 = 100.0;
    let east = |speed: f32| {
        let mut camera = FollowCamera::new(FOV);
        let mut player = Player(Some(EAST));
        settle(&mut camera, EAST, &mut player);
        camera.set_free_cam_speed(speed);
        let (start, end) = fly(&mut camera, &mut player, FLY_FRAMES, false);
        end[0] - start[0]
    };
    let (default, doubled) = (east(1000.0), east(2000.0));
    assert!(doubled > 1.5 * default, "{default} vs {doubled}");
    let reach = |distance: f32| {
        let mut camera = FollowCamera::new(FOV);
        let mut player = Player(Some(EAST));
        camera.set_max_distance(distance);
        settle(&mut camera, EAST, &mut player);
        camera.on_mouse_wheel(-MANY, &mut player);
        camera.distance()
    };
    assert_eq!(reach(MAX_DISTANCE), MAX_DISTANCE);
    assert_eq!(reach(2000.0), 2000.0);
    assert_eq!(reach(9000.0), 5000.0, "clamped");
}

/// The shake (`StoC` 69–71, `shake`): while it runs `get` moves the eye and the
/// look-at point by one offset, so the view vector stays; it ends after its
/// seconds of `advance`. **Fails if** the offset is not applied or never ends.
#[test]
fn a_shake_moves_eye_and_target_together_until_it_ends() {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    let (eye0, look0, _) = camera.get();
    camera.shake(20.0, 0.1);
    let (eye, look, _) = camera.get();
    assert_ne!(eye, eye0, "shaken");
    for k in 0..3 {
        assert!(((eye[k] - eye0[k]) - (look[k] - look0[k])).abs() < 1e-3);
        assert!((eye[k] - eye0[k]).abs() <= 10.0);
    }
    for _ in 0..10 {
        camera.advance(DT, Some(&agent(EAST)), &mut player);
    }
    let (eye1, look1, _) = camera.get();
    let (eye2, look2, _) = camera.get();
    assert_eq!((eye1, look1), (eye2, look2), "still once it ended");
}

/// A target jumping 500+ in a frame (a map change) snaps the smoothed
/// points instead of gliding across.
#[test]
fn a_far_jump_snaps_the_smoothed_points() {
    const FAR: f32 = 10_000.0;
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    let mut moved = agent(EAST);
    moved.position[0] += FAR;
    camera.advance(DT, Some(&moved), &mut player);
    let (_, look, _) = camera.get();
    assert_eq!(look[0], moved.position[0]);
}

/// A camera settled behind an east-facing agent, the player wanting east.
fn settled() -> (FollowCamera, Player) {
    let mut camera = FollowCamera::new(FOV);
    let mut player = Player(Some(EAST));
    settle(&mut camera, EAST, &mut player);
    (camera, player)
}

/// The walk follows the desired direction again once the mouse has
/// been still 0.25 s, not only when it never moved.
#[test]
fn the_walk_follows_again_a_quarter_second_after_the_mouse() {
    const STILL_FRAMES: usize = 60;
    let (mut camera, mut player) = settled();
    camera.on_mouse_look([1.0, 0.0], &mut player);
    for _ in 0..STILL_FRAMES {
        camera.advance(DT, Some(&agent(EAST)), &mut player);
    }
    camera.set_walking(true, player.desired());
    player.set_desired(cos_sin(FRAC_PI_2));
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert!(
        (camera.yaw_target - FRAC_PI_2).abs() < CLOSE,
        "{}",
        camera.yaw_target
    );
}

/// Walking, never zoomed and the mouse idle for 60 s (both timers start
/// at `+inf`), the distance target creeps in at 5 u/s toward 275.
#[test]
fn the_walking_camera_creeps_in_when_never_zoomed() {
    /// Two seconds at 60 frames per second.
    const FRAMES: u16 = 120;
    let seconds = f32::from(FRAMES) * DT;
    let (mut camera, mut player) = settled();
    camera.set_walking(true, player.desired());
    for _ in 0..FRAMES {
        camera.advance(DT, Some(&agent(EAST)), &mut player);
    }
    let crept = START_DISTANCE - super::CREEP_SPEED * seconds;
    assert!(
        (camera.distance_target - crept).abs() < 0.1,
        "{}",
        camera.distance_target
    );
}

/// Looking up (pitch < 0), the eye stays at most 60 below the target:
/// `dist ≤ 60 / −sin(pitch)`.
#[test]
fn looking_up_pulls_the_camera_in() {
    const LOOK_UP: f32 = 700.0;
    let (mut camera, mut player) = settled();
    camera.on_mouse_look([0.0, LOOK_UP], &mut player);
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert!(camera.pitch < 0.0);
    let bound = super::LOOK_UP_DROP / -camera.pitch.sin();
    assert!(
        camera.distance <= bound + CLOSE,
        "{} > {bound}",
        camera.distance
    );
}

/// The look-at point never sits below `z = −20` (game `−Z` up),
/// and an eye that would is lifted with it.
#[test]
fn the_rig_stays_above_the_floor_plane() {
    const SEA: f32 = 1_000.0;
    const LOOK_UP: f32 = 500.0;
    let mut camera = FollowCamera::new(FOV);
    camera.set_smoothing(false);
    let mut player = Player(Some(EAST));
    let mut low = agent(EAST);
    low.position[2] = SEA;
    camera.advance(DT, Some(&low), &mut player);
    let (eye, look, _) = camera.get();
    assert!(look[2] <= super::FLOOR_Z, "look {look:?}");
    assert!(eye[2] <= super::FLOOR_Z, "eye {eye:?}");
    // Looking up from there: the eye would dip under the plane, so all lift.
    camera.on_mouse_look([0.0, LOOK_UP], &mut player);
    camera.advance(DT, Some(&low), &mut player);
    let (eye, look, _) = camera.get();
    assert!(eye[2] <= super::FLOOR_Z + CLOSE, "eye {eye:?}");
    assert!(look[2] < super::FLOOR_Z, "lifted with it: {look:?}");
}

/// After the walk (rate 8) the standing rate eases back to 6 at
/// `clamp(dt)` per frame, not at once.
#[test]
fn the_rate_eases_back_to_six_after_a_walk() {
    let (mut camera, mut player) = settled();
    camera.set_walking(true, player.desired());
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert_eq!(camera.rate, super::WALKING_RATE);
    camera.set_walking(false, player.desired());
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    let want = super::WALKING_RATE + DT * (super::STANDING_RATE - super::WALKING_RATE);
    assert_eq!(camera.rate, want);
}

/// The angle ease takes the short way across ±π.
#[test]
fn angle_ease_takes_the_short_way() {
    const FROM: f32 = 3.0;
    const TO: f32 = -3.0;
    const HALF: f32 = 0.5;
    let mid = super::angle_ease(FROM, TO, HALF);
    assert!((mid - std::f32::consts::PI).abs() < 1e-3, "{mid}");
}

/// When the walk stops the standing controller turns to the desired
/// direction (the mouse quiet, 0.25 s in the map) — even when the walk did
/// not (here: the direction was detached while walking).
#[test]
fn stopping_the_walk_realigns_to_the_desired_direction() {
    let (mut camera, mut player) = settled();
    camera.flags |= super::FLAG_DETACHED;
    camera.set_walking(true, player.desired());
    player.set_desired(cos_sin(FRAC_PI_2));
    camera.advance(DT, Some(&agent(EAST)), &mut player);
    assert!(camera.yaw_target.abs() < CLOSE, "detached: no follow");
    camera.set_walking(false, player.desired());
    assert!(
        (camera.yaw_target - FRAC_PI_2).abs() < CLOSE,
        "{}",
        camera.yaw_target
    );
}

/// `get` hands back the previous pair when the eye stands over the target (a
/// degenerate look).
#[test]
fn get_keeps_the_last_pair_when_the_eye_is_over_the_target() {
    let (mut camera, _) = settled();
    let before = camera.get();
    camera.eye.current = [before.1[0], before.1[1], before.0[2]];
    let after = camera.get();
    assert_eq!((after.0, after.1), (before.0, before.1));
}

/// The camera's invert (flag 2, the `0x16` pref) negates `dy` before
/// add pitch; a new camera is not inverted (the pref's default, 0), and
/// clearing it restores the sign. The device → frame delta flips `y` only.
#[test]
fn invert_negates_the_vertical_look() {
    const DY: f32 = 100.0;
    let (mut camera, mut player) = settled();
    assert_eq!(
        camera.flags & super::FLAG_INVERT,
        0,
        "default: not inverted"
    );
    camera.set_invert(true);
    let before = camera.pitch_target;
    camera.on_mouse_look([0.0, DY], &mut player);
    let want = before + DY * LOOK_RAD_PER_UNIT;
    assert!(
        (camera.pitch_target - want).abs() < CLOSE,
        "{}",
        camera.pitch_target
    );
    camera.set_invert(false);
    camera.on_mouse_look([0.0, DY], &mut player);
    assert!((camera.pitch_target - before).abs() < CLOSE);
    assert_eq!(super::frame_look_delta([3.0, 10.0]), [3.0, -10.0]);
}

/// **death hands the camera to the dead controller**:
/// it pulls out toward 700 (never nearer
/// than 150) at the slow rate, its pitch rides the dead curve (15° at 150,
/// 45° at 700) and its yaw orbits the corpse at 0.04 rad/s and aims at its
/// feet; a wheel stops the orbit and frees the pitch; the resurrection gives
/// the standing camera back, 25 its nearest again, and asks for the autorun
/// to stop.
#[test]
fn death_hands_the_camera_to_the_dead_controller() {
    let (mut camera, mut player) = settled();
    let mut corpse = agent(EAST);
    corpse.dead = true;
    assert!(!camera.set_dead(true, EAST), "a death is no resurrection");
    assert!(camera.dead());
    assert!(
        !camera.set_dead(true, EAST),
        "the same state rebuilds nothing"
    );
    assert_eq!(
        (camera.distance_target, camera.min_distance),
        (700.0, 150.0)
    );
    assert!((camera.pitch_from_curve(150.0) - super::DEAD_NEAR_PITCH).abs() < CLOSE);
    assert!((camera.pitch_from_curve(700.0) - super::DEAD_FAR_PITCH).abs() < CLOSE);
    let yaw0 = camera.yaw_target;
    let before = camera.distance;
    camera.advance(1.0, Some(&corpse), &mut player);
    assert!(
        (super::wrap(camera.yaw_target - yaw0).abs() - super::DEAD_ORBIT_RAD_PER_S).abs() < CLOSE,
        "one second of orbit: {} -> {}",
        yaw0,
        camera.yaw_target
    );
    assert!(
        (camera.pitch_target - camera.pitch_from_curve(700.0)).abs() < CLOSE,
        "mode 0: the pitch target is the curve's"
    );
    let pulled = camera.distance - before;
    assert!(
        pulled > 0.0 && pulled < (700.0 - before) * 0.25,
        "a slow pull-out: {pulled}"
    );
    camera.on_mouse_wheel(1.0, &mut player);
    let yaw1 = camera.yaw_target;
    camera.advance(1.0, Some(&corpse), &mut player);
    assert!(
        (camera.yaw_target - yaw1).abs() < CLOSE,
        "the wheel stopped the orbit"
    );
    assert!(!camera.pitch_from_distance, "and freed the pitch");
    assert!(camera.set_dead(false, EAST), "the resurrection");
    assert!(!camera.dead());
    assert_eq!(camera.min_distance, MIN_DISTANCE);
}

/// **an agent fades out over 4,750..5,000 from the eye**: its own opacity up to
/// 4,750, then `own − round((d − 4750)·own/250)`, 0 past 5,000 (`d` the table
/// root); a lower own opacity scales with it.
#[test]
fn an_agent_fades_out_over_the_last_250_units_before_5000() {
    use super::agent_distance_opacity as fade;
    let eye = [100.0, -200.0, -50.0];
    let at = |d: f32| [eye[0], eye[1], eye[2] - d];
    // The client's distance is its table root, not `sqrtf`.
    let want = |d: f32, own: u8| {
        let s = eden_compat::table_sqrt(d * d);
        let cut = ((s - 4750.0) * f32::from(own) / 250.0).round();
        f32::from(own) - cut
    };
    assert_eq!(fade(eye, at(1000.0), 255), 255);
    assert_eq!(fade(eye, at(4700.0), 255), 255, "before the ramp: whole");
    let half = fade(eye, at(4875.0), 255);
    assert_eq!(f32::from(half), want(4875.0, 255), "on the ramp");
    assert!((100..=140).contains(&half), "about halfway: {half}");
    assert_eq!(
        f32::from(fade(eye, at(4875.0), 100)),
        want(4875.0, 100),
        "own scales"
    );
    assert_eq!(fade(eye, at(5100.0), 255), 0, "past 5,000: gone");
    // 3-D: 4,875 split over x and z is the same distance.
    let tilted = [eye[0] + 4875.0 * 0.6, eye[1], eye[2] - 4875.0 * 0.8];
    assert!(fade(eye, tilted, 255).abs_diff(half) <= 2, "3-D, not 2-D");
}

/// `wrap` takes an `fmod` by 2π past 3π before its one wrap.
#[test]
fn wrap_folds_large_angles_with_fmod() {
    const EXTRA: f32 = 0.5;
    let big = 2.0 * std::f32::consts::TAU + EXTRA;
    assert!(
        (super::wrap(big) - EXTRA).abs() < 1e-3,
        "{}",
        super::wrap(big)
    );
}

/// GWToolbox's "Camera movement smoothing"
/// (off by default): off, a held key moves the debug camera at once; on, its
/// input eases in at 10/s (`SmoothMovement`), so the first frame moves a
/// sixth of it, and the move keeps easing out after the release. **Fails
/// if** the switch is not read or off eases.
#[test]
fn camera_smoothing_eases_the_free_camera_only_when_on() {
    let step = |smoothing: Option<bool>, frames: usize, release: bool| {
        let mut camera = FollowCamera::new(FOV);
        let mut player = Player(Some(EAST));
        settle(&mut camera, EAST, &mut player);
        if let Some(on) = smoothing {
            camera.set_debug_smoothing(on);
        }
        let (start, end) = fly(&mut camera, &mut player, frames, release);
        end[0] - start[0]
    };
    let off = step(None, 1, false);
    assert!(off > 0.0, "moved");
    assert_eq!(step(Some(false), 1, false), off, "off is the default");
    let on = step(Some(true), 1, false);
    assert!(
        (on - off * DT * super::FREE_CAM_MOVE_SMOOTHING).abs() < 1e-3,
        "{on} vs {off}"
    );
    assert_eq!(
        step(None, 3, true),
        step(None, 3, false),
        "off: nothing after the release"
    );
    assert!(
        step(Some(true), 3, true) > step(Some(true), 3, false),
        "on: eases out"
    );
    assert_eq!(
        super::smooth_movement(0.0, 1.0, 1.0, 10.0),
        1.0,
        "at most the whole way"
    );
}
