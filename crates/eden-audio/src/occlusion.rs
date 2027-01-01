//! EAX per-voice occlusion: the
//! client's per-voice EAX source update, called from the sound effects
//! update.
//!
//! | Here | Client |
//! |---|---|
//! | [`LISTENER_DROP`] | 120 below the listener |
//! | [`MIN_DISTANCE_SQ`] | `d² <= 57600.0` → no test, target 1 |
//! | [`MIN_QUALITY`] | sound quality `< 3` → no test |
//! | [`RAYS_PER_FRAME`] | past 3 rays a frame, except a voice's first test → target 1 |
//! | [`RETEST_MS`] | next test in 1500 ms plus 0..=500 |
//! | [`HIT_SHARE`] | a sight hit (mask `0x1c`) in the first 75 % of the segment |
//! | [`occluded_level`] | `0.4 − 0.2·clamp(d² / 3.59424e7, 0, 1)` |
//! | [`RAMP_PER_S`] | `current → target` at `0.5·dt` (the first test snaps) |
//! | [`VoiceOcclusion::step`]'s mB | `min(cap, current in mB)`, the source's occlusion |
//!
//! A voice is re-tested only when its time is due; between tests the target
//! holds. With EAX off (no [`SightRay`]) the client tests nothing and sends no
//! occlusion: the voice plays as today.
//!
//! The global cap (script opcode `0x2a`'s volume scale, `crate::reverb`)
//! deepens every voice's occlusion to at least its own: `min(cap, mB)`. The
//! ray budget's counter is reset once per voice-effects update, with the
//! cap's step.
//! The random generator is Eden's (the client's is not ported): any 0..=500.
//!
//! **The muffle** (`Shelf`): the client hands `lOcclusion` to EAX / EFX,
//! which attenuates a voice's direct path above its HF reference by the
//! occlusion and below it by `occlusion · lOcclusionLFRatio`. Assumed: EAX
//! 4.0's documented defaults, [`HF_REFERENCE_HZ`] 5000 and [`LF_RATIO`] 0.25
//! (the source's ratio is not known); split by one one-pole low-pass at the
//! reference.

use eden_math::Vec3;

use crate::mixer::range_to_millibels;

/// How far below the listener the ray starts (`L.z − 120`).
pub const LISTENER_DROP: f32 = 120.0;
/// No test within 240 units (`d² <= 57600`).
pub const MIN_DISTANCE_SQ: f32 = 57_600.0;
/// The sound quality a test needs.
pub const MIN_QUALITY: u8 = 3;
/// Rays one frame may cast (the 4th is refused).
pub const RAYS_PER_FRAME: u32 = 3;
/// A re-test's delay: 1500 ms plus `0..=`[`RETEST_JITTER_MS`].
pub const RETEST_MS: u32 = 0x5dc;
/// The re-test's random spread, ms.
pub const RETEST_JITTER_MS: u32 = 500;
/// Only a hit in the first 75 % of the segment occludes.
pub const HIT_SHARE: f32 = 0.75;
/// The sight mask the client asks (`0x1c`: both hull classes and terrain).
pub const SIGHT_MASK: u32 = 0x1c;
/// The distance² at which the occluded level reaches its floor (5995.2²).
const FAR_SQ: f32 = 3.594_24e7;
/// `current → target`, linear amplitude per second.
pub const RAMP_PER_S: f32 = 0.5;
/// Assumed (EAX 4.0 default): the HF reference, Hz.
pub const HF_REFERENCE_HZ: f32 = 5000.0;
/// Assumed (EAX 4.0 default): `lOcclusionLFRatio`.
pub const LF_RATIO: f32 = 0.25;

/// The map's sight test: the share of the segment
/// `from → to` at its first hit with `mask`, `None` for a clear line. The
/// composition root implements it over the loaded map, per update.
pub trait SightRay {
    /// The first hit's share of the segment, `0..=1`.
    fn hit_fraction(&mut self, from: Vec3, to: Vec3, mask: u32) -> Option<f32>;

    /// The map's surfaces within `radius` of `centre`, for the traced sound
    /// (`crate::acoustics`), taken later on its worker. None by default:
    /// everything is heard clear.
    fn surfaces(&self, _centre: Vec3, _radius: f32) -> crate::acoustics::Take {
        crate::acoustics::Take(Box::new(Vec::new))
    }

    /// Whether `at` is beneath the ground, which [`Self::surfaces`] then
    /// leaves out.
    fn under_ground(&self, _at: Vec3) -> bool {
        false
    }

    /// Another number once [`Self::surfaces`] would answer differently at
    /// one place: another map, a door moved.
    fn surfaces_version(&self) -> u64 {
        0
    }
}

/// The occluded level at squared distance `d_sq`.
#[must_use]
pub fn occluded_level(d_sq: f32) -> f32 {
    0.4 - (d_sq / FAR_SQ).clamp(0.0, 1.0) * 0.2
}

