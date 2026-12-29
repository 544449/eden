//! The foliage sway: its constants, the shared wind and the phase clock.

/// The cluster sway's amplitude, world units (a client constant).
pub(super) const SWAY_AMPLITUDE: f32 = 16.0;

/// Seed to phase scale.
const SWAY_SEED_SCALE: f32 = 0.2;

/// Radians per second the phase advances. The client's is
/// the environment's current wind (not read by Eden); Eden's clock runs at 1.
const SWAY_SPEED: f64 = 1.0;

/// OURS: the foliage sway's
/// wind this frame, renderer-neutral (`eden_client::weather::wind::SwayWind`
/// fills it). `None` ([`Scene::set_sway_wind`](super::Scene::set_sway_wind)): today's
/// constant sway.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwayWind {
    /// The phase rate, rad/s (`SWAY_SPEED` in a calm).
    pub rate: f32,
    /// The amplitude's scale (1 in a calm).
    pub amplitude_scale: f32,
}

/// The sway phase's state across frames: `offset` is exactly `0.0` until a
/// [`SwayWind`] has been set, so the off path's phase is today's expression
/// bit for bit (`x + 0.0 == x` for the finite, non-negative `x` here); after
/// one, it keeps the phase continuous when the wind goes again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct SwayPhase {
    /// Radians added to `seconds · SWAY_SPEED`.
    offset: f64,
    /// The seconds of the last frame, for the integrated rate.
    last: Option<f64>,
}

impl SwayPhase {
    /// The sway constants at `seconds` under `wind`: `[16 · scale, 0.2, 0,
    /// phase]`.
    pub(super) fn constants(&mut self, seconds: f64, wind: Option<SwayWind>) -> [f32; 4] {
        let step = self.last.map_or(0.0, |last| (seconds - last).max(0.0));
        self.last = Some(seconds);
        let mut amplitude = SWAY_AMPLITUDE;
        if let Some(wind) = wind {
            self.offset += step * (f64::from(wind.rate) - SWAY_SPEED);
            amplitude = SWAY_AMPLITUDE * wind.amplitude_scale;
        }
        let phase = (seconds * SWAY_SPEED + self.offset) % std::f64::consts::TAU;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a phase in [0, 2pi) is exact enough in f32"
        )]
        let phase = phase as f32;
        [amplitude, SWAY_SEED_SCALE, 0.0, phase]
    }
}

#[cfg(test)]
mod sway_tests {
    use super::{SWAY_AMPLITUDE, SWAY_SEED_SCALE, SWAY_SPEED, SwayPhase, SwayWind};

    /// Today's `sway_constants` expression, as it stood before the wind input.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the old expression, copied"
    )]
    fn today(seconds: f64) -> [f32; 4] {
        let phase = (seconds * SWAY_SPEED) % std::f64::consts::TAU;
        [SWAY_AMPLITUDE, SWAY_SEED_SCALE, 0.0, phase as f32]
    }

    /// Off, the constants equal today's bit for bit at held
    /// and running seconds; on, the amplitude scales and the phase runs at
    /// the wind's rate; off again, the phase goes on with no jump beyond one
    /// frame's step.
    /// Fails if the off phase is computed through the rate (`seconds · 1.0`
    /// integrated: the last bits differ), or the offset is dropped (the phase
    /// jumps back on the switch).
    #[test]
    fn the_sway_takes_the_wind_and_leaves_no_jump() {
        let bits = |v: [f32; 4]| v.map(f32::to_bits);
        let mut off = SwayPhase::default();
        for k in 0..600_u32 {
            let seconds = 3.7 + f64::from(k) / 60.0;
            assert_eq!(bits(off.constants(seconds, None)), bits(today(seconds)));
        }
        let mut held = SwayPhase::default();
        for _ in 0..3 {
            assert_eq!(bits(held.constants(12.0, None)), bits(today(12.0)));
        }

        let wind = SwayWind {
            rate: 3.0,
            amplitude_scale: 2.0,
        };
        let dt = 1.0 / 60.0;
        let mut p = SwayPhase::default();
        let mut t = 10.0;
        p.constants(t, None);
        let mut last = p.constants(t, Some(wind))[3];
        for _ in 0..60 {
            t += dt;
            let c = p.constants(t, Some(wind));
            assert_eq!(c[0], SWAY_AMPLITUDE * 2.0);
            let step = (c[3] - last).rem_euclid(std::f32::consts::TAU);
            assert!((f64::from(step) - 3.0 * dt).abs() < 1e-4, "{step}");
            last = c[3];
        }
        t += dt;
        let c = p.constants(t, None);
        let step = (c[3] - last).rem_euclid(std::f32::consts::TAU);
        assert!(f64::from(step) <= 3.0 * dt + 1e-4, "a jump: {step}");
        assert_eq!(c[0], SWAY_AMPLITUDE);
    }
}
