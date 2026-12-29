//! The air of the hour in the finished picture: the haze that colours what is
//! far away, and the rays of the sun or the moon.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp`
//! (`BuildFinishConstants`) (MIT).

use super::climate::{air_palette, climate};
use super::settings::DaySettings;
use super::state::DayState;
use crate::lerp::{lerp, lerp3};

/// The haze and the rays of one moment: the finish's constants, by name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayAir {
    /// Toward the light, Z up; 0 while it is under the horizon.
    light: [f32; 4],
    /// How low the sun stands, the night, the cloud cover, the haze's
    /// strength.
    hour: [f32; 4],
    /// The mist's colour by day, and how thick it is.
    mist_day: [f32; 4],
    /// Its colour at night, and how thick the distance is at any hour.
    mist_night: [f32; 4],
    /// The moonlight, the moon's own, the glow around the sun, the rays'
    /// strength.
    rays: [f32; 4],
}

impl DayAir {
    /// The air of `state`; `None` on a map without a day, and with neither
    /// haze nor rays.
    #[must_use]
    pub fn new(settings: &DaySettings, state: &DayState) -> Option<Self> {
        let haze = if settings.haze {
            settings.ambience * settings.style_strength
        } else {
            0.0
        };
        if !state.cycle || (haze <= 0.0 && state.ray_gain <= 0.0) {
            return None;
        }
        let climate = climate(state.profile, state.map_id);
        let air = air_palette(climate.air);
        let low_sun = (state.dawn + state.dusk).clamp(0.0, 1.0);
        let humidity = (lerp(0.65, climate.mist, state.climate_mix) * 0.8).clamp(0.0, 1.0);
        let [day_r, day_g, day_b] = lerp3(air.day, [0.41, 0.86, 0.873], 0.36 * humidity);
        let [night_r, night_g, night_b] =
            lerp3(air.night, [0.058, 0.414, 0.876], 0.43 + 0.46 * humidity);
        let [x, y, up] = state.light_direction;
        // The moon has no glow of its own.
        let glow = if state.moon_gain > 0.0 {
            0.0
        } else {
            settings.sun_glow
        };
        Some(Self {
            light: [x, y, up, state.light_visibility],
            hour: [low_sun, state.night, state.cloud_cover, haze],
            mist_day: [
                day_r,
                day_g,
                day_b,
                0.31 + 0.55 * humidity + 0.14 * state.fog,
            ],
            mist_night: [
                night_r,
                night_g,
                night_b,
                0.095 + 0.25 * state.night + 0.10 * low_sun,
            ],
            rays: [state.moon_gain, state.moon_envelope, glow, state.ray_gain],
        })
    }

    /// The constants in the order of the shader's block, the rays at `sun`
    /// (`0..=1`) of their strength: what the weather leaves of the sun.
    #[must_use]
    pub const fn constants(&self, sun: f32) -> [[f32; 4]; 5] {
        let [moon, envelope, glow, gain] = self.rays;
        [
            self.light,
            self.hour,
            self.mist_day,
            self.mist_night,
            [moon, envelope, glow, gain * sun],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::climate::map_profile;
    use crate::day_night::clock::{CloudTravel, Moment, set_clock};
    use crate::day_night::settings::ClockMode;
    use crate::day_night::state::evaluate;

    const GADDS: u32 = 638;
    const INDOORS: u32 = 27;

    fn at(hour: f32, map: u32, change: fn(&mut DaySettings)) -> Option<DayAir> {
        let mut settings = DaySettings::default();
        change(&mut settings);
        set_clock(&mut settings, ClockMode::Fixed, hour, 0.0);
        let now = Moment {
            utc_seconds: 900_000.0,
            local_hours: 0.0,
            map_sun: None,
        };
        let state = evaluate(&settings, map, now, &mut CloudTravel::default(), None);
        DayAir::new(&settings, &state)
    }

    /// The source's constants, worked out by hand for the air of the Maguuma
    /// Jungle at a humidity of .52.
    ///
    /// Fails when a constant is changed or the two palettes are swapped.
    #[test]
    fn the_air_is_the_sources() {
        let state = DayState {
            cycle: true,
            map_id: GADDS,
            profile: map_profile(GADDS),
            dawn: 0.5,
            dusk: 0.25,
            night: 0.4,
            fog: 0.5,
            cloud_cover: 0.3,
            light_direction: [0.6, 0.0, 0.8],
            light_visibility: 0.9,
            ray_gain: 0.7,
            ..DayState::default()
        };
        let settings = DaySettings::default();
        let air = DayAir::new(&settings, &state).expect("air");
        let want = [
            [0.6, 0.0, 0.8, 0.9],
            [0.75, 0.4, 0.3, 0.255],
            [0.531_92, 0.831_552, 0.763_272, 0.666],
            [0.051_053, 0.351_479, 0.687_113, 0.27],
            [0.0, 0.0, 0.30, 0.35],
        ];
        for (row, (got, want)) in air.constants(0.5).iter().zip(want).enumerate() {
            for (got, want) in got.iter().zip(want) {
                assert!((got - want).abs() < 1e-5, "row {row}: {got} for {want}");
            }
        }
        let moonlit = DayState {
            moon_gain: 0.2,
            ..state
        };
        let air = DayAir::new(&settings, &moonlit).expect("air");
        let [.., [moon, _, glow, _]] = air.constants(1.0);
        assert!(moon > 0.0 && glow <= 0.0, "the moon glows: {glow}");
    }

    /// A map without a day has neither haze nor rays; elsewhere each goes
    /// with its own row, and with both at 0 there is nothing.
    ///
    /// Fails when `state.cycle` or either strength is dropped from the test in
    /// `new`.
    #[test]
    fn indoor_has_no_haze() {
        assert_eq!(at(13.0, INDOORS, |_| ()), None);
        let strengths = |change| {
            at(13.0, GADDS, change).map(|air| {
                let [_, [_, _, _, haze], _, _, [_, _, _, rays]] = air.constants(1.0);
                [haze > 0.0, rays > 0.0]
            })
        };
        assert_eq!(strengths(|_| ()), Some([true, true]));
        assert_eq!(strengths(|s| s.haze = false), Some([false, true]));
        assert_eq!(strengths(|s| s.sun_rays = 0.0), Some([true, false]));
        let neither = |s: &mut DaySettings| {
            s.haze = false;
            s.sun_rays = 0.0;
        };
        assert_eq!(strengths(neither), None);
    }
}
