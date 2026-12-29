//! Precipitation: the falling particles —
//! rain and snow drops in a bubble anchored on the focus, the splashes and
//! settled flakes they leave — stepped on the CPU, renderer-neutral. The
//! caller (`eden-cli` `map_weather`) culls them to the view and hands them to
//! the renderer as sprites; nothing here draws.
//!
//! | here | GWToolbox `e49e6ad6f`, `Modules/WeatherModule.cpp` |
//! |---|---|
//! | [`Particles::step`] | `UpdateCondition` 585–651 (fall, sway, wrap, land, recycle, splash / settle, ageing) |
//! | the seed | `seed_drop` 558–570, `SpawnGrid` 542–545 |
//! | the landing height | `LandingGroundZ` 547–556, `GroundZAt` 451–466 (the 64-unit memo) |
//! | [`fall_direction`] | `WindDir` 418–425 |
//! | [`in_front`], [`in_view`] | `InFront` / `InView` 690–702 |
//! | [`Splash::frame`], [`Settled::alpha`] | `AppendSplashes` 762, `AppendSettledInstances` 775–777 |
//! | the constants | 128–140 |
//!
//! **OURS:** the wrap is a modulo (GWToolbox steps one diameter per tick, so a
//! focus jump of more than a diameter leaves drops outside for a few ticks);
//! the source of the ground heights is the caller's ([`Particles::step`]'s
//! `ground`: the path planes, then the terrain).
//!
//! **Deterministic:** the time step, the focus and the ground are the
//! caller's, and the draws come from this module's own [`Lcg`] (the weather
//! schedule keeps its own), so a held clock (`dt` 0) steps to the same drops.
//!
//! **Bounds:** at most [`super::condition::MAX_PARTICLES`] drops (the
//! condition's count is capped there), [`MAX_SPLASHES`] splashes,
//! [`MAX_SETTLED`] settled flakes, [`GROUND_CACHE_MAX`] memoised cells.
//!
//! Source: the particle schedule and constants transcribed from GWToolbox++
//! (`GWToolboxdll/Modules/WeatherModule.cpp`,
//! `e49e6ad6f`).

use std::collections::HashMap;

use super::condition::FloorDecal;
use super::rng::{Lcg, WeatherRng};
use super::{Precipitation, WeatherFrame};

/// `splash_duration` (130): seconds the 16 splash frames play over.
pub const SPLASH_DURATION: f32 = 0.5;
/// `kSplashFrames` (118): the splash sheet's frames, 4 × 4.
pub const SPLASH_FRAMES: u32 = 16;
/// `kSplashCols` (118).
pub const SPLASH_COLS: u32 = 4;
/// `splash_size` (129): a splash billboard's world size.
pub const SPLASH_SIZE: f32 = 8.0;
/// `splash_lift` (132): a splash or settled flake is raised this far off the
/// ground (against z-fighting; the game's up is `−Z`, so it is subtracted).
pub const SPLASH_LIFT: f32 = 5.0;
/// `max_splashes` (133).
pub const MAX_SPLASHES: usize = 4000;
/// `recycle_below` (131): where a drop lands with no ground under it, below
/// the focus.
pub const RECYCLE_BELOW: f32 = 600.0;
/// `snow_sway_speed` (134): radians a second the sway vector turns.
pub const SNOW_SWAY_SPEED: f32 = 1.5;
/// `snow_settle_size` (137): a settled flake's world size.
pub const SETTLE_SIZE: f32 = 14.0;
/// `snow_settle_duration` (138): seconds a settled flake lasts.
pub const SETTLE_DURATION: f32 = 4.0;
/// `snow_settle_fade` (139): the last share of its life spent fading.
pub const SETTLE_FADE: f32 = 0.4;
/// `max_settled` (140).
pub const MAX_SETTLED: usize = 4000;
/// `kGroundCell` (445): the ground memo's cell, world units.
pub const GROUND_CELL: f32 = 64.0;
/// `kGroundCacheMax` (446): the memo is cleared wholesale past this.
pub const GROUND_CACHE_MAX: usize = 1 << 16;
/// `kZNear` (GWToolbox's compositor near plane): a point nearer than this
/// along the view is behind the camera for the cull.
pub const Z_NEAR: f32 = 1.0;

const FULL_TURN: f32 = std::f32::consts::TAU;

/// One falling particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    /// World position (the game's axes, up is `−Z`).
    pub position: [f32; 3],
    /// The height it lands at (it falls in `+z`).
    ground_z: f32,
    /// Its unit sway vector `(sin, cos)`, turned each tick.
    sway: [f32; 2],
}

/// A splash where a raindrop landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splash {
    /// Where it landed.
    pub position: [f32; 3],
    /// Seconds since.
    pub age: f32,
}

