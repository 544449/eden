//! What the night of the day's sky is drawn from: the stars, the Milky Way,
//! the moon and the northern lights.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp` (MIT):
//! `BuildSkyConstants`, the numbers that only the night's shader reads.

use super::climate::sky_palette;
use super::settings::DaySettings;
use super::state::DayState;

/// The numbers of the night's shader, row by row as it takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarTerms {
    /// The stars' strength, the Milky Way's, the cosine and sine of its turn.
    /// The first two are 0 until the stars' texture is made.
    pub stars: [f32; 4],
    /// Cloud cover, the region's share, the region's strength of the stars,
    /// how far the whole sky has turned round the zenith, radians.
    pub sky: [f32; 4],
    /// The moon's glow; 0 for the sun, up to 1 the more it is the moon.
    pub moon: [f32; 4],
    /// The northern lights' strength (0 until their texture is made), their
    /// shape tonight, the hour's fraction.
    pub aurora: [f32; 4],
}

/// How far the stars and the Milky Way have turned round the zenith at `hour`,
/// radians: once round in a day, the way the moon goes, and not at all at
/// midnight.
///
/// Eden's own; in the source they stand still.
fn sky_turn(hour: f32) -> f32 {
    (hour / 24.0).fract() * std::f32::consts::TAU
}

impl StarTerms {
    /// The night of `state`.
    #[must_use]
    pub fn new(settings: &DaySettings, state: &DayState) -> Self {
        let palette = sky_palette(state.profile, state.map_id);
        let (sin, cos) = settings.galaxy_angle.to_radians().sin_cos();
        let shown = |on: bool, strength: f32| if on { strength } else { 0.0 };
        Self {
            stars: [
                shown(settings.stars, 1.0),
                shown(settings.milky_way, settings.galaxy_strength),
                cos,
                sin,
            ],
            sky: [
                state.cloud_cover,
                state.sky_style,
                palette.stars,
                sky_turn(state.hour),
            ],
            moon: [state.moon_gain, state.moon_envelope, 0.0, 0.0],
            aurora: [
                state.aurora_gain,
                state.aurora_seed,
                state.seconds / 3600.0,
                0.0,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::climate::map_profile;

    /// The numbers were printed by the source's own code.
    ///
    /// Fails when the turn's sine and cosine are swapped.
    #[test]
    fn the_nights_numbers_are_gwtoolboxs() {
        let state = DayState {
            // Midnight: no turn, as in the source.
            hour: 0.0,
            map_id: 638,
            profile: map_profile(638),
            night: 0.8,
            cloud_cover: 0.3,
            sky_style: 0.88,
            moon_gain: 0.22,
            moon_transmission: 0.4,
            moon_envelope: 0.5,
            aurora_gain: 0.75,
            aurora_seed: 0.37,
            seconds: 1512.0,
            ..DayState::default()
        };
        let settings = DaySettings::default();
        let terms = StarTerms::new(&settings, &state);
        let got = [terms.stars, terms.sky, terms.moon, terms.aurora];
        let want = [
            [1.0, 0.59, 0.838_670_55, -0.544_639_05],
            [0.3, 0.88, 0.73, 0.0],
            [0.22, 0.5, 0.0, 0.0],
            [0.75, 0.37, 0.42, 0.0],
        ];
        for (got, want) in got.iter().flatten().zip(want.iter().flatten()) {
            assert!((got - want).abs() < 2e-6, "{got} {want}");
        }

        // Either can be switched off alone.
        let off = DaySettings {
            stars: false,
            ..settings
        };
        let [stars, galaxy, ..] = StarTerms::new(&off, &state).stars;
        assert!(stars <= 0.0 && galaxy > 0.5);
        let off = DaySettings {
            milky_way: false,
            ..settings
        };
        let [stars, galaxy, ..] = StarTerms::new(&off, &state).stars;
        assert!(stars > 0.5 && galaxy <= 0.0);
    }

    /// One hour is 15 degrees, whatever the Milky Way's own angle; the end of
    /// a day meets the start of the next, and noon is nothing special.
    ///
    /// Fails with a turn of 180 degrees a day, or one counted from noon.
    #[test]
    fn the_sky_turns_once_a_day() {
        let turn = |hour, galaxy_angle| {
            let settings = DaySettings {
                galaxy_angle,
                ..DaySettings::default()
            };
            let state = DayState {
                hour,
                ..DayState::default()
            };
            let [_, _, _, turn] = StarTerms::new(&settings, &state).sky;
            turn.to_degrees()
        };
        assert!(turn(0.0, -33.0).abs() < 1e-4, "midnight");
        for hour in [1.0, 11.5, 12.0, 23.0] {
            let step = turn(hour + 0.5, 90.0) - turn(hour, -33.0);
            assert!((step - 7.5).abs() < 1e-3, "{hour}: {step}");
        }
        let end = turn(23.999, -33.0);
        assert!((360.0 - end - 0.015).abs() < 1e-3, "{end}");
        assert!(turn(24.0, -33.0).abs() < 1e-4, "a clock at 24");
    }
}
