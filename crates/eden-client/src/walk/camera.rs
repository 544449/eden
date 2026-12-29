//! The client's follow camera, a minimum port: one camera rig driven
//! by the standing controller while standing and the keyboard-walk controller
//! while the keyboard walk is active, the mouse look and
//! wheel of the controllers' base,
//! and the camera vector, which the walk
//! seeds from.
//!
//! The camera's yaw IS the player's desired direction: every mouse look and
//! wheel step sets it, the walking controller eases the yaw after it, and the
//! standing controller hands the eased body facing back to it after a
//! keyboard turn. So the next walk starts the way the player last went.
//!
//! # Not here (separable from the walk seed)
//!
//! The terrain steps are in [`terrain`], over the map's [`CameraGround`]
//! ([`FollowCamera::advance_on`]): the clearance and the slope pitch — the latter on a line list
//! Eden derives from the undecimated heightfield, where the client walks its streamed chunk meshes
//! (that walk is not ported). The sight pull-in is [`sight`], over the map's
//! `Sight` chunk in the same [`CameraGround`], with the instance states `StoC` 273
//! writes ([`sight::state`]). The altitude floor is the observer cameras' alone.
//! Not ported: the reversed eye's use (`Z`); the camera buffs and shake; the
//! look-at agent; gamepad look; the standing controller's disable; the standing
//! controller's attack re-aim (while attacking) and the camera-follows-player
//! toggle re-aim (Eden has neither state). The mouse rotation speed is
//! [`FollowCamera::set_rotation_speed`], fed by the Options window. Whether the
//! keyboard-walk controller's wheel also sets the desired direction is not
//! known; Eden's does not.
//!
//! First person: a standing wheel step that leaves
//! the distance target at 25 enters it ([`FIRST_PERSON_AT`]); the limits
//! become (2, 1); a quick wheel-out total above 2 leaves it. The viewpoint
//! agent's fade by camera distance is [`viewpoint_opacity`].
//!
//! **Eden-only**: [`FollowCamera::set_smoothing`]
//! off sets `t = 1` in every rig ease. Default on = retail.
//!
//! **Precision:** `f32` state and `f32` per operation, as the client's; `atan2`/`cos`/`sin`
//! and the table normalise are the world model's; `fmod` is the `f64` one, stored `f32`.
//!
//! Source: field layout cross-checked with GWCA `GW::Camera`. GWCA names are labels only.

// The gamepad-walk controller's goals and the stick look.
pub mod gamepad;
pub mod observer_auto;
pub mod shake;
pub mod sight;
pub mod terrain;

pub use terrain::CameraGround;

use crate::world::agent::{atan2, cos_sin, normalised};

/// The camera's initial far-end pitch of the mode-0 curve, rad (30°,
/// `0.5235988f`; the pitch-from-distance curve).
pub const FAR_PITCH: f32 = std::f32::consts::FRAC_PI_6;
/// Initial near-end pitch of the mode-0 curve, rad (−22.5°,
/// `−0.3926991f`).
pub const NEAR_PITCH: f32 = -std::f32::consts::FRAC_PI_8;
/// The mode-0 curve's initial far and near distances.
pub const CURVE_FAR_DISTANCE: f32 = MAX_DISTANCE;
/// See [`CURVE_FAR_DISTANCE`].
pub const CURVE_NEAR_DISTANCE: f32 = MIN_DISTANCE;
/// The pitch-from-distance exponent.
pub const PITCH_CURVE_POWER: f32 = 0.35;

/// The dead controller's camera: the
/// mode-0 curve's far pitch (45°) at [`DEAD_FAR_DISTANCE`] and near pitch (15°)
/// at [`DEAD_NEAR_DISTANCE`].
pub const DEAD_FAR_PITCH: f32 = std::f32::consts::FRAC_PI_4;
/// See [`DEAD_FAR_PITCH`].
pub const DEAD_NEAR_PITCH: f32 = 0.261_799_4;
/// The dead camera's curve far distance and its distance target (`700`).
pub const DEAD_FAR_DISTANCE: f32 = 700.0;
/// Its curve near distance and its nearest distance (`150`).
pub const DEAD_NEAR_DISTANCE: f32 = 150.0;
/// The dead camera's slow orbit: its yaw speed, rad/s (`dt · 0.04 · sign`),
/// until a mouse look or wheel stops it.
pub const DEAD_ORBIT_RAD_PER_S: f32 = 0.04;
/// Its target height offset's speed toward the corpse's aim, units/s.
pub const DEAD_HEIGHT_SPEED: f32 = 100.0;
/// Its ease rate: a slow pull-out.
pub const DEAD_RATE: f32 = 0.2;
/// Initial pitch target, rad (12.8°).
pub const START_PITCH: f32 = 0.224;
/// Initial distance and distance target, world units.
pub const START_DISTANCE: f32 = 400.0;
/// The standing limits (the standing and keyboard-walk controllers, not first
/// person): the farthest distance.
pub const MAX_DISTANCE: f32 = 900.0;
/// The nearest distance.
pub const MIN_DISTANCE: f32 = 25.0;
/// The observer cameras' limits: the plain one's farthest and nearest
/// distance (the auto one's are [`observer_auto::DISTANCE`]).
pub const OBSERVER_FAR_DISTANCE: f32 = 1400.0;
/// See [`OBSERVER_FAR_DISTANCE`].
pub const OBSERVER_NEAR_DISTANCE: f32 = 150.0;
/// The plain observer camera's distance as it starts...
pub const OBSERVER_START_DISTANCE: f32 = 700.0;
/// ... and its curve's far pitch (36°) and near pitch (15°).
pub const OBSERVER_PITCH: [f32; 2] = [std::f32::consts::PI / 5.0, DEAD_NEAR_PITCH];
/// Its point eases to the viewpoint at this rate, 1/s.
pub const OBSERVER_EASE: f32 = 2.5;
/// The free camera's way back to the observer's orbit, seconds (OURS).
pub const OBSERVER_RETURN_S: f32 = 0.8;
/// The observer cameras keep the eye this far over the ground.
pub const OBSERVER_CLEARANCE: f32 = 100.0;
/// The standing controller's ease rate, 1/s.
pub const STANDING_RATE: f32 = 6.0;
/// The walking controller's ease rate, 1/s.
pub const WALKING_RATE: f32 = 8.0;
/// The aim point is raised by this fraction of the agent's model height.
pub const HEAD_FRACTION: f32 = 0.92;
/// The same with agent status `& 0x2000` (standing controller only).
pub const LOW_HEAD_FRACTION: f32 = 0.33;
/// The look-at point and both eyes stay at `z ≤` this (`−Z` up).
pub const FLOOR_Z: f32 = -20.0;
/// While looking up the eye stays at most this far below the target.
pub const LOOK_UP_DROP: f32 = 60.0;
/// The cosine floor in that bound.
pub const LOOK_UP_COS_MIN: f32 = 0.001;
/// A standing wheel step that leaves the distance target at exactly this
/// enters first person (the standing controller's wheel).
pub const FIRST_PERSON_AT: f32 = 25.0;
/// First person's limits: the farthest distance...
pub const FIRST_PERSON_MAX_DISTANCE: f32 = 2.0;
/// ... and the nearest.
pub const FIRST_PERSON_MIN_DISTANCE: f32 = 1.0;
/// First person ends when the wheel-out counter is above this.
pub const FIRST_PERSON_LEAVE_OUT: f32 = 2.0;
/// The counter decays by `(dt + dt) · this` per frame.
pub const FIRST_PERSON_DECAY: f32 = 0.25;
/// The viewpoint agent is faded while `|look − eye|²` is under this (65²)...
pub const VIEWPOINT_FADE_FAR_SQ: f32 = 4225.0;
/// ... over `(d − 55) / 10 · 255` above this (55²), and 0 at or under it.
pub const VIEWPOINT_FADE_NEAR_SQ: f32 = 3025.0;
/// The ramp's start, units.
pub const VIEWPOINT_FADE_NEAR: f32 = 55.0;
/// The ramp's length, units.
pub const VIEWPOINT_FADE_SPAN: f32 = 10.0;
/// The opacity of a viewpoint agent the camera is not close to.
pub const VIEWPOINT_OPAQUE: u8 = 255;

/// The viewpoint agent's opacity `o`: 255 at `|look − eye| ≥ 65`,
/// `round((d − 55) / 10 · 255)` (at most 255) in `(55, 65)`, and 0 at `≤ 55`
/// (0 counts as first person). A NaN distance gives 255. The client skips the
/// fade under one camera buff (Eden has no buffs). The opacity goes into the
/// model's `draw_gate`.
#[must_use]
pub fn viewpoint_opacity(eye: [f32; 3], look: [f32; 3]) -> u8 {
    let d_sq = sq(look[2] - eye[2]) + sq(look[0] - eye[0]) + sq(look[1] - eye[1]);
    #[allow(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "a NaN distance must take this branch (255)"
    )]
    if !(d_sq < VIEWPOINT_FADE_FAR_SQ) {
        return VIEWPOINT_OPAQUE;
    }
    if VIEWPOINT_FADE_NEAR_SQ < d_sq {
        let ramp = (eden_compat::table_sqrt(d_sq) - VIEWPOINT_FADE_NEAR) / VIEWPOINT_FADE_SPAN
            * f32::from(VIEWPOINT_OPAQUE);
        u8::try_from(eden_compat::table_math::f32_to_u32(ramp)).unwrap_or(VIEWPOINT_OPAQUE)
    } else {
        0
    }
}

