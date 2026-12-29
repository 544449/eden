//! One agent's movement state and the operations on it: where an agent is and
//! which way it faces.
//!
//! **Precision:** `f32` arithmetic, one rounding per operation. The exceptions:
//! the double constant `0.001` in `leg_seconds` enters exactly, and
//! `sin`/`cos`/`atan2` run at their own precision and are stored as `f32`.
//!
//! Not here: body blocking ([`super::collision`]), the movement history, and
//! the path-around detour *search* — a detour already in progress when an agent
//! is created is followed, but none is started here.

use std::f32::consts::{PI, TAU};

// The float-to-unsigned floor: Eden's one copy.
use eden_compat::table_math::f32_to_u32_floor as float_to_unsigned_floor;
use eden_pathing::MapPoint;

/// Agent flags bit 0x4, persistent rotation: the agent may keep turning while
/// it moves.
pub const FLAG_PERSISTENT_ROTATION: u32 = 0x4;
/// Agent flags bit 0x2: toggling it re-places the agent, which is only allowed
/// at rest.
pub const FLAG_PLACEMENT: u32 = 0x2;
/// Agent flags bits the server may not set: an update keeps these from the old
/// word (`0x3f0000`) and takes the rest from the message.
pub const FLAGS_INTERNAL: u32 = 0x003f_0000;
/// Internal flag 0x40000: the current leg is a detour and the agent walks on to
/// its target when it ends.
pub(super) const FLAG_DETOUR: u32 = 0x0004_0000;
/// The squared distance within which two points are "here": a leg this
/// short snaps (the leg start), and an arrival this close lands on its target
/// (the stop-movement timer).
const SAME_POINT_SQ: f32 = 1.0;
/// Internal flag 0x80000: set by the move-type update, cleared by the movement
/// update.
const FLAG_STALE: u32 = 0x0008_0000;

/// The rotation start's horizon for an infinite target: `now + 0x1fffffff`.
const SPIN_HORIZON_MS: u32 = 0x1fff_ffff;

/// One copy's body-blocking state (the agent's fields; the events are
/// [`super::collision`]'s).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BodyState {
    /// When the agent's disk next crosses a 2048-unit cell boundary; `0` = no
    /// event.
    pub cell_boundary: u32,
    /// The obstacle (tag-13 circle) event; `0` = none.
    pub external: u32,
    /// The agent-contact event; `0` = none.
    pub radius_event: u32,
    /// The path-around count: sidesteps since the last leg that was not a
    /// detour.
    pub path_around_count: u32,
    /// The agent's cell rectangles, layer 0 ("where I am") and layer 1 ("what I
    /// look at"), `[x0, y0, x1, y1]`, half open; all zero when unregistered.
    pub cells: [[i8; 4]; 2],
}

/// The events an agent operation runs once it is done
/// ([`super::collision`]): the movement update's or the point update's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recalc {
    /// The movement update's: at the agent's time, the cell boundary,
    /// the obstacle event, own-radius `(1, 0)`, other-radius `(1, 0)`.
    Movement,
    /// The point update's: at the clock, the cell boundary,
    /// no obstacle event, own-radius `(1, 1)`, other-radius `(1, 1)`.
    Point,
}

/// The world rect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Minimum x.
    pub x0: f32,
    /// Minimum y.
    pub y0: f32,
    /// Maximum x.
    pub x1: f32,
    /// Maximum y.
    pub y1: f32,
}

impl Bounds {
    /// Whether the point is inside the rect, edges included.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.x0 <= x && self.y0 <= y && x <= self.x1 && y <= self.y1
    }

    /// The point-at-time clamp: an edge replaces a value only on an **ordered**
    /// compare, so NaN is kept.
    fn clamp(self, x: f32, y: f32) -> (f32, f32) {
        let edge = |v: f32, lo: f32, hi: f32| {
            if v < lo {
                lo
            } else if v > hi {
                hi
            } else {
                v
            }
        };
        (edge(x, self.x0, self.x1), edge(y, self.y0, self.y1))
    }
}

