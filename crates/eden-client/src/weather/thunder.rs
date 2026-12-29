//! Thunder. A condition with thunder strikes at random intervals: the
//! scene flashes, and the thunderclap follows after the sound's travel time.
//! Renderer- and audio-neutral: [`Thunder::step`] hands back what struck and
//! which claps are due; the caller lights the flash and plays the sound.
//!
//! | here | GWToolbox `d897bbceb` (reverted the same day, `fb9844716`), `Modules/WeatherModule.cpp` |
//! |---|---|
//! | the schedule ([`Thunder::step`]) | `UpdateThunder`: the first active frame schedules and does not strike; a strike every `thunder_min_interval..thunder_max_interval` (15-60 s); a pending clap still plays when thunder is turned off |
//! | [`CLAP_SOUNDS`] | `kThunderFileIds` `{0x20ed0, 0x20ed1}`, one at random a strike |
//! | the flash ([`Thunder::flash`]) | `flash_peak` 0.8, `flash_duration` 0.25 s, a linear fade |
//!
//! **OURS**: each strike has a distance and a heading; the clap is delayed by
//! the sound's travel time ([`clap_delay`], replacing GWToolbox's fixed 0.5 s),
//! it is quieter ([`clap_volume`]) and duller ([`clap_cutoff_hz`]) far away,
//! and a far strike flashes dimmer ([`flash_peak`]). The curves are `untuned`.
//!
//! **World scale:** one game unit is one "gwinch", about an imperial inch:
//! [`METRES_PER_UNIT`].
//!
//! **Deterministic:** the draws are the caller's ([`WeatherRng`]).
//!
//! Source: the schedule and the constants transcribed from GWToolbox++
//! (`d897bbceb`).

use super::rng::WeatherRng;

/// The client's two thunderclaps (`kThunderFileIds`).
pub const CLAP_SOUNDS: [u32; 2] = [0x2_0ed0, 0x2_0ed1];
/// `flash_peak`: a strike's brightness at its nearest.
pub const FLASH_PEAK: f32 = 0.8;
/// `flash_duration`: seconds the flash fades over.
pub const FLASH_SECONDS: f32 = 0.25;
/// One game unit ("gwinch") in metres (about an inch).
pub const METRES_PER_UNIT: f32 = 0.0254;
/// The speed of sound, metres a second.
pub const SOUND_SPEED: f32 = 343.0;
/// The nearest and farthest strike, metres (OURS).
pub const STRIKE_METRES: (f32, f32) = (300.0, 6000.0);
/// A clap plays at the client file's own level (volume 1) out to this
/// distance and falls as `1/d` past it. **OURS**. 1250 m is about one map
/// across (map 289960's rect is 49,152 units ≈ 1248 m at 0.0254 m a unit). A
/// strike over the map plays as GWToolbox plays every clap (volume 1); the
/// median strike (4331 m) plays 10.8 dB below it, the farthest (6 km) 13.6 dB
/// below.
pub const CLAP_FULL_METRES: f32 = 1250.0;
/// The quietest a clap plays (`untuned`; reached only past
/// [`STRIKE_METRES`]'s far end).
pub const CLAP_FLOOR: f32 = 0.05;

/// One strike: how far and in which direction from the listener.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// Distance, metres.
    pub metres: f32,
    /// Direction from the listener, degrees from east.
    pub heading_degrees: f32,
    /// The clap it will play ([`CLAP_SOUNDS`]).
    pub sound: u32,
}

/// The clap's travel time for a strike `metres` away, seconds.
#[must_use]
pub fn clap_delay(metres: f32) -> f32 {
    metres.max(0.0) / SOUND_SPEED
}

/// The clap's volume, `0..=1`: 1 out to [`CLAP_FULL_METRES`], `1/d` past
/// it, at least [`CLAP_FLOOR`]. Plain `1/d` from the nearest
/// strike (300 m) would play the median strike at 0.07 (-23 dB).
#[must_use]
pub fn clap_volume(metres: f32) -> f32 {
    (CLAP_FULL_METRES / metres.max(1.0)).clamp(CLAP_FLOOR, 1.0)
}