/// Where an agent's distance fade starts, units from the camera eye.
pub const AGENT_FADE_START: f32 = 4750.0;
/// The fade's length: 0 from `START + SPAN` (5,000) on.
pub const AGENT_FADE_SPAN: f32 = 250.0;

/// The distance fade of characters, gadgets and items: `d` is the 3-D distance
/// from the agent to the camera's eye (table square root); past 5,000 the model's
/// opacity is 0; past 4,750 it is `own − round((d − 4750) · own / 250)` (0
/// should that wrap); nearer, the agent's own opacity (e.g.
/// [`viewpoint_opacity`]).
#[must_use]
pub fn agent_distance_opacity(eye: [f32; 3], at: [f32; 3], own: u8) -> u8 {
    let d = eden_compat::table_sqrt(sq(at[2] - eye[2]) + sq(at[0] - eye[0]) + sq(at[1] - eye[1]));
    if AGENT_FADE_START + AGENT_FADE_SPAN < d {
        return 0;
    }
    if AGENT_FADE_START < d {
        let cut = eden_compat::table_math::f32_to_u32(
            (d - AGENT_FADE_START) * f32::from(own) / AGENT_FADE_SPAN,
        );
        return u32::from(own)
            .checked_sub(cut)
            .and_then(|o| u8::try_from(o).ok())
            .unwrap_or(0);
    }
    own
}

/// `π/2` as the rig adds it (`1.5707964f`).
pub const HALF_PI: f32 = 1.570_796_4;
/// The eye, reversed eye and look-at smoothing rate, 1/s (a smoothed point).
pub const SMOOTH_RATE: f32 = 10.0;
/// A smoothed goal jumping at least this far (squared, 500²) snaps.
pub const SMOOTH_SNAP_SQ: f32 = 250_000.0;
/// The fov ease rate, 1/s.
pub const FOV_RATE: f32 = 10.0;
/// Mouse look, rad per unit of mouse delta (0.08°).
pub const LOOK_RAD_PER_UNIT: f32 = 0.001_396_263_4;
/// The rotation speed at start.
pub const ROTATION_SPEED_START: f32 = 1.0;
/// The rotation speed's floor.
pub const ROTATION_SPEED_MIN: f32 = 0.001;
/// The pitch target's bound, rad (±54°).
pub const PITCH_TARGET_LIMIT: f32 = 0.942_477_9;
/// One wheel step, world units.
pub const WHEEL_STEP: f32 = 93.75;
/// The middle-button zoom drag: the distance moves by `−dy · 750 · s`. The
/// client applies it to `dy` in frame units — a pixel at UI scale 1 — so one
/// pixel is 750 units and the drag jumps between the limits. **Eden (OURS)**
/// applies it to `dy` as a fraction of the frame's height: a drag of the whole
/// height moves 750 units.
pub const ZOOM_DRAG_SCALE: f32 = 750.0;
/// The zoom-in slow-down `s = max(0.2, min(1, (target − 25) / 375))`; zooming
/// out `s = 1`.
pub const ZOOM_DRAG_SLOW_FROM: f32 = 25.0;
/// See [`ZOOM_DRAG_SLOW_FROM`].
pub const ZOOM_DRAG_SLOW_SPAN: f32 = 375.0;
/// See [`ZOOM_DRAG_SLOW_FROM`].
pub const ZOOM_DRAG_SLOW_MIN: f32 = 0.2;
/// No mouse rotation within this many seconds: the walk turns the camera.
pub const MOUSE_QUIET_S: f32 = 0.25;
/// The walking controller creeps in after this many idle seconds...
pub const CREEP_IDLE_S: f32 = 60.0;
/// ...toward this distance...
pub const CREEP_DISTANCE: f32 = 275.0;
/// ...at this speed, units per second.
pub const CREEP_SPEED: f32 = 5.0;
/// `Aligned`: the yaw target within this of the desired direction (1°).
pub const ALIGNED_RAD: f32 = 0.017_453_292;
/// `Wrap`'s `fmod` threshold (3π).
pub const WRAP_FMOD_ABOVE: f32 = 9.424_778;

/// Flag `1`: the direction is detached.
pub const FLAG_DETACHED: u32 = 1;
/// Flag `2`: invert the mouse's vertical look (the camera's invert; the mouse
/// look negates `dy` under it).
pub const FLAG_INVERT: u32 = 2;
/// Pref flag `0x16`, the invert-vertical checkbox: the camera's invert follows
/// it. The account defaults set it to 0 — not inverted.
pub const PREF_FLAG_INVERT_VERTICAL: u32 = 0x16;

/// A device-pixel mouse delta (`x` right, `y` **down**, as raw input and the
/// cursor report it) in the frame space the mouse look receives: **y
/// up**: a mouse moved up is a positive `dy`. At UI scale 1 a frame unit is a
/// device pixel; Eden passes device pixels.
#[must_use]
pub const fn frame_look_delta(device: [f32; 2]) -> [f32; 2] {
    [device[0], -device[1]]
}
/// Flag `0x20`: targets are persisted.
pub const FLAG_PERSIST: u32 = 0x20;
/// Flag `4`: no occlusion pull-in (the debug and observer cameras).
pub const FLAG_NO_PULL_IN: u32 = 4;
/// Flag `0x10`: no slope, no altitude floor (the debug camera).
pub const FLAG_NO_SLOPE: u32 = 0x10;
/// Camera flag `8`: the altitude floor (the observer cameras); with it, or
/// [`FLAG_NO_SLOPE`], the slope pitch is skipped.
pub const FLAG_ALTITUDE_FLOOR: u32 = 8;
/// The sight pull-in and the clearance need the camera farther than this.
pub const PULL_IN_MIN_DISTANCE: f32 = 55.0;
/// ... and the clearance farther than this too.
pub const CLEARANCE_MIN_DISTANCE: f32 = 25.0;

/// The debug camera's turn per unit of angular speed per second, rad
/// (`±0.0008726647`; 0.05°).
pub const DEBUG_TURN_RAD: f32 = 0.000_872_664_7;
/// Its vertical moves at this fraction of the linear speed (`0.2`).
pub const DEBUG_VERTICAL: f32 = 0.2;
/// Speed gained per second while a key of the rule is held, × `k`.
pub const DEBUG_ACCEL: f32 = 1750.0;
/// Speed lost per second while none is held, × `k`.
pub const DEBUG_DECEL: f32 = 3500.0;
/// The most speed, × `k`.
pub const DEBUG_MAX_SPEED: f32 = 5000.0;
/// The least speed, × `k`; also both speeds on entry.
pub const DEBUG_MIN_SPEED: f32 = 50.0;
/// Both speeds when the debug camera starts (the controller reset).
pub const DEBUG_START_SPEED: f32 = 50.0;
/// GWToolbox's "Camera movement smoothing"
/// (`camera_smoothing`, off; `CameraUnlockModule.cpp` d67747b9b 294) eases
/// each move key's -1..1 input toward its target at this rate, 1/s
/// (`translation_smoothing_rate`, `.cpp` 21) ...
pub const FREE_CAM_MOVE_SMOOTHING: f32 = 10.0;
/// ... and each turn key's at this one (`rotation_smoothing_rate`, 22).
pub const FREE_CAM_TURN_SMOOTHING: f32 = 6.0;
/// GWToolbox's "Camera speed multiplier" (`rotation_speed_multiplier`,
/// `.cpp` 301) as a percent: 100 (1.00x), from 50 to 500 (its slider's
/// 0.5-5). It multiplies the Options window's rotation speed
/// (`OnSetRotationSpeed` / `ApplyRotationSpeed`, 36-46; GWToolbox).
pub const ROTATION_MULTIPLIER_PERCENT: u32 = 100;
/// Its bounds.
pub const ROTATION_MULTIPLIER_RANGE: (u32, u32) = (50, 500);
/// GWToolbox's "Camera speed" (`cam_speed`, `.cpp` 295, world units a
/// second): its default, 1000 (`default_cam_speed`). Eden's debug camera
/// keeps the client's speed rule and scales it by `cam_speed / 1000`.
pub const FREE_CAM_SPEED_DEFAULT: f32 = 1000.0;
/// The row's bounds (OURS: GWToolbox's `InputFloat` has none).
pub const FREE_CAM_SPEED_RANGE: (u32, u32) = (100, 10_000);
/// GWToolbox's "Camera max distance" (`cam_max_distance`, `.cpp` 297):
/// its bounds (`std::clamp(…, 25.f, 5000.f)`); its default is
/// [`MAX_DISTANCE`].
pub const MAX_DISTANCE_RANGE: (u32, u32) = (25, 5000);

/// `SmoothMovement` (`CameraUnlockModule.cpp` 154-157): `current` toward
/// `target` by `dt · rate`, at most the whole way.
#[must_use]
pub fn smooth_movement(current: f32, target: f32, dt: f32, rate: f32) -> f32 {
    current + (target - current) * (dt * rate).clamp(0.0, 1.0)
}

/// `f32` π and 2π as the rig's constants hold them.
const PI: f32 = std::f32::consts::PI;
const TAU: f32 = std::f32::consts::TAU;

/// What the camera follows this frame: the followed agent's view
/// (its position, direction, height and status).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowTarget {
    /// The drawn position, `−Z` up.
    pub position: [f32; 3],
    /// The eased facing.
    pub facing: [f32; 2],
    /// The model height, scaled.
    pub height: f32,
    /// Status `& 0x2000` (assumed: sitting or down).
    pub low: bool,
    /// Status `& 0x10` (dead): the dead camera aims at its feet.
    pub dead: bool,
}

