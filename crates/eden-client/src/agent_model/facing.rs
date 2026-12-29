//! The view's eased facing: each drawn agent turns toward its simulated
//! direction over a few frames instead of at once
//! (the drawn agent's direction advance). The world is not touched: the
//! simulation turns instantly (the direction update), only the drawn copy eases.
//!
//! Per frame, after the world update ([`DrawnFacings::ease`]): the step is
//! `Δ · 20/π · dt` radians, at least `5 · dt`, never past the target; under
//! 1° it snaps to the simulation's pair. The eased facing is what the model
//! is drawn with and what picks the 8-way locomotion state and the standing
//! turn states `0x1f`/`0x20` (the default animation select).
//!
//! The state is picked from the **animation velocity** ([`AnimVelocity`],
//! the drawn agent's advance): the drawn copy's velocity smoothed ½ per frame, zeroed
//! on a frame the drawn point did not move.
//!
//! **Precision:** `f32` per operation; `atan2`/`cos`/`sin` and the wrap are the
//! world model's copies.

use std::collections::BTreeMap;

use super::AgentFrame;
use crate::world::agent::{atan2, cos_sin, wrap_once};
use crate::world::{AgentId, CharAnimation, Posture, WorldSnapshot, movement_animation};

/// Under this `|Δ|` the view snaps to the simulation (`0.017453292f`, 1°,
/// and its negation).
pub const FACING_SNAP_RAD: f32 = 0.017_453_292;
/// The ease rate per radian left, per second (`f32(20/π)`).
pub const FACING_EASE_PER_RAD: f32 = 6.366_197_6;
/// The least turn rate, rad/s.
pub const FACING_MIN_RATE: f32 = 5.0;
/// Turn bit: turning counter-clockwise (`Δ > 0`).
pub const TURN_CCW: u32 = 0x2000;
/// Turn bit: turning clockwise (`Δ ≤ 0`, or NaN).
pub const TURN_CW: u32 = 0x4000;
/// The standing turn states the default animation select returns for
/// [`TURN_CCW`] and [`TURN_CW`].
pub const TURN_CCW_STATE: CharAnimation = 0x1f;
/// See [`TURN_CCW_STATE`].
pub const TURN_CW_STATE: CharAnimation = 0x20;

/// A zero simulated direction reads as `+x` (`d.x = 1.0`).
const ZERO_DIRECTION_X: f32 = 1.0;

/// The animation velocity keeps half of itself each frame.
pub const ANIM_VELOCITY_KEEP: f32 = 0.5;

/// One drawn agent's animation velocity: what the locomotion state reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimVelocity {
    /// The drawn point last frame.
    at: [f32; 2],
    /// Units per second.
    v: [f32; 2],
}

impl AnimVelocity {
    /// A new view agent standing at `at` (`(0, 0)`).
    #[must_use]
    pub const fn spawn(at: [f32; 2]) -> Self {
        Self { at, v: [0.0, 0.0] }
    }

    /// The smoothed velocity.
    #[must_use]
    pub const fn velocity(&self) -> [f32; 2] {
        self.v
    }

    /// One frame: the drawn point `at` and the
    /// drawn copy's velocity `velocity`. A point equal to last frame's on
    /// both axes (exactly; a NaN counts as moved) zeroes
    /// the velocity at once; otherwise it becomes
    /// `f32(f32(v.x + a.x) · 0.5)`, `f32(f32(a.y + v.y) · 0.5)`.
    pub fn advance(&mut self, at: [f32; 2], velocity: [f32; 2]) {
        #[allow(clippy::float_cmp, reason = "the client compares the points exactly")]
        let still = at[0] == self.at[0] && at[1] == self.at[1];
        if still {
            self.v = [0.0, 0.0];
            return;
        }
        self.v = [
            (velocity[0] + self.v[0]) * ANIM_VELOCITY_KEEP,
            (self.v[1] + velocity[1]) * ANIM_VELOCITY_KEEP,
        ];
        self.at = at;
    }
}

/// One drawn agent's facing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacingEase {
    /// The eased angle, radians.
    angle: f32,
    /// The eased direction (`cos`/`sin` of `angle`, or the simulation's pair
    /// after a snap).
    dir: [f32; 2],
    /// [`TURN_CCW`] / [`TURN_CW`], or `0`.
    flags: u32,
}

/// The simulation's pair as the view reads it: `(0, 0)` becomes `(1, 0)`
/// (exact compares; NaN is "not zero").
fn read_direction(d: [f32; 2]) -> [f32; 2] {
    #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
    if d[0] == 0.0 && d[1] == 0.0 {
        [ZERO_DIRECTION_X, d[1]]
    } else {
        d
    }
}

impl FacingEase {
    /// A new view agent: its simulated facing at
    /// once, no ease.
    #[must_use]
    pub fn spawn(direction: [f32; 2]) -> Self {
        let dir = read_direction(direction);
        Self {
            angle: atan2(dir[1], dir[0]),
            dir,
            flags: 0,
        }
    }

    /// The eased direction the model is drawn with.
    #[must_use]
    pub const fn dir(&self) -> [f32; 2] {
        self.dir
    }

