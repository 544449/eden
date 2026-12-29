//! (OURS, a full-screen analytic fog): **the air a condition fills**.
//! Renderer-neutral: [`air`] gives a condition's fog, and the caller hands it
//! to the renderer's fog pass (`eden_render::fog`). GWToolbox has no fog
//! volume. Its fog is a billboard band (`super::band`), so every number here
//! is Eden's and `untuned` (to tune).
//!
//! Only the conditions that are *about* the air have one: Fog, Sandstorm,
//! Blizzard and Ashfall. A user's own condition has none.
//!
//! **Every air and veil is the zone haze's colour**, no tint of its own.
//! The client's only air colour is the zone haze: no weather input reaches it, and the client
//! has no precipitation field. The conditions keep their own colours where GWToolbox draws
//! them: the bands (`super::band`, `WeatherModule.cpp` `v[n].cloud`, e.g. Sandstorm's tan
//! `0x38C8B080`) and the drops.
//!
//! A falling rain or snow with no air of its own gets a light
//! **veil** ([`veil`]): the air's moisture or the snow's drift, much thinner
//! than Fog, in the zone haze's colour, its density following the drops'.

use super::condition::{Condition, Deposit, Precip};

/// The Blizzard preset's name.
pub const BLIZZARD: &str = "Blizzard";
/// The Ashfall preset's name.
pub const ASHFALL: &str = "Ashfall";

/// A condition's fog at full intensity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// How far one sees at the ground, world units (gwinches): the
    /// extinction there is `3 / visibility` (5 % left).
    pub visibility: f32,
    /// The height over which the fog thins by `e`, world units.
    pub falloff: f32,
    // No colour of its own: every air is the zone haze.
    /// How much a wind-scrolled noise varies it, `0..=1`.
    pub noise: f32,
    /// How much of the key light reaches it, `0..=1`.
    pub sun: f32,
    /// (OURS): the key light's share of the froxel volume's light,
    /// `0..=1`, read by the volumetric path only (the analytic fog reads
    /// `sun`). Larger, so the sun shadow's gaps read as shafts. `untuned`:
    /// Fog's 0.7 is the chosen start; the others are their `sun` times
    /// Fog's ratio (7/3), at most 0.9.
    pub volume_sun: f32,
    /// (OURS): the least wind strength the froxel volume's
    /// billows drift at, `0..=1`, whatever the condition's tilt (Fog's is 0:
    /// without this it would only creep). The volumetric path only.
    /// `untuned`.
    pub volume_wind: f32,
    /// Its drift on the wind, world units a second.
    pub drift: f32,
    /// **OURS**: how far
    /// the froxel billows are pushed by an evolving domain warp, world
    /// units, so they stretch, fold and dissolve as they drift. The
    /// volumetric path only. `untuned`.
    pub billow_warp: f32,
    /// The billows' contrast, 1 as before: above it the dense and thin
    /// parts part further (the dust reads stronger than Fog). The
    /// volumetric path only. `untuned`.
    pub billow_contrast: f32,
    /// How fast the billows rise, world units a second of the wind's
    /// travel. The volumetric path only. `untuned`.
    pub billow_rise: f32,
}

/// Fog: a ground fog in the zone haze's colour, ~75 m of sight (`untuned`).
/// No tint over the haze. The game's only fog is the zone's haze record;
/// GWToolbox's Fog adds a white billboard band (`WeatherModule.cpp`
/// `v[4].cloud`, `0x11C8C8D0`), which Eden draws too.
const FOG_AIR: Air = Air {
    visibility: 3000.0,
    falloff: 500.0,
    noise: 0.5,
    sun: 0.3,
    volume_sun: 0.7,
    volume_wind: 0.25,
    drift: 40.0,
    billow_warp: 140.0,
    billow_contrast: 1.0,
    billow_rise: 4.0,
};
/// Sandstorm: thick dust, fast on the wind (`untuned`); its tan is the band's.
const SANDSTORM_AIR: Air = Air {
    visibility: 2600.0,
    falloff: 450.0,
    noise: 0.7,
    sun: 0.4,
    volume_sun: 0.9,
    volume_wind: 0.0,
    drift: 220.0,
    billow_warp: 260.0,
    billow_contrast: 1.7,
    billow_rise: 12.0,
};
/// Blizzard: driven snow (`untuned`); its white is the band's and the flakes'.
const BLIZZARD_AIR: Air = Air {
    visibility: 2800.0,
    falloff: 400.0,
    noise: 0.6,
    sun: 0.3,
    volume_sun: 0.7,
    volume_wind: 0.0,
    drift: 160.0,
    billow_warp: 220.0,
    billow_contrast: 1.4,
    billow_rise: 3.0,
};
/// Ashfall: a thinner ash haze (`untuned`).
const ASHFALL_AIR: Air = Air {
    visibility: 4500.0,
    falloff: 900.0,
    noise: 0.4,
    sun: 0.2,
    volume_sun: 0.45,
    volume_wind: 0.1,
    drift: 40.0,
    billow_warp: 120.0,
    billow_contrast: 1.2,
    billow_rise: 2.0,
};

