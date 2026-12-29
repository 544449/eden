//! Day and Night's rows in the options as the settings they stand for.
//!
//! The options store whole numbers from 0 up: a strength is its percent, an
//! hour its hundredths, and an angle that can be negative is moved up
//! ([`ELEVATION_BIAS`], [`GALAXY_BIAS`]).
//!
//! Source: GWToolbox++ `Windows/GwForeverWindow.cpp` (MIT): the sliders'
//! ranges.

use super::climate::Region;
use super::finish::ImageSettings;
use super::lights::LightSettings;
use super::settings::{AuroraMode, ClockMode, CloudKind, DaySettings};
use super::shadow_terms::ShadowSettings;
use super::water::WaterSettings;
use crate::options::{EdenPref, OptionsPrefs, PrefId, flag};

/// "Length of a day", minutes: `[default, min, max]`.
pub const CYCLE_MINUTES: [u32; 3] = [180, 10, 1440];
/// "Time of day", hundredths of an hour: `[default, min, max]`.
pub const FIXED_HOUR: [u32; 3] = [1300, 0, 2399];
/// The placed sun's direction, degrees: `[default, min, max]`.
pub const SUN_AZIMUTH: [u32; 3] = [200, 0, 360];
/// Its height, degrees + [`ELEVATION_BIAS`]: `[default, min, max]`.
pub const SUN_ELEVATION: [u32; 3] = [40, 0, 95];
/// Degrees added to the stored height: the sun may stand 5 below the horizon.
pub const ELEVATION_BIAS: u16 = 5;
/// Degrees added to the stored angle of the Milky Way.
pub const GALAXY_BIAS: u16 = 180;

/// The hundredths in a day.
const DAY: u32 = 2400;

/// The day's settings as the options have them, whether [`switched_on`] or
/// not.
#[must_use]
pub fn settings(prefs: &OptionsPrefs) -> DaySettings {
    use EdenPref as P;
    let on = |pref| prefs.get(PrefId::Eden(pref)) != 0;
    let number = |pref| shown(prefs.get(PrefId::Eden(pref)));
    let hundredths = |pref| number(pref) / 100.0;
    let choice = |pref| usize::try_from(prefs.get(PrefId::Eden(pref))).unwrap_or(0);
    DaySettings {
        replace_sky: on(P::DayNightReplaceSky),
        clouds: on(P::DayNightClouds),
        sun_and_moon: on(P::DayNightSunAndMoon),
        map_clouds: on(P::DayNightMapClouds),
        map_canopy: on(P::DayNightMapCanopy),
        stars: on(P::DayNightStars),
        milky_way: on(P::DayNightMilkyWay),
        moonlight: on(P::DayNightMoonlight),
        haze: on(P::DayNightHaze),
        change_time: on(P::DayNightChangeTime),
        clock_mode: clock_mode(prefs.get(PrefId::Eden(P::DayNightClockMode))),
        cycle_minutes: number(P::DayNightCycleMinutes),
        cycle_offset_hours: hundredths(P::DayNightCycleOffset),
        fixed_hour: hundredths(P::DayNightFixedHour),
        place_sun: on(P::DayNightPlaceSun),
        sun_azimuth: number(P::DayNightSunAzimuth),
        sun_elevation: number(P::DayNightSunElevation) - f32::from(ELEVATION_BIAS),
        region: Region::CHOICES
            .get(choice(P::DayNightRegion))
            .copied()
            .unwrap_or_default(),
        cloud_kind: choice(P::DayNightCloudKind)
            .checked_sub(1)
            .and_then(|at| CloudKind::ALL.get(at).copied()),
        aurora_mode: match choice(P::DayNightAuroraMode) {
            0 => AuroraMode::Automatic,
            1 => AuroraMode::Always,
            _ => AuroraMode::Never,
        },
        cloud_speed: hundredths(P::DayNightCloudSpeed),
        sky_style: hundredths(P::DayNightSkyStyle),
        style_strength: hundredths(P::DayNightStyleStrength),
        ambience: hundredths(P::DayNightAmbience),
        sun_rays: hundredths(P::DayNightSunRays),
        sun_glow: hundredths(P::DayNightSunGlow),
        moon_rays: hundredths(P::DayNightMoonRays),
        moon_strength: hundredths(P::DayNightMoonStrength),
        night_light: hundredths(P::DayNightNightLight),
        galaxy_strength: hundredths(P::DayNightGalaxyStrength),
        galaxy_angle: number(P::DayNightGalaxyAngle) - f32::from(GALAXY_BIAS),
        aurora_strength: hundredths(P::DayNightAuroraStrength),
        water: WaterSettings {
            enabled: on(P::DayNightWater),
            strength: hundredths(P::DayNightWaterStrength),
            ripples: hundredths(P::DayNightWaterRipples),
            speed: hundredths(P::DayNightWaterSpeed),
            sparkle: hundredths(P::DayNightWaterSparkle),
            tint: hundredths(P::DayNightWaterTint),
        },
        image: ImageSettings {
            sharpen: on(P::DayNightSharpen),
            sharpen_strength: hundredths(P::DayNightSharpenStrength),
            grade: on(P::DayNightGrade),
            exposure: hundredths(P::DayNightExposure),
            contrast: hundredths(P::DayNightContrast),
            vibrance: hundredths(P::DayNightVibrance),
            warmth: hundredths(P::DayNightWarmth),
            // As the window shows it: a part of the light of fires.
            glow: if on(P::DayNightFireLights) {
                hundredths(P::DayNightLightGlow)
            } else {
                0.0
            },
            // Its own setting: also without the light of fires.
            screen_light: on(P::ScreenLight),
        },
    }
}

