//! GWToolbox's cloud-cover band, the soft puffs a condition carries
//! in a band above the focus (`CloudCover`; for Sandstorm a tan band at
//! ground level, fast and tight, which is the layered airborne dust). Stepped
//! on the CPU, renderer-neutral, like [`super::precip`]; the caller draws the
//! puffs as billboards.
//!
//! | here | GWToolbox `e49e6ad6f`, `Modules/WeatherModule.cpp` |
//! |---|---|
//! | [`Band::step`] | `UpdateCloudCover` 690–709, `seed_cloud` 572–580 |
//! | [`Band::alpha`] | `AppendCloudCoverInstances` 711–726 (the band's feathered edges) |
//!
//! **Deterministic:** the draws come from this band's own [`Lcg`].
//! **Bounds:** at most the condition's `cloud_count` puffs
//! (`MAX_PARTICLES`).
//!
//! Source: transcribed from GWToolbox++ (`GWToolboxdll/Modules/WeatherModule.cpp`,
//! `e49e6ad6f`).

use super::FogBand;
use super::rng::{Lcg, WeatherRng};

/// One puff: world `x, y`, and its height above the focus (world `z` is the
/// focus's minus it: up is `−Z`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    /// World `x, y`.
    pub position: [f32; 2],
    /// Height above the focus, within the band.
    pub height: f32,
}

/// The band's puffs.
#[derive(Clone, Debug, Default)]
pub struct Band {
    puffs: Vec<Puff>,
    rng: Lcg,
}

impl Band {
    /// The puffs.
    #[must_use]
    pub fn puffs(&self) -> &[Puff] {
        &self.puffs
    }