/// The movement and facing state of one agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentMotion {
    /// The agent flags.
    pub flags: u32,
    /// The ms `point` and `angle` are valid at.
    pub time: u32,
    /// The movement stop time; `0` = not moving.
    pub stop_movement: u32,
    /// The rotation stop time; `0` = not turning.
    pub stop_rotation: u32,
    /// The max speed, units per second.
    pub max_speed: f32,
    /// The move speed, in `[0.01, 1]`.
    pub move_speed: f32,
    /// The point.
    pub point: MapPoint,
    /// Where the current leg ends.
    pub segment: Option<MapPoint>,
    /// The move target agent id; `0` for a point move.
    pub move_target: u32,
    /// The commanded destination; `None`: there is none.
    pub target: Option<MapPoint>,
    /// The velocity, units per second.
    pub velocity: [f32; 2],
    /// The angle; `None`: recompute it from `direction`.
    pub angle: Option<f32>,
    /// The direction.
    pub direction: [f32; 2],
    /// How a new leg turns the agent (`update_direction`).
    pub facing: u32,
    /// The rotation rate, radians per second.
    pub rotation_rate: f32,
    /// The target angle, radians, or `±inf` for a spin.
    pub target_angle: f32,
    /// Set at the end of a non-snapping leg start, the movement stop and a
    /// still point update; the world consumes it to record the history.
    pub tracker_update: bool,
    /// The body-blocking timers, counter and cells.
    pub body: BodyState,
    /// Set by [`Self::update_movement`] and [`Self::update_point`]: the
    /// body events due at the end of those operations, which the world runs
    /// and clears ([`super::collision`]).
    pub recalc: Option<Recalc>,
}

impl AgentMotion {
    /// Whether a leg is active.
    #[must_use]
    pub const fn is_moving(&self) -> bool {
        self.stop_movement != 0
    }

    /// The angle, computing it from the direction when it is stale.
    fn current_angle(&self) -> f32 {
        match self.angle {
            Some(a) => a,
            None => atan2(self.direction[1], self.direction[0]),
        }
    }

    /// The angle at `now` without writing it back (the
    /// interpolation's rotation half).
    ///
    /// The step is `angle + (float)Δt · (rate · 0.001f)`,
    /// each operation rounded to `f32`, then `fmod 2π` and one wrap.
    #[must_use]
    pub fn angle_at(&self, now: u32) -> f32 {
        let angle = self.current_angle();
        if self.stop_rotation == 0 {
            return angle;
        }
        let delta = wrap_once(self.target_angle - angle);
        let rate = if delta < 0.0 {
            -self.rotation_rate
        } else {
            self.rotation_rate
        };
        let step = ms_as_f32(now, self.time) * (rate * 0.001_f32);
        wrap_once((angle + step) % TAU)
    }

    /// The facing direction at `now`.
    #[must_use]
    pub fn direction_at(&self, now: u32) -> [f32; 2] {
        // Every writer of `angle` writes the matching `direction`.
        if self.stop_rotation == 0 {
            return self.direction;
        }
        cos_sin(self.angle_at(now))
    }

    /// The point at time `t`: the point integrated to `t`,
    /// clamped, on the agent point's plane.
    ///
    /// `t` should not have passed the stop time, since timers end the leg
    /// first. Such a `t` is evaluated at the stop time instead of trusting
    /// every caller.
    #[must_use]
    pub fn point_at(&self, t: u32, bounds: Option<Bounds>) -> MapPoint {
        let t = if self.stop_movement != 0 && reached(t, self.stop_movement) {
            self.stop_movement
        } else {
            t
        };
        let dt = leg_seconds(t, self.time);
        let mut p = self.point;
        p.x = self.velocity[0] * dt + self.point.x;
        p.y = dt * self.velocity[1] + self.point.y;
        if let Some(b) = bounds {
            (p.x, p.y) = b.clamp(p.x, p.y);
        }
        p
    }

    /// The leg's end once `t` has reached the stop
    /// time, else [`Self::point_at`]. What the tracker reads.
    #[must_use]
    pub fn point_or_leg_end(&self, t: u32, bounds: Option<Bounds>) -> MapPoint {
        if self.stop_movement != 0
            && reached(t, self.stop_movement)
            && let Some(segment) = self.segment
        {
            return segment;
        }
        self.point_at(t, bounds)
    }

    /// The velocity at `t`: zero once the leg has ended.
    #[must_use]
    pub fn velocity_at(&self, t: u32) -> [f32; 2] {
        if self.stop_movement != 0 && !reached(t, self.stop_movement) {
            self.velocity
        } else {
            [0.0, 0.0]
        }
    }

    /// Brings `point` and `angle` forward to `now` and stamps `time`. The
    /// caller guarantees `now` has not passed a pending stop (timers fire
    /// first).
    pub fn interpolate(&mut self, now: u32, bounds: Option<Bounds>) {
        if self.stop_movement != 0 {
            self.point = self.point_at(now, bounds);
        }
        if self.stop_rotation != 0 {
            let a = self.angle_at(now);
            self.angle = Some(a);
            self.direction = cos_sin(a);
        }
        self.time = now;
    }