/// The clock a stored "Clock" stands for.
#[must_use]
pub const fn clock_mode(stored: u32) -> ClockMode {
    match stored {
        0 => ClockMode::System,
        1 => ClockMode::Cycle,
        3 => ClockMode::Map,
        _ => ClockMode::Fixed,
    }
}

/// The lights' settings as the options have them, whether [`switched_on`] or
/// not.
#[must_use]
pub fn light_settings(prefs: &OptionsPrefs) -> LightSettings {
    use EdenPref as P;
    let stored = |pref| prefs.get(PrefId::Eden(pref));
    let on = |pref| stored(pref) != 0;
    LightSettings {
        enabled: on(P::DayNightFireLights),
        intensity: shown(stored(P::DayNightFireStrength)) / 100.0,
        reach: shown(stored(P::DayNightFireRadius)),
        flicker: on(P::DayNightFireFlicker),
        count: usize::try_from(stored(P::DayNightFireCount)).unwrap_or(0),
        effects: on(P::DayNightSpellLights),
        glowing: on(P::DayNightGlowLights),
        highlights: shown(stored(P::DayNightHighlights)) / 100.0,
        shadows: on(P::DayNightFireShadows),
    }
}

/// Whether the frame draws the depth that the shadows in the light of fires
/// are looked up in: for dynamic shadows or for the ambient occlusion. Without
/// either their row does nothing. `day`: the map has one, else the shadows
/// are the player's own.
#[must_use]
pub fn fires_can_shade(prefs: &OptionsPrefs, day: bool) -> bool {
    use EdenPref as P;
    let on = |pref| prefs.get(PrefId::Eden(pref)) != 0;
    let own = P::Shadows.env_text(prefs.get(PrefId::Eden(P::Shadows)));
    let dynamic =
        own == "dynamic" || (day && on(P::DayNightShadows) && on(P::DayNightReplaceShadows));
    let occlusion =
        prefs.flag(flag::POST_PROCESS) && prefs.flag(flag::SSAO) && on(P::AmbientOcclusion);
    dynamic || occlusion
}

/// The shadows' settings as the options have them, whether [`switched_on`] or
/// not.
#[must_use]
pub fn shadow_settings(prefs: &OptionsPrefs) -> ShadowSettings {
    use EdenPref as P;
    let on = |pref| prefs.get(PrefId::Eden(pref)) != 0;
    let number = |pref| shown(prefs.get(PrefId::Eden(pref)));
    let hundredths = |pref| number(pref) / 100.0;
    ShadowSettings {
        enabled: on(P::DayNightShadows),
        strength: hundredths(P::DayNightShadowStrength),
        distance: number(P::DayNightShadowDistance),
        characters: on(P::DayNightCharacterShadows),
        character_distance: number(P::DayNightCharacterShadowDistance),
        replace_game: on(P::DayNightReplaceShadows),
        high_resolution: on(P::DayNightHighResShadows),
        shade_tint: hundredths(P::DayNightShadowTint),
        contact_hardening: hundredths(P::DayNightShadowHardening),
    }
}

/// "Mod effects": without it nothing of the day shows.
#[must_use]
pub fn switched_on(prefs: &OptionsPrefs) -> bool {
    prefs.get(PrefId::Eden(EdenPref::DayNight)) != 0
}