/// What the observer camera looks at this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewpoint {
    /// The camera point: the agent's position or the marker's ground, raised.
    pub point: [f32; 3],
    /// The observed agent's position and team; `None` on a marker.
    pub agent: Option<([f32; 3], u32)>,
    /// The auto camera.
    pub auto: bool,
}

/// The player's desired direction (read and set).
pub trait DesiredDirection {
    /// The direction the next move walks along, once there is one.
    fn desired(&self) -> Option<[f32; 2]>;
    /// Sets it.
    fn set_desired(&mut self, dir: [f32; 2]);
}

/// A smoothed point: `{current, goal}`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SmoothPoint {
    current: [f32; 3],
    goal: [f32; 3],
}

impl SmoothPoint {
    const UNSET: Self = Self {
        current: [f32::INFINITY; 3],
        goal: [f32::INFINITY; 3],
    };

    /// The smoothed point's advance: a goal 500+ from the last goal snaps (`inf
    /// − inf` is NaN, which does not compare below, so the first call snaps);
    /// else a clamped linear ease.
    fn advance(&mut self, t: f32, goal: [f32; 3]) {
        let jump =
            sq(goal[0] - self.goal[0]) + sq(goal[1] - self.goal[1]) + sq(goal[2] - self.goal[2]);
        // `jump < 250000` ordered: NaN snaps.
        #[allow(clippy::neg_cmp_op_on_partial_ord, reason = "the client's NaN arm")]
        if !(jump < SMOOTH_SNAP_SQ) {
            self.goal = goal;
            self.current = goal;
            return;
        }
        self.goal = goal;
        for (cur, g) in self.current.iter_mut().zip(goal) {
            *cur += (g - *cur) * t;
        }
    }
}

fn sq(v: f32) -> f32 {
    v * v
}

/// `clamp(v, 0, 1)` as the rig writes it.
fn unit_clamp(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The angle wrap: past 3π an `fmod` by 2π, then one wrap into `[−π, π]`.
fn wrap(v: f32) -> f32 {
    let v = if v.abs() > WRAP_FMOD_ABOVE {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "stored as the client's float"
        )]
        let r = (f64::from(v) % f64::from(TAU)) as f32;
        r
    } else {
        v
    };
    if v > PI {
        v - TAU
    } else if v < -PI {
        v + TAU
    } else {
        v
    }
}

/// The client's `min(a, b)`: `b` when `b <= a` or unordered, else `a`.
fn client_min(a: f32, b: f32) -> f32 {
    if b > a { a } else { b }
}

/// The client's `max(a, b)`: `a` when `b < a`, else `b` (so NaN `b` is `b`).
fn client_max(a: f32, b: f32) -> f32 {
    if b < a { a } else { b }
}

/// The angle ease `(a, b, t)`: the short way, not wrapped
/// again.
fn angle_ease(a: f32, b: f32, t: f32) -> f32 {
    let (mut a, mut b) = (wrap(a), wrap(b));
    if b - a > PI {
        a += TAU;
    } else if a - b > PI {
        b += TAU;
    }
    a + (b - a) * t
}

/// The debug controller's speed rule: while `held`, up by
/// `(dt · 1750) · k`, at most `5000 · k`; else down by `(dt · 3500) · k`, at
/// least `50 · k`. One ordered compare each, so a NaN speed stays NaN.
fn debug_speed(speed: f32, held: bool, dt: f32, k: f32) -> f32 {
    if held {
        let up = dt * DEBUG_ACCEL * k + speed;
        let cap = DEBUG_MAX_SPEED * k;
        if cap < up { cap } else { up }
    } else {
        let down = speed - dt * DEBUG_DECEL * k;
        let floor = k * DEBUG_MIN_SPEED;
        if down < floor { floor } else { down }
    }
}

/// The way back from the free camera to the observer's orbit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Return {
    /// The view it left.
    from: ([f32; 3], [f32; 3]),
    /// How much of the way is done, `0..1`.
    done: f32,
    /// The view on the way.
    view: ([f32; 3], [f32; 3]),
}

/// The viewer's own orbit: free or curve pitch, the pitch, the distance.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewerOrbit {
    pitch_from_distance: bool,
    pitch: f32,
    distance: f32,
}

/// The heading, the pitch and the length of `eye` to `look`.
fn arm((eye, look): ([f32; 3], [f32; 3])) -> [f32; 3] {
    let v = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
    let d = eden_compat::table_sqrt(sq(v[0]) + sq(v[1]) + sq(v[2]));
    let pitch = if d > 0.0 {
        (v[2] / d).clamp(-1.0, 1.0).asin()
    } else {
        0.0
    };
    [v[1].atan2(v[0]), pitch, d]
}

/// [`arm`]'s vector.
fn reach([yaw, pitch, d]: [f32; 3]) -> [f32; 3] {
    let ((s, c), (up, flat)) = (yaw.sin_cos(), pitch.sin_cos());
    [c * flat * d, s * flat * d, up * d]
}

/// The controller the camera mode picks: standing or walking.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Controller {
    /// The standing controller.
    Default {
        /// Whether the yaw target matched the desired direction.
        aligned: bool,
    },
    /// The keyboard-walk controller.
    KeyWalk,
    /// The GM debug camera.
    Debug {
        /// The look-at point the keys move.
        point: [f32; 3],
        /// The linear speed, units per second.
        linear: f32,
        /// The angular speed.
        angular: f32,
    },
    /// The dead controller, death's camera.
    Dead {
        /// The orbit's direction, ±1.
        sign: f32,
        /// Orbiting (a mouse look or wheel stops it).
        orbiting: bool,
        /// The target height offset, eased at 100/s.
        height: f32,
    },
    /// The observer's camera: the point it orbits.
    Observer([f32; 3]),
    /// The observer's auto camera.
    ObserverAuto(observer_auto::ObserverAuto),
}

impl Controller {
    /// The controller id's kind, for the controller reset's "a change rebuilds".
    const fn same_kind(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Default { .. }, Self::Default { .. })
                | (Self::KeyWalk, Self::KeyWalk)
                | (Self::Debug { .. }, Self::Debug { .. })
                | (Self::Dead { .. }, Self::Dead { .. })
                | (Self::Observer(_), Self::Observer(_))
                | (Self::ObserverAuto(_), Self::ObserverAuto(_))
        )
    }
}

/// The follow camera: the camera fields and the controller.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent camera / controller flags, as the client's"
)]
pub struct FollowCamera {
    /// The pitch target follows the distance (mode 0, the pitch-from-distance
    /// curve); `false` = mode 1, free pitch (the start).
    pitch_from_distance: bool,
    /// The mode-0 curve's far and near pitch.
    curve_pitch: [f32; 2],
    /// Its far and near distance.
    curve_distance: [f32; 2],
    yaw: f32,
    pitch: f32,
    distance: f32,
    height_offset: f32,
    height_target: f32,
    flags: u32,
    /// The yaw target at the last mouse look or wheel.
    yaw_at_mouse: f32,
    persist_yaw: f32,
    persist_pitch: f32,
    persist_distance: f32,
    /// The ease rate, smoothed toward 6.
    rate: f32,
    /// Since the keyboard look started.
    since_keyboard_look: f32,
    /// Since the last mouse look or wheel.
    since_mouse_rotation: f32,
    /// Since the mouse last moved the player.
    since_mouse_move: f32,
    /// Since the last agent selection.
    since_selection: f32,
    /// Seconds in the map.
    in_map: f32,
    /// Since the last zoom (`+inf`: never).
    since_zoom: f32,
    yaw_target: f32,
    pitch_target: f32,
    distance_target: f32,
    max_distance: f32,
    min_distance: f32,
    eye: SmoothPoint,
    eye_reversed: SmoothPoint,
    look: SmoothPoint,
    fov_eased: f32,
    fov: f32,
    controller: Controller,
    /// [`Self::get`]'s last distinct pair.
    last_pair: Option<([f32; 3], [f32; 3])>,
    /// The keyboard walk is active.
    walking_mode: bool,
    /// The debug camera is on.
    debug_mode: bool,
    /// The active player is dead: the facing the dead controller is built with.
    dead_mode: Option<[f32; 2]>,
    /// The observer camera on this viewpoint.
    observer_mode: Option<Viewpoint>,
    /// The debug camera flies free of the observer's viewpoint
    /// ([`Self::start_free`]).
    free: bool,
    /// The orbit the free camera left.
    viewer_orbit: Option<ViewerOrbit>,
    /// The way back to it.
    returning: Option<Return>,
    /// The debug camera's key bits this frame.
    debug_keys: u32,
    /// Its speed scale `k`.
    debug_scale: f32,
    /// Eden-only.
    smoothing: bool,
    /// The rotation speed: the mouse look's multiplier
    /// ([`Self::set_rotation_speed`]).
    rotation_speed: f32,
    /// GWToolbox's `forward_fix_z` (`CameraUnlockModule.cpp` 221): the
    /// debug camera's forward and back keep its height.
    debug_keep_height: bool,
    /// GWToolbox's `camera_smoothing`, and the
    /// eased inputs: forward, side, vertical, yaw, pitch.
    debug_smoothing: bool,
    debug_eased: [f32; 5],
    /// GWToolbox's `cam_speed` over its default: the debug camera's speed
    /// rule scales by it ([`Self::set_free_cam_speed`]).
    debug_speed_scale: f32,
    /// GWToolbox's `cam_max_distance`: the standing and walking
    /// controllers' farthest distance ([`Self::set_max_distance`]).
    standing_max_distance: f32,
    /// The screen shake (`shake`).
    shake: shake::Shake,
    /// First person.
    first_person: bool,
    /// The wheel-out total in first person.
    first_person_out: f32,
}

