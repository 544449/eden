//! What the player can set about the hour, the sky, the air, the water and
//! the picture.
//!
//! Source: GWToolbox++ `Windows/GwForever/Environment.{h,cpp}` (MIT): the
//! settings, their defaults and the names of the cloud types.

use super::climate::Region;
use super::finish::ImageSettings;
use super::water::WaterSettings;

/// Where the hour comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClockMode {
    /// The computer's local time.
    System,
    /// A day of [`DaySettings::cycle_minutes`], the same for every player.
    #[default]
    Cycle,
    /// [`DaySettings::fixed_hour`].
    Fixed,
    /// The map's own time: the afternoon hour at which the travelling sun is
    /// as high as the map's own ([`super::clock::map_hour`]).
    Map,
}

/// The cloud types, in the order of [`CloudFamilies`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CloudKind {
    /// Heaps.
    Cumulus,
    /// High streaks.
    Cirrus,
    /// A low sheet.
    Stratus,
    /// Small high heaps.
    Altocumulus,
    /// Lenses over mountains.
    Lenticular,
    /// Towers.
    Cumulonimbus,
    /// A high sheet.
    Altostratus,
}

/// How much of each cloud type is in the sky, by [`CloudKind::ALL`]; sums
/// to 1.
pub type CloudFamilies = [f32; CloudKind::ALL.len()];

impl CloudKind {
    /// Every type; the setting lists them in this order after "Automatic".
    pub const ALL: [Self; 7] = [
        Self::Cumulus,
        Self::Cirrus,
        Self::Stratus,
        Self::Altocumulus,
        Self::Lenticular,
        Self::Cumulonimbus,
        Self::Altostratus,
    ];

    /// The name the setting shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cumulus => "Cumulus",
            Self::Cirrus => "Cirrus",
            Self::Stratus => "Stratus",
            Self::Altocumulus => "Altocumulus",
            Self::Lenticular => "Lenticular",
            Self::Cumulonimbus => "Cumulonimbus",
            Self::Altostratus => "Altostratus",
        }
    }
}

/// When there are northern lights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AuroraMode {
    /// On some nights in the far north.
    #[default]
    Automatic,
    /// Every night, on every map with a day.
    Always,
    /// Never.
    Never,
}

/// The settings of the hour, the sky, the air, the water and the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one tick box of the window"
)]
pub struct DaySettings {
    /// Paint a sky of the region's colours in the place of the map's own; off,
    /// the hour tints the map's.
    pub replace_sky: bool,
    /// Draw clouds in the place of the map's.
    pub clouds: bool,
    /// Draw a sun and a moon in the place of the map's sun.
    pub sun_and_moon: bool,
    /// Show the map's own clouds, while [`Self::clouds`] is off.
    pub map_clouds: bool,
    /// Show the branches some maps have across their sky.
    pub map_canopy: bool,
    /// Draw stars.
    pub stars: bool,
    /// Draw the Milky Way.
    pub milky_way: bool,
    /// Let the moon shine.
    pub moonlight: bool,
    /// Haze in the distance, and fog at dawn.
    pub haze: bool,
    /// Replace the map's time of day; without, it stays [`ClockMode::Map`]'s.
    pub change_time: bool,
    /// Where the hour comes from.
    pub clock_mode: ClockMode,
    /// Length of a day, minutes.
    pub cycle_minutes: f32,
    /// Hours added to the cycle ([`super::clock::set_clock`]).
    pub cycle_offset_hours: f32,
    /// The hour of [`ClockMode::Fixed`].
    pub fixed_hour: f32,
    /// Take the light's direction from the two angles below.
    pub place_sun: bool,
    /// Its azimuth, degrees.
    pub sun_azimuth: f32,
    /// Its height over the horizon, degrees.
    pub sun_elevation: f32,
    /// The climate forced on every map with a day.
    pub region: Region,
    /// The cloud type; `None` follows the forecast.
    pub cloud_kind: Option<CloudKind>,
    /// When there are northern lights.
    pub aurora_mode: AuroraMode,
    /// How fast the clouds move.
    pub cloud_speed: f32,
    /// How far a replaced sky takes its region's colours.
    pub sky_style: f32,
    /// Strength of the painted light.
    pub style_strength: f32,
    /// How far the map takes its climate.
    pub ambience: f32,
    /// Strength of the sun's rays.
    pub sun_rays: f32,
    /// Strength of the glow around the sun.
    pub sun_glow: f32,
    /// Strength of the moon's rays.
    pub moon_rays: f32,
    /// Strength of the moonlight.
    pub moon_strength: f32,
    /// How bright the night is.
    pub night_light: f32,
    /// Strength of the Milky Way.
    pub galaxy_strength: f32,
    /// How far it is turned, degrees.
    pub galaxy_angle: f32,
    /// Strength of the northern lights.
    pub aurora_strength: f32,
    /// The water.
    pub water: WaterSettings,
    /// How the finished picture is changed.
    pub image: ImageSettings,
}

impl DaySettings {
    /// Whether the hour is the map's own ([`ClockMode::Map`]).
    #[must_use]
    pub const fn own_time(&self) -> bool {
        !self.change_time || matches!(self.clock_mode, ClockMode::Map)
    }

    /// Whether a map with a day shows anything of it: another hour, or
    /// something drawn on its sky at its own.
    #[must_use]
    pub const fn has_effect(&self) -> bool {
        self.change_time || self.replace_sky || self.clouds || self.sun_and_moon
    }
}

impl Default for DaySettings {
    fn default() -> Self {
        Self {
            replace_sky: false,
            clouds: true,
            sun_and_moon: true,
            map_clouds: true,
            map_canopy: true,
            stars: true,
            milky_way: true,
            moonlight: true,
            haze: true,
            change_time: true,
            clock_mode: ClockMode::Cycle,
            cycle_minutes: 180.0,
            cycle_offset_hours: 0.0,
            fixed_hour: 13.0,
            place_sun: false,
            sun_azimuth: 200.0,
            sun_elevation: 35.0,
            region: Region::Automatic,
            cloud_kind: None,
            aurora_mode: AuroraMode::Automatic,
            cloud_speed: 1.0,
            sky_style: 0.88,
            style_strength: 0.85,
            ambience: 0.30,
            sun_rays: 0.75,
            sun_glow: 0.30,
            moon_rays: 0.70,
            moon_strength: 0.55,
            night_light: 0.12,
            galaxy_strength: 0.59,
            galaxy_angle: -33.0,
            aurora_strength: 1.0,
            water: WaterSettings::default(),
            image: ImageSettings::default(),
        }
    }
}