/// The clap's low-pass cutoff, Hz: air absorbs the highs with distance, a
/// bright crack near (about 11 kHz at 300 m), about 3 kHz at 1 km, a low
/// rumble far (about 400 Hz at 6 km). `3000 · (1000 / d)^1.1`, at most
/// 20 kHz (`untuned`).
#[must_use]
pub fn clap_cutoff_hz(metres: f32) -> f32 {
    (3000.0 * (1000.0 / metres.max(1.0)).powf(1.1)).min(20_000.0)
}

/// A strike's flash peak: [`FLASH_PEAK`] near, falling with `1/d` past
/// 1 km, at least a tenth of it.
#[must_use]
pub fn flash_peak(metres: f32) -> f32 {
    FLASH_PEAK * (1000.0 / metres.max(1.0)).clamp(0.1, 1.0)
}

/// The thunder's state: the next strike's countdown, the claps on their way
/// and the flash.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thunder {
    /// Seconds to the next strike; `None`: not scheduled (the next active
    /// frame schedules).
    next: Option<f32>,
    /// Claps on their way: seconds left, the strike.
    pending: Vec<(f32, Strike)>,
    /// The flash's brightness, `0..=FLASH_PEAK`.
    flash: f32,
}

/// What one step produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThunderStep {
    /// A strike this step (its flash has started).
    pub strike: Option<Strike>,
    /// The claps arriving this step, to play now.
    pub claps: Vec<Strike>,
}

impl Thunder {
    /// The flash's brightness now, `0..=FLASH_PEAK`.
    #[must_use]
    pub const fn flash(&self) -> f32 {
        self.flash
    }