impl Splash {
    /// The sheet frame it shows, `0..SPLASH_FRAMES` (`AppendSplashes` 762).
    #[must_use]
    pub fn frame(&self) -> u32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the sheet's 16 frames"
        )]
        let f = (self.age / SPLASH_DURATION * 16.0).clamp(0.0, 15.0) as u32;
        f.min(SPLASH_FRAMES - 1)
    }

    /// The frame's UV rectangle on the 4 × 4 sheet: `(u0, v0, u1, v1)`.
    #[must_use]
    pub fn uv_rect(&self) -> [f32; 4] {
        let f = self.frame();
        let step = 1.0 / 4.0;
        #[allow(clippy::cast_precision_loss, reason = "at most 3")]
        let (u0, v0) = (
            (f % SPLASH_COLS) as f32 * step,
            f.div_euclid(SPLASH_COLS) as f32 * step,
        );
        [u0, v0, u0 + step, v0 + step]
    }
}

/// A snowflake lying where it landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settled {
    /// Where it landed.
    pub position: [f32; 3],
    /// Seconds since.
    pub age: f32,
}

impl Settled {
    /// Its alpha: 1, then fading to 0 over the last [`SETTLE_FADE`] of its
    /// life (`AppendSettledInstances` 775–777).
    #[must_use]
    pub fn alpha(&self) -> f32 {
        let span = SETTLE_FADE.clamp(0.01, 1.0);
        let life = self.age / SETTLE_DURATION;
        if life < 1.0 - span {
            1.0
        } else {
            ((1.0 - life) / span).max(0.0)
        }
    }
}

/// What one step reads besides the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepInput {
    /// The bubble's centre: the camera's focus (or the camera, per the
    /// condition's `center_on_camera`; the caller picks).
    pub focus: [f32; 3],
    /// Seconds since the last step (0: a held clock).
    pub dt: f32,
    /// Shared wind: the wind's heading, a unit world xy vector (the
    /// shared wind's `dir`; a camera-relative wind already turned by the
    /// caller, `map_weather::precip_draw`).
    pub wind_dir: [f32; 2],
}

/// The heights drops land on, memoised by [`GROUND_CELL`] (`GroundZAt`).
#[derive(Clone, Debug, Default)]
struct GroundMemo {
    cells: HashMap<(i32, i32), f32>,
}

impl GroundMemo {
    /// The height at `(x, y)`, from `ground` once per cell; a miss (no
    /// ground) is not memoised and gives `fallback`.
    fn at(
        &mut self,
        [x, y]: [f32; 2],
        fallback: f32,
        ground: &mut dyn FnMut([f32; 2]) -> Option<f32>,
    ) -> f32 {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a world coordinate over 64 fits an i32"
        )]
        let key = (
            (x / GROUND_CELL).floor() as i32,
            (y / GROUND_CELL).floor() as i32,
        );
        if let Some(&z) = self.cells.get(&key) {
            return z;
        }
        let Some(z) = ground([x, y]) else {
            return fallback;
        };
        if self.cells.len() >= GROUND_CACHE_MAX {
            self.cells.clear();
        }
        self.cells.insert(key, z);
        z
    }
}

/// The falling particles' state.
#[derive(Clone, Debug, Default)]
pub struct Particles {
    drops: Vec<Drop>,
    splashes: Vec<Splash>,
    settled: Vec<Settled>,
    rng: Lcg,
    /// The focus height last stepped at: the column follows it.
    focus_z: Option<f32>,
    ground: GroundMemo,
}

/// `WindDir` (418–425): the unit fall direction for a wind heading (degrees
/// from east) and a tilt from straight down (degrees). The game's up is `−Z`, so
/// down is `+z`.
#[must_use]
pub fn fall_direction(heading_degrees: f32, tilt_degrees: f32) -> [f32; 3] {
    fall_along(heading_dir(heading_degrees), tilt_degrees)
}

/// Shared wind: a wind heading (degrees from east) as a unit world xy
/// vector, `(cos, sin)`: the shared wind's `dir` for that heading, bit for
/// bit (`map_weather`'s `weather_wind`).
#[must_use]
pub fn heading_dir(heading_degrees: f32) -> [f32; 2] {
    let (sh, ch) = heading_degrees.to_radians().sin_cos();
    [ch, sh]
}

/// [`fall_direction`] along a unit heading `dir` (world xy).
#[must_use]
pub fn fall_along(dir: [f32; 2], tilt_degrees: f32) -> [f32; 3] {
    let (st, ct) = tilt_degrees.to_radians().sin_cos();
    [st * dir[0], st * dir[1], ct]
}

