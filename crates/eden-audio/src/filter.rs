//! (OURS, thunder): a per-voice
//! **low-pass**. The client has no such filter (its distant sounds are only
//! quieter). Eden's thunder is duller as well as quieter far away: air
//! absorbs the highs with distance (`eden_client::weather::thunder::clap_cutoff_hz`).
//!
//! Two cascaded one-pole stages (12 dB an octave, no resonance, stable at any
//! cutoff), each `y += a·(x − y)` with `a = 1 − e^(−2π·f/fs)`. Each stage's
//! frequency is the cutoff over `√(√2 − 1)`, so the pair is 3 dB down at the
//! cutoff, as one stage is at its own. It runs on the audio thread: no
//! allocation, two floats of state a channel.
//!
//! Eden-original.

/// Stages in the cascade.
const STAGES: usize = 2;

/// A cutoff at or above this share of the sample rate passes everything (the
/// filter is off).
const BYPASS_SHARE: f32 = 0.45;

/// The cascade's state for a stereo voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LowPass {
    /// The per-stage coefficient.
    a: f32,
    /// `[stage][channel]`.
    z: [[f32; 2]; STAGES],
    /// Whether the first sample has seeded the state.
    primed: bool,
}

impl LowPass {
    /// A low-pass at `cutoff_hz` for a `sample_rate` stream; `None` when the
    /// cutoff is at or past `BYPASS_SHARE` of the rate (nothing to cut), or
    /// is not a positive finite number.
    #[must_use]
    pub fn new(cutoff_hz: f32, sample_rate: u32) -> Option<Self> {
        #[expect(clippy::cast_precision_loss, reason = "an audio sample rate")]
        let fs = sample_rate.max(1) as f32;
        if !(cutoff_hz.is_finite() && cutoff_hz > 0.0) || cutoff_hz >= BYPASS_SHARE * fs {
            return None;
        }
        let stage = cutoff_hz / (std::f32::consts::SQRT_2 - 1.0).sqrt();
        let a = 1.0 - (-std::f32::consts::TAU * stage / fs).exp();
        Some(Self {
            a: a.clamp(0.0, 1.0),
            z: [[0.0; 2]; STAGES],
            primed: false,
        })
    }

    /// One stereo frame through the cascade. The first frame seeds the state
    /// with itself, so a voice that starts loud does not ramp up from zero.
    pub fn process(&mut self, (l, r): (f32, f32)) -> (f32, f32) {
        if !self.primed {
            self.z = [[l, r]; STAGES];
            self.primed = true;
        }
        let mut x = [l, r];
        for stage in &mut self.z {
            for (y, input) in stage.iter_mut().zip(&mut x) {
                *y += self.a * (*input - *y);
                *input = *y;
            }
        }
        (x[0], x[1])
    }
}

/// The pitch [`air_loss_db`] is told at, Hz.
const AIR_HZ: f32 = 4000.0;
/// What a metre of air takes there, dB (ISO 9613-1, 20 °C, half humid); the
/// loss grows with the pitch's square, as the cascade's does.
const AIR_DB_M: f32 = 0.0297;
/// The most a voice loses there, dB.
const AIR_MOST_DB: f32 = 40.0;
/// Per-frame smoothing toward the target (as the mixer's gains).
const AIR_SMOOTHING: f32 = 1.0 / 256.0;

/// What the air takes at 4 kHz, dB, from a sound `units` from the listener.
/// The first [`crate::listener::LISTENER_PULLBACK`] are free: the listener
/// stands that far behind the character, whose own sounds stay whole.
#[must_use]
pub fn air_loss_db(units: f32) -> f32 {
    let metres = (units - crate::listener::LISTENER_PULLBACK) * crate::acoustics::METRES_PER_UNIT;
    (metres * AIR_DB_M).clamp(0.0, AIR_MOST_DB)
}

/// (OURS, traced sound): the air between a voice and the listener, the
/// cascade at a cutoff that moves with the distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Air {
    pass: LowPass,
    target: f32,
}

impl Air {
    /// The air that takes `loss_db` at 4 kHz, at once.
    pub(crate) fn new(loss_db: f32, sample_rate: u32) -> Self {
        let a = Self::coefficient(loss_db, sample_rate);
        Self {
            pass: LowPass {
                a,
                z: [[0.0; 2]; STAGES],
                primed: false,
            },
            target: a,
        }
    }

