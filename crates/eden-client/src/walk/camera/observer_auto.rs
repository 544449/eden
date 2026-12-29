//! The observer's auto camera (camera mode 8, the observer box's Auto tick):
//! the point follows the cluster of agents round the observed one, looks
//! toward the other team's mean further out, and zooms out on a jump.
//!
//! Coordinates are the client's world units (`x`, `y` on the ground, `z` the
//! altitude, smaller is higher). The rig that chases the point is
//! [`super::FollowCamera`]'s.

use std::f32::consts::{FRAC_PI_4, FRAC_PI_8, PI, TAU};

/// The cluster's radius round the observed agent.
pub const CLUSTER: f32 = 168.0;
/// The others' band, nearest and furthest.
pub const OTHERS: [f32; 2] = [1000.0, 2000.0];
/// The look offset toward the others.
pub const LOOK_AHEAD: f32 = 600.0;
/// The near and far distance (the camera's range).
pub const DISTANCE: [f32; 2] = [500.0, 2250.0];
/// A point jump at least this far zooms out.
pub const JUMP: f32 = 2000.0;
/// The pitch at the near and the far distance.
pub const PITCH: [f32; 2] = [FRAC_PI_8, FRAC_PI_4];
/// The pitch's bound either way.
pub const PITCH_MAX: f32 = 0.942_477_9;
/// The yaw error past which the yaw ramp climbs.
pub const YAW_SLACK: f32 = PI / 16.0;
/// The ramps' top.
pub const RAMP_MAX: f32 = 2.0;
/// The lift of the point over the cluster's mean.
pub const LIFT: f32 = 100.0;

/// One agent the camera can count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// Its position.
    pub position: [f32; 3],
    /// Its team token (`0`: none).
    pub team: u32,
}

/// The camera fields the auto camera steers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The yaw, radians.
    pub yaw: f32,
    /// The pitch, radians.
    pub pitch: f32,
    /// The distance from the point.
    pub distance: f32,
}

/// The mean position of the agents whose ground distance from `centre` is
/// in `[near, far]`, skipping those of `team` when it is not `0`; none:
/// `centre`.
#[must_use]
pub fn find_average(
    centre: [f32; 3],
    near: f32,
    far: f32,
    team: u32,
    agents: &[Agent],
) -> [f32; 3] {
    let (mut sum, mut n) = ([0.0f32; 3], 0u32);
    for a in agents {
        if team != 0 && a.team == team {
            continue;
        }
        let [dx, dy] = [a.position[0] - centre[0], a.position[1] - centre[1]];
        let d = dx * dx + dy * dy;
        if (near * near..=far * far).contains(&d) {
            for (s, p) in sum.iter_mut().zip(a.position) {
                *s += p;
            }
            n = n.saturating_add(1);
        }
    }
    if n == 0 {
        return centre;
    }
    #[allow(clippy::cast_precision_loss, reason = "an agent count")]
    let n = n as f32;
    sum.map(|s| s / n)
}

/// `a` into `(−π, π]` once either way, as the client's.
fn wrap(a: f32) -> f32 {
    if a > PI {
        a - TAU
    } else if a < -PI {
        a + TAU
    } else {
        a
    }
}

/// The pitch for distance `d`: near's at the near distance, rising to far's
/// on a power 0.35 curve.
#[must_use]
pub fn pitch_for(d: f32) -> f32 {
    let [near, far] = DISTANCE;
    let a = (d + 1.0 - near).max(0.0).powf(0.35);
    let b = (far + 1.0 - near).powf(0.35);
    let t = if a <= 1.0 {
        0.0
    } else if a < b {
        (a - 1.0) / (b - 1.0)
    } else {
        1.0
    };
    (PITCH[1] - PITCH[0]) * t + PITCH[0]
}

/// The auto camera's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObserverAuto {
    yaw_ramp: f32,
    move_ramp: f32,
    /// The point the camera chases.
    current: [f32; 3],
    /// The last frame's target.
    last: [f32; 3],
}

