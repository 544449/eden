//! The pad's camera rules, pure (no wiring yet):
//! the gamepad walk controller's goals and the right stick's look.
//!
//! [`look_delta`], [`stick_direction`] and [`gamepad_walk_goal`] port the
//! client's gamepad look and the gamepad walk controller:
//! - the look: `y` negated unless camera pref bit `& 2`; each frame the camera
//!   manager feeds the mouse look `(dt·x·1600, dt·y·1600)` while either is
//!   non-zero; the stick as a unit vector;
//! - the walk's goals: the pivot (agent position raised by `0.92·height`, or by
//!   80 in the raised mode, or by 180 and 150 ahead in the ahead mode), the yaw
//!   goal and its rate (face the tracked agent at 3.0; while blending in at
//!   8.0, on the latch's first frame goal and current both the camera's own
//!   yaw; else the agent's facing at 0.7, the latch cleared), the current yaw
//!   moved by `±2π` to within π of a new goal; the distance pair `{900, 25}` /
//!   `{550, 400}` / `{2, 1}`.
//!
//! The game world is `−Z` up: "raised by `h`" is `z − h`. What the two modes and the camera
//! flag are is not known. The caller says whether the blend-in condition holds
//! ([`GamepadWalkInput::blending`]).

use std::f32::consts::{PI, TAU};

/// The look's scale: `dt · axis · 1600` (the camera manager's advance).
pub const LOOK_SCALE: f32 = 1600.0;
/// The pivot height over the agent, as a fraction of its height.
pub const PIVOT_HEIGHT_FRACTION: f32 = 0.92;
/// The raised mode's pivot height.
pub const PIVOT_MODE8_RAISE: f32 = 80.0;
/// The ahead mode's pivot height.
pub const PIVOT_MODE4_RAISE: f32 = 180.0;
/// The ahead mode's pivot, ahead along the facing.
pub const PIVOT_MODE4_AHEAD: f32 = 150.0;
/// The blend rate toward a tracked agent.
pub const RATE_TRACK: f32 = 3.0;
/// The blend rate while blending in.
pub const RATE_BLEND_IN: f32 = 8.0;
/// The blend rate following behind the character.
pub const RATE_FOLLOW: f32 = 0.7;
/// The distance pair (max, min) per mode.
pub const DISTANCE_DEFAULT: [f32; 2] = [900.0, 25.0];
/// The ahead mode's distance pair.
pub const DISTANCE_MODE4: [f32; 2] = [550.0, 400.0];
/// The pair while is set.
pub const DISTANCE_SPECIAL: [f32; 2] = [2.0, 1.0];

/// The right stick's look for one frame of `dt` seconds: the mouse-look
/// delta the base mouse look takes, `None` for a centred stick.
/// `invert` is the camera pref bit (`& 2`): set, y is not negated.
#[must_use]
pub fn look_delta(stick: [f32; 2], dt: f32, invert: bool) -> Option<[f32; 2]> {
    let y = if invert { stick[1] } else { -stick[1] };
    if stick[0] == 0.0 && y == 0.0 {
        return None;
    }
    Some([dt * stick[0] * LOOK_SCALE, dt * y * LOOK_SCALE])
}

/// The stick as a unit vector (the table inverse square root of its square
/// length); `None` for a centred stick.
#[must_use]
pub fn stick_direction(stick: [f32; 2]) -> Option<[f32; 2]> {
    let len2 = stick[0] * stick[0] + stick[1] * stick[1];
    if len2 <= 0.0 {
        return None;
    }
    let inv = len2.sqrt().recip();
    Some([stick[0] * inv, stick[1] * inv])
}

/// What the advance reads.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent input states")]
pub struct GamepadWalkInput {
    /// The agent's position.
    pub position: [f32; 3],
    /// Its facing, a unit vector.
    pub facing: [f32; 2],
    /// Its height.
    pub height: f32,
    /// A tracked agent's position, if one.
    pub tracked: Option<[f32; 3]>,
    /// The ahead mode (pivot ahead).
    pub mode_ahead: bool,
    /// The raised mode.
    pub mode_raised: bool,
    /// The camera is still blending in (the caller's reading of the
    /// condition).
    pub blending: bool,
    /// The camera's eye-to-pivot yaw (`atan2` of the camera's own vector).
    pub camera_yaw: f32,
    /// The camera's current yaw, `INFINITY` for none.
    pub current_yaw: f32,
    /// The controller's blend-in latch: set after the first blending frame took
    /// the camera's yaw.
    pub latched: bool,
    /// The first-person flag.
    pub special: bool,
}

/// What the walk controller's advance hands the rig advance and keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GamepadWalkGoal {
    /// The pivot.
    pub pivot: [f32; 3],
    /// A new yaw goal; `None` keeps the camera's.
    pub yaw: Option<f32>,
    /// The camera's current yaw after the step: moved by `±2π` toward a new
    /// goal, or set to it on the latch's first frame.
    pub current_yaw: f32,
    /// The blend rate.
    pub rate: f32,
    /// The distance pair (max, min).
    pub distance: [f32; 2],
    /// The latch after this frame.
    pub latched: bool,
}

/// `current` moved by `±2π` to within π of `goal` (unchanged when infinite:
/// no yaw yet).
fn unwrap_toward(current: f32, goal: f32) -> f32 {
    if !current.is_finite() {
        return current;
    }
    if current - goal > PI {
        current - TAU
    } else if goal - current > PI {
        current + TAU
    } else {
        current
    }
}

/// The gamepad walk controller's goals for one frame.
#[must_use]
pub fn gamepad_walk_goal(input: &GamepadWalkInput) -> GamepadWalkGoal {
    let [x, y, z] = input.position;
    let pivot = if input.mode_ahead {
        [
            x + input.facing[0] * PIVOT_MODE4_AHEAD,
            y + input.facing[1] * PIVOT_MODE4_AHEAD,
            z - PIVOT_MODE4_RAISE,
        ]
    } else if input.mode_raised {
        [x, y, z - PIVOT_MODE8_RAISE]
    } else {
        [x, y, z - PIVOT_HEIGHT_FRACTION * input.height]
    };
    let distance = if input.special {
        DISTANCE_SPECIAL
    } else if input.mode_ahead {
        DISTANCE_MODE4
    } else {
        DISTANCE_DEFAULT
    };
    let goal = |yaw: Option<f32>, current_yaw: f32, rate: f32, latched: bool| GamepadWalkGoal {
        pivot,
        yaw,
        current_yaw,
        rate,
        distance,
        latched,
    };
    if let Some(t) = input.tracked {
        let yaw = (t[1] - y).atan2(t[0] - x);
        return goal(
            Some(yaw),
            unwrap_toward(input.current_yaw, yaw),
            RATE_TRACK,
            input.latched,
        );
    }
    if input.blending {
        if input.latched {
            return goal(None, input.current_yaw, RATE_BLEND_IN, true);
        }
        return goal(
            Some(input.camera_yaw),
            input.camera_yaw,
            RATE_BLEND_IN,
            true,
        );
    }
    let yaw = input.facing[1].atan2(input.facing[0]);
    goal(
        Some(yaw),
        unwrap_toward(input.current_yaw, yaw),
        RATE_FOLLOW,
        false,
    )
}

#[cfg(test)]
mod tests;