impl FollowCamera {
    /// The camera at the client's starting values with the standing controller
    /// built, at field of view `fov`.
    #[must_use]
    pub fn new(fov: f32) -> Self {
        let mut camera = Self {
            pitch_from_distance: false,
            curve_pitch: [FAR_PITCH, NEAR_PITCH],
            curve_distance: [CURVE_FAR_DISTANCE, CURVE_NEAR_DISTANCE],
            yaw: f32::INFINITY,
            pitch: 0.0,
            distance: START_DISTANCE,
            height_offset: 0.0,
            height_target: 0.0,
            flags: 0,
            yaw_at_mouse: f32::INFINITY,
            persist_yaw: f32::INFINITY,
            persist_pitch: START_PITCH,
            persist_distance: START_DISTANCE,
            rate: STANDING_RATE,
            since_keyboard_look: f32::INFINITY,
            since_mouse_rotation: f32::INFINITY,
            since_mouse_move: f32::INFINITY,
            since_selection: f32::INFINITY,
            in_map: 0.0,
            since_zoom: f32::INFINITY,
            yaw_target: f32::INFINITY,
            pitch_target: START_PITCH,
            distance_target: START_DISTANCE,
            max_distance: MAX_DISTANCE,
            min_distance: MIN_DISTANCE,
            eye: SmoothPoint::UNSET,
            eye_reversed: SmoothPoint::UNSET,
            look: SmoothPoint::UNSET,
            fov_eased: fov,
            fov,
            controller: Controller::KeyWalk,
            walking_mode: false,
            debug_mode: false,
            dead_mode: None,
            observer_mode: None,
            free: false,
            viewer_orbit: None,
            returning: None,
            debug_keys: 0,
            debug_scale: crate::keybinds::game_keys::DEBUG_SCALE_START,
            last_pair: None,
            smoothing: true,
            rotation_speed: ROTATION_SPEED_START,
            debug_keep_height: shake::KEEP_HEIGHT_DEFAULT,
            debug_smoothing: false,
            debug_eased: [0.0; 5],
            debug_speed_scale: 1.0,
            standing_max_distance: MAX_DISTANCE,
            shake: shake::Shake::default(),
            first_person: false,
            first_person_out: 0.0,
        };
        camera.build_default(None);
        camera
    }

    /// Eden-only: smoothing on (retail) or off (every rig value is
    /// its target each frame).
    pub const fn set_smoothing(&mut self, on: bool) {
        self.smoothing = on;
    }

    /// The walk started or stopped: the controller is rebuilt. `desired`: the
    /// player's desired direction, which the standing controller may take.
    pub fn set_walking(&mut self, walking: bool, desired: Option<[f32; 2]>) {
        self.walking_mode = walking;
        self.reset_controller(desired);
    }

    /// The GM debug camera on or off (Ctrl+Shift+F, behind Eden's local
    /// unlock). It outranks the walk.
    pub fn set_debug(&mut self, on: bool, desired: Option<[f32; 2]>) {
        self.debug_mode = on;
        self.reset_controller(desired);
    }

    /// The active player died or was resurrected. Dead, the controller is the
    /// dead controller built on `facing` (the followed agent's direction); it
    /// outranks the walk and the default, the debug camera outranks it. Called
    /// again with the same state, nothing is rebuilt. `true` on a resurrection
    /// (the caller's auto-walk stop).
    pub fn set_dead(&mut self, dead: bool, facing: [f32; 2]) -> bool {
        if dead == self.dead_mode.is_some() {
            return false;
        }
        self.dead_mode = dead.then_some(facing);
        self.reset_controller(None);
        !dead
    }

    /// Whether the dead camera is the controller.
    #[must_use]
    pub const fn dead(&self) -> bool {
        matches!(self.controller, Controller::Dead { .. })
    }

    /// Ends the observer camera: the follow camera's controllers again.
    pub fn end_observer(&mut self, desired: Option<[f32; 2]>) {
        self.forget_free();
        if self.observer_mode.take().is_some() {
            self.reset_controller(desired);
        }
    }

    /// Takes the view over from another camera, as if this one had come to
    /// rest there: its next frame starts from `eye` toward `look`.
    pub fn take_view(&mut self, eye: [f32; 3], look: [f32; 3]) {
        let [_, pitch, d] = arm((eye, look));
        self.eye = SmoothPoint {
            current: eye,
            goal: eye,
        };
        self.look = SmoothPoint {
            current: look,
            goal: look,
        };
        self.yaw = atan2(look[1] - eye[1], look[0] - eye[0]);
        self.yaw_target = self.yaw;
        self.pitch = pitch;
        self.pitch_target = self.pitch.clamp(-PITCH_TARGET_LIMIT, PITCH_TARGET_LIMIT);
        self.pitch_from_distance = false;
        self.distance = d;
        self.distance_target = d;
    }

    /// **OURS**: whether the free camera left the observer's viewpoint.
    #[must_use]
    pub const fn is_free(&self) -> bool {
        self.free
    }

    /// **OURS**: the debug camera takes the observer's view over where it
    /// is: the eye stays, with the look-at point no farther than the debug
    /// camera's farthest distance. The viewer's orbit is kept for
    /// [`Self::return_to`], and nothing it does lasts for the follow camera.
    pub fn start_free(&mut self, (eye, look): ([f32; 3], [f32; 3])) {
        if self.observer_mode.take().is_some() {
            self.viewer_orbit = Some(ViewerOrbit {
                pitch_from_distance: self.pitch_from_distance,
                pitch: self.pitch_target,
                distance: self.distance_target,
            });
        }
        self.returning = None;
        self.free = true;
        self.debug_mode = true;
        let persists = self.flags & FLAG_PERSIST;
        self.reset_controller(None);
        self.flags = (self.flags & !FLAG_PERSIST) | persists;
        let [yaw, pitch, d] = arm((eye, look));
        let v = reach([yaw, pitch, d.min(self.standing_max_distance)]);
        let look = [eye[0] + v[0], eye[1] + v[1], eye[2] + v[2]];
        self.take_view(eye, look);
        self.height_offset = 0.0;
        self.height_target = 0.0;
        if let Controller::Debug { point, .. } = &mut self.controller {
            *point = look;
        }
    }

    /// One frame of the free camera, its eye kept over `ground`.
    pub fn advance_free(&mut self, dt: f32, ground: Option<&CameraGround<'_>>) {
        self.shake.advance(dt);
        let Controller::Debug {
            point,
            linear,
            angular,
        } = self.controller
        else {
            return;
        };
        self.advance_debug(dt, point, linear, angular, ground);
        let lift = ground.map_or(0.0, |g| terrain::lift_over(g, self.eye.current));
        if lift < 0.0 {
            for point in [&mut self.eye, &mut self.eye_reversed, &mut self.look] {
                point.current[2] += lift;
                point.goal[2] += lift;
            }
            if let Controller::Debug { point, .. } = &mut self.controller {
                point[2] += lift;
            }
        }
    }

    /// **OURS**: ends the free camera at the view `from`: the observer camera
    /// stands on `point` with the viewer's pitch and distance, on the side the
    /// eye is, and the view goes there in [`OBSERVER_RETURN_S`].
    pub fn return_to(&mut self, from: ([f32; 3], [f32; 3]), point: [f32; 3]) {
        let orbit = self.viewer_orbit.take().unwrap_or(ViewerOrbit {
            pitch_from_distance: true,
            pitch: OBSERVER_PITCH[0],
            distance: OBSERVER_START_DISTANCE,
        });
        self.forget_free();
        let (eye, _) = from;
        let yaw = if (point[0] - eye[0]).hypot(point[1] - eye[1]) > 1.0 {
            atan2(point[1] - eye[1], point[0] - eye[0])
        } else {
            arm(from)[0]
        };
        let v = reach([yaw, orbit.pitch, orbit.distance]);
        self.take_view([point[0] - v[0], point[1] - v[1], point[2] - v[2]], point);
        self.pitch_from_distance = orbit.pitch_from_distance;
        self.returning = Some(Return {
            from,
            done: 0.0,
            view: from,
        });
    }

    /// Drops the free camera and its way back.
    pub const fn forget_free(&mut self) {
        if self.free {
            self.free = false;
            self.debug_mode = false;
        }
        self.viewer_orbit = None;
        self.returning = None;
    }

    /// A frame of the way back: the eye in a line to the orbit's, lifted over
    /// `ground`, the view turning the short way.
    fn advance_return(&mut self, dt: f32, ground: Option<&CameraGround<'_>>) {
        let Some(mut back) = self.returning.take() else {
            return;
        };
        back.done += dt / OBSERVER_RETURN_S;
        // A NaN ends it too.
        if back.done < 1.0 {
            let t = back.done * back.done * (3.0 - 2.0 * back.done);
            let to = (self.eye.current, self.look.current);
            let mut eye = back.from.0;
            for (e, to) in eye.iter_mut().zip(to.0) {
                *e += (to - *e) * t;
            }
            eye[2] += ground.map_or(0.0, |g| terrain::lift_over(g, eye));
            let ([yaw, pitch, d], [yaw_to, pitch_to, d_to]) = (arm(back.from), arm(to));
            let v = reach([
                angle_ease(yaw, yaw_to, t),
                pitch + (pitch_to - pitch) * t,
                d + (d_to - d) * t,
            ]);
            back.view = (eye, [eye[0] + v[0], eye[1] + v[1], eye[2] + v[2]]);
            self.returning = Some(back);
        }
    }

