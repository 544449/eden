//! The weather's random draws, injected so a test is exact.

/// A source of uniform draws.
pub trait WeatherRng {
    /// A draw in `lo..hi` (`hi` reached only by rounding).
    fn range(&mut self, lo: f32, hi: f32) -> f32;
}

/// GWToolbox's `frand` (`WeatherModule.cpp` 392–396): the
/// `1664525 / 1013904223` LCG, its top 24 bits over `0xFFFFFF`. The default
/// seed is GWToolbox's (`rng = 0x1234567`, 377).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lcg(pub u32);

/// GWToolbox's seed.
pub const SEED: u32 = 0x0123_4567;

impl Default for Lcg {
    fn default() -> Self {
        Self(SEED)
    }
}

impl WeatherRng for Lcg {
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // At most 24 bits: exact in an f32.
        #[allow(clippy::cast_precision_loss, reason = "24 bits fit an f32 exactly")]
        let unit = (self.0 >> 8) as f32 / 0x00FF_FFFF as f32;
        lo + unit * (hi - lo)
    }
}