/// The per-frame inputs [`VoiceOcclusion::step`] shares across voices.
pub struct OcclusionFrame<'a> {
    /// The ray.
    pub sight: &'a mut dyn SightRay,
    /// The listener's position.
    pub listener: Vec3,
    /// Engine time, ms.
    pub now_ms: u32,
    /// Since the last update, ms.
    pub dt_ms: u32,
    /// The sound quality.
    pub quality: u8,
    /// Rays cast this frame so far.
    pub rays: u32,
    /// Eden's random state (xorshift32, never 0).
    pub rng: u32,
}

impl std::fmt::Debug for OcclusionFrame<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OcclusionFrame")
            .field("now_ms", &self.now_ms)
            .field("rays", &self.rays)
            .finish_non_exhaustive()
    }
}

impl OcclusionFrame<'_> {
    fn jitter(&mut self) -> u32 {
        let mut x = self.rng.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x % (RETEST_JITTER_MS + 1)
    }
}

/// One voice's occlusion state (the next test time and the current level, kept
/// per sound).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceOcclusion {
    /// The next test, engine ms; `None` before the first.
    next_ms: Option<u32>,
    /// The target level, linear.
    target: f32,
    /// The current level, linear (`None` before the first step).
    current: Option<f32>,
}

impl VoiceOcclusion {
    /// One update for a voice at `pos`: its occlusion, mB (`0` = none).
    pub fn step(&mut self, pos: Vec3, frame: &mut OcclusionFrame<'_>) -> i32 {
        let first = self.next_ms.is_none();
        let due = self
            .next_ms
            .is_none_or(|at| frame.now_ms.wrapping_sub(at) < u32::MAX >> 1);
        if due {
            let l = Vec3::new(
                frame.listener.x,
                frame.listener.y,
                frame.listener.z - LISTENER_DROP,
            );
            let d = Vec3::new(l.x - pos.x, l.y - pos.y, l.z - pos.z);
            let d_sq = d.dot(d);
            if d_sq <= MIN_DISTANCE_SQ
                || frame.quality < MIN_QUALITY
                || (frame.rays >= RAYS_PER_FRAME && !first)
            {
                self.target = 1.0;
            } else {
                let hit = frame
                    .sight
                    .hit_fraction(l, pos, SIGHT_MASK)
                    .is_some_and(|f| f < HIT_SHARE);
                frame.rays = frame.rays.saturating_add(1);
                let jitter = frame.jitter();
                self.next_ms = Some(frame.now_ms.wrapping_add(RETEST_MS).wrapping_add(jitter));
                self.target = if hit { occluded_level(d_sq) } else { 1.0 };
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "a frame's milliseconds")]
        let step = RAMP_PER_S * frame.dt_ms as f32 / 1000.0;
        // Until the first test the level snaps (`current = target`); after it,
        // it ramps.
        let current = match self.current {
            Some(c) if !first && c > self.target => (c - step).max(self.target),
            Some(c) if !first => (c + step).min(self.target),
            _ => self.target,
        };
        self.current = Some(current);
        range_to_millibels(current).min(0)
    }
}

/// The mixer's muffle for one stereo voice: below [`HF_REFERENCE_HZ`] the
/// voice is scaled by `lf`, above it by `hf`, both smoothed per frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shelf {
    a: f32,
    z: [f32; 2],
    lf: f32,
    hf: f32,
    target_lf: f32,
    target_hf: f32,
}

/// Per-frame smoothing toward the target gains (as the mixer's gains).
const SHELF_SMOOTHING: f32 = 1.0 / 256.0;

impl Shelf {
    /// A shelf at `out_rate`, passing everything.
    pub(crate) fn new(out_rate: u32) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "an audio sample rate")]
        let fs = out_rate.max(1) as f32;
        let a = 1.0 - (-std::f32::consts::TAU * HF_REFERENCE_HZ / fs).exp();
        Self {
            a: a.clamp(0.0, 1.0),
            z: [0.0; 2],
            lf: 1.0,
            hf: 1.0,
            target_lf: 1.0,
            target_hf: 1.0,
        }
    }

    /// The gains for `millibels` of occlusion: `hf = 10^(mB/2000)`,
    /// `lf = 10^(mB·LF_RATIO/2000)`.
    pub(crate) fn gains(millibels: i32) -> (f32, f32) {
        #[expect(clippy::cast_precision_loss, reason = "millibels are small")]
        let mb = millibels.min(0) as f32;
        (
            10_f32.powf(mb * LF_RATIO / 2000.0),
            10_f32.powf(mb / 2000.0),
        )
    }

    /// New target gains.
    pub(crate) fn set(&mut self, lf: f32, hf: f32) {
        self.target_lf = lf;
        self.target_hf = hf;
    }

    /// One stereo frame.
    pub(crate) fn process(&mut self, (l, r): (f32, f32)) -> (f32, f32) {
        self.lf += (self.target_lf - self.lf) * SHELF_SMOOTHING;
        self.hf += (self.target_hf - self.hf) * SHELF_SMOOTHING;
        let mut out = [l, r];
        for (y, x) in self.z.iter_mut().zip(&mut out) {
            *y += self.a * (*x - *y);
            let low = *y;
            *x = low * self.lf + (*x - low) * self.hf;
        }
        (out[0], out[1])
    }
}

#[cfg(test)]
mod tests;
