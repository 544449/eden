//! The agent view's projectiles: an arrow, a
//! wand bolt, a thrown or spell missile flying from its launcher to the
//! point `164 NotifyLaunchPoint` named, on a parabola fitted over the terrain
//! once at launch, with no collision in flight.
//!
//! **The client's road**:
//!
//! - `164` queues the missile; it launches on the launcher's execute trigger.
//! - The start is the launcher model's point `0xaff10225`, else `0x5f19ea9b`. With `a` the altitude there (radius 5), `a < start.z` sets `start.z = a − 1`.
//! - The model is the effect table's file for the effect (a `"$"` agent's effect `0x8f`: its item's).
//! - The end is the target at `altitude(target, 5) − 24`.
//! - [`Projectile::launch`] makes it; [`Projectile::advance`] and [`Projectile::frame`] move and draw it.
//!
//! The arrow zip sound is
//! [`ARROW_ZIP_SOUND`] and its kin.
//!
//! **Not here**: the streak (the projectile streak set), the impact's intrinsic
//! sound, the land trigger `0xe` and `167 NotifyProjectileLand`, the projectile
//! list's reuse of freed records.

/// The arrow zip sound's file (played as `\x9d39\x0104`, flags `local ? 0x2001 : 1`, at
/// `start + 0.9 (end - start)`, volume 0), which the missile's launch trigger plays after creating the
/// projectile when the launcher's wield is 4 (a bow) and the flight is over
/// [`ARROW_ZIP_MIN_FLIGHT`].
pub const ARROW_ZIP_SOUND: u32 = super::cast::dat_name([0x9d39, 0x0104]);
/// The flight a zip needs (more than `0.25`).
pub const ARROW_ZIP_MIN_FLIGHT: f32 = 0.25;
/// Where on the line the zip plays (`lerp(start, end, 0.9)`).
pub const ARROW_ZIP_AT: f32 = 0.9;
/// The arrow zip's script variable.
pub const ARROW_ZIP_VAR: u32 = 0xf604_410c;

/// The arrow zip's variable value: `int((flight - 0.22) * 1000)`, at
/// least 100 (`< 0x65` reads 100).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client's float-to-int, finite and small here"
)]
pub fn arrow_zip_value(flight: f32) -> i32 {
    (((flight - 0.22) * 1000.0) as i32).max(100)
}

/// The arrow zip's play flags.
#[must_use]
pub const fn arrow_zip_flags(local: bool) -> u32 {
    if local { 0x2001 } else { 1 }
}

/// Where the zip plays between `start` and `end`.
#[must_use]
pub fn arrow_zip_at(start: [f32; 3], end: [f32; 3]) -> [f32; 3] {
    let ([sx, sy, sz], [ex, ey, ez]) = (start, end);
    [
        sx + (ex - sx) * ARROW_ZIP_AT,
        sy + (ey - sy) * ARROW_ZIP_AT,
        sz + (ez - sz) * ARROW_ZIP_AT,
    ]
}

/// The point a missile launches from when the launcher's animation table
/// has it (a key of the model animation tables).
pub const LAUNCH_POINT: u32 = 0xAFF1_0225;
/// The launch point when the table lacks [`LAUNCH_POINT`].
pub const LAUNCH_POINT_FALLBACK: u32 = 0x5F19_EA9B;
/// The altitude query's radius at both ends.
pub const ALTITUDE_RADIUS: f32 = 5.0;
/// A start under the ground is put this far above it (`a − 1`).
pub const START_CLEARANCE: f32 = 1.0;
/// The end is this far above the ground at the target (`a − 24`).
pub const TARGET_LIFT: f32 = 24.0;
/// The model's sequence (sequence set `(model, 0xf60d3909, 6)`).
pub const SEQUENCE: u32 = 0xf60d_3909;

/// A new projectile's horizontal range, squared: at least 12 ...
pub const MIN_DISTANCE_SQ: f32 = 144.0;
/// ... and at most 5000.
pub const MAX_DISTANCE_SQ: f32 = 2.5e7;
/// The height's starting quadratic term (`0x44340000`).
pub const CURVATURE: f32 = 720.0;
/// The terrain fit raises it to at most this; a larger one is refused.
pub const MAX_CURVATURE: f32 = 7200.0;
/// A linear height term larger than this is refused.
pub const MAX_RISE: f32 = 5000.0;
/// Flights at or below this are not fitted over the terrain.
pub const TERRAIN_FIT_FLIGHT: f32 = 0.25;
/// The drawn projectile's forward for a degenerate tangent (`1/√3`).
const DEGENERATE_FORWARD: f32 = 0.577_35;

/// One projectile in flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    /// Where it left.
    start: [f32; 3],
    /// The flight time `T`, seconds.
    flight: f32,
    /// The horizontal velocity.
    velocity: [f32; 2],
    /// The height's linear term.
    rise: f32,
    /// The height's quadratic term.
    curvature: f32,
    /// The time flown.
    t: f32,
}

/// A 3x4 world transform's rows.
pub type Frame = [[f32; 4]; 3];