    /// `dir` turned by the facing mode. Mode `1` faces along it, `4` against
    /// it, `7`/`8` ±90°, `2`/`3` ±26.6° and `5`/`6` ±135°; any other mode
    /// leaves the facing alone. A turn under way is not cancelled.
    pub fn update_direction(&mut self, dir: [f32; 2], facing: u32) {
        // Sums with `a + b` per
        // component, `f32`, normalised with the table root.
        let [x, y] = dir;
        self.direction = match facing {
            1 => [x, y],
            2 => normalised((x + x) + y, (y + y) + -x),
            3 => normalised((x + x) + -y, (y + y) + x),
            4 => [-x, -y],
            5 => normalised(-x + y, -y + -x),
            6 => normalised(-x + -y, -y + x),
            7 => [y, -x],
            8 => [-y, x],
            _ => return,
        };
        self.angle = None;
    }

    /// The leg start `(dest, detour, turn)`.
    pub fn begin_segment(
        &mut self,
        dest: MapPoint,
        detour: bool,
        turn: bool,
        now: u32,
        bounds: Option<Bounds>,
    ) {
        self.interpolate(now, bounds);
        if self.flags & FLAG_PERSISTENT_ROTATION == 0 {
            self.stop_rotation = 0;
            self.rotation_rate = 0.0;
            self.target_angle = 0.0;
        }
        // A leg that is not a detour zeroes the sidestep counter; a detour
        // leaves it.
        if detour {
            self.flags |= FLAG_DETOUR;
        } else {
            self.flags &= !FLAG_DETOUR;
            self.body.path_around_count = 0;
        }
        let dx = dest.x - self.point.x;
        let dy = dest.y - self.point.y;
        // `dy² + dx²`, each operation in `f32`.
        let d2 = dy * dy + dx * dx;
        if d2 <= SAME_POINT_SQ {
            self.point = dest;
            self.velocity = [0.0, 0.0];
            self.stop_movement = stop_stamp(self.time.wrapping_add(1));
            return;
        }
        self.segment = Some(dest);
        let d = d2.sqrt();
        let speed = self.move_speed * self.max_speed;
        // `d · 1000.0 / speed`, each operation in `f32`
        // (`1000.0` is exact in `f32`), then the floor.
        let ticks = float_to_unsigned_floor(d * 1000.0 / speed);
        self.stop_movement = stop_stamp(ticks.wrapping_add(self.time));
        let dir = [dx / d, dy / d];
        self.velocity = [dir[0] * speed, dir[1] * speed];
        if turn {
            self.update_direction(dir, self.facing);
        }
        self.tracker_update = true;
    }

    /// The movement update `(dest, move_target, plane)`: the server's movement
    /// order. `plane`, when given, is the plane the agent is on now.
    pub fn update_movement(
        &mut self,
        dest: MapPoint,
        move_target: u32,
        plane: Option<u32>,
        now: u32,
        bounds: Option<Bounds>,
    ) {
        self.flags &= !FLAG_STALE;
        if let Some(plane) = plane {
            self.point.plane = plane;
        }
        self.segment = Some(dest);
        self.move_target = move_target;
        self.target = Some(dest);
        self.begin_segment(dest, false, true, now, bounds);
        self.recalc = Some(Recalc::Movement);
    }

    /// The movement stop `(p)`: the agent stands at `p`, with no target.
    pub fn stop_movement(&mut self, p: MapPoint, now: u32, bounds: Option<Bounds>) {
        self.interpolate(now, bounds);
        self.point = p;
        self.velocity = [0.0, 0.0];
        self.target = None;
        self.segment = None;
        self.move_target = 0;
        self.stop_movement = 0;
        // The stop: the cell and obstacle events go; the contact
        // event stays.
        self.body.cell_boundary = 0;
        self.body.external = 0;
        self.tracker_update = true;
    }

    /// The stop-movement timer, fired at `stop_movement`: a detour walks on to
    /// the target; otherwise the agent stops on the leg's end.
    pub fn stop_movement_due(&mut self, bounds: Option<Bounds>) {
        let t = self.stop_movement;
        if self.flags & FLAG_DETOUR != 0
            && let Some(target) = self.target
        {
            self.begin_segment(target, false, false, t, bounds);
            return;
        }
        // A leg that reached `|target − p|² ≤ 1` stops at the target point.
        // One that did not (a zero-speed leg ends at once, far from its
        // target) stops the agent where it is instead of teleporting it.
        let reached = self.point_at(t, bounds);
        let end = match self.target {
            Some(target) => {
                let dx = target.x - reached.x;
                let dy = target.y - reached.y;
                if dy * dy + dx * dx <= SAME_POINT_SQ {
                    target
                } else {
                    reached
                }
            }
            None => self.segment.unwrap_or(reached),
        };
        self.stop_movement(end, t, bounds);
    }