    /// One frame of the observer camera on `viewpoint` (the auto camera with
    /// [`Viewpoint::auto`]). The look, the wheel and the zoom drag are the
    /// base's; the rig keeps the eye over `ground`.
    pub fn advance_observer(
        &mut self,
        dt: f32,
        viewpoint: Viewpoint,
        agents: &[observer_auto::Agent],
        ground: Option<&CameraGround<'_>>,
    ) {
        self.observer_mode = Some(viewpoint);
        self.reset_controller(None);
        self.shake.advance(dt);
        let point = match self.controller {
            Controller::ObserverAuto(mut camera) => {
                let mut pose = observer_auto::Pose {
                    yaw: self.yaw_target,
                    pitch: self.pitch_target,
                    distance: self.distance_target,
                };
                let [x, y, _] = self.eye.current;
                let point = camera.advance(
                    dt,
                    viewpoint.agent,
                    agents,
                    [x, y],
                    self.since_mouse_rotation,
                    &mut pose,
                );
                self.pitch_from_distance = false;
                self.yaw_target = pose.yaw;
                self.pitch_target = pose.pitch;
                self.distance_target = pose.distance;
                self.controller = Controller::ObserverAuto(camera);
                point
            }
            Controller::Observer(mut point) => {
                let t = unit_clamp(OBSERVER_EASE * dt);
                for (p, to) in point.iter_mut().zip(viewpoint.point) {
                    *p += (to - *p) * t;
                }
                self.controller = Controller::Observer(point);
                point
            }
            _ => return,
        };
        self.rig(dt, STANDING_RATE, point, [1.0, 0.0], ground);
        self.advance_return(dt, ground);
    }

    /// The debug camera's keys this frame: `GameKeys`' bits
    /// (`crate::keybinds::game_keys::debug_bits`) and its speed scale `k`.
    pub const fn set_debug_keys(&mut self, bits: u32, scale: f32) {
        self.debug_keys = bits;
        self.debug_scale = scale;
    }

    /// GWToolbox's "Fix height when moving forward": the debug
    /// camera's forward and back move it level, at the view's heading.
    pub const fn set_debug_keep_height(&mut self, on: bool) {
        self.debug_keep_height = on;
    }

    /// GWToolbox's "Camera movement smoothing":
    /// the debug camera's key inputs ease in and out ([`smooth_movement`]).
    pub const fn set_debug_smoothing(&mut self, on: bool) {
        self.debug_smoothing = on;
    }

    /// GWToolbox's "Camera speed" (`cam_speed`, world units a second):
    /// the debug camera's speed rule scales by `speed / 1000`, its default.
    pub fn set_free_cam_speed(&mut self, speed: f32) {
        self.debug_speed_scale = speed / FREE_CAM_SPEED_DEFAULT;
    }

    /// GWToolbox's "Camera max distance" (`cam_max_distance`, clamped
    /// to 25-5000; the client's max distance): the standing and walking
    /// controllers' farthest distance (and the debug camera's), from their
    /// next advance.
    pub fn set_max_distance(&mut self, distance: f32) {
        let (lo, hi) = MAX_DISTANCE_RANGE;
        #[allow(clippy::cast_precision_loss, reason = "25..=5000, exact in f32")]
        let d = distance.clamp(lo as f32, hi as f32);
        self.standing_max_distance = d;
    }

    /// The camera shake `(magnitude, seconds)`: the
    /// shake restarts with these values ([`shake`]).
    pub const fn shake(&mut self, magnitude: f32, seconds: f32) {
        self.shake.start(magnitude, seconds);
    }

    /// The shaky camera `(a, b, s)`
    /// on the same manager state ([`shake::Shake::start_shaky`]).
    pub fn shake_shaky(&mut self, a: f32, b: f32, seconds: f32) {
        self.shake.start_shaky(a, b, seconds);
    }

    /// The shake offset this camera's last [`Self::get`] added. The client
    /// shakes whichever view is drawn, so the cinematic's view adds this same
    /// offset (a shake outlives a controller switch).
    #[must_use]
    pub fn shake_offset(&self) -> Option<[f32; 3]> {
        self.shake.last_offset()
    }

    /// The controller reset: the controller picked (observer, debug, dead, the
    /// walk, then the default), rebuilt only when it changes; the old one is
    /// undone first.
    fn reset_controller(&mut self, desired: Option<[f32; 2]>) {
        let wanted = if let Some(viewpoint) = self.observer_mode {
            let look = self.look.current;
            let look = look.iter().all(|v| v.is_finite()).then_some(look);
            if viewpoint.auto {
                let [x, y, z] = viewpoint.point;
                let start = [x, y, z + observer_auto::LIFT];
                Controller::ObserverAuto(observer_auto::ObserverAuto::new(start, look))
            } else {
                Controller::Observer(look.unwrap_or(viewpoint.point))
            }
        } else if self.debug_mode {
            Controller::Debug {
                point: self.eye.current,
                linear: DEBUG_START_SPEED,
                angular: DEBUG_START_SPEED,
            }
        } else if self.dead_mode.is_some() {
            Controller::Dead {
                sign: 1.0,
                orbiting: true,
                height: 0.0,
            }
        } else if self.walking_mode {
            Controller::KeyWalk
        } else {
            Controller::Default { aligned: true }
        };
        if wanted.same_kind(&self.controller) {
            return;
        }
        match self.controller {
            // Leaving the debug camera.
            Controller::Debug { .. } => self.flags &= !(FLAG_NO_PULL_IN | FLAG_NO_SLOPE),
            // Leaving the dead camera.
            Controller::Dead { .. } => self.min_distance = MIN_DISTANCE,
            Controller::Observer(_) | Controller::ObserverAuto(_) => {
                self.max_distance = MAX_DISTANCE;
                self.min_distance = MIN_DISTANCE;
                self.flags &= !(FLAG_NO_PULL_IN | FLAG_ALTITUDE_FLOOR);
            }
            Controller::Default { .. } | Controller::KeyWalk => {}
        }
        match wanted {
            Controller::Default { .. } => self.build_default(desired),
            Controller::Debug { .. } => {
                self.flags |= FLAG_PERSIST | FLAG_NO_PULL_IN | FLAG_NO_SLOPE;
                self.controller = wanted;
                // The eased inputs start at rest, as GWToolbox's.
                self.debug_eased = [0.0; 5];
            }
            Controller::Dead { .. } => self.build_dead(self.dead_mode.unwrap_or([1.0, 0.0])),
            Controller::KeyWalk => self.controller = wanted,
            Controller::Observer(_) => {
                let limits = [OBSERVER_FAR_DISTANCE, OBSERVER_NEAR_DISTANCE];
                self.build_observer(wanted, limits, OBSERVER_PITCH, OBSERVER_START_DISTANCE);
            }
            Controller::ObserverAuto(_) => {
                let [near, far] = observer_auto::DISTANCE;
                let [near_pitch, far_pitch] = observer_auto::PITCH;
                self.build_observer(wanted, [far, near], [far_pitch, near_pitch], near);
            }
        }
    }

    /// The observer controllers' construction: their limits and flags; from
    /// the follow camera (flag `0x20`) also the start `distance` with the
    /// pitch on the curve, the view's yaw kept. Between the two, and on a
    /// return from the free view, the viewer's own angles and distance stay.
    fn build_observer(
        &mut self,
        controller: Controller,
        limits: [f32; 2],
        pitch: [f32; 2],
        distance: f32,
    ) {
        self.controller = controller;
        [self.max_distance, self.min_distance] = limits;
        self.flags |= FLAG_NO_PULL_IN | FLAG_ALTITUDE_FLOOR;
        if self.flags & FLAG_PERSIST == 0 {
            return;
        }
        self.pitch_from_distance = true;
        self.curve_pitch = pitch;
        self.curve_distance = limits;
        self.height_target = 0.0;
        self.distance_target = distance;
        let (eye, look) = (self.eye.current, self.look.current);
        if eye.iter().chain(&look).all(|v| v.is_finite()) {
            self.yaw_target = atan2(look[1] - eye[1], look[0] - eye[0]);
        }
        self.flags &= !FLAG_PERSIST;
        self.unwrap_yaw();
    }

    /// The dead controller's construction: the orbit turns
    /// from the view's yaw toward `facing`'s the short way; the pitch follows
    /// the distance on the dead curve (45° at 700, 15° at 150); the target
    /// pulls out to 700, no nearer than 150; the aim height starts at 0;
    /// nothing persists (flag `0x20` cleared).
    fn build_dead(&mut self, facing: [f32; 2]) {
        let facing_yaw = atan2(facing[1], facing[0]);
        let (eye, look) = (self.eye.current, self.look.current);
        let view_yaw = atan2(look[1] - eye[1], look[0] - eye[0]);
        // `(|f − c| < π) == (c < f)`: +1, else −1.
        let sign = if ((facing_yaw - view_yaw).abs() < PI) == (view_yaw < facing_yaw) {
            1.0
        } else {
            -1.0
        };
        self.controller = Controller::Dead {
            sign,
            orbiting: true,
            height: 0.0,
        };
        self.pitch_from_distance = true;
        self.curve_pitch = [DEAD_FAR_PITCH, DEAD_NEAR_PITCH];
        self.curve_distance = [DEAD_FAR_DISTANCE, DEAD_NEAR_DISTANCE];
        self.distance_target = DEAD_FAR_DISTANCE;
        self.min_distance = DEAD_NEAR_DISTANCE;
        self.height_target = 0.0;
        self.yaw_target = view_yaw;
        self.flags &= !FLAG_PERSIST;
        self.unwrap_yaw();
    }

