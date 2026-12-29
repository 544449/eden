//! **OURS**: what weather leaves on surfaces over time. GWToolbox has
//! none of it. The renderer reads the three levels from the frame.
//!
//! Each level moves toward a **target**: the active condition's
//! [`Condition::deposit_level`](super::Condition::deposit_level) × the
//! cross-fade intensity for its own [`Deposit`], 0 for the others.
//! - Below the target it **builds** on an ease-in, `level = p²` with `p`
//!   rising linearly at `1 / FILL_SECONDS` a second: a slow start, the same
//!   time to full.
//! - Above the target it **decays** exponentially with a half-life, so the
//!   ground dries fast at first and slowly at the end; [`CLEARED_SPEEDUP`]
//!   times faster once the weather is switched off, and snow melts up to
//!   [`RAIN_MELT_SPEEDUP`] times faster under rain or on wet ground.
//!
//! A map change clears all three (a new map starts dry).

use super::condition::Deposit;

/// Seconds for wetness to go from dry to soaked.
pub const WET_FILL_SECONDS: f32 = 60.0;
/// Half-life of wetness once the rain stops, seconds.
pub const WET_HALF_LIFE_SECONDS: f32 = 180.0;
/// Seconds for snow cover to build from none to full.
pub const SNOW_FILL_SECONDS: f32 = 240.0;
/// Half-life of snow cover once the snow stops (melting), seconds.
pub const SNOW_HALF_LIFE_SECONDS: f32 = 600.0;
/// Seconds for dust or ash cover to build from none to full.
pub const DUST_FILL_SECONDS: f32 = 120.0;
/// Half-life of dust cover once the storm stops, seconds.
pub const DUST_HALF_LIFE_SECONDS: f32 = 300.0;
/// How many times faster every level decays once the weather is switched
/// off (no condition and no automatic weather), `untuned`: wet dries by half
/// in 18 s.
pub const CLEARED_SPEEDUP: f32 = 10.0;
/// How many times faster snow melts under full rain or on soaked ground,
/// `untuned`: by half in 60 s.
pub const RAIN_MELT_SPEEDUP: f32 = 10.0;

/// The three surface levels, each 0..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    /// Wetness.
    pub wetness: f32,
    /// Snow cover.
    pub snow: f32,
    /// Dust or ash cover.
    pub dust: f32,
}

impl Cover {
    /// Nothing on any surface.
    pub const DRY: Self = Self {
        wetness: 0.0,
        snow: 0.0,
        dust: 0.0,
    };

    /// Advances `dt` seconds under `deposit` at `target` (the deposit level ×
    /// intensity; clamped to 0..=1).
    pub fn advance(&mut self, dt: f32, deposit: Deposit, target: f32) {
        self.advance_in(dt, (deposit, target), Decay::NATURAL);
    }

    /// [`Cover::advance`] under `decay`: the weather switched off, and the
    /// rain melting the snow.
    pub fn advance_in(&mut self, dt: f32, (deposit, target): (Deposit, f32), decay: Decay) {
        let goal = |kind| if deposit == kind { target } else { 0.0 };
        self.advance_toward(
            dt,
            [
                goal(Deposit::Water),
                goal(Deposit::Snow),
                goal(Deposit::Dust),
            ],
            decay,
        );
    }

    /// [`Cover::advance_in`] toward a target per level (wetness,
    /// snow, dust; each clamped to 0..=1): through a switch, both
    /// conditions' deposits at their shares.
    pub fn advance_toward(&mut self, dt: f32, [wet, snow, dust]: [f32; 3], decay: Decay) {
        let dt = dt.max(0.0);
        let cleared = if decay.cleared { CLEARED_SPEEDUP } else { 1.0 };
        let melt = (RAIN_MELT_SPEEDUP - 1.0).mul_add(decay.rain.clamp(0.0, 1.0), 1.0);
        let goal = |target: f32| target.clamp(0.0, 1.0);
        self.wetness = step(
            self.wetness,
            goal(wet),
            dt,
            WET_FILL_SECONDS,
            WET_HALF_LIFE_SECONDS / cleared,
        );
        self.snow = step(
            self.snow,
            goal(snow),
            dt,
            SNOW_FILL_SECONDS,
            SNOW_HALF_LIFE_SECONDS / (cleared * melt),
        );
        self.dust = step(
            self.dust,
            goal(dust),
            dt,
            DUST_FILL_SECONDS,
            DUST_HALF_LIFE_SECONDS / cleared,
        );
    }
}

/// How the levels decay this step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decay {
    /// The weather is switched off: every level decays
    /// [`CLEARED_SPEEDUP`] times faster.
    pub cleared: bool,
    /// The rain falling, or the wetness, `0..=1`: snow melts up to
    /// [`RAIN_MELT_SPEEDUP`] times faster.
    pub rain: f32,
}

impl Decay {
    /// A natural stop, no rain.
    pub const NATURAL: Self = Self {
        cleared: false,
        rain: 0.0,
    };
}

/// One level: an ease-in up to `target` (`p²`, `p` linear), exponential
/// decay down toward it.
fn step(level: f32, target: f32, dt: f32, fill_seconds: f32, half_life: f32) -> f32 {
    if level < target {
        let p = level.max(0.0).sqrt() + dt / fill_seconds;
        (p * p).min(target)
    } else {
        let keep = 0.5_f32.powf(dt / half_life);
        target + (level - target) * keep
    }
}