    /// The stop-rotation timer, fired at `stop_rotation`: a finite target is
    /// landed on exactly.
    ///
    /// An infinite target has no direction of its own (that timer is
    /// `0x1fffffff` ms out): the integrated angle is kept.
    pub fn stop_rotation_due(&mut self, bounds: Option<Bounds>) {
        let t = self.stop_rotation;
        let landed = if self.target_angle.is_infinite() {
            self.angle_at(t)
        } else {
            self.target_angle
        };
        self.stop_rotation = 0;
        self.interpolate(t, bounds);
        self.angle = Some(landed);
        self.direction = cos_sin(landed);
        self.rotation_rate = 0.0;
        self.target_angle = 0.0;
    }

    /// The rotation update `(target, rate)` then the rotation start. Ignored while
    /// moving unless the agent has persistent rotation; returns whether it
    /// was taken.
    pub fn update_rotation(
        &mut self,
        target: f32,
        rate: f32,
        now: u32,
        bounds: Option<Bounds>,
    ) -> bool {
        if self.is_moving() && self.flags & FLAG_PERSISTENT_ROTATION == 0 {
            return false;
        }
        self.rotation_rate = rate;
        self.target_angle = target;
        self.interpolate(now, bounds);
        if target.is_infinite() {
            self.stop_rotation = stop_stamp(self.time.wrapping_add(SPIN_HORIZON_MS));
            return true;
        }
        let angle = self.current_angle();
        self.angle = Some(angle);
        let delta = wrap_once(target - angle);
        // `|Δ| · 1000.0 / rate`, each operation in
        // `f32`, then the floor.
        let ticks = float_to_unsigned_floor(delta.abs() * 1000.0 / rate);
        self.stop_rotation = stop_stamp(ticks.wrapping_add(self.time));
        true
    }

    /// The rotation abort: frozen at the current angle.
    pub fn abort_rotation(&mut self, now: u32, bounds: Option<Bounds>) {
        self.interpolate(now, bounds);
        self.rotation_rate = 0.0;
        self.target_angle = 0.0;
        self.stop_rotation = 0;
    }

    /// Faces `a`: the angle and the direction `(cos a, sin a)` (the resync's).
    pub(super) fn face_angle(&mut self, a: f32) {
        self.angle = Some(a);
        self.direction = cos_sin(a);
    }

    /// The movement abort: stops where it is.
    pub fn abort_movement(&mut self, now: u32, bounds: Option<Bounds>) {
        self.interpolate(now, bounds);
        let here = self.point;
        self.stop_movement(here, now, bounds);
    }

    /// A commanded destination is re-walked at the new speed from where the
    /// agent is.
    pub fn update_max_speed(&mut self, v: f32, now: u32, bounds: Option<Bounds>) {
        self.interpolate(now, bounds);
        self.max_speed = v;
        if let Some(target) = self.target {
            self.update_movement(target, self.move_target, None, now, bounds);
        }
    }

    /// Stored for the **next** leg; the leg under way keeps its velocity.
    pub fn update_move_type(&mut self, move_speed: f32, facing: u32) {
        self.facing = facing;
        self.move_speed = move_speed;
        self.flags |= FLAG_STALE;
    }

    /// A moving agent is stopped at `p`; a still one is moved there.
    pub fn update_point(&mut self, p: MapPoint, now: u32, bounds: Option<Bounds>) {
        if self.is_moving() {
            self.stop_movement(p, now, bounds);
        } else {
            self.point = p;
            self.tracker_update = true;
        }
        self.recalc = Some(Recalc::Point);
    }

    /// The flags update, the part that is state: the internal bits are kept.
    /// The caller refuses a placement-bit toggle while moving.
    pub fn update_flags(&mut self, flags: u32) {
        self.flags = (self.flags & FLAGS_INTERNAL) | (flags & !FLAGS_INTERNAL);
    }

    /// When the timer queue next fires this copy, rescheduled at `now`: the
    /// earliest of the leg's stop and
    /// the turn's end, exactly, and of the three body events each rounded up
    /// to the next [`BODY_EVENT_GRAIN`] (`| 0x3f`), at most
    /// [`SCHEDULE_HORIZON_MS`] ahead; `None` with no timer set. A time
    /// already reached is due at `now`: nothing is scheduled in the past.
    #[must_use]
    pub fn next_due(&self, now: u32) -> Option<u32> {
        let ahead = |t: u32| {
            if reached(now, t) {
                0
            } else {
                t.wrapping_sub(now).min(SCHEDULE_HORIZON_MS)
            }
        };
        let exact = [self.stop_movement, self.stop_rotation];
        let grained = [
            self.body.cell_boundary,
            self.body.external,
            self.body.radius_event,
        ];
        let soonest = exact
            .into_iter()
            .filter(|&t| t != 0)
            .map(ahead)
            .chain(
                grained
                    .into_iter()
                    .filter(|&t| t != 0)
                    .map(|t| ahead(t | BODY_EVENT_GRAIN)),
            )
            .min()?;
        Some(now.wrapping_add(soonest))
    }
}