/// The two rows [`super::clock::set_clock`] changes besides the mode, as the
/// options store them.
#[must_use]
pub fn clock_rows(settings: &DaySettings) -> [(EdenPref, u32); 2] {
    [
        (
            EdenPref::DayNightFixedHour,
            stored_hour(settings.fixed_hour),
        ),
        (
            EdenPref::DayNightCycleOffset,
            stored_hour(settings.cycle_offset_hours),
        ),
    ]
}

/// A stored number (all of them are small) to reckon with.
fn shown(stored: u32) -> f32 {
    f32::from(u16::try_from(stored).unwrap_or(u16::MAX))
}

/// Hours as hundredths within one day.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to one day's hundredths"
)]
fn stored_hour(hours: f32) -> u32 {
    ((hours * 100.0).round().clamp(0.0, 2400.0) as u32) % DAY
}

#[cfg(test)]
mod tests {
    use super::super::clock::{Moment, current_hour, set_clock};
    use super::*;

    /// Off without a setting; every row stands for GWToolbox's own default.
    ///
    /// Fails when a default or bias of the rows is one off.
    #[test]
    fn the_defaults_are_gwtoolboxs() {
        let mut prefs = OptionsPrefs::new();
        assert!(!switched_on(&prefs));
        assert_eq!(settings(&prefs), DaySettings::default());
        assert_eq!(light_settings(&prefs), LightSettings::default());
        assert_eq!(shadow_settings(&prefs), ShadowSettings::default());
        assert!(prefs.set(PrefId::Eden(EdenPref::DayNight), 1));
        assert!(switched_on(&prefs));

        // The rows of the water, the lights, the shadows and the picture.
        let percents = [
            (EdenPref::DayNightWaterStrength, 0.76),
            (EdenPref::DayNightWaterRipples, 0.88),
            (EdenPref::DayNightWaterSpeed, 1.0),
            (EdenPref::DayNightWaterSparkle, 0.46),
            (EdenPref::DayNightWaterTint, 0.48),
            (EdenPref::DayNightLightGlow, 0.8),
            (EdenPref::DayNightHighlights, 1.0),
            (EdenPref::DayNightShadowStrength, 0.6),
            (EdenPref::DayNightShadowHardening, 1.0),
            (EdenPref::DayNightShadowTint, 1.0),
            (EdenPref::DayNightSharpenStrength, 0.3),
            (EdenPref::DayNightExposure, 1.0),
            (EdenPref::DayNightContrast, 1.0),
            (EdenPref::DayNightVibrance, 1.0),
            (EdenPref::DayNightWarmth, 1.0),
        ];
        for (pref, value) in percents {
            let row = shown(prefs.get(PrefId::Eden(pref))) / 100.0;
            assert!((row - value).abs() < 1e-6, "{pref:?}: {row}, not {value}");
        }
        let whole = [
            (EdenPref::DayNightAdvanced, 0),
            (EdenPref::DayNightWater, 1),
            (EdenPref::DayNightFireShadows, 0),
            (EdenPref::DayNightShadows, 1),
            (EdenPref::DayNightShadowDistance, 2400),
            (EdenPref::DayNightCharacterShadows, 1),
            (EdenPref::DayNightCharacterShadowDistance, 900),
            (EdenPref::DayNightReplaceShadows, 1),
            (EdenPref::DayNightHighResShadows, 1),
            (EdenPref::DayNightSharpen, 1),
            (EdenPref::DayNightGrade, 1),
        ];
        for (pref, value) in whole {
            assert_eq!(prefs.get(PrefId::Eden(pref)), value, "{pref:?}");
        }
    }

    /// The light of what glows is one of the graphics settings, not of Day and
    /// Night's: it is on with the light of fires off, and with all of them off.
    ///
    /// Fails when it is read beside the fires' row, or the pref is among Day
    /// and Night's.
    #[test]
    fn the_screens_light_has_its_row() {
        let mut prefs = OptionsPrefs::new();
        assert!(!settings(&prefs).image.screen_light);
        assert!(prefs.set(PrefId::Eden(EdenPref::ScreenLight), 1));
        assert!(settings(&prefs).image.screen_light);
        assert!(prefs.set(PrefId::Eden(EdenPref::DayNightFireLights), 0));
        assert!(settings(&prefs).image.screen_light && !switched_on(&prefs));
        assert!(!EdenPref::ScreenLight.is_day_night());
    }