impl Projectile {
    /// Creates a projectile `(model, start, end, flight, 0)`, less the model:
    /// `line` is the map's line list `(start.xy, end.xy)`, the terrain under
    /// the flight as world points. `None` where the client creates nothing.
    ///
    /// ```text
    /// T == 0, |start.x| or |end.x| infinite, |end.xy − start.xy|² ∉ [144, 2.5e7], no line → none
    /// each line point → (h = |p.xy − start.xy|, z = p.z − start.z); the last z := min(it, end.z − start.z)
    /// v = h_last / T (0 → none); a = 720; b = dz / T − 720 T
    /// T > 0.25, > 2 points: each inner point under the arc (z < τ(aτ + b), τ = h / v)
    ///   raises a := min(v(v z T − dz h) / (T h (h − v T)), 7200), b := dz / T − a T
    /// (vx, vy) = v (cos, sin) atan2(end − start); none when both 0, |a| > 7200 or |b| > 5000
    /// ```
    #[must_use]
    pub fn launch(start: [f32; 3], end: [f32; 3], flight: f32, line: &[[f32; 3]]) -> Option<Self> {
        #[allow(clippy::float_cmp, reason = "the client's exact compare")]
        if flight == 0.0 || start[0].abs() == f32::INFINITY || end[0].abs() == f32::INFINITY {
            return None;
        }
        let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
        let d2 = dx * dx + dy * dy;
        if MAX_DISTANCE_SQ < d2 || d2 < MIN_DISTANCE_SQ {
            return None;
        }
        let mut profile: Vec<[f32; 2]> = line
            .iter()
            .map(|p| {
                let (px, py) = (p[0] - start[0], p[1] - start[1]);
                [(px * px + py * py).sqrt(), p[2] - start[2]]
            })
            .collect();
        let last = profile.last_mut()?;
        let end_dz = end[2] - start[2];
        if end_dz <= last[1] {
            last[1] = end_dz;
        }
        let [reach, dz] = *last;
        let speed = reach / flight;
        #[allow(clippy::float_cmp, reason = "the client's exact compare")]
        if speed == 0.0 {
            return None;
        }
        let mut curvature = CURVATURE;
        let mut rise = flight * -CURVATURE + dz / flight;
        if TERRAIN_FIT_FLIGHT < flight && profile.len() > 2 {
            let inner = profile
                .get(1..profile.len().saturating_sub(1))
                .unwrap_or_default();
            for &[h, z] in inner {
                let tau = h / speed;
                let under = flight * h * (-flight * speed + h);
                #[allow(clippy::float_cmp, reason = "the client's exact compare")]
                if z < tau * (curvature * tau + rise) && under != 0.0 {
                    curvature = (speed * (speed * z * flight - dz * h)) / under;
                    if MAX_CURVATURE <= curvature {
                        curvature = MAX_CURVATURE;
                    }
                    rise = dz / flight - curvature * flight;
                }
            }
        }
        let bearing = dy.atan2(dx);
        let velocity = [speed * bearing.cos(), speed * bearing.sin()];
        #[allow(clippy::float_cmp, reason = "the client's exact compare")]
        let still = velocity[0] == 0.0 && velocity[1] == 0.0;
        if still || MAX_CURVATURE < curvature.abs() || MAX_RISE < rise.abs() {
            return None;
        }
        Some(Self {
            start,
            flight,
            velocity,
            rise,
            curvature,
            t: 0.0,
        })
    }

    /// Where it is at time `t`: `start + (v t, t (b + a t))`.
    #[must_use]
    pub fn position(&self, t: f32) -> [f32; 3] {
        let [x, y, z] = self.start;
        [
            x + t * self.velocity[0],
            y + t * self.velocity[1],
            z + t * (self.rise + self.curvature * t),
        ]
    }

    /// One frame's step: `t += dt`; `false` once past the flight (it is then
    /// gone).
    pub fn advance(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.t <= self.flight
    }

    /// The time flown.
    #[must_use]
    pub const fn time(&self) -> f32 {
        self.t
    }

    /// The flight time `T`.
    #[must_use]
    pub const fn flight(&self) -> f32 {
        self.flight
    }

    /// The model's transform now: at [`Self::position`], forward `f` along the
    /// tangent `(vx, vy, b + 2at)` (`1/√3` each when it is zero), up `u =
    /// norm(f_z f − ẑ)` — the game's `−Z` is up, so a level flight's `u` is `(0,
    /// 0, −1)`.
    ///
    /// Assumed: the model axes as an agent's (`Placement::root`): `+y` forward,
    /// `+z` along `−u`, `+x = y × z`.
    #[must_use]
    pub fn frame(&self) -> Frame {
        let t = self.t;
        let [vx, vy] = self.velocity;
        let tangent = [vx, vy, self.rise + self.curvature * (t + t)];
        let length = tangent.iter().map(|c| c * c).sum::<f32>().sqrt();
        let forward = if length > 0.0 && length.is_finite() {
            tangent.map(|c| c / length)
        } else {
            [DEGENERATE_FORWARD; 3]
        };
        let [fx, fy, fz] = forward;
        // `f × (f × ẑ)` = `f_z f − ẑ`.
        let up_raw = [fx * fz, fy * fz, -(fx * fx + fy * fy)];
        let up_len = up_raw.iter().map(|c| c * c).sum::<f32>().sqrt();
        let up = if up_len > 0.0 {
            up_raw.map(|c| c / up_len)
        } else {
            [0.0, 0.0, -1.0]
        };
        let down = up.map(|c| -c);
        let side = [
            fy * down[2] - fz * down[1],
            fz * down[0] - fx * down[2],
            fx * down[1] - fy * down[0],
        ];
        let [px, py, pz] = self.position(t);
        [
            [side[0], fx, down[0], px],
            [side[1], fy, down[1], py],
            [side[2], fz, down[2], pz],
        ]
    }
}

#[cfg(test)]
mod tests;