/// The body events fire on 64-ms boundaries: the reschedule rounds each
/// up with `OR 0x3f`.
pub const BODY_EVENT_GRAIN: u32 = 0x3f;

/// The furthest the reschedule looks ahead, ms (`0x1fffffff`).
pub const SCHEDULE_HORIZON_MS: u32 = 0x1fff_ffff;

/// `(int)(a - b) >= 0`: `a` is at or after `b` on the wrapping ms clock.
#[must_use]
pub(super) fn reached(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) < 0x8000_0000
}

/// `(int)(a - b)`: the signed ms delta.
#[allow(clippy::cast_possible_wrap, reason = "the client's `(int)(t - time)`")]
const fn signed_delta(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

/// A leg's elapsed seconds, as the point at time computes them:
/// the signed delta times the **double** 0.001 (not a `float`), as `f32`. The
/// exact product is rounded once to `f32`; the double path's two roundings
/// differ from that only for `|Δt| ≥ 2,097,152,125` ms (checked over every
/// `i32`).
fn leg_seconds(a: u32, b: u32) -> f32 {
    mul_round_f32(f64::from(signed_delta(a, b)), 0.001)
}

/// `a · c` for exact `a` and `c`, rounded **once** to `f32`. The double product
/// is rounded to `f32`, then moved to the neighbour when it sat exactly on a
/// midpoint that the exact product (`product + error`, the error from a fused
/// multiply-add) lies beyond.
#[allow(clippy::float_cmp, reason = "a midpoint is an exact equality")]
fn mul_round_f32(a: f64, c: f64) -> f32 {
    let product = a * c;
    let error = a.mul_add(c, -product);
    let rounded = round_f32(product);
    if error == 0.0 || rounded == 0.0 || !rounded.is_finite() {
        return rounded;
    }
    // Exact: `product` is within half an `f32` ulp of `rounded`.
    let off = product - f64::from(rounded);
    if off == 0.0 {
        return rounded;
    }
    // A finite non-zero `f32`'s bits are neither 0 nor `u32::MAX`.
    let away = (off > 0.0) == (rounded > 0.0);
    let bits = rounded.to_bits();
    let neighbour = f32::from_bits(if away {
        bits.wrapping_add(1)
    } else {
        bits.wrapping_sub(1)
    });
    let tie = (f64::from(neighbour) - f64::from(rounded)).abs() == 2.0 * off.abs();
    if tie && (error > 0.0) == (off > 0.0) {
        neighbour
    } else {
        rounded
    }
}

/// The turn's elapsed ms as `f32`.
#[allow(
    clippy::cast_precision_loss,
    reason = "the client's `(float)(int)(t - time)`"
)]
const fn ms_as_f32(a: u32, b: u32) -> f32 {
    signed_delta(a, b) as f32
}

/// A double result stored to a `float`: one rounding.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client stores a double result as f32"
)]
pub(super) const fn round_f32(v: f64) -> f32 {
    v as f32
}

/// The double `atan2` on two floats, stored as `f32`.
pub(crate) fn atan2(y: f32, x: f32) -> f32 {
    round_f32(f64::from(y).atan2(f64::from(x)))
}

/// `(cos a, sin a)` through the double routines, each stored as `f32`.
pub(crate) fn cos_sin(a: f32) -> [f32; 2] {
    let a = f64::from(a);
    [round_f32(a.cos()), round_f32(a.sin())]
}

/// `max(t, 1)`: 0 means "no stop time".
const fn stop_stamp(t: u32) -> u32 {
    if t == 0 { 1 } else { t }
}

/// A single wrap into `[-π, π]` (`> π` subtracts `2π`, `< -π` adds it — once).
/// The view's facing ease uses it too.
pub(crate) fn wrap_once(a: f32) -> f32 {
    if PI < a {
        a - TAU
    } else if a < -PI {
        a + TAU
    } else {
        a
    }
}

/// The table normalise: `v · inv_sqrt(|v|²)`, the squared length in
/// `f32` operations, and the reciprocal root a **table approximation**
/// (~0.4 % off), not `1/sqrt`. No guard on a zero vector.
pub(crate) fn normalised(x: f32, y: f32) -> [f32; 2] {
    let len2 = y * y + x * x;
    let inv = eden_compat::table_inv_sqrt(len2);
    [x * inv, y * inv]
}