/// `InFront` (690–693): `point` lies at least [`Z_NEAR`] ahead of `eye` along
/// the unit `forward`.
#[must_use]
pub fn in_front(point: [f32; 3], eye: [f32; 3], forward: [f32; 3]) -> bool {
    depth(point, eye, forward) >= Z_NEAR
}

/// `InView` (695–702): `point` is in front and inside the view cone whose
/// half-angle's squared tangent is `cone_tan_sq`.
#[must_use]
pub fn in_view(point: [f32; 3], eye: [f32; 3], forward: [f32; 3], cone_tan_sq: f32) -> bool {
    let d = depth(point, eye, forward);
    if d < Z_NEAR {
        return false;
    }
    let rel = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
    let lateral_sq = rel[0].mul_add(rel[0], rel[1].mul_add(rel[1], rel[2] * rel[2])) - d * d;
    lateral_sq <= d * d * cone_tan_sq
}

/// The view cone's squared half-angle tangent for a vertical field of view
/// and an aspect, with GWToolbox's 10 % margin (996–1005).
#[must_use]
pub fn cone_tan_sq(fov_y_radians: f32, aspect: f32) -> f32 {
    let t = (fov_y_radians * 0.5).tan();
    t * t * aspect.mul_add(aspect, 1.0) * 1.21
}

fn depth(point: [f32; 3], eye: [f32; 3], forward: [f32; 3]) -> f32 {
    (point[0] - eye[0]).mul_add(
        forward[0],
        (point[1] - eye[1]).mul_add(forward[1], (point[2] - eye[2]) * forward[2]),
    )
}

/// `SpawnGrid` (542–545): the side of the stratified seeding grid.
pub(super) fn spawn_grid(count: usize) -> usize {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count of at most 30,000"
    )]
    let side = (count.max(1) as f32).sqrt().ceil() as usize;
    side.max(1)
}

/// `x` wrapped into `[centre − radius, centre + radius)`; a point already
/// inside is returned as it is (bit for bit: a held clock moves nothing).
pub(super) fn wrap(x: f32, centre: f32, radius: f32) -> f32 {
    let low = centre - radius;
    if x >= low && x < centre + radius {
        return x;
    }
    low + (x - low).rem_euclid(2.0 * radius)
}

impl Particles {
    /// The drops.
    #[must_use]
    pub fn drops(&self) -> &[Drop] {
        &self.drops
    }

    /// The live splashes.
    #[must_use]
    pub fn splashes(&self) -> &[Splash] {
        &self.splashes
    }

    /// The live settled flakes.
    #[must_use]
    pub fn settled(&self) -> &[Settled] {
        &self.settled
    }