    /// Nothing alive.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.puffs.is_empty()
    }

    /// One step: no band (`None`) empties it; a new count reseeds the puffs
    /// stratified over the bubble around `focus` at random heights in the
    /// band (`seed_cloud`); then each drifts `drift_speed` along the wind's
    /// unit heading `wind_dir` (the shared wind's, world xy), times `1 +
    /// gust_at` its position (the shared wind's gust there, its front
    /// included; 0 for none), and wraps around the focus.
    pub fn step(
        &mut self,
        band: Option<&FogBand>,
        (wind_dir, gust_at): ([f32; 2], &dyn Fn([f32; 2]) -> f32),
        focus: [f32; 2],
        dt: f32,
    ) {
        let Some(band) = band.filter(|b| b.puffs > 0 && b.top > b.base) else {
            self.puffs.clear();
            return;
        };
        let count = usize::try_from(band.puffs).unwrap_or(0);
        let [cx, cy] = focus;
        let r = band.radius.max(1.0);
        if self.puffs.len() != count {
            let grid = super::precip::spawn_grid(count);
            #[allow(clippy::cast_precision_loss, reason = "a grid side of at most 174")]
            let cell = 2.0 * r / grid as f32;
            self.puffs.clear();
            for i in 0..count {
                #[allow(clippy::cast_precision_loss, reason = "indices of at most 30,000")]
                let (gx, gy) = (
                    i.checked_rem(grid).unwrap_or(0) as f32,
                    i.checked_div(grid).unwrap_or(0) as f32,
                );
                let x = cx - r + (gx + self.rng.range(0.0, 1.0)) * cell;
                let y = cy - r + (gy + self.rng.range(0.0, 1.0)) * cell;
                let height = self.rng.range(band.base, band.top);
                self.puffs.push(Puff {
                    position: [x, y],
                    height,
                });
            }
        }
        let [dx, dy, _] = super::precip::fall_along(wind_dir, 90.0);
        let (vx, vy) = (dx * band.drift_speed * dt, dy * band.drift_speed * dt);
        for puff in &mut self.puffs {
            let [x, y] = puff.position;
            let k = 1.0 + gust_at(puff.position);
            puff.position = [
                super::precip::wrap(vx.mul_add(k, x), cx, r),
                super::precip::wrap(vy.mul_add(k, y), cy, r),
            ];
        }
    }

    /// A puff's opacity in `band`: feathered over the bottom and top fifth
    /// (`AppendCloudCoverInstances`).
    #[must_use]
    pub fn alpha(band: &FogBand, puff: &Puff) -> f32 {
        let span = (band.top - band.base).max(1.0);
        let t = (puff.height - band.base) / span;
        if t < 0.2 {
            t / 0.2
        } else if t > 0.8 {
            (1.0 - t) / 0.2
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band() -> FogBand {
        FogBand {
            base: -400.0,
            top: 60.0,
            radius: 600.0,
            density: 0.1,
            puffs: 50,
            puff_size: 500.0,
            drift_speed: 700.0,
            tint: [0.78, 0.69, 0.5, 0.22],
        }
    }

    /// The band seeds its count inside the bubble and the band, drifts along
    /// the wind and wraps, and empties with no band.
    ///
    /// Fails when the drift is against the heading.
    #[test]
    fn the_band_seeds_drifts_with_the_wind_and_wraps() {
        let b = band();
        let mut band_state = Band::default();
        band_state.step(Some(&b), ([1.0, 0.0], &|_| 0.0), [1000.0, 0.0], 0.0);
        assert_eq!(band_state.puffs().len(), 50);
        assert!(band_state.puffs().iter().all(|p| {
            (p.position[0] - 1000.0).abs() <= 600.0
                && p.position[1].abs() <= 600.0
                && (-400.0..=60.0).contains(&p.height)
        }));
        let before: Vec<Puff> = band_state.puffs().to_vec();
        band_state.step(Some(&b), ([1.0, 0.0], &|_| 0.0), [1000.0, 0.0], 0.1);
        let moved = before
            .iter()
            .zip(band_state.puffs())
            .filter(|(a, b)| b.position[0] > a.position[0])
            .count();
        assert!(moved > 40, "east with the wind (heading 0): {moved} of 50");
        assert!(
            band_state
                .puffs()
                .iter()
                .all(|p| (p.position[0] - 1000.0).abs() <= 600.0),
            "wrapped"
        );
        band_state.step(None, ([1.0, 0.0], &|_| 0.0), [1000.0, 0.0], 0.1);
        assert!(band_state.is_empty());
    }

    /// Shared wind: a gust front sweeping downwind
    /// speeds the upwind puff before the downwind one. Two puffs 600 apart
    /// on the wind's line (heading east), a full Sandstorm-strength wind
    /// stepped at 50 Hz: each puff's step over the calm one, less the
    /// map-wide gust, is the front's share; it first passes 0.25 earlier for
    /// the upwind puff.
    ///
    /// Fails when the step ignores `gust_at`.
    #[test]
    fn a_gust_front_speeds_the_upwind_puff_before_the_downwind_one() {
        use super::super::wind::{ClientWind, WindClock};
        use super::super::{WeatherFrame, Wind};
        let b = FogBand {
            radius: 20_000.0,
            puffs: 2,
            ..band()
        };
        let puff = |x: f32| Puff {
            position: [x, 0.0],
            height: 0.0,
        };
        let mut band_state = Band {
            puffs: vec![puff(-1500.0), puff(-900.0)],
            rng: Lcg::default(),
        };
        let frame = WeatherFrame {
            condition: Some(0),
            intensity: 1.0,
            wind: Wind {
                heading_degrees: 0.0,
                camera_relative: false,
                strength: 1.0,
            },
            ..WeatherFrame::CLEAR
        };
        let mut clock = WindClock::default();
        let dt = 0.02;
        let mut first: [Option<u32>; 2] = [None; 2];
        for step in 0..250 {
            let wind = clock
                .step(dt, &frame, ClientWind::default())
                .expect("a condition shows");
            let before = band_state.puffs.clone();
            band_state.step(Some(&b), (wind.dir, &|p| wind.gust_at(p)), [0.0, 0.0], dt);
            for (k, (a, z)) in before.iter().zip(&band_state.puffs).enumerate() {
                let factor = (z.position[0] - a.position[0]) / (b.drift_speed * dt);
                if factor - 1.0 - wind.gust > 0.25 && first[k].is_none() {
                    first[k] = Some(step);
                }
            }
        }
        let [Some(up), Some(down)] = first else {
            panic!("both puffs surge within 5 s: {first:?}");
        };
        assert!(up < down, "the upwind puff first: {up} vs {down}");
    }
}
