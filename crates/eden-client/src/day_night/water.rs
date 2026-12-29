//! What the day makes of the water: its ripples, its colour, the glitter of
//! the sun and the moon, the sky in it and the rings around walking feet.
//!
//! Source: GWToolbox++ `Windows/GwForever/WaterMaterial.{h,cpp}` (MIT): the
//! settings, `TrackSteps`, `FillLight`, `FillSky` and `BeginFrame`.

use super::climate::{Biome, MapProfile, rgb, sky_palette};
use super::clock::narrow;
use super::state::{CLOUD_PROJECTION, DayState};
use crate::lerp::lerp3;

/// How long a ring around a foot lives, seconds.
const STEP_LIFE: f64 = 0.62;
/// The least time between two of them.
const STEP_EVERY: f64 = 0.317;
/// The longest step of the ripples: a pause does not make them jump.
const LONGEST_FRAME: f64 = 0.125;
/// How long the ripples take to come round at speed 1.
const DRIFT_SECONDS: f64 = 64.0;

/// The settings of the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSettings {
    /// Better water.
    pub enabled: bool,
    /// How much of all below is seen, `0..=1`.
    pub strength: f32,
    /// How high the ripples are.
    pub ripples: f32,
    /// How fast they move.
    pub speed: f32,
    /// Strength of the glitter.
    pub sparkle: f32,
    /// How far the water takes a blue and green tint.
    pub tint: f32,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 0.76,
            ripples: 0.88,
            speed: 1.0,
            sparkle: 0.46,
            tint: 0.48,
        }
    }
}

/// The numbers of the water's shader, row by row as it takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterTerms {
    /// How far the second layer of ripples has moved, and the third.
    pub drift: [f32; 4],
    /// Strength, height of the ripples, glitter, tint.
    pub control: [f32; 4],
    /// Toward the light, Z up; how much the ripples turn its reflection.
    pub light: [f32; 4],
    /// The glitter's colour; the glow of warm water at night.
    pub glint: [f32; 4],
    /// The light on the ripples' backs, and where on them it lies.
    pub incident: [f32; 4],
    /// The sky's colour; how much of it is in the water.
    pub sky: [f32; 4],
    /// The clouds' colour; the fourth is not read.
    pub cloud_colour: [f32; 4],
    /// The offset of the clouds' pattern, its scale, the bend at the horizon.
    pub cloud_drift: [f32; 4],
    /// Turns and stretches the pattern: a 2x2 matrix by rows.
    pub cloud_frame: [f32; 4],
    /// Cutoff, inverse width, opacity: the full one, which the caller lowers
    /// while the clouds' texture is missing or fades in; the fourth is not
    /// read.
    pub cloud_shape: [f32; 4],
    /// The last two steps: where, in the game's space, and their age, 0 new
    /// and 1 gone.
    pub steps: [[f32; 4]; 2],
}

/// What of the water goes on from frame to frame. One per game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterMotion {
    /// How far round the ripples are, `0..1`.
    phase: f64,
    previous: Option<f64>,
    map_id: u32,
    /// The last two steps, the newer first: where and when.
    steps: [Option<([f32; 3], f64)>; 2],
}