    /// The lists' ends and the angles below 0.
    ///
    /// Fails when the climate's range is one short or two rows of the water are
    /// swapped.
    #[test]
    fn the_rows_ends_stand_for_the_settings_ends() {
        let mut prefs = OptionsPrefs::new();
        for (pref, value) in [
            (EdenPref::DayNightChangeTime, 0),
            (EdenPref::DayNightClockMode, 3),
            (EdenPref::DayNightSunAndMoon, 0),
            (EdenPref::DayNightMapCanopy, 0),
            (EdenPref::DayNightReplaceSky, 1),
            (EdenPref::DayNightSkyStyle, 100),
            (EdenPref::DayNightRegion, 9),
            (EdenPref::DayNightCloudKind, 7),
            (EdenPref::DayNightAuroraMode, 2),
            (EdenPref::DayNightSunElevation, 0),
            (EdenPref::DayNightGalaxyAngle, 0),
            (EdenPref::DayNightWater, 0),
            (EdenPref::DayNightWaterStrength, 6),
            (EdenPref::DayNightWaterRipples, 7),
            (EdenPref::DayNightWaterSpeed, 8),
            (EdenPref::DayNightWaterSparkle, 9),
            (EdenPref::DayNightWaterTint, 10),
            (EdenPref::DayNightSharpen, 0),
            (EdenPref::DayNightSharpenStrength, 1),
            (EdenPref::DayNightGrade, 0),
            (EdenPref::DayNightExposure, 102),
            (EdenPref::DayNightContrast, 3),
            (EdenPref::DayNightVibrance, 4),
            (EdenPref::DayNightWarmth, 5),
        ] {
            assert!(prefs.set(PrefId::Eden(pref), value), "{pref:?}");
        }
        // The rows no setting above reads, at the source's upper ends.
        for (pref, value) in [
            (EdenPref::DayNightFireCount, 32),
            (EdenPref::DayNightCharacterShadowDistance, 400),
            (EdenPref::DayNightCharacterShadowDistance, 3000),
        ] {
            prefs.set(PrefId::Eden(pref), value);
            assert_eq!(prefs.get(PrefId::Eden(pref)), value, "{pref:?}");
        }
        let expected = DaySettings {
            change_time: false,
            clock_mode: ClockMode::Map,
            sun_and_moon: false,
            map_canopy: false,
            replace_sky: true,
            sky_style: 1.0,
            region: Region::RingOfFire,
            cloud_kind: Some(CloudKind::Altostratus),
            aurora_mode: AuroraMode::Never,
            sun_elevation: -5.0,
            galaxy_angle: -180.0,
            water: WaterSettings {
                enabled: false,
                strength: 0.06,
                ripples: 0.07,
                speed: 0.08,
                sparkle: 0.09,
                tint: 0.10,
            },
            image: ImageSettings {
                sharpen: false,
                sharpen_strength: 0.01,
                grade: false,
                exposure: 1.02,
                contrast: 0.03,
                vibrance: 0.04,
                warmth: 0.05,
                glow: 0.8,
                screen_light: false,
            },
            ..DaySettings::default()
        };
        assert_eq!(settings(&prefs), expected);
        assert_eq!(
            [0, 1, 2, 3].map(clock_mode),
            [
                ClockMode::System,
                ClockMode::Cycle,
                ClockMode::Fixed,
                ClockMode::Map
            ]
        );

        // The glow goes with the light of fires.
        let mut prefs = OptionsPrefs::new();
        let glow = |prefs: &OptionsPrefs| settings(prefs).image.glow;
        prefs.set(PrefId::Eden(EdenPref::DayNightLightGlow), 25);
        assert!((glow(&prefs) - 0.25).abs() < 1e-6);
        prefs.set(PrefId::Eden(EdenPref::DayNightFireLights), 0);
        assert!(glow(&prefs) <= 0.0, "no light of fires, no glow");
    }

    /// Every row of the lights moves its own setting and no other.
    ///
    /// Fails when the spells' row is read for the glowing things.
    #[test]
    fn each_row_of_the_lights_is_its_own_setting() {
        use EdenPref as P;
        type Change = fn(&mut LightSettings);
        let rows: [(EdenPref, u32, Change); 9] = [
            (P::DayNightFireShadows, 1, |s| s.shadows = true),
            (P::DayNightHighlights, 200, |s| s.highlights = 2.0),
            (P::DayNightFireLights, 0, |s| s.enabled = false),
            (P::DayNightFireStrength, 125, |s| s.intensity = 1.25),
            (P::DayNightFireRadius, 500, |s| s.reach = 500.0),
            (P::DayNightFireFlicker, 0, |s| s.flicker = false),
            (P::DayNightFireCount, 32, |s| s.count = 32),
            (P::DayNightSpellLights, 0, |s| s.effects = false),
            (P::DayNightGlowLights, 0, |s| s.glowing = false),
        ];
        for (pref, value, change) in rows {
            let mut prefs = OptionsPrefs::new();
            assert!(prefs.set(PrefId::Eden(pref), value), "{pref:?}");
            let mut expected = LightSettings::default();
            change(&mut expected);
            assert_eq!(light_settings(&prefs), expected, "{pref:?}");
        }
    }