/// Test fixture: an agent standing still at the origin at `time` (the
/// agent and history tests' start state).
#[cfg(test)]
pub(crate) fn still(time: u32) -> AgentMotion {
    AgentMotion {
        flags: 0,
        time,
        stop_movement: 0,
        stop_rotation: 0,
        max_speed: 288.0,
        move_speed: 1.0,
        point: MapPoint::new(0.0, 0.0, 0),
        segment: None,
        move_target: 0,
        target: None,
        velocity: [0.0, 0.0],
        angle: None,
        direction: [1.0, 0.0],
        facing: 1,
        rotation_rate: 0.0,
        target_angle: 0.0,
        tracker_update: false,
        body: BodyState::default(),
        recalc: None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // exact: snapped points and landed angles

    use super::{Bounds, FLAG_PERSISTENT_ROTATION, still};
    use eden_pathing::MapPoint;
    use std::f32::consts::{FRAC_PI_2, PI};

    const ORIGIN: MapPoint = MapPoint::new(0.0, 0.0, 0);

    #[test]
    fn a_leg_takes_distance_over_speed_truncated_and_ends_on_its_point() {
        let mut a = still(5000);
        a.update_movement(MapPoint::new(1000.0, 0.0, 3), 0, None, 5000, None);
        // 1000 / 288 s = 3472.2 ms, floored.
        assert_eq!(a.stop_movement, 5000 + 3472);
        let mid = a.point_at(6000, None);
        assert!((mid.x - 288.0).abs() < 1e-3);
        assert_eq!(mid.plane, 0, "the plane changes only on arrival");
        // At the stop time the integration falls short (999.93597, bits
        // 0x4479_FBE7); the timer then lands it on the target.
        assert_eq!(a.point_at(8472, None).x.to_bits(), 0x4479_FBE7);
        a.stop_movement_due(None);
        assert!(!a.is_moving());
        assert_eq!(a.point, MapPoint::new(1000.0, 0.0, 3));
        assert_eq!(a.target, None);
    }

    #[test]
    fn a_destination_within_one_unit_snaps_with_a_one_millisecond_leg() {
        let mut a = still(100);
        let dest = MapPoint::new(0.5, 0.5, 7);
        a.update_movement(dest, 0, None, 100, None);
        assert_eq!(a.point, dest);
        assert_eq!(a.velocity, [0.0, 0.0]);
        assert_eq!(a.stop_movement, 101);
        let mut b = still(u32::MAX);
        b.update_movement(dest, 0, None, u32::MAX, None);
        assert_eq!(b.stop_movement, 1, "a wrap to 0 is stamped 1");
    }

    #[test]
    fn a_new_leg_turns_the_agent_by_its_facing_mode() {
        let north = MapPoint::new(0.0, 100.0, 0);
        for (mode, want) in [
            (1, [0.0, 1.0]),
            (4, [0.0, -1.0]),
            (7, [1.0, 0.0]),
            (8, [-1.0, 0.0]),
        ] {
            let mut a = still(0);
            a.facing = mode;
            a.update_movement(north, 0, None, 0, None);
            let d = a.direction_at(0);
            assert!(
                (d[0] - want[0]).abs() < 1e-6 && (d[1] - want[1]).abs() < 1e-6,
                "mode {mode}: {d:?}"
            );
        }
        // Mode 0 leaves the facing alone.
        let mut a = still(0);
        a.facing = 0;
        a.update_movement(north, 0, None, 0, None);
        assert_eq!(a.direction_at(0), [1.0, 0.0]);
    }

    #[test]
    fn a_turn_takes_the_short_way_and_lands_on_its_target() {
        let mut a = still(1000);
        a.angle = Some(170f32.to_radians());
        let to = (-170f32).to_radians();
        assert!(a.update_rotation(to, 2.0944, 1000, None));
        // 20° at 120°/s = 166.67 ms, floored.
        assert_eq!(a.stop_rotation, 1166);
        let at = a.angle_at(1050).to_degrees();
        assert!((at - 176.0).abs() < 0.01, "{at}");
        let past = a.angle_at(1100).to_degrees();
        assert!((past + 178.0).abs() < 0.01, "{past}");
        a.stop_rotation_due(None);
        assert_eq!(a.angle, Some(to));
    }

    #[test]
    fn a_turn_is_refused_while_moving_unless_rotation_persists() {
        let mut a = still(0);
        a.update_movement(MapPoint::new(500.0, 0.0, 0), 0, None, 0, None);
        assert!(!a.update_rotation(FRAC_PI_2, PI, 10, None));
        a.flags |= FLAG_PERSISTENT_ROTATION;
        assert!(a.update_rotation(FRAC_PI_2, PI, 10, None));
        // And a new leg cancels a turn only without the flag.
        a.update_movement(MapPoint::new(0.0, 500.0, 0), 0, None, 20, None);
        assert_ne!(a.stop_rotation, 0);
        a.flags = 0;
        a.update_movement(MapPoint::new(500.0, 0.0, 0), 0, None, 30, None);
        assert_eq!(a.stop_rotation, 0);
    }

    #[test]
    fn integration_is_clamped_into_the_world_rect() {
        let bounds = Bounds {
            x0: -50.0,
            y0: -50.0,
            x1: 50.0,
            y1: 50.0,
        };
        let mut a = still(0);
        a.update_movement(MapPoint::new(40.0, 0.0, 0), 0, None, 0, Some(bounds));
        a.velocity = [1000.0, 0.0];
        assert_eq!(a.point_at(100, Some(bounds)).x, 50.0);
    }

    /// Eden's own regression vectors for the point at time. Columns: point
    /// x/y, velocity x/y (`f32` bits), the agent time, `t`, expected x/y bits,
    /// taken **before** the clamp, so Eden runs them unclamped. Rewrite them
    /// from Eden's output with `EDEN_BLESS=1` and `bless_point_at_rows`.
    #[rustfmt::skip]
    #[allow(
        clippy::unreadable_literal,
        clippy::type_complexity,
        reason = "one row per line: f32 bit patterns and ms, as printed"
    )]
    const POINT_AT_ROWS: [(u32, u32, u32, u32, u32, u32, u32, u32); 22] = [
        (0x00000000, 0x00000000, 0x43900000, 0x00000000, 494312, 494312, 0x00000000, 0x00000000),
        (0xc6022729, 0x4662a385, 0x434ba591, 0xc34ba591, 494312, 494313, 0xc6022658, 0x4662a2b4),
        (0x449a522b, 0xc476e9db, 0x00000000, 0x00000000, 494312, 494319, 0x449a522b, 0xc476e9db),
        (0x00000000, 0x00000000, 0xc18a0000, 0x4395bffd, 494312, 494329, 0xbe9624de, 0x40a2ed8f),
        (0xc6022729, 0x4662a385, 0x43580000, 0x43100000, 494312, 494332, 0xc60215e1, 0x4662af0a),
        (0x449a522b, 0xc476e9db, 0x43900000, 0x00000000, 494312, 494645, 0x44a64f19, 0xc476e9db),
        (0x00000000, 0x00000000, 0x434ba591, 0xc34ba591, 494312, 495311, 0x434b716f, 0xc34b716f),
        (0xc6022729, 0x4662a385, 0x00000000, 0x00000000, 494312, 495312, 0xc6022729, 0x4662a385),
        (0x449a522b, 0xc476e9db, 0xc18a0000, 0x4395bffd, 494312, 495313, 0x4498299e, 0xc42bf6b2),
        (0x00000000, 0x00000000, 0x43580000, 0x43100000, 494312, 497784, 0x443b7ced, 0x43f9fbe7),
        (0xc6022729, 0x4662a385, 0x43900000, 0x00000000, 494312, 506657, 0xc5953370, 0x4662a385),
        (0x449a522b, 0xc476e9db, 0x434ba591, 0xc34ba591, 494312, 559849, 0x4663d3dc, 0xc65ff835),
        (0x00000000, 0x00000000, 0x00000000, 0x00000000, 494312, 1494315, 0x00000000, 0x00000000),
        (0xc6022729, 0x4662a385, 0xc18a0000, 0x4395bffd, 494312, 17271529, 0xc8916119, 0x4a99c960),
        (0x449a522b, 0xc476e9db, 0x43580000, 0x43100000, 494312, 2147977959, 0x4ddd2f42, 0x4d93749e),
        (0x00000000, 0x00000000, 0x43900000, 0x00000000, 494312, 494311, 0xbe9374bd, 0x00000000),
        (0xc6022729, 0x4662a385, 0x434ba591, 0xc34ba591, 494312, 494062, 0xc602f2cf, 0x46636f2b),
        (0x449a522b, 0xc476e9db, 0x00000000, 0x00000000, 494312, 394312, 0x449a522b, 0xc476e9db),
        (0x00000000, 0x00000000, 0x7f800000, 0xff800000, 10, 510, 0x7f800000, 0xff800000),
        (0x0da24260, 0xff7fc99e, 0x7f61b1e6, 0x000116c2, 0, 1000, 0x7f61b1e6, 0xff7fc99e),
        (0x3dcccccd, 0x3e4ccccd, 0x3e99999a, 0x3f333333, 4294967040, 256, 0x3e81d7dc, 0x3f0ef34e),
        (0x00000000, 0x00000000, 0x43900000, 0x00000000, 1000, 4472, 0x4479fbe7, 0x00000000),
    ];

    /// Eden's unclamped point at `t` for one row's inputs, as `f32` bits.
    fn point_at_row(px: u32, py: u32, vx: u32, vy: u32, time: u32, t: u32) -> (u32, u32) {
        let mut a = still(time);
        a.point = MapPoint::new(f32::from_bits(px), f32::from_bits(py), 0);
        a.velocity = [f32::from_bits(vx), f32::from_bits(vy)];
        a.stop_movement = 0;
        let p = a.point_at(t, None);
        (p.x.to_bits(), p.y.to_bits())
    }

    #[test]
    fn point_at_keeps_its_expected_bits() {
        for (i, &(px, py, vx, vy, time, t, ex, ey)) in POINT_AT_ROWS.iter().enumerate() {
            assert_eq!(
                point_at_row(px, py, vx, vy, time, t),
                (ex, ey),
                "row {i}: t − time = {}",
                t.wrapping_sub(time).cast_signed()
            );
        }
    }

    /// With `EDEN_BLESS` set, rewrites [`POINT_AT_ROWS`] from Eden's output.
    #[test]
    fn bless_point_at_rows() {
        let rows: Vec<String> = POINT_AT_ROWS
            .iter()
            .map(|&(px, py, vx, vy, time, t, _, _)| {
                let (x, y) = point_at_row(px, py, vx, vy, time, t);
                format!(
                    "(0x{px:08x}, 0x{py:08x}, 0x{vx:08x}, 0x{vy:08x}, {time}, {t}, \
                     0x{x:08x}, 0x{y:08x})"
                )
            })
            .collect();
        crate::world::tests::bless_rows("world/agent.rs", "POINT_AT_ROWS", &rows);
    }

    /// A leg whose duration depends on the precision: `f32` operations (the
    /// client's) give 22644; double intermediates would give 22643.
    #[test]
    fn a_legs_duration_rounds_in_f32_operations() {
        let mut a = still(0);
        a.move_speed = 0.5;
        let dest = MapPoint::new(f32::from_bits(0x4531_49b7), f32::from_bits(0x44c9_03ee), 0);
        a.update_movement(dest, 0, None, 0, None);
        assert_eq!(a.stop_movement, 22644);
    }

    /// The turn step `angle + (float)Δt · (rate · 0.001f)` in `f32`
    /// operations: from −3 at π rad/s, 27 ms on is `0xc03a9242`; double
    /// intermediates would give `…43`.
    #[test]
    fn a_turn_steps_in_f32_operations() {
        let mut a = still(0);
        a.angle = Some(-3.0);
        a.rotation_rate = PI;
        a.target_angle = 0.0;
        a.stop_rotation = 1000;
        assert_eq!(a.angle_at(27).to_bits(), 0xc03a_9242);
    }

    /// A multiply by the double `0.001` at 24 bits rounds the exact product once:
    /// 2097152125 ms × 0.001 lies just above the midpoint 2097152.125, so it
    /// rounds up to 2097152.25; the double path rounds to 2097152.125 first
    /// and then, as a tie, down to 2097152.0.
    #[test]
    fn the_leg_seconds_round_the_exact_product_once() {
        assert_eq!(super::leg_seconds(2_097_152_125, 0).to_bits(), 0x4a00_0001);
        assert_eq!(super::leg_seconds(1000, 0), 1.0);
        assert_eq!(
            super::leg_seconds(0, 2_097_152_125).to_bits(),
            0xca00_0001,
            "the same, negative"
        );
    }

    /// Facing modes 2/3/5/6 normalise through the client's table
    /// inverse square root, about 0.4 % short of `1/sqrt`.
    #[test]
    fn a_diagonal_facing_mode_uses_the_tables_reciprocal_root() {
        let mut a = still(0);
        a.update_direction([1.0, 0.0], 2);
        let inv = eden_compat::table_inv_sqrt(5.0);
        assert_eq!(a.direction, [2.0 * inv, -inv]);
        assert!((a.direction[0] - 2.0 / 5f32.sqrt()).abs() > 1e-3);
    }

    #[test]
    fn zero_speed_ends_its_leg_at_once() {
        // `d·1000/0` is +inf; the 64-bit truncation of +inf has a low word of 0
        // — so the leg stops where it began.
        let mut a = still(500);
        a.max_speed = 0.0;
        a.update_movement(MapPoint::new(100.0, 0.0, 0), 0, None, 500, None);
        assert!(a.is_moving());
        assert_eq!(a.velocity, [0.0, 0.0]);
        assert_eq!(a.stop_movement, 500);
        // Arrival is 100 units short: the agent stays put.
        a.stop_movement_due(None);
        assert_eq!(a.point, ORIGIN);
        assert!(!a.is_moving());
    }

    /// NaN survives the clamp: the edges replace a value only on an ordered
    /// compare.
    #[test]
    fn the_clamp_keeps_a_nan_coordinate() {
        let bounds = Bounds {
            x0: -10.0,
            y0: -10.0,
            x1: 10.0,
            y1: 10.0,
        };
        let mut a = still(0);
        a.point = MapPoint::new(f32::NAN, 20.0, 0);
        let p = a.point_at(0, Some(bounds));
        assert!(p.x.is_nan());
        assert_eq!(p.y, 10.0);
    }
}