impl WaterMotion {
    /// The water of `state` at `seconds` (of any clock that does not go back
    /// and stands still with the world); `None` where the game's own water
    /// stays: switched off, at strength 0 and around volcanoes.
    ///
    /// `map_sun`: where the map's own sun shines, as the game has it (along
    /// the light, Z down). A map without a day keeps it, at its full strength.
    /// `walking`: where the player stands, while they move.
    pub fn advance(
        &mut self,
        settings: &WaterSettings,
        state: &DayState,
        map_sun: [f32; 3],
        seconds: f64,
        walking: Option<[f32; 3]>,
    ) -> Option<WaterTerms> {
        if self.map_id != state.map_id {
            self.map_id = state.map_id;
            self.steps = [None; 2];
        }
        let volcanic = state.profile.biome == Biome::Volcanic;
        if !settings.enabled || settings.strength <= 0.0 || volcanic {
            return None;
        }
        let elapsed = (seconds - self.previous.unwrap_or(seconds)).clamp(0.0, LONGEST_FRAME);
        self.previous = Some(seconds);
        let waves = 1.0 + 0.06 * state.wind;
        self.phase = (self.phase + elapsed * f64::from(settings.speed * waves) / DRIFT_SECONDS)
            .rem_euclid(1.0);
        self.track(walking, seconds);

        let phase = narrow(self.phase);
        let direction = if state.cycle {
            state.light_direction
        } else {
            let [x, y, down] = map_sun;
            [-x, -y, down]
        };
        let light = Light::of(state, direction);
        let sky = sky(state);
        let warm_water = matches!(state.profile.biome, Biome::Coast | Biome::Jungle);
        let glow = if warm_water {
            0.27 * ((state.night - 0.55) / 0.45).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let [x, y] = state.cloud_offset;
        Some(WaterTerms {
            drift: [phase * 2.0, phase * 3.0, phase * -4.0, phase],
            control: [
                settings.strength,
                settings.ripples * waves,
                settings.sparkle,
                settings.tint,
            ],
            light: row(direction, 0.34),
            glint: row(light.glint, glow),
            incident: row(light.incident, light.fold),
            sky: row(sky.colour, 0.34),
            cloud_colour: row(sky.cloud, 0.0),
            cloud_drift: [x, y, state.cloud_scale, CLOUD_PROJECTION],
            cloud_frame: state.cloud_frame,
            cloud_shape: [
                state.cloud_cutoff,
                state.cloud_inverse_width,
                state.cloud_opacity,
                0.0,
            ],
            steps: self.steps.map(|step| {
                let (at, when) = step.unwrap_or(([0.0; 3], f64::NEG_INFINITY));
                row(at, narrow(((seconds - when) / STEP_LIFE).min(1.0)))
            }),
        })
    }

    /// Notes a step of the player at `walking`.
    fn track(&mut self, walking: Option<[f32; 3]>, seconds: f64) {
        let [last, _] = self.steps;
        if let Some(at) = walking
            && last.is_none_or(|(_, when)| seconds - when >= STEP_EVERY)
        {
            self.steps = [Some((at, seconds)), last];
        }
    }
}

/// Three numbers and a fourth.
const fn row([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
    [x, y, z, w]
}

/// The light on the water.
struct Light {
    /// The glitter's colour.
    glint: [f32; 3],
    /// The light on the ripples' backs.
    incident: [f32; 3],
    /// Where on them it lies.
    fold: f32,
}

impl Light {
    /// The sun's or the moon's of `state`, standing at `direction`.
    fn of(state: &DayState, [_, _, up]: [f32; 3]) -> Self {
        let moon = state.moon_gain > 0.0;
        let height = up.clamp(0.0, 1.0);
        let (power, colour, [glint, incident]) = if moon {
            (state.moon_gain, [0.73, 0.88, 1.0], [6.6, 0.66])
        } else {
            let warmth = (state.dawn + state.dusk).clamp(0.0, 1.0);
            let sun = lerp3([1.0, 0.98, 0.90], [1.0, 0.64, 0.25], warmth);
            // The map's own sun does not set. The state's is the placed one.
            let power = if state.cycle { state.sun_gain } else { 1.0 };
            (power, sun, [4.15, 1.04])
        };
        let power = power.clamp(0.0, 1.0);
        Self {
            glint: colour.map(|v| v * power * glint),
            incident: colour.map(|v| v * power * incident * (0.82 + 0.18 * height)),
            fold: 0.11 + 0.18 * height,
        }
    }
}

/// The sky in the water.
struct SkyLight {
    colour: [f32; 3],
    cloud: [f32; 3],
}

/// The sky of `state`, as plain as the water shows it: in the region's colours
/// where it is replaced.
fn sky(state: &DayState) -> SkyLight {
    let palette = if state.replaced {
        sky_palette(state.profile, state.map_id)
    } else {
        sky_palette(MapProfile::default(), 0)
    };
    let twilight = (state.dawn + state.dusk).clamp(0.0, 1.0);
    let daylight = lerp3(rgb(palette.daylight), rgb(palette.sunset), twilight);
    let cloud = lerp3(
        [0.92, 0.94, 0.96],
        rgb(palette.cloud_base),
        0.35 + 0.4 * twilight,
    );
    SkyLight {
        colour: lerp3(daylight, rgb(palette.night_rim), state.night),
        cloud: lerp3(cloud, [0.10, 0.15, 0.26], state.night),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day_night::climate::map_profile;
    use crate::day_night::clock::{CloudTravel, Moment};
    use crate::day_night::settings::DaySettings;
    use crate::day_night::state::evaluate;

    /// Kamadan: a coast.
    const COAST: u32 = 449;
    const SUN: [f32; 3] = [0.6, 0.0, 0.8];

    fn rows(t: &WaterTerms) -> [[f32; 4]; 12] {
        let [new, old] = t.steps;
        [
            t.drift,
            t.control,
            t.light,
            t.glint,
            t.incident,
            t.sky,
            t.cloud_colour,
            t.cloud_drift,
            t.cloud_frame,
            t.cloud_shape,
            new,
            old,
        ]
    }

    fn near(got: &WaterTerms, want: [[f32; 4]; 12]) {
        for (index, (got, want)) in rows(got).iter().zip(&want).enumerate() {
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() < 4e-6, "row {index}: {got:?}, not {want:?}");
            }
        }
    }

    fn evening() -> DayState {
        DayState {
            cycle: true,
            map_id: COAST,
            profile: map_profile(COAST),
            light_direction: [0.48, -0.6, 0.64],
            dawn: 0.1,
            day: 0.3,
            dusk: 0.5,
            sun_gain: 0.7,
            wind: 0.3,
            cloud_offset: [3.25, -1.5],
            cloud_scale: 1.1,
            cloud_frame: [0.8, -0.6, 0.72, 0.96],
            cloud_cutoff: 0.42,
            cloud_inverse_width: 4.0,
            cloud_opacity: 0.95,
            ..DayState::default()
        }
    }

    /// Four seconds of an evening at 25 frames a second, the player walking
    /// for a part of them; then a pause, and a night with other settings.
    /// The numbers were printed by the source's own code.
    ///
    /// Fails with any of: the pause not cut to one short frame; the wind not in
    /// the waves; the moon's light with the sun's strength; the steps in the
    /// other order; the glow by night alone.
    #[test]
    fn the_waters_numbers_are_gwtoolboxs() {
        let mut water = WaterMotion::default();
        let mut state = evening();
        let mut settings = WaterSettings::default();
        let mut terms = water.advance(&settings, &state, SUN, 0.0, None);
        for frame in 0..100_u8 {
            let i = f32::from(frame);
            let walking = (80..95)
                .contains(&frame)
                .then_some([100.0 + i, 200.0 - i, 5.0]);
            let now = f64::from(frame + 1) * 0.04;
            terms = water.advance(&settings, &state, SUN, now, walking);
        }
        let cloud_drift = [3.25, -1.5, 1.1, 0.245];
        let cloud_frame = [0.8, -0.6, 0.72, 0.96];
        let cloud_shape = [0.42, 4.0, 0.95, 0.0];
        near(
            &terms.expect("a coast"),
            [
                [0.127_25, 0.190_875, -0.254_5, 0.063_625],
                [0.76, 0.895_84, 0.46, 0.48],
                [0.48, -0.6, 0.64, 0.34],
                [2.905, 2.254_28, 1.481_55, 0.0],
                [0.680_825_6, 0.528_320_6, 0.347_221_05, 0.225_2],
                [0.905_882_35, 0.745_098_04, 0.653_333_3, 0.34],
                [0.645_592_1, 0.713_949, 0.814_698_04, 0.0],
                cloud_drift,
                cloud_frame,
                cloud_shape,
                [188.0, 112.0, 5.0, 0.709_677_4],
                [180.0, 120.0, 5.0, 1.0],
            ],
        );

        state = DayState {
            dawn: 0.0,
            day: 0.0,
            dusk: 0.2,
            night: 0.8,
            sun_gain: 0.0,
            moon_gain: 0.22,
            wind: 0.5,
            map_id: 638,
            profile: map_profile(638),
            ..state
        };
        settings = WaterSettings {
            enabled: true,
            strength: 0.5,
            ripples: 1.2,
            speed: 2.0,
            sparkle: 0.3,
            tint: 0.9,
        };
        let terms = water.advance(&settings, &state, SUN, 4.9, None);
        // Another map: the source forgets the steps there, in a line that the
        // printing leaves out.
        let gone = [0.0, 0.0, 0.0, 1.0];
        near(
            &terms.expect("a jungle"),
            [
                [0.135_296_88, 0.202_945_32, -0.270_593_76, 0.067_648_44],
                [0.5, 1.236, 0.3, 0.9],
                [0.48, -0.6, 0.64, 0.34],
                [1.059_96, 1.277_76, 1.452, 0.15],
                [0.099_127_46, 0.119_496_11, 0.135_791_03, 0.225_2],
                [0.212_549_02, 0.260_392_16, 0.342_117_65, 0.34],
                [0.224_001_57, 0.275_050_2, 0.378_820_4, 0.0],
                cloud_drift,
                cloud_frame,
                cloud_shape,
                gone,
                gone,
            ],
        );

        // Cold water does not glow.
        state.profile.biome = Biome::Snow;
        let terms = water.advance(&settings, &state, SUN, 4.9, None);
        let [.., glow] = terms.expect("water").glint;
        assert!(glow <= 0.0, "{glow}");
    }

    /// **Under a sky that is replaced the water has the region's colours**, as
    /// the source had them under its own sky.
    ///
    /// Fails when `replaced` is not asked.
    #[test]
    fn a_replaced_sky_colours_the_water() {
        let night = DayState {
            dawn: 0.0,
            day: 0.0,
            dusk: 0.2,
            night: 0.8,
            map_id: 638,
            profile: map_profile(638),
            ..evening()
        };
        for (state, sky, cloud) in [
            (
                evening(),
                [0.882_352_95, 0.742_745_1, 0.578_823_5, 0.34],
                [0.638_650_95, 0.688_498, 0.803_129_43, 0.0],
            ),
            (
                night,
                [0.196_235_28, 0.414_431_36, 0.380_549, 0.34],
                [0.212_534_92, 0.265_944_27, 0.361_620_37, 0.0],
            ),
        ] {
            let state = DayState {
                replaced: true,
                ..state
            };
            let terms = WaterMotion::default()
                .advance(&WaterSettings::default(), &state, SUN, 0.0, None)
                .expect("water");
            for (got, want) in [(terms.sky, sky), (terms.cloud_colour, cloud)] {
                for (g, w) in got.iter().zip(want) {
                    assert!((g - w).abs() < 4e-6, "{got:?}, not {want:?}");
                }
            }
        }
    }

    /// Fails when any of the three conditions is dropped.
    #[test]
    fn volcanic_water_is_the_clients() {
        let usual = WaterSettings::default();
        let water = |settings: WaterSettings, state: DayState| {
            WaterMotion::default().advance(&settings, &state, SUN, 0.0, None)
        };
        assert!(water(usual, evening()).is_some());
        let volcano = DayState {
            map_id: 35,
            profile: map_profile(35),
            ..evening()
        };
        assert_eq!(volcano.profile.biome, Biome::Volcanic);
        assert_eq!(water(usual, volcano), None);
        let off = WaterSettings {
            enabled: false,
            ..usual
        };
        assert_eq!(water(off, evening()), None);
        let none = WaterSettings {
            strength: 0.0,
            ..usual
        };
        assert_eq!(water(none, evening()), None);
    }

    /// Its sun stands where the map has it and is as bright as the source's
    /// for the game's own, wherever a sun was placed.
    ///
    /// Fails when the state's direction, or its strength, is taken everywhere.
    #[test]
    fn a_map_without_a_day_keeps_its_sun() {
        let placed = |sun_elevation| DaySettings {
            change_time: false,
            place_sun: true,
            sun_elevation,
            ..DaySettings::default()
        };
        let moment = Moment {
            utc_seconds: 0.0,
            local_hours: 0.0,
            map_sun: None,
        };
        for settings in [DaySettings::default(), placed(-5.0), placed(60.0)] {
            let mut travel = CloudTravel::default();
            let state = evaluate(
                &DaySettings {
                    change_time: false,
                    clouds: false,
                    sun_and_moon: false,
                    ..settings
                },
                COAST,
                moment,
                &mut travel,
                None,
            );
            assert!(!state.cycle);
            let terms = WaterMotion::default()
                .advance(&settings.water, &state, SUN, 0.0, None)
                .expect("water");
            let near = |got: [f32; 4], want: [f32; 4]| {
                for (g, w) in got.iter().zip(want) {
                    assert!((g - w).abs() < 1e-5, "{got:?}, not {want:?}");
                }
            };
            near(terms.light, [-0.6, 0.0, 0.8, 0.34]);
            near(terms.glint, [4.15, 4.067, 3.735, 0.0]);
        }
    }
}