impl ObserverAuto {
    /// Made at `start` (the observed agent, else the marker) with the
    /// camera's look point, when it has one, as the first point.
    #[must_use]
    pub fn new(start: [f32; 3], look: Option<[f32; 3]>) -> Self {
        let last = [start[0], start[1], start[2] - LIFT];
        Self {
            yaw_ramp: 1.0,
            move_ramp: 1.0,
            current: look.unwrap_or(last),
            last,
        }
    }

    /// The point the camera chases.
    #[must_use]
    pub const fn point(&self) -> [f32; 3] {
        self.current
    }

    /// One frame of `dt` s: `followed` is the observed agent's position and
    /// team (`None`: the last target stands); `eye` the camera's eye on the
    /// ground; `clock` the seconds since the viewer last turned or zoomed the
    /// camera: nothing steers for 2 s, and in full from 7 s on.
    /// Steers `pose` and returns the point to chase.
    pub fn advance(
        &mut self,
        dt: f32,
        followed: Option<([f32; 3], u32)>,
        agents: &[Agent],
        eye: [f32; 2],
        clock: f32,
        pose: &mut Pose,
    ) -> [f32; 3] {
        let origin = followed.map_or(self.last, |(p, _)| p);
        let mut c = find_average(origin, 0.0, CLUSTER, 0, agents);
        #[allow(clippy::float_cmp, reason = "the client's exact compare")]
        let moved = c != self.last;
        if moved {
            c[2] -= LIFT;
        }
        let team = followed.map_or(0, |(_, t)| t);
        let others = find_average(c, OTHERS[0], OTHERS[1], team, agents);
        let [dx, dy] = [others[0] - c[0], others[1] - c[1]];
        let offset = if dx * dx + dy * dy > OTHERS[0] * OTHERS[0] {
            let step = (dy.atan2(dx) / FRAC_PI_4).round() * FRAC_PI_4;
            [LOOK_AHEAD * step.cos(), LOOK_AHEAD * step.sin()]
        } else {
            [0.0; 2]
        };
        let jump = c
            .iter()
            .zip(self.current)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>();
        let target = if jump.sqrt() >= JUMP {
            DISTANCE[1]
        } else {
            DISTANCE[0]
        };
        let ramp_in = if clock >= 7.0 {
            1.0
        } else {
            (clock - 2.0).max(0.0) * 0.2
        };
        // Yaw toward the look point.
        let want = (c[1] + offset[1] - eye[1]).atan2(c[0] + offset[0] - eye[0]);
        let err = wrap(want - pose.yaw);
        self.yaw_ramp = if err.abs() > YAW_SLACK {
            (self.yaw_ramp + dt).min(RAMP_MAX)
        } else {
            (self.yaw_ramp - dt).max(0.0)
        };
        pose.yaw = wrap(pose.yaw + err * (dt * self.yaw_ramp * ramp_in).min(1.0));
        let ease = (dt * ramp_in).min(1.0);
        pose.pitch =
            (pose.pitch + (pitch_for(target) - pose.pitch) * ease).clamp(-PITCH_MAX, PITCH_MAX);
        pose.distance =
            (pose.distance + (target - pose.distance) * ease).clamp(DISTANCE[0], DISTANCE[1]);
        // The point toward the target, its speed capped by the distance.
        let gap = self
            .current
            .iter()
            .zip(c)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>();
        self.move_ramp = if gap > CLUSTER * CLUSTER {
            (self.move_ramp + dt).min(RAMP_MAX)
        } else {
            (self.move_ramp - dt).max(0.0)
        };
        self.last = c;
        let alpha = (dt * self.move_ramp * 0.8).clamp(0.0, 1.0);
        let mut step = [0.0f32; 3];
        for ((s, to), from) in step.iter_mut().zip(c).zip(self.current) {
            *s = (to - from) * alpha;
        }
        let len = step.iter().map(|v| v * v).sum::<f32>();
        let cap = dt * ((pose.distance / DISTANCE[0]).powi(2)).min(6.0) * 300.0;
        let step = if cap * cap < len {
            let scale = cap / len.sqrt();
            step.map(|v| v * scale)
        } else {
            step
        };
        for (p, s) in self.current.iter_mut().zip(step) {
            *p += s;
        }
        self.current
    }
}

#[cfg(test)]
mod tests;