    /// The pitch from distance `d`: the mode-0
    /// pitch between the curve's near and far ends.
    fn pitch_from_curve(&self, d: f32) -> f32 {
        let [far_pitch, near_pitch] = self.curve_pitch;
        let [far, near] = self.curve_distance;
        let a = ((d + 1.0) - near).powf(PITCH_CURVE_POWER);
        let p1 = 1.0_f32.powf(PITCH_CURVE_POWER);
        // Ordered compares: NaN takes the else arms, as the client's.
        let f = if p1 < a {
            let b = ((far + 1.0) - near).powf(PITCH_CURVE_POWER);
            if b <= a { 1.0 } else { (a - p1) / (b - p1) }
        } else {
            0.0
        };
        near_pitch + (far_pitch - near_pitch) * f
    }

    /// The standing controller's construction.
    fn build_default(&mut self, desired: Option<[f32; 2]>) {
        self.controller = Controller::Default { aligned: true };
        self.flags |= FLAG_PERSIST;
        self.yaw_target = self.persist_yaw;
        self.distance_target = self.persist_distance;
        self.unwrap_yaw();
        if self.since_mouse_rotation >= MOUSE_QUIET_S
            && self.in_map >= MOUSE_QUIET_S
            && let Some([x, y]) = desired
        {
            self.yaw_target = atan2(y, x);
            self.persist_yaw();
        }
    }

    /// The keyboard look starts: the walk began turning.
    pub const fn on_keyboard_look(&mut self) {
        self.since_keyboard_look = 0.0;
    }

    /// A click ordered a move.
    pub const fn on_mouse_move(&mut self) {
        self.since_mouse_move = 0.0;
    }

    /// A click selected an agent.
    pub const fn on_mouse_select(&mut self) {
        self.since_selection = 0.0;
    }

    /// The camera's direction is detached: flag 1.
    #[must_use]
    pub const fn is_direction_detached(&self) -> bool {
        self.flags & FLAG_DETACHED != 0
    }

    /// The camera's invert: sets or clears [`FLAG_INVERT`]. It follows
    /// [`PREF_FLAG_INVERT_VERTICAL`]; a new camera is not inverted, the pref's
    /// default.
    pub const fn set_invert(&mut self, on: bool) {
        if on {
            self.flags |= FLAG_INVERT;
        } else {
            self.flags &= !FLAG_INVERT;
        }
    }

    /// [`FLAG_INVERT`] is set (the pad's look reads it).
    #[must_use]
    pub const fn is_inverted(&self) -> bool {
        self.flags & FLAG_INVERT != 0
    }

    /// The rotation speed: the mouse look's multiplier, at least
    /// [`ROTATION_SPEED_MIN`]. The Options window's "Camera Rotation Speed:"
    /// hands its value `/ 100`.
    pub fn set_rotation_speed(&mut self, speed: f32) {
        self.rotation_speed = speed.max(ROTATION_SPEED_MIN);
    }

    /// The mouse look: the yaw and pitch turn at once, and the desired direction is the new yaw.
    /// `delta` is in frame space, **y up** ([`frame_look_delta`]): `dy > 0` (the mouse moved up)
    /// lowers the pitch, the eye drops and the view looks up; [`FLAG_INVERT`] negates `dy`
    /// first.
    pub fn on_mouse_look(&mut self, delta: [f32; 2], player: &mut dyn DesiredDirection) {
        self.stop_dead_orbit();
        let detached = self.flags & FLAG_DETACHED != 0;
        // The standing controller's mouse look, which the debug controller shares.
        let standing = matches!(
            self.controller,
            Controller::Default { .. } | Controller::Debug { .. }
        );
        if standing && !detached {
            self.yaw_at_mouse = self.yaw_target;
        }
        let [dx, mut dy] = delta;
        // The mouse look: `dy = −dy` under flag 2.
        if self.flags & FLAG_INVERT != 0 {
            dy = -dy;
        }
        if dx != 0.0 {
            self.add_yaw(-dx * LOOK_RAD_PER_UNIT * self.rotation_speed);
        }
        if dy != 0.0 {
            self.add_pitch(-dy * LOOK_RAD_PER_UNIT * self.rotation_speed);
        }
        if !detached && self.yaw_target.is_finite() {
            player.set_desired(cos_sin(self.yaw_target));
        }
        self.since_mouse_rotation = 0.0;
    }

    /// The mouse wheel: the distance moves at once. `notches` is the wheel's
    /// `WM_MOUSEWHEEL` delta over 120, so a notch rolled forward, away from the
    /// user, is `+1` and zooms in.
    pub fn on_mouse_wheel(&mut self, notches: f32, player: &mut dyn DesiredDirection) {
        self.controller_wheel(notches, player);
        self.since_mouse_rotation = 0.0;
    }

    /// The controller's wheel. In first person the standing
    /// and walking controllers only count a wheel-out (`w < 0`: `−w` onto the
    /// counter). Else the base, and the
    /// standing controller enters first person when the target is then
    /// exactly [`FIRST_PERSON_AT`].
    fn controller_wheel(&mut self, notches: f32, player: &mut dyn DesiredDirection) {
        self.stop_dead_orbit();
        let follows = matches!(
            self.controller,
            Controller::Default { .. } | Controller::KeyWalk
        );
        if follows && self.first_person {
            if notches < 0.0 {
                self.first_person_out -= notches;
            }
            return;
        }
        // The standing controller's wheel; the debug controller's is the base plus
        // the desired-direction set too.
        let standing = matches!(
            self.controller,
            Controller::Default { .. } | Controller::Debug { .. }
        );
        if standing {
            self.yaw_at_mouse = self.yaw_target;
        }
        if notches != 0.0 {
            self.distance_target = (self.distance_target - notches * WHEEL_STEP)
                .min(self.max_distance)
                .max(self.min_distance);
            self.persist_distance();
            self.distance = self.distance_target;
            self.since_zoom = 0.0;
        }
        if standing && self.yaw_target.is_finite() {
            player.set_desired(cos_sin(self.yaw_target));
        }
        #[allow(clippy::float_cmp, reason = "the client compares the target exactly")]
        if matches!(self.controller, Controller::Default { .. })
            && self.distance_target == FIRST_PERSON_AT
        {
            self.first_person = true;
        }
    }

    /// The dead controller's mouse look / wheel,
    /// before the base: the orbit stops, and the pitch is
    /// free again.
    const fn stop_dead_orbit(&mut self) {
        if let Controller::Dead { orbiting, .. } = &mut self.controller {
            *orbiting = false;
            self.pitch_from_distance = false;
        }
    }

    /// The first-person timer at the top of the standing and walking
    /// controllers' advance: a wheel-out total
    /// above [`FIRST_PERSON_LEAVE_OUT`] leaves first person and steps one
    /// notch out (the controller's own wheel `(−1)`, under the limits
    /// still in force); else a positive total decays by `(dt + dt) · 0.25`.
    fn first_person_timer(&mut self, dt: f32, player: &mut dyn DesiredDirection) {
        if !self.first_person {
            return;
        }
        if self.first_person_out > FIRST_PERSON_LEAVE_OUT {
            self.first_person = false;
            self.first_person_out = 0.0;
            self.controller_wheel(-1.0, player);
            return;
        }
        if 0.0 < self.first_person_out {
            let out = self.first_person_out + (dt + dt) * -FIRST_PERSON_DECAY;
            self.first_person_out = if out <= 0.0 { 0.0 } else { out };
        }
    }

    /// The standing and walking controllers' limits:
    /// first person (2, 1), else (the max distance, 25): 900 unless
    /// GWToolbox's "Camera max distance" moves it. The buffs'
    /// (550, 400) are not modelled.
    const fn follow_limits(&mut self) {
        if self.first_person {
            self.max_distance = FIRST_PERSON_MAX_DISTANCE;
            self.min_distance = FIRST_PERSON_MIN_DISTANCE;
        } else {
            self.max_distance = self.standing_max_distance;
            self.min_distance = MIN_DISTANCE;
        }
    }

    /// Whether the camera is in first person.
    #[must_use]
    pub const fn first_person(&self) -> bool {
        self.first_person
    }

    /// The mouse look with the middle button: the distance moves at once, `−dy ·
    /// 750 · s`, slowed toward the near limit while zooming in; the zoom clock
    /// restarts. `dy` is frame space, y up ([`frame_look_delta`]: the mouse
    /// moved up zooms in), negated under [`FLAG_INVERT`] as the look's is.
    /// **OURS:** `dy` counts in `frame_height`s (see [`ZOOM_DRAG_SCALE`]); the
    /// client counts it in pixels and saturates. The rest is the mouse look's:
    /// the standing controllers' yaw at the mouse, the desired direction unless
    /// detached, the mouse-rotation clock.
    pub fn on_mouse_zoom(&mut self, dy: f32, frame_height: f32, player: &mut dyn DesiredDirection) {
        // The dead controller's mouse look takes the drag too.
        self.stop_dead_orbit();
        let detached = self.flags & FLAG_DETACHED != 0;
        let standing = matches!(
            self.controller,
            Controller::Default { .. } | Controller::Debug { .. }
        );
        if standing && !detached {
            self.yaw_at_mouse = self.yaw_target;
        }
        let mut dy = dy / frame_height;
        if self.flags & FLAG_INVERT != 0 {
            dy = -dy;
        }
        // Only an exact zero is no drag (NaN goes on).
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        if dy != 0.0 {
            // An ordered `0 < dy` slows; NaN does not.
            let s = if 0.0 < dy {
                let r = (self.distance_target - ZOOM_DRAG_SLOW_FROM) / ZOOM_DRAG_SLOW_SPAN;
                client_max(ZOOM_DRAG_SLOW_MIN, client_min(1.0, r))
            } else {
                1.0
            };
            self.add_distance(-dy * ZOOM_DRAG_SCALE * s);
            self.since_zoom = 0.0;
        }
        if !detached && self.yaw_target.is_finite() {
            player.set_desired(cos_sin(self.yaw_target));
        }
        self.since_mouse_rotation = 0.0;
    }