    /// A stage loses `10·log10(1 + (f / f0)²)`, the pair twice that; 1 (all
    /// passes) for no loss.
    fn coefficient(loss_db: f32, sample_rate: u32) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "an audio sample rate")]
        let fs = sample_rate.max(1) as f32;
        let ratio = (10.0_f32.powf(loss_db.max(0.0) / 20.0) - 1.0).sqrt();
        if ratio > 0.0 {
            1.0 - (-std::f32::consts::TAU * AIR_HZ / ratio / fs).exp()
        } else {
            1.0
        }
    }

    /// Moves to `loss_db`.
    pub(crate) fn set(&mut self, loss_db: f32, sample_rate: u32) {
        self.target = Self::coefficient(loss_db, sample_rate);
    }

    /// One stereo frame.
    pub(crate) fn process(&mut self, frame: (f32, f32)) -> (f32, f32) {
        self.pass.a += (self.target - self.pass.a) * AIR_SMOOTHING;
        self.pass.process(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::{Air, LowPass, air_loss_db};

    const RATE: u32 = 48_000;

    /// What `air` takes from a sine at `freq`, dB, once settled.
    fn lost(air: &mut Air, freq: f32) -> f32 {
        let (mut before, mut after) = (0.0_f32, 0.0_f32);
        for n in 0..RATE {
            #[expect(clippy::cast_precision_loss, reason = "a sample index")]
            let x = (std::f32::consts::TAU * freq * n as f32 / RATE as f32).sin();
            let y = air.process((x, x)).0;
            if n > 24_000 {
                before += x * x;
                after += y * y;
            }
        }
        10.0 * (before / after).log10()
    }

    /// The air takes nothing near, then more with the distance and the
    /// pitch, about the published loss. **Fails if** near sounds are dulled,
    /// or far ones lose their mids.
    #[test]
    fn air_takes_the_highs_with_the_distance() {
        assert!(air_loss_db(300.0).abs() < 1e-6);
        let at = |units: f32, freq| lost(&mut Air::new(air_loss_db(units), RATE), freq);
        assert!(at(300.0, 8000.0).abs() < 0.01);
        // 4297 units: 100 m past the free stretch.
        let (one, four, eight) = (at(4297.0, 1000.0), at(4297.0, 4000.0), at(4297.0, 8000.0));
        assert!(one < 0.5, "{one}");
        assert!((2.0..4.0).contains(&four), "{four}");
        assert!((6.0..11.0).contains(&eight), "{eight}");
        // Moved, it arrives where a new one starts.
        let mut moved = Air::new(0.0, RATE);
        moved.set(air_loss_db(4297.0), RATE);
        assert!((lost(&mut moved, 8000.0) - eight).abs() < 0.05);
    }

    /// The steady gain of a sine at `freq` through a fresh filter at `cutoff`,
    /// measured after the start-up has settled.
    fn gain(cutoff: f32, freq: f32) -> f32 {
        let mut f = LowPass::new(cutoff, RATE).expect("a filter");
        let (mut peak_in, mut peak_out) = (0.0_f32, 0.0_f32);
        for n in 0..RATE {
            #[expect(clippy::cast_precision_loss, reason = "a sample index")]
            let t = n as f32 / RATE as f32;
            let x = (std::f32::consts::TAU * freq * t).sin();
            let (y, _) = f.process((x, x));
            if n.saturating_mul(2) > RATE {
                peak_in = peak_in.max(x.abs());
                peak_out = peak_out.max(y.abs());
            }
        }
        peak_out / peak_in
    }

    /// DC passes whole; the cutoff is 3 dB down (within 10 %); an octave
    /// above it is ~8.5 dB down (the cascade's `1 / (1 + 4·(√2 − 1))`), a
    /// decade above it ~32 dB; the attenuation only grows with frequency.
    ///
    /// With one stage at the cutoff (no `√(√2 − 1)` spread) the octave above is
    /// only ~7 dB down (0.45), and this fails.
    #[test]
    fn the_cascade_is_three_db_down_at_the_cutoff_and_falls_twelve_an_octave() {
        let mut dc = LowPass::new(1000.0, RATE).expect("a filter");
        let mut y = (0.0, 0.0);
        for _ in 0..RATE {
            y = dc.process((0.5, -0.25));
        }
        assert!(
            (y.0 - 0.5).abs() < 1e-4 && (y.1 + 0.25).abs() < 1e-4,
            "{y:?}"
        );

        let at_cutoff = gain(1000.0, 1000.0);
        assert!(
            (at_cutoff - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.07,
            "{at_cutoff}"
        );
        let octave = gain(1000.0, 2000.0);
        assert!(octave < 0.40, "an octave up: {octave}");
        let decade = gain(1000.0, 10_000.0);
        assert!(decade < 0.05, "a decade up: {decade}");
        let mut last = 1.0;
        for f in [100.0, 500.0, 1000.0, 3000.0, 8000.0] {
            let g = gain(1000.0, f);
            assert!(g <= last, "monotone: {f} Hz {g} after {last}");
            last = g;
        }
    }

    /// No filter where there is nothing to cut: a cutoff past 0.45 of the
    /// rate, or a non-positive or non-finite one; and the first frame seeds
    /// the state, so a loud start is not ramped in.
    ///
    /// Fails when the state starts at zero: the first output is a fraction of
    /// the input.
    #[test]
    fn a_cutoff_past_the_band_bypasses_and_the_start_is_not_ramped() {
        assert!(LowPass::new(22_000.0, RATE).is_none());
        assert!(LowPass::new(0.0, RATE).is_none());
        assert!(LowPass::new(f32::NAN, RATE).is_none());
        assert!(LowPass::new(3000.0, RATE).is_some());
        let mut f = LowPass::new(300.0, RATE).expect("a filter");
        assert_eq!(f.process((0.8, 0.8)), (0.8, 0.8));
    }
}