    /// Nothing falls and nothing lies: no drops, splashes or flakes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.drops.is_empty() && self.splashes.is_empty() && self.settled.is_empty()
    }

    /// A new map: everything goes, the ground memo included.
    pub fn clear(&mut self) {
        self.drops.clear();
        self.splashes.clear();
        self.settled.clear();
        self.focus_z = None;
        self.ground.cells.clear();
    }

    /// One step (`UpdateCondition`). No precipitation in `frame` (the weather
    /// off, a condition without particles, the world map up): the drops,
    /// splashes and flakes are dropped and nothing is drawn or simulated.
    /// `ground` answers the highest surface at a point, `None` where there is
    /// none (called once per 64-unit cell, [`GROUND_CELL`]).
    pub fn step(
        &mut self,
        frame: &WeatherFrame,
        input: &StepInput,
        ground: &mut dyn FnMut([f32; 2]) -> Option<f32>,
    ) {
        let Some(fall) = frame.precipitation else {
            self.drops.clear();
            self.splashes.clear();
            self.settled.clear();
            self.focus_z = None;
            return;
        };
        let dt = input.dt.max(0.0);
        let [cx, cy, cz] = input.focus;
        let center_dz = self.focus_z.map_or(0.0, |z| cz - z);
        self.focus_z = Some(cz);

        let dir = fall_along(input.wind_dir, fall.tilt_degrees);
        let vel = dir.map(|drop| drop * fall.fall_speed);
        let top_z = cz - fall.column_height;

        let count = usize::try_from(fall.count).unwrap_or(0);
        if self.drops.len() != count {
            self.seed(&fall, input.focus, vel, ground, count);
        }

        let (rs, rc) = (SNOW_SWAY_SPEED * dt).sin_cos();
        let sways = fall.drift > 0.0;
        for drop in &mut self.drops {
            drop.position[2] += vel[2].mul_add(dt, center_dz);
            let (mut sway_x, mut sway_y) = (0.0, 0.0);
            if sways {
                let [sin, cos] = drop.sway;
                sway_x = fall.drift * sin;
                sway_y = fall.drift * cos;
                drop.sway = [sin.mul_add(rc, cos * rs), cos.mul_add(rc, -(sin * rs))];
            }
            drop.position[0] = wrap(
                (vel[0] + sway_x).mul_add(dt, drop.position[0]),
                cx,
                fall.radius,
            );
            drop.position[1] = wrap(
                (vel[1] + sway_y).mul_add(dt, drop.position[1]),
                cy,
                fall.radius,
            );
        }
        // Landings, in drop order: the decal, then the recycle (the draws are
        // GWToolbox's order: the decal's chance, then x, y, z).
        let decal = fall.floor_decal;
        for i in 0..self.drops.len() {
            let Some(drop) = self.drops.get(i).copied() else {
                continue;
            };
            if drop.position[2] < drop.ground_z {
                continue;
            }
            let [px, py, _] = drop.position;
            match decal {
                FloorDecal::Splash
                    if self.rng.range(0.0, 1.0) < fall.decal_chance
                        && self.splashes.len() < MAX_SPLASHES =>
                {
                    let pz = self.ground.at([px, py], drop.ground_z, ground);
                    self.splashes.push(Splash {
                        position: [px, py, pz],
                        age: 0.0,
                    });
                }
                FloorDecal::Settle
                    if self.rng.range(0.0, 1.0) < fall.decal_chance
                        && self.settled.len() < MAX_SETTLED =>
                {
                    let pz = self.ground.at([px, py], drop.ground_z, ground);
                    self.settled.push(Settled {
                        position: [px, py, pz],
                        age: 0.0,
                    });
                }
                _ => {}
            }
            let nx = cx - fall.radius + self.rng.range(0.0, 2.0 * fall.radius);
            let ny = cy - fall.radius + self.rng.range(0.0, 2.0 * fall.radius);
            let nz = top_z + self.rng.range(0.0, (vel[2] * dt).max(1.0));
            let ground_z = self.landing_z(&fall, [nx, ny], top_z, vel, cz, ground);
            if let Some(slot) = self.drops.get_mut(i) {
                slot.position = [nx, ny, nz];
                slot.ground_z = ground_z;
            }
        }
        self.splashes.retain_mut(|splash| {
            splash.age += dt;
            splash.age < SPLASH_DURATION
        });
        self.settled.retain_mut(|flake| {
            flake.age += dt;
            flake.age < SETTLE_DURATION
        });
    }

    /// `seed_drop` (558–570) for `count` drops on the stratified grid.
    fn seed(
        &mut self,
        fall: &Precipitation,
        [cx, cy, cz]: [f32; 3],
        vel: [f32; 3],
        ground: &mut dyn FnMut([f32; 2]) -> Option<f32>,
        count: usize,
    ) {
        let top_z = cz - fall.column_height;
        let grid = spawn_grid(count);
        #[allow(clippy::cast_precision_loss, reason = "a grid side of at most 174")]
        let cell = 2.0 * fall.radius / grid as f32;
        self.drops.clear();
        self.drops.reserve(count);
        for i in 0..count {
            #[allow(clippy::cast_precision_loss, reason = "indices below 30,000")]
            let (gx, gy) = (i.rem_euclid(grid) as f32, i.div_euclid(grid) as f32);
            let px = cx - fall.radius + (gx + self.rng.range(0.0, 1.0)) * cell;
            let py = cy - fall.radius + (gy + self.rng.range(0.0, 1.0)) * cell;
            let ground_z = self.landing_z(fall, [px, py], top_z, vel, cz, ground);
            let pz = top_z + self.rng.range(0.0, (ground_z - top_z).max(0.0));
            let (sin, cos) = self.rng.range(0.0, FULL_TURN).sin_cos();
            self.drops.push(Drop {
                position: [px, py, pz],
                ground_z,
                sway: [sin, cos],
            });
        }
    }

    /// `LandingGroundZ` (547–556): the ground under where a drop starting at
    /// `(x, y)` on the column top will land, its horizontal travel clamped to
    /// the bubble.
    fn landing_z(
        &mut self,
        fall_spec: &Precipitation,
        [px, py]: [f32; 2],
        top: f32,
        [vx, vy, vz]: [f32; 3],
        cz: f32,
        ground: &mut dyn FnMut([f32; 2]) -> Option<f32>,
    ) -> f32 {
        let fallback = cz + RECYCLE_BELOW;
        let local = self.ground.at([px, py], fallback, ground);
        if vz < 1.0 {
            return local;
        }
        let height = (local - top).max(0.0);
        let (mut hx, mut hy) = (vx / vz * height, vy / vz * height);
        let reach = hx.hypot(hy);
        if reach > fall_spec.radius {
            let scale = fall_spec.radius / reach;
            hx *= scale;
            hy *= scale;
        }
        self.ground.at([px + hx, py + hy], fallback, ground)
    }
}

#[cfg(test)]
mod tests;