    /// Add distance `δ`: the target moves by `δ` and clamps — `<= max` else max
    /// (so NaN is the max), then `< min` is the min — persisted; instant, the
    /// distance too.
    fn add_distance(&mut self, delta: f32) {
        let mut target = delta + self.distance_target;
        if target <= self.max_distance {
            if target < self.min_distance {
                target = self.min_distance;
            }
        } else {
            target = self.max_distance;
        }
        self.distance_target = target;
        self.persist_distance();
        self.distance = target;
    }

    /// Add yaw `δ`. Before the first frame seeds the yaw there is none to turn:
    /// the unset target stays unset rather than becoming NaN.
    fn add_yaw(&mut self, delta: f32) {
        if !self.yaw_target.is_finite() {
            return;
        }
        self.yaw_target = wrap(self.yaw_target + delta);
        self.persist_yaw();
        self.yaw = self.yaw_target;
    }

    /// Add pitch `δ`: free pitch again (mode 1).
    fn add_pitch(&mut self, delta: f32) {
        self.pitch_from_distance = false;
        self.pitch_target =
            (self.pitch_target + delta).clamp(-PITCH_TARGET_LIMIT, PITCH_TARGET_LIMIT);
        self.persist_pitch();
        self.pitch = self.pitch_target;
    }

    /// With flag `0x20`, persists the yaw target.
    const fn persist_yaw(&mut self) {
        if self.flags & FLAG_PERSIST != 0 {
            self.persist_yaw = self.yaw_target;
        }
    }

    /// With flag `0x20`, persists the pitch target.
    const fn persist_pitch(&mut self) {
        if self.flags & FLAG_PERSIST != 0 {
            self.persist_pitch = self.pitch_target;
        }
    }

    /// With flag `0x20`, persists the distance target.
    const fn persist_distance(&mut self) {
        if self.flags & FLAG_PERSIST != 0 {
            self.persist_distance = self.distance_target;
        }
    }

    /// A finite yaw more than π from the target moves by 2π, so the ease takes
    /// the short way.
    fn unwrap_yaw(&mut self) {
        if !self.yaw.is_finite() {
            return;
        }
        if self.yaw - self.yaw_target > PI {
            self.yaw -= TAU;
        } else if self.yaw_target - self.yaw > PI {
            self.yaw += TAU;
        }
    }

    /// Aligned: the yaw target within 1° of `desired`; NaN is not aligned.
    fn aligned(&self, desired: Option<[f32; 2]>) -> bool {
        desired.is_some_and(|[x, y]| wrap(self.yaw_target - atan2(y, x)).abs() <= ALIGNED_RAD)
    }

    /// One frame: `None` keeps the last pose (no agent). No ground: the eye is
    /// not kept out of the terrain ([`Self::advance_on`]).
    pub fn advance(
        &mut self,
        dt: f32,
        agent: Option<&FollowTarget>,
        player: &mut dyn DesiredDirection,
    ) -> bool {
        self.advance_on(dt, agent, player, None)
    }

    /// [`Self::advance`] over `ground`: the rig keeps the eye clear of its
    /// terrain (the clearance, [`terrain`]).
    pub fn advance_on(
        &mut self,
        dt: f32,
        agent: Option<&FollowTarget>,
        player: &mut dyn DesiredDirection,
        ground: Option<&CameraGround<'_>>,
    ) -> bool {
        // The shake runs first, before the controller.
        self.shake.advance(dt);
        let Some(agent) = agent else {
            return false;
        };
        let mut p = agent.position;
        if matches!(
            self.controller,
            Controller::Default { .. } | Controller::KeyWalk
        ) {
            self.first_person_timer(dt, player);
            self.follow_limits();
        }
        match self.controller {
            Controller::Default { aligned } => {
                let fraction = if agent.low {
                    LOW_HEAD_FRACTION
                } else {
                    HEAD_FRACTION
                };
                p[2] -= agent.height * fraction;
                let desired = player.desired();
                let keyboard_after_mouse = self.since_keyboard_look < self.since_mouse_rotation
                    && self.since_keyboard_look < self.since_mouse_move;
                let aligned = if keyboard_after_mouse {
                    let aligned = aligned || self.aligned(desired);
                    if aligned {
                        player.set_desired(agent.facing);
                    }
                    aligned
                } else {
                    self.aligned(desired)
                };
                self.controller = Controller::Default { aligned };
                self.rig(dt, STANDING_RATE, p, agent.facing, ground);
            }
            Controller::KeyWalk => {
                p[2] -= agent.height * HEAD_FRACTION;
                let desired = player.desired().unwrap_or(agent.facing);
                if self.since_mouse_rotation >= MOUSE_QUIET_S
                    && self.in_map >= MOUSE_QUIET_S
                    && self.flags & FLAG_DETACHED == 0
                {
                    self.yaw_target = atan2(desired[1], desired[0]);
                    self.persist_yaw();
                    self.unwrap_yaw();
                }
                if self.since_selection >= CREEP_IDLE_S
                    && self.since_mouse_move >= CREEP_IDLE_S
                    && self.since_zoom == f32::INFINITY
                    && self.distance_target > CREEP_DISTANCE
                {
                    self.distance_target +=
                        (-CREEP_SPEED * dt).max(CREEP_DISTANCE - self.distance_target);
                    self.persist_distance();
                }
                self.rig(dt, WALKING_RATE, p, desired, ground);
            }
            Controller::Debug {
                point,
                linear,
                angular,
            } => self.advance_debug(dt, point, linear, angular, ground),
            Controller::Dead {
                sign,
                orbiting,
                height,
            } => self.advance_dead(dt, agent, (sign, orbiting, height), ground),
            // [`Self::advance_observer`]'s.
            Controller::Observer(_) | Controller::ObserverAuto(_) => return false,
        }
        true
    }

    /// The dead controller's advance: while orbiting, the
    /// yaw target turns `dt · 0.04 · sign` (one wrap into ±π); the aim
    /// height eases at 100/s toward the feet of a dead agent, else
    /// `−0.92 · height`; then the rig at rate 0.2 on the agent's position.
    fn advance_dead(
        &mut self,
        dt: f32,
        agent: &FollowTarget,
        (sign, orbiting, mut height): (f32, bool, f32),
        ground: Option<&CameraGround<'_>>,
    ) {
        if orbiting {
            let mut yaw = dt * DEAD_ORBIT_RAD_PER_S * sign + self.yaw_target;
            if yaw > PI {
                yaw -= TAU;
            } else if yaw < -PI {
                yaw += TAU;
            }
            self.yaw_target = yaw;
            self.persist_yaw();
            self.unwrap_yaw();
        }
        let aim = if agent.dead {
            0.0
        } else {
            agent.height * -HEAD_FRACTION
        };
        let step = dt * DEAD_HEIGHT_SPEED;
        if height < aim {
            height += step.min(aim - height);
        } else if aim < height {
            height -= step.min(height - aim);
        }
        self.controller = Controller::Dead {
            sign,
            orbiting,
            height,
        };
        self.height_target = height;
        self.rig(dt, DEAD_RATE, agent.position, agent.facing, ground);
    }

    /// The debug controller's advance,
    /// in its order: the turns (instant), the moves of the look-at point
    /// along the view, the two speed rules, the limits, then the rig at rate
    /// 6 on the point. Not ported: the Alt chat line, the preset restore.
    fn advance_debug(
        &mut self,
        dt: f32,
        mut point: [f32; 3],
        linear: f32,
        angular: f32,
        ground: Option<&CameraGround<'_>>,
    ) {
        use crate::keybinds::game_keys::debug_bits as bit;
        let (bits, k) = (self.debug_keys, self.debug_scale * self.debug_speed_scale);
        // Each key pair as -1..1 (forward, side, vertical, yaw, pitch);
        // eased when the switch is on.
        let axis = |plus: u32, minus: u32| {
            f32::from(u8::from(bits & plus != 0)) - f32::from(u8::from(bits & minus != 0))
        };
        let raw = [
            axis(bit::FORWARD, bit::BACK),
            axis(bit::LEFT, bit::RIGHT),
            axis(bit::DOWN, bit::UP),
            axis(bit::YAW_LEFT, bit::YAW_RIGHT),
            axis(bit::PITCH_UP, bit::PITCH_DOWN),
        ];
        for (k, (eased, raw)) in self.debug_eased.iter_mut().zip(raw).enumerate() {
            *eased = if self.debug_smoothing {
                let rate = if k < 3 {
                    FREE_CAM_MOVE_SMOOTHING
                } else {
                    FREE_CAM_TURN_SMOOTHING
                };
                smooth_movement(*eased, raw, dt, rate)
            } else {
                raw
            };
        }
        let [forward, side, vertical, yaw, pitch] = self.debug_eased;
        if yaw != 0.0 {
            self.add_yaw(angular * DEBUG_TURN_RAD * dt * yaw);
        }
        if pitch != 0.0 {
            self.add_pitch(angular * DEBUG_TURN_RAD * dt * pitch);
        }
        // `normalise(target − eye)` of the smoothed points.
        let (eye, look) = (self.eye.current, self.look.current);
        let v = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
        let inv = eden_compat::table_inv_sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
        let view = [v[0] * inv, v[1] * inv, v[2] * inv];
        // `forward_fix_z` (OURS on this camera: GWToolbox moves its own unlocked camera
        // by `cos/sin(yaw)` with `forward_fix_z`): the heading, level.
        let level = {
            let [x, y] = normalised(view[0], view[1]);
            [x, y, 0.0]
        };
        let dir = if self.debug_keep_height && view[0].hypot(view[1]) > 0.0 {
            level
        } else {
            view
        };
        if forward != 0.0 {
            for (p, d) in point.iter_mut().zip(dir) {
                *p += (d * linear) * dt * forward;
            }
        }
        if side != 0.0 {
            point[0] -= view[1] * linear * dt * side;
            point[1] += linear * view[0] * dt * side;
        }
        if vertical != 0.0 {
            point[2] += linear * dt * DEBUG_VERTICAL * vertical;
        }
        let linear = debug_speed(linear, bits & bit::MOVES != 0, dt, k);
        let angular = debug_speed(angular, bits & bit::TURNS != 0, dt, k);
        self.controller = Controller::Debug {
            point,
            linear,
            angular,
        };
        self.max_distance = self.standing_max_distance;
        self.min_distance = MIN_DISTANCE;
        self.rig(dt, STANDING_RATE, point, [1.0, 0.0], ground);
    }

