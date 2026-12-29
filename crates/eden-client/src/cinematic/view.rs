//! The view a cinematic draws: the camera's
//! override step. Each frame a cinematic hands the script camera's eye, look-at
//! and FOV to the camera's override with `(flags >> 1) & 1`, the look-at-lerps
//! bit ([`super::Cinematic::look_lerps`]). Set, the eye moves around the
//! look-at goal (turning about it), the look-at eases (smoothing with `(dt,
//! +inf, 10, goal, 1)`), and the drawn FOV eases by `clamp(10·dt, 0, 1)`.
//! Clear, all three are set outright.
//!
//! **Eden** leaves out the camera's reversed eye (smoothed around the look-at
//! goal from the eye mirrored through it). The client reads it only for a
//! reversed view , and the cinematic never asks for one. The start-up ramp is
//! left out too: it is idle after start-up.

/// The smoothing rate, 1/s.
pub const SMOOTH_RATE: f32 = 10.0;
/// A goal that moves this far (squared) from the previous goal snaps
/// (`>= 250000.0`: 500 units).
pub const SNAP_SQ: f32 = 250_000.0;

/// A smoothed point (`{current, goal}`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct SmoothPoint {
    current: [f32; 3],
    goal: [f32; 3],
}

impl SmoothPoint {
    const fn at(p: [f32; 3]) -> Self {
        Self {
            current: p,
            goal: p,
        }
    }

    /// Stores `goal`. Returns `true` when it moved 500 units or more from the
    /// previous goal, and the current point then snaps to it.
    fn take_goal(&mut self, goal: [f32; 3]) -> bool {
        let jump = dist_sq(goal, self.goal);
        self.goal = goal;
        if jump >= SNAP_SQ {
            self.current = goal;
            return true;
        }
        false
    }

    /// The smooth point's advance `(dt, +inf, rate, goal, snap = 1)`: a lerp of
    /// `clamp(rate·dt, 0, 1)` toward the goal. The `+inf` speed cap never
    /// applies.
    fn advance(&mut self, dt: f32, rate: f32, goal: [f32; 3]) {
        if self.take_goal(goal) {
            return;
        }
        let k = unit(rate * dt);
        for (c, g) in self.current.iter_mut().zip(goal) {
            *c += (g - *c) * k;
        }
    }

    /// Eases the smoothed point about a pivot `(dt, goal, pivot)`. After the same
    /// snap test, the current point and the goal are each turned into yaw
    /// (`atan2f`), pitch (`asin(dz / d)`) and distance about `pivot`. The goal's
    /// yaw is brought within π of the current's, and all three lerp by
    /// `clamp(10·dt, 0, 1)` (the client does this in f64). The new point is
    /// `pivot + d·(cos p·cos y, cos p·sin y, sin p)`. The `dt·inf` step cap never
    /// applies.
    fn advance_around_pivot(&mut self, dt: f32, goal: [f32; 3], pivot: [f32; 3]) {
        use std::f64::consts::{PI, TAU};
        if self.take_goal(goal) {
            return;
        }
        let polar = |p: [f32; 3]| {
            let (dx, dy, dz) = (p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]);
            let yaw = f64::from(dy.atan2(dx));
            let d = f64::from((dz * dz + (dx * dx + dy * dy)).sqrt());
            (yaw, (f64::from(dz) / d).asin(), d)
        };
        let (yaw0, pitch0, d0) = polar(self.current);
        let (mut yaw1, pitch1, d1) = polar(goal);
        if yaw0 + PI < yaw1 {
            yaw1 -= TAU;
        } else if yaw0 - PI > yaw1 {
            yaw1 += TAU;
        }
        let k = f64::from(unit(SMOOTH_RATE * dt));
        let yaw = k * (yaw1 - yaw0) + yaw0;
        let pitch = k * (pitch1 - pitch0) + pitch0;
        let d = k * (d1 - d0) + d0;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the client narrows these to f32"
        )]
        let next = [
            (pitch.cos() * (d * yaw.cos()) + f64::from(pivot[0])) as f32,
            (pitch.cos() * (d * yaw.sin()) + f64::from(pivot[1])) as f32,
            (d * pitch.sin() + f64::from(pivot[2])) as f32,
        ];
        // A goal on the pivot has no direction (asin(NaN)): the client would
        // carry NaN. **Eden** keeps the last finite point.
        if next.iter().all(|v| v.is_finite()) {
            self.current = next;
        }
    }
}