    /// The turn bits ([`TURN_CCW`], [`TURN_CW`]).
    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// The direction advance `(dt)` toward the simulation's `direction`; whether
    /// the facing changed (a turn or a snap). In the client's order.
    pub fn advance(&mut self, direction: [f32; 2], dt: f32) -> bool {
        let d = read_direction(direction);
        #[allow(clippy::float_cmp, reason = "the client compares the pairs exactly")]
        if self.dir[0] == d[0] && self.dir[1] == d[1] {
            self.flags &= !(TURN_CCW | TURN_CW);
            return false;
        }
        let target = atan2(d[1], d[0]);
        let delta = wrap_once(target - self.angle);
        // Both strict and ordered: NaN takes the turn path.
        if -FACING_SNAP_RAD < delta && delta < FACING_SNAP_RAD {
            self.dir = d;
            self.angle = target;
        } else {
            let mut rate = delta * FACING_EASE_PER_RAD;
            // `0 < Δ` ordered: NaN takes the clockwise arm.
            let step = if 0.0 < delta {
                if rate < FACING_MIN_RATE {
                    rate = FACING_MIN_RATE;
                }
                let step = rate * dt;
                if step > delta { delta } else { step }
            } else {
                if rate > -FACING_MIN_RATE {
                    rate = -FACING_MIN_RATE;
                }
                let step = rate * dt;
                if step < delta { delta } else { step }
            };
            self.angle = wrap_once(self.angle + step);
            self.dir = cos_sin(self.angle);
        }
        self.flags |= if 0.0 < delta { TURN_CCW } else { TURN_CW };
        true
    }

    /// The default animation select's movement arms against this facing: the
    /// 8-way state for `velocity`, else the standing turn state, else `None`
    /// (the view's idle). The posture bits stay clear, as in the world's
    /// snapshot.
    #[must_use]
    pub fn animation(&self, velocity: [f32; 2]) -> Option<CharAnimation> {
        self.animation_in(velocity, 0)
    }

    /// [`Self::animation`] for an agent whose status word
    /// (`240`/`241`) is `status`: [`STATUS_CRIPPLED`] moves it on the crippled
    /// table.
    #[must_use]
    pub fn animation_in(&self, velocity: [f32; 2], status: u32) -> Option<CharAnimation> {
        let turning = if self.flags & TURN_CCW != 0 {
            Some(TURN_CCW_STATE)
        } else if self.flags & TURN_CW != 0 {
            Some(TURN_CW_STATE)
        } else {
            None
        };
        let posture = Posture {
            swimming: status & STATUS_CRIPPLED != 0,
            ..Posture::default()
        };
        movement_animation(self.dir, velocity, posture).or(turning)
    }
}

/// The status word's bit the default animation select
/// tests for its first movement table (state 29 ahead and to the sides):
/// **Crippled**. Crippled sets `0x0A` (`StoC 241`), and no other condition sets
/// `0x08`. (`world::Posture::swimming` names the same table differently.)
pub const STATUS_CRIPPLED: u32 = 0x08;

/// The drawn set's facings and animation velocities, by agent id: seeded
/// when an agent is first drawn, dropped when it is no longer.
#[derive(Debug, Default)]
pub struct DrawnFacings {
    eases: BTreeMap<u32, (FacingEase, AnimVelocity)>,
}

impl DrawnFacings {
    /// One frame of `dt` seconds after the world update
    /// (the agent's advance: the direction advance, then the animation
    /// velocity): each of `frames` (made from `snapshot` by
    /// [`super::frames_from`]) is drawn facing its eased direction and plays
    /// the state that facing and its animation velocity pick. A frame
    /// without a snapshot row keeps its own placement.
    pub fn ease(&mut self, snapshot: &WorldSnapshot, frames: &mut [AgentFrame], dt: f32) {
        self.ease_with(snapshot, frames, (dt, &|_| 0));
    }

    /// [`Self::ease`] with each agent's status word (`status(id)`): a crippled
    /// agent moves on the crippled table ([`FacingEase::animation_in`]).
    pub fn ease_with(
        &mut self,
        snapshot: &WorldSnapshot,
        frames: &mut [AgentFrame],
        (dt, status): (f32, &dyn Fn(u32) -> u32),
    ) {
        let mut seen = BTreeMap::new();
        for frame in frames.iter_mut() {
            let Some(row) = snapshot.agent(AgentId(frame.agent_id)) else {
                continue;
            };
            let at = [row.point.x, row.point.y];
            let (ease, anim) = match self.eases.remove(&frame.agent_id) {
                Some((mut ease, mut anim)) => {
                    ease.advance(row.direction, dt);
                    anim.advance(at, row.velocity);
                    (ease, anim)
                }
                None => (FacingEase::spawn(row.direction), AnimVelocity::spawn(at)),
            };
            frame.placement.facing = ease.dir;
            frame.state = ease.animation_in(anim.velocity(), status(frame.agent_id));
            seen.insert(frame.agent_id, (ease, anim));
        }
        self.eases = seen;
    }

    /// Agent `id`'s eased facing, if it is drawn.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&FacingEase> {
        self.eases.get(&id).map(|(ease, _)| ease)
    }

    /// Agent `id`'s animation velocity, if it is drawn.
    #[must_use]
    pub fn velocity(&self, id: u32) -> Option<[f32; 2]> {
        self.eases.get(&id).map(|(_, anim)| anim.velocity())
    }
}

#[cfg(test)]
mod tests;