    /// The rig advance, with the slope step, the altitude floor, the sight
    /// pull-in (`sight`) and the terrain clearance on `ground`.
    #[allow(
        clippy::too_many_lines,
        reason = "one client routine, kept in its order"
    )]
    fn rig(
        &mut self,
        dt: f32,
        rate: f32,
        target: [f32; 3],
        fallback: [f32; 2],
        ground: Option<&CameraGround<'_>>,
    ) {
        if self.yaw_target == f32::INFINITY {
            self.yaw_target = atan2(fallback[1], fallback[0]);
        }
        if self.yaw == f32::INFINITY {
            self.yaw = self.yaw_target;
        }
        if self.persist_yaw == f32::INFINITY {
            self.persist_yaw = self.yaw_target;
        }
        #[allow(clippy::float_cmp, reason = "the client compares the rate exactly")]
        let rate = if rate == STANDING_RATE {
            self.rate + unit_clamp(dt) * (STANDING_RATE - self.rate)
        } else {
            rate
        };
        self.rate = rate;

        self.distance_target = self
            .distance_target
            .max(self.min_distance)
            .min(self.max_distance);
        if self.pitch_from_distance {
            self.pitch_target = self.pitch_from_curve(self.distance_target);
        }
        let t = if self.smoothing {
            unit_clamp(rate * dt)
        } else {
            1.0
        };
        self.yaw = angle_ease(self.yaw, self.yaw_target, t);
        self.pitch = angle_ease(self.pitch, self.pitch_target, t);
        self.distance += (self.distance_target - self.distance) * t;
        self.height_offset += (self.height_target - self.height_offset) * t;
        if !self.pitch_from_distance && self.pitch < 0.0 {
            let [c, _] = cos_sin(self.pitch + HALF_PI);
            let c = c.max(LOOK_UP_COS_MIN);
            self.distance = self.distance.min(LOOK_UP_DROP / c).max(self.min_distance);
        }

        let mut look = [
            target[0],
            target[1],
            (self.height_offset + target[2]).min(FLOOR_Z),
        ];
        let [c, s] = cos_sin(self.yaw);
        let d = self.distance;
        // `(flags & 0x18) == 0`: each eye's line lifted over the terrain
        // between it and the target (the slope pitch); no ground, the
        // pitch as it is.
        let (pitch_a, pitch_b) = match ground {
            Some(ground) if self.flags & (FLAG_ALTITUDE_FLOOR | FLAG_NO_SLOPE) == 0 => (
                terrain::slope_pitch(ground, [c, s], self.pitch, d, look),
                terrain::slope_pitch(ground, [-c, -s], self.pitch, d, look),
            ),
            _ => (self.pitch, self.pitch),
        };
        let [cos_a, sin_a] = cos_sin(pitch_a);
        let [cos_b, sin_b] = cos_sin(pitch_b);
        let mut eye = [
            look[0] - c * cos_a * d,
            look[1] - s * cos_a * d,
            look[2] - sin_a * d,
        ];
        let mut eye_reversed = [
            look[0] + c * cos_b * d,
            look[1] + s * cos_b * d,
            look[2] - sin_b * d,
        ];
        let floor = ground
            .filter(|_| self.flags & (FLAG_ALTITUDE_FLOOR | FLAG_NO_SLOPE) == FLAG_ALTITUDE_FLOOR);
        if let Some(ground) = floor {
            for eye in [&mut eye, &mut eye_reversed] {
                eye[2] = eye[2].min(terrain::altitude(ground, *eye) - OBSERVER_CLEARANCE);
            }
        }
        let mut lift = 0.0_f32;
        if eye[2] > FLOOR_Z {
            lift = FLOOR_Z - eye[2];
        }
        if eye_reversed[2] > FLOOR_Z {
            lift = lift.min(FLOOR_Z - eye_reversed[2]);
        }
        if lift != 0.0 {
            eye[2] += lift;
            eye_reversed[2] += lift;
            look[2] += lift;
        }
        // Without flag 4 and past 55: the sight pull-in (the goal moves to the
        // first hull entry; the eye's smoothing glides it), then, past 25, the
        // clearance on the pulled eye. Only the normal eye.
        if self.flags & FLAG_NO_PULL_IN == 0
            && self.distance > PULL_IN_MIN_DISTANCE
            && let Some(ground) = ground
        {
            let hit = ground.sight.and_then(|s| {
                sight::sight_intersect(s.chunk, s.state, look, eye, sight::SIGHT_MASK_CAMERA)
            });
            if let Some(frac) = hit {
                eye = [
                    look[0] + (eye[0] - look[0]) * frac,
                    look[1] + (eye[1] - look[1]) * frac,
                    look[2] + (eye[2] - look[2]) * frac,
                ];
            }
            if self.distance > CLEARANCE_MIN_DISTANCE {
                eye = terrain::terrain_clearance(ground, eye, terrain::CLEARANCE_RADIUS);
            }
        }
        if !self.smoothing {
            // Smoothing off: every smoothed point IS its goal (`current = goal`).
            for (point, goal) in [
                (&mut self.eye, eye),
                (&mut self.eye_reversed, eye_reversed),
                (&mut self.look, look),
            ] {
                point.goal = goal;
                point.current = goal;
            }
        }
        let smooth = unit_clamp(SMOOTH_RATE * dt);
        self.eye.advance(smooth, eye);
        // **OURS**: the drawn eye glides straight to its goal, through a hill
        // between the two; the client lets it, Eden lifts it over.
        if let Some(ground) = floor {
            self.eye.current[2] += terrain::lift_over(ground, self.eye.current);
        }
        self.eye_reversed.advance(smooth, eye_reversed);
        self.look.advance(smooth, look);
        let fov_t = if self.smoothing {
            unit_clamp(FOV_RATE * dt)
        } else {
            1.0
        };
        self.fov_eased += fov_t * (self.fov - self.fov_eased);
        for timer in [
            &mut self.since_keyboard_look,
            &mut self.since_mouse_rotation,
            &mut self.since_mouse_move,
            &mut self.since_selection,
            &mut self.in_map,
            &mut self.since_zoom,
        ] {
            *timer += dt;
        }
    }

    /// The eye, the look-at point and the eased fov; when the eye stands over
    /// the target, the previous distinct pair.
    pub fn get(&mut self) -> ([f32; 3], [f32; 3], f32) {
        let (mut eye, mut look) = self
            .returning
            .map_or((self.eye.current, self.look.current), |back| back.view);
        // The shake's offset on both, before the over test.
        if let Some(d) = self.shake.offset() {
            for ((e, l), o) in eye.iter_mut().zip(look.iter_mut()).zip(d) {
                *e += o;
                *l += o;
            }
        }
        #[allow(clippy::float_cmp, reason = "the client compares exactly")]
        let over = eye[0] == look[0] && eye[1] == look[1];
        let (eye, look) = if let (true, Some(pair)) = (over, self.last_pair) {
            pair
        } else {
            self.last_pair = Some((eye, look));
            (eye, look)
        };
        (eye, look, self.fov_eased)
    }

    /// The camera vector: `target − eye`, not normalised.
    pub fn vector(&mut self) -> [f32; 3] {
        let (eye, look, _) = self.get();
        [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]]
    }

    /// The walk's seed from [`Self::vector`] (the walk normalises its
    /// xy with the table root).
    pub fn walk_seed(&mut self) -> [f32; 2] {
        let [x, y, _] = self.vector();
        normalised(x, y)
    }

    /// The current yaw, rad (may sit outside `[−π, π]`).
    #[must_use]
    pub const fn yaw(&self) -> f32 {
        self.yaw
    }

    /// The yaw target, rad.
    #[must_use]
    pub const fn yaw_target(&self) -> f32 {
        self.yaw_target
    }

    /// The current distance, world units.
    #[must_use]
    pub const fn distance(&self) -> f32 {
        self.distance
    }

    /// Whether the walking controller runs.
    #[must_use]
    pub fn walking(&self) -> bool {
        self.controller == Controller::KeyWalk
    }
}

#[cfg(test)]
mod observer_tests;
#[cfg(test)]
mod tests;