/// The camera's override state: the eye, the look-at and the eased FOV, carried
/// from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverrideView {
    eye: SmoothPoint,
    look: SmoothPoint,
    fov: f32,
}

impl OverrideView {
    /// The camera as the cinematic found it (the gameplay view).
    #[must_use]
    pub const fn new(eye: [f32; 3], look: [f32; 3], fov: f32) -> Self {
        Self {
            eye: SmoothPoint::at(eye),
            look: SmoothPoint::at(look),
            fov,
        }
    }

    /// The override advance `(dt, eye, look, fov, smooth)`: one frame. Returns the
    /// drawn `(eye, look_at, fov)` (the camera's get: the smoothed eye and
    /// look-at, the eased FOV).
    pub fn advance(
        &mut self,
        dt: f32,
        (eye, look, fov): ([f32; 3], [f32; 3], f32),
        smooth: bool,
    ) -> ([f32; 3], [f32; 3], f32) {
        if smooth {
            self.eye.advance_around_pivot(dt, eye, look);
            self.look.advance(dt, SMOOTH_RATE, look);
            self.fov += (fov - self.fov) * unit(dt * SMOOTH_RATE);
        } else {
            self.eye = SmoothPoint::at(eye);
            self.look = SmoothPoint::at(look);
            self.fov = fov;
        }
        (self.eye.current, self.look.current, self.fov)
    }
}

fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    d[2] * d[2] + (d[0] * d[0] + d[1] * d[1])
}

/// `clamp(v, 0, 1)` (`v > 1 → 1`, then `v < 0 → 0`).
fn unit(v: f32) -> f32 {
    let v = if v > 1.0 { 1.0 } else { v };
    if v < 0.0 { 0.0 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    /// With smoothing on, the eye
    /// keeps its distance from the pivot and turns a tenth of the way per
    /// 0.01 s (`k = 10·dt`), the look-at eases linearly, and the FOV eases
    /// by the same `k`. A goal 500+ from the last goal snaps. With smoothing
    /// off, all three are set outright. Fails when the eye lerps linearly
    /// instead of around the pivot, or the snap tests the current point instead
    /// of the goal.
    #[test]
    fn the_override_turns_around_the_pivot_and_snaps_on_a_cut() {
        let mut v = OverrideView::new([100.0, 0.0, 0.0], [0.0; 3], 1.0);
        let (eye, look, fov) = v.advance(0.01, ([0.0, 100.0, 0.0], [0.0; 3], 2.0), true);
        let turn = std::f32::consts::FRAC_PI_2 * 0.1;
        assert!(
            close(eye, [100.0 * turn.cos(), 100.0 * turn.sin(), 0.0]),
            "{eye:?}"
        );
        assert!(close(look, [0.0; 3]));
        assert!((fov - 1.1).abs() < 1e-5);
        let (_, look, _) = v.advance(0.05, ([0.0, 100.0, 0.0], [10.0, 0.0, 0.0], 2.0), true);
        assert!(
            close(look, [5.0, 0.0, 0.0]),
            "half way at k = 0.5: {look:?}"
        );
        let (eye, _, _) = v.advance(0.01, ([900.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0), true);
        assert!(close(eye, [900.0, 0.0, 0.0]), "a 500+ goal jump snaps");
        let out = v.advance(0.01, ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 0.5), false);
        assert_eq!(out, ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 0.5));
    }
}