/// The drop density (`Precipitation::density`, the
/// percent over 100 × the share) at which a veil is full: Heavy Rain's 70 %.
pub const VEIL_FULL_DENSITY: f32 = 0.7;

/// Rain's veil at [`VEIL_FULL_DENSITY`]: 8x Fog's sight, a deep haze in the
/// zone's colour (`untuned`).
const RAIN_VEIL: Air = Air {
    visibility: 24_000.0,
    falloff: 1500.0,
    noise: 0.2,
    sun: 0.3,
    volume_sun: 0.5,
    volume_wind: 0.1,
    drift: 30.0,
    billow_warp: 0.0,
    billow_contrast: 1.0,
    billow_rise: 0.0,
};
/// Snow's veil at [`VEIL_FULL_DENSITY`]: a little thicker than rain's
/// (`untuned`).
const SNOW_VEIL: Air = Air {
    visibility: 16_000.0,
    falloff: 1200.0,
    noise: 0.25,
    sun: 0.3,
    volume_sun: 0.5,
    volume_wind: 0.1,
    drift: 40.0,
    billow_warp: 0.0,
    billow_contrast: 1.0,
    billow_rise: 0.0,
};

/// The veil of a condition with no [`air`] whose drops
/// are rain that wets or snow that settles; `None` for anything else (an air
/// condition, dust or ash, nothing falling). Its fog's density is the veil's
/// `3 / visibility` times [`veil_share`].
#[must_use]
pub fn veil(condition: &Condition) -> Option<Air> {
    if condition.density == 0 || air(condition).is_some() {
        return None;
    }
    match (condition.precip, condition.deposit) {
        (Precip::Rain, Deposit::Water) => Some(RAIN_VEIL),
        (Precip::Snow, Deposit::Snow) => Some(SNOW_VEIL),
        _ => None,
    }
}

/// How much of its veil a fall of drop density `density` (already at its
/// share) shows, `0..=1`: [`VEIL_FULL_DENSITY`] is all of it.
#[must_use]
pub fn veil_share(density: f32) -> f32 {
    (density / VEIL_FULL_DENSITY).clamp(0.0, 1.0)
}

/// `condition`'s fog: the four presets' by name (ASCII case-insensitive, as
/// the commands match); `None` for any other.
#[must_use]
pub fn air(condition: &Condition) -> Option<Air> {
    let name = condition.name.as_str();
    [
        (super::FOG, FOG_AIR),
        (super::SANDSTORM, SANDSTORM_AIR),
        (BLIZZARD, BLIZZARD_AIR),
        (ASHFALL, ASHFALL_AIR),
    ]
    .into_iter()
    .find(|(preset, _)| preset.eq_ignore_ascii_case(name))
    .map(|(_, air)| air)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The air presets have a fog and the rest none; every preset name is
    /// one `default_conditions` ships.
    ///
    /// Fails when Heavy Rain has an entry.
    #[test]
    fn only_the_air_conditions_fog() {
        let conditions = super::super::condition::default_conditions();
        let fogged: Vec<&str> = conditions
            .iter()
            .filter(|c| air(c).is_some())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(fogged.len(), 4, "{fogged:?}");
        for name in [
            super::super::FOG,
            super::super::SANDSTORM,
            BLIZZARD,
            ASHFALL,
        ] {
            assert!(fogged.contains(&name), "{name} ships and fogs");
        }
    }

    /// The rain and snow presets with no air have a veil
    /// (Heavy Rain, Light Rain, Snow), the air ones none; a full veil is much
    /// thinner than the thinnest air (at most half its density; Fog's is
    /// 8x a full rain veil's).
    ///
    /// Fails when Fog has a veil too.
    #[test]
    #[allow(clippy::float_cmp, reason = "the veil's exact clamps")]
    fn rain_and_snow_take_a_light_veil() {
        let conditions = super::super::condition::default_conditions();
        let veiled: Vec<&str> = conditions
            .iter()
            .filter(|c| veil(c).is_some())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(veiled, ["Heavy Rain", "Light Rain", "Snow"], "{veiled:?}");
        let thinnest_air = conditions
            .iter()
            .filter_map(air)
            .map(|a| a.visibility)
            .fold(0.0_f32, f32::max);
        for v in conditions.iter().filter_map(veil) {
            assert!(v.visibility >= 2.0 * thinnest_air, "{v:?}");
        }
        assert!(veil_share(0.0) == 0.0 && veil_share(0.7) == 1.0 && veil_share(2.0) == 1.0);
    }
}