    /// Fires cast shadows with either kind of dynamic shadows or with the
    /// ambient occlusion, which needs its three switches.
    ///
    /// Fails when the client's "SSAO" or the map's day is not asked.
    #[test]
    fn a_fires_shadows_need_the_scenes_depth() {
        use EdenPref as P;
        let ssao = PrefId::Flag(flag::SSAO);
        let post = PrefId::Flag(flag::POST_PROCESS);
        let on = |day, changes: &[(PrefId, u32)]| {
            let mut prefs = OptionsPrefs::new();
            // Neither of the two.
            for (pref, value) in [
                (PrefId::Eden(P::Shadows), 1),
                (PrefId::Eden(P::DayNightReplaceShadows), 0),
                (PrefId::Eden(P::AmbientOcclusion), 1),
                (post, 1),
                (ssao, 0),
            ] {
                prefs.set(pref, value);
            }
            for &(pref, value) in changes {
                prefs.set(pref, value);
                assert_eq!(prefs.get(pref), value, "{pref:?}");
            }
            fires_can_shade(&prefs, day)
        };
        let can = |changes: &[(PrefId, u32)]| on(true, changes);
        assert!(!can(&[]));
        assert!(can(&[(PrefId::Eden(P::Shadows), 0)]), "dynamic");
        let replaced = (PrefId::Eden(P::DayNightReplaceShadows), 1);
        assert!(can(&[replaced]), "the day's own");
        assert!(!on(false, &[replaced]), "a map without a day");
        assert!(!can(&[replaced, (PrefId::Eden(P::DayNightShadows), 0)]));
        assert!(can(&[(ssao, 1)]), "ambient occlusion");
        assert!(!can(&[(ssao, 1), (post, 0)]));
        assert!(!can(&[(ssao, 1), (PrefId::Eden(P::AmbientOcclusion), 0)]));
    }

    /// Every row of the shadows moves its own setting and no other.
    ///
    /// Fails when the characters' distance is read for the shadows'.
    #[test]
    fn each_row_of_the_shadows_is_its_own_setting() {
        use EdenPref as P;
        type Change = fn(&mut ShadowSettings);
        let rows: [(EdenPref, u32, Change); 9] = [
            (P::DayNightShadows, 0, |s| s.enabled = false),
            (P::DayNightShadowStrength, 25, |s| s.strength = 0.25),
            (P::DayNightShadowDistance, 1200, |s| s.distance = 1200.0),
            (P::DayNightCharacterShadows, 0, |s| s.characters = false),
            (P::DayNightCharacterShadowDistance, 400, |s| {
                s.character_distance = 400.0;
            }),
            (P::DayNightReplaceShadows, 0, |s| s.replace_game = false),
            (P::DayNightHighResShadows, 0, |s| s.high_resolution = false),
            (P::DayNightShadowTint, 50, |s| s.shade_tint = 0.5),
            (P::DayNightShadowHardening, 75, |s| {
                s.contact_hardening = 0.75;
            }),
        ];
        for (pref, value, change) in rows {
            let mut prefs = OptionsPrefs::new();
            assert!(prefs.set(PrefId::Eden(pref), value), "{pref:?}");
            let mut expected = ShadowSettings::default();
            change(&mut expected);
            assert_eq!(shadow_settings(&prefs), expected, "{pref:?}");
        }
    }

    /// An hour that was set survives the way through the options.
    ///
    /// Fails without the offset in `clock_rows`.
    #[test]
    fn a_set_hour_is_the_same_after_storing_it() {
        let utc_seconds = 1_798_000_000.0;
        let mut prefs = OptionsPrefs::new();
        for hour in [0.0, 7.25, 23.99] {
            let mut day = settings(&prefs);
            set_clock(&mut day, ClockMode::Cycle, hour, utc_seconds);
            for (pref, value) in clock_rows(&day) {
                prefs.set(PrefId::Eden(pref), value);
            }
            let stored = settings(&prefs);
            assert!((stored.fixed_hour - hour).abs() < 1e-3, "{hour}");
            let moment = Moment {
                utc_seconds,
                local_hours: 0.0,
                map_sun: None,
            };
            let off = (current_hour(&stored, moment) - hour).abs();
            assert!(off.min(24.0 - off) < 0.011, "{hour}: {off} hours off");
        }
    }
}