    /// One step of `dt` seconds. `interval` is the active condition's
    /// `(min, max)` seconds between strikes, `None` when it has no thunder
    /// (or the weather is off): no strike is scheduled, but a clap already
    /// on its way still arrives (GWToolbox). The first active step
    /// schedules and does not strike.
    pub fn step(
        &mut self,
        dt: f32,
        interval: Option<(f32, f32)>,
        rng: &mut impl WeatherRng,
    ) -> ThunderStep {
        let dt = dt.max(0.0);
        let mut out = ThunderStep::default();
        // The claps first, so a strike's still booms after thunder stops.
        let mut i = 0;
        while let Some((left, strike)) = self.pending.get_mut(i) {
            *left -= dt;
            if *left <= 0.0 {
                out.claps.push(*strike);
                self.pending.swap_remove(i);
            } else {
                i = i.saturating_add(1);
            }
        }
        self.flash = (self.flash - dt / FLASH_SECONDS).max(0.0);
        let Some((lo, hi)) = interval.filter(|(_, hi)| *hi > 0.0) else {
            self.next = None;
            return out;
        };
        let hi = hi.max(lo);
        let Some(next) = self.next.as_mut() else {
            self.next = Some(rng.range(lo, hi));
            return out;
        };
        *next -= dt;
        if *next > 0.0 {
            return out;
        }
        // Distances area-weighted (a far strike is likelier than a near one).
        let (near, far) = STRIKE_METRES;
        let metres = near + (far - near) * rng.range(0.0, 1.0).sqrt();
        let heading_degrees = rng.range(0.0, 360.0);
        let sound = if rng.range(0.0, 1.0) < 0.5 {
            CLAP_SOUNDS[0]
        } else {
            CLAP_SOUNDS[1]
        };
        let strike = Strike {
            metres,
            heading_degrees,
            sound,
        };
        self.flash = self.flash.max(flash_peak(metres));
        self.pending.push((clap_delay(metres), strike));
        self.next = Some(rng.range(lo, hi));
        out.strike = Some(strike);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::rng::Lcg;

    /// The schedule: nothing on the first active step (it schedules), a
    /// strike within the interval after, its clap after `d / 343` s, and a
    /// clap on its way still arrives after thunder stops.
    ///
    /// Fails when the first active step strikes.
    #[test]
    fn strikes_come_within_the_interval_and_claps_after_the_travel_time() {
        let mut t = Thunder::default();
        let mut rng = Lcg::default();
        let interval = Some((15.0, 60.0));
        assert_eq!(
            t.step(0.1, interval, &mut rng),
            ThunderStep::default(),
            "schedules only"
        );
        let mut elapsed = 0.0;
        let strike = loop {
            elapsed += 0.1;
            assert!(elapsed <= 60.5, "a strike within the interval");
            if let Some(strike) = t.step(0.1, interval, &mut rng).strike {
                break strike;
            }
        };
        assert!(
            elapsed >= 14.9,
            "not before the interval's start: {elapsed}"
        );
        assert!((STRIKE_METRES.0..=STRIKE_METRES.1).contains(&strike.metres));
        assert!(CLAP_SOUNDS.contains(&strike.sound));
        assert!(t.flash() > 0.0);
        // Thunder off now: no new strike, the clap still comes, on time.
        let delay = clap_delay(strike.metres);
        let mut waited = 0.0;
        let clap = loop {
            waited += 0.05;
            let step = t.step(0.05, None, &mut rng);
            assert!(step.strike.is_none());
            if let Some(clap) = step.claps.first() {
                break *clap;
            }
            assert!(waited < delay + 1.0, "the clap arrives");
        };
        assert_eq!(clap, strike);
        assert!((waited - delay).abs() <= 0.06, "{waited} vs {delay}");
    }

    /// The travel time is `d / 343`; the cutoff, the volume and the flash
    /// all fall with distance; the flash fades to nothing in 0.25 s.
    ///
    /// Fails when the cutoff rises with distance.
    #[test]
    fn distance_delays_dulls_and_dims_the_strike() {
        assert!((clap_delay(343.0) - 1.0).abs() < 1e-6);
        assert!((clap_delay(6000.0) - 17.492_712).abs() < 1e-3);
        let ds = [300.0, 1000.0, 3000.0, 6000.0];
        for pair in ds.windows(2) {
            assert!(clap_cutoff_hz(pair[1]) < clap_cutoff_hz(pair[0]));
            assert!(clap_volume(pair[1]) <= clap_volume(pair[0]));
            assert!(flash_peak(pair[1]) <= flash_peak(pair[0]));
        }
        assert!(flash_peak(6000.0) < flash_peak(300.0));
        assert!((2500.0..3500.0).contains(&clap_cutoff_hz(1000.0)));
        assert!((300.0..600.0).contains(&clap_cutoff_hz(6000.0)));
        // GWToolbox's fade: 1/0.25 a second, so the peak is gone in 0.25 s.
        let mut t = Thunder {
            flash: FLASH_PEAK,
            ..Thunder::default()
        };
        let mut rng = Lcg::default();
        t.step(FLASH_SECONDS / 2.0, None, &mut rng);
        assert!(
            (t.flash() - (FLASH_PEAK - 0.5)).abs() < 1e-5,
            "{}",
            t.flash()
        );
        t.step(FLASH_SECONDS / 2.0, None, &mut rng);
        assert!(t.flash() == 0.0, "{}", t.flash());
    }

    /// Full level to
    /// 1250 m (about one map across): a strike over the map
    /// plays at the client file's own level, as GWToolbox plays every clap
    /// (no boost past the file); the median strike about 11 dB below, the
    /// farthest about 14 dB below. Fixture: 300 m, one map (1250 m), the
    /// draw's median from its own formula, 6 km, twice the full distance and
    /// far past the floor.
    ///
    /// Fails with a 300 m reference (the median at 0.07, -23 dB) or a 4331 m
    /// one (1.0, 0 dB).
    #[test]
    fn claps_over_the_map_play_at_the_files_level_and_farther_ones_fall_off() {
        let (near, far) = STRIKE_METRES;
        let median = near + (far - near) * 0.5_f32.sqrt();
        assert_eq!(clap_volume(near), 1.0);
        assert_eq!(clap_volume(1250.0), 1.0);
        let db = |m: f32| 20.0 * clap_volume(m).log10();
        assert!(
            (-11.5..-10.0).contains(&db(median)),
            "median: {} dB",
            db(median)
        );
        assert!((-14.0..-13.0).contains(&db(far)), "6 km: {} dB", db(far));
        assert!(
            (clap_volume(2.0 * CLAP_FULL_METRES) - 0.5).abs() < 1e-6,
            "1/d past it"
        );
        assert_eq!(clap_volume(1.0e9), CLAP_FLOOR);
    }
}
