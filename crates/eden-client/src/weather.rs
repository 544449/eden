//! Eden's weather state: which
//! condition is showing, how far it has faded in, the automatic rolls, and
//! what it has left on surfaces. One renderer-neutral [`WeatherFrame`] per
//! tick; nothing here draws.
//!
//! The client has no weather. This is an Eden feature, **off by default**
//! ([`WeatherPrefs::enabled`]); while off, every tick returns
//! [`WeatherFrame::CLEAR`] and the state is reset.
//!
//! | here | GWToolbox `e49e6ad6f`, `Modules/WeatherModule.cpp` |
//! |---|---|
//! | [`condition`] | `WeatherCondition`, `CloudCover` 40–89; `DefaultConditions` 181–211; derived values 144–179 |
//! | [`climate`] | `Climate` 92–109; `DefaultClimateProfiles` 214–225; `ClimateForMap` 267–310; `RerollAutoWeather` 495–519 |
//! | [`Weather::tick`] | `UpdateAutoWeather` 523–539; `SyncWeather`'s cross-fade and overcast easing 950–1041 |
//! | [`WeatherPrefs`] | the settings 236–238 and the condition / climate lists; `OnSettingsLoaded` 1323–1346 |
//! | [`Weather::set_condition`], [`Weather::clear`], [`Weather::stop`], [`Weather::follow_map`], [`Weather::force_climate`] | `/weather` and `/climate` 1103–1215 |
//! | [`rng::Lcg`] | `frand` 392–396 |
//! | [`command`] | `CmdWeather` 1131–1180, `CmdClimate` 1184–1214 |
//!
//! **Taken:** the data model and the schedule. **Not taken:** the look
//! (GWToolbox's screen tint and billboards) and its sounds' playback; the
//! renderer and the audio own those.
//!
//! **OURS**:
//! - the surface levels ([`cover`]): wetness, snow cover, dust;
//! - the wind's strength (`sin(tilt)` × intensity), handed on beside
//!   GWToolbox's heading;
//! - the fog band, which is GWToolbox's cloud-cover band handed on as data;
//! - the master switch.
//!
//! **Deterministic:** the time step and the random source are the caller's
//! ([`TickInput::dt`], [`rng::WeatherRng`]), so a test is exact.
//!
//! Source: data model, presets, climate table and schedule transcribed
//! from GWToolbox++ (`GWToolboxdll/Modules/WeatherModule.cpp`, `e49e6ad6f`).

pub mod air;
pub mod band;
pub mod climate;
pub mod command;
pub mod condition;
pub mod cover;
pub mod doc;
pub mod overcast;
pub mod precip;
pub mod rng;
pub mod sounds;
pub mod thunder;
pub mod voices;
pub mod wind;

#[cfg(test)]
mod tests;

pub use climate::{Climate, ClimateEntry, ClimateProfile, MapArea, climate_for_map};
pub use condition::{CloudCover, Condition, Deposit, FloorDecal, Precip};
pub use cover::Cover;
pub use rng::{Lcg, WeatherRng};

use crate::day_night::settings::{CloudFamilies, CloudKind};

/// GWToolbox's default gap between automatic rolls, minutes
/// (`auto_change_min` / `auto_change_max`, 237–238).
pub const CHANGE_MINUTES_DEFAULT: (f32, f32) = (2.0, 5.0);
/// The smallest gap `OnSettingsLoaded` allows (1341), minutes.
pub const CHANGE_MINUTES_MIN: f32 = 0.1;
/// (OURS, `untuned`; 2 s): a fade in, a fade
/// out and a switch (A → B, a crossfade) each take this many seconds, on
/// [`onset`]'s curve. It replaces GWToolbox's exponential ease
/// (`+= (target − i)·clamp(dt·2)`, 979), whose start is its steepest, and
/// its fade-out, swap below 0.02 and fade-in (981).
pub const FADE_SECONDS: f32 = 2.0;
/// (OURS): the most of a fade one tick advances, seconds, so a
/// hitch frame (the first rain draw builds its buffers) does not skip a
/// stretch of it. Every fade, in, out or across.
pub const FADE_MAX_STEP: f32 = 0.1;
/// (OURS): what the weather does to Day and Night's clouds takes this many
/// seconds. Within [`FADE_SECONDS`] a closed sky tears open at a stroke.
pub const CLOUD_SECONDS: f32 = 20.0;

/// (OURS): the cross-fade's shape on its linear progress `p`:
/// smoothstep, `p²(3 − 2p)`. Level and still at both ends, so the weather
/// neither pops in nor creeps at the end.
#[must_use]
pub fn onset(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * 2.0f32.mul_add(-p, 3.0)
}
/// The overcast's easing rate, per second (`dt * 3.f`, 1041): about ⅓ s.
/// Only where no condition shows (a loading screen, the weather off).
pub const OVERCAST_RATE: f32 = 3.0;
/// The full circle the wind heading is rolled over (986), degrees.
pub const FULL_CIRCLE_DEGREES: f32 = 360.0;
/// Shared wind (OURS): on a map that blows, the heading is
/// rolled within this many degrees either side of the map's own azimuth
/// (GWToolbox keeps `wind_dir_min/max` unused, `WeatherModule.cpp` 70-71),
/// so a storm arrives roughly along the map's authored wind.
pub const AZIMUTH_SPREAD_DEGREES: f32 = 45.0;

/// The weather's settings: GWToolbox's (defaults: automatic weather off,
/// Fog and Sandstorm disabled) and Eden's master switch.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct WeatherPrefs {
    /// **OURS**: the master switch (default off).
    pub enabled: bool,
    /// `auto_weather`: roll the condition from the map's climate (off).
    pub auto_weather: bool,
    /// `auto_change_min` / `auto_change_max`: minutes between rolls.
    pub change_minutes: (f32, f32),
    /// The conditions.
    pub conditions: Vec<Condition>,
    /// The climate → weather table.
    pub climates: Vec<ClimateProfile>,
    /// The condition showing (GWToolbox's `active` flags, one at most).
    /// Automatic weather writes it, as GWToolbox's rolls write the flags.
    pub active: Option<usize>,
    /// (OURS, default off): the air's fog as a froxel volume.
    pub volumetric: bool,
    /// `hide_game_weather`: while a condition shows, the map's own rain and
    /// snow stop (on).
    pub hide_map_own: bool,
}

impl Default for WeatherPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_weather: false,
            change_minutes: CHANGE_MINUTES_DEFAULT,
            conditions: condition::default_conditions(),
            climates: climate::default_profiles(),
            active: None,
            volumetric: false,
            hide_map_own: true,
        }
    }
}

impl WeatherPrefs {
    /// `OnSettingsLoaded` (1323–1346): a missing or disabled active
    /// condition is cleared; every value is clamped; the change gap is at
    /// least [`CHANGE_MINUTES_MIN`] and `max ≥ min`; weights are 0..=1.
    pub fn sanitize(&mut self) {
        for c in &mut self.conditions {
            c.sanitize();
        }
        if self
            .active
            .is_some_and(|i| self.conditions.get(i).is_none_or(|c| !c.enabled))
        {
            self.active = None;
        }
        let min = self.change_minutes.0.max(CHANGE_MINUTES_MIN);
        self.change_minutes = (min, self.change_minutes.1.max(min));
        for entry in self.climates.iter_mut().flat_map(|p| p.entries.iter_mut()) {
            entry.weight = entry.weight.clamp(0.0, 1.0);
        }
    }

    /// Takes the Options rows ([`WeatherRows`]): the switches, the change gap,
    /// every condition's `Enabled` and the climate table's chances;
    /// then [`Self::sanitize`].
    pub fn apply_rows(&mut self, rows: &WeatherRows) {
        self.enabled = rows.enabled;
        // A forced climate is automatic weather.
        self.auto_weather = rows.auto_weather || rows.climate.is_some();
        #[allow(clippy::cast_precision_loss, reason = "whole minutes, at most 240")]
        let gap = (rows.change_minutes.0 as f32, rows.change_minutes.1 as f32);
        self.change_minutes = gap;
        self.volumetric = rows.volumetric;
        self.hide_map_own = rows.hide_map_own;
        let others = OTHER_CONDITIONS.into_iter().zip(rows.others);
        for (name, on) in [(FOG, rows.fog), (SANDSTORM, rows.sandstorm)]
            .into_iter()
            .chain(others)
        {
            if let Some(c) = self.find(name).and_then(|i| self.conditions.get_mut(i)) {
                c.enabled = on;
            }
        }
        for (&(climate, name, _), &tenths) in CHANCE_ROWS.iter().zip(&rows.chances) {
            let entry = self
                .climates
                .iter_mut()
                .filter(|p| p.climate == climate)
                .flat_map(|p| p.entries.iter_mut())
                .find(|e| e.condition.eq_ignore_ascii_case(name));
            if let Some(e) = entry {
                #[allow(clippy::cast_precision_loss, reason = "at most 1000")]
                let weight = tenths.min(CHANCE_MAX) as f32 / CHANCE_MAX as f32;
                e.weight = weight;
            }
        }
        self.sanitize();
    }

    /// The index of the condition named `name` (ASCII case-insensitive, as
    /// `/weather`'s lookup, 1166–1168).
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.conditions
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The names `/weather` turns on, for the chat's suggestions: the
    /// enabled conditions its words find.
    #[must_use]
    pub fn values(&self) -> Vec<crate::qol::command_list::Value> {
        const WORDS: [&str; 8] = ["auto", "off", "clear", "on", "toggle", "1", "0", ""];
        self.conditions
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                let words: Vec<&str> = c.name.split_whitespace().collect();
                let last = words.last().copied().unwrap_or_default();
                c.enabled
                    && words.join(" ") == c.name
                    && !WORDS.iter().any(|w| w.eq_ignore_ascii_case(last))
                    && self.find(&c.name) == Some(*i)
            })
            .map(|(_, c)| crate::qol::command_list::Value::new(c.name.as_str()))
            .collect()
    }
}

/// The Fog preset's name (GWToolbox ships it disabled, 208).
pub const FOG: &str = "Fog";
/// The Sandstorm preset's name (disabled, 209).
pub const SANDSTORM: &str = "Sandstorm";
/// The Options rows' range for the change gap, whole minutes (GWToolbox's
/// drag is 0.1–240, 1545).
pub const CHANGE_MINUTES_ROW: (u32, u32) = (1, 240);
/// The rows' defaults, whole minutes (GWToolbox's 2 and 5).
pub const CHANGE_MINUTES_ROW_DEFAULT: (u32, u32) = (2, 5);

/// The weather's Options rows, as the caller reads them (no `EdenPref`
/// here: the caller owns the rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent Options rows")]
pub struct WeatherRows {
    /// The master switch.
    pub enabled: bool,
    /// Automatic weather.
    pub auto_weather: bool,
    /// The change gap, whole minutes.
    pub change_minutes: (u32, u32),
    /// Fog enabled.
    pub fog: bool,
    /// Sandstorm enabled.
    pub sandstorm: bool,
    /// The fog as a froxel volume.
    pub volumetric: bool,
    /// The map's own rain and snow stop while a condition shows.
    pub hide_map_own: bool,
    /// The other conditions' `Enabled` (1411), in
    /// [`OTHER_CONDITIONS`]' order (on).
    pub others: [bool; OTHER_CONDITIONS.len()],
    /// The climate table's chances (1577), tenths of a
    /// percent, in [`CHANCE_ROWS`]' order.
    pub chances: [u32; CHANCE_ROWS.len()],
    /// The forced climate (GWToolbox's per-climate
    /// tickbox, 1553-1557; `None`: none forced). Forced, automatic weather
    /// is on whatever [`Self::auto_weather`] says, which is then GWToolbox's
    /// "follow map" box (`auto_weather && override == None`, 1537).
    pub climate: Option<Climate>,
}

/// The forced-climate row's value for `climate`:
/// 0 none, else its place in [`climate::CLIMATES`] plus one.
#[must_use]
pub fn climate_row(climate: Option<Climate>) -> u32 {
    climate
        .and_then(|c| climate::CLIMATES.iter().position(|&k| k == c))
        .and_then(|i| u32::try_from(i.saturating_add(1)).ok())
        .unwrap_or(0)
}

/// The climate a forced-climate row's value names.
#[must_use]
pub fn row_climate(value: u32) -> Option<Climate> {
    let i = usize::try_from(value.checked_sub(1)?).ok()?;
    climate::CLIMATES.get(i).copied()
}

/// The forced climate after the rows went from `old`
/// to `new` (GWToolbox's checkboxes, 1537-1557): a newly picked climate is
/// forced; "follow map" newly ticked clears the force; otherwise it stays.
#[must_use]
pub fn rows_forced(
    old: Option<&WeatherRows>,
    new: &WeatherRows,
    forced: Option<Climate>,
) -> Option<Climate> {
    let climate_changed = old.is_none_or(|o| o.climate != new.climate);
    let follow_ticked = new.auto_weather && old.is_none_or(|o| !o.auto_weather);
    if climate_changed {
        new.climate
    } else if follow_ticked {
        None
    } else {
        forced
    }
}

/// The two rows as the state reads them (a command
/// may have changed it): "follow map" (`auto_weather && override == None`)
/// and the forced climate while automatic weather is on.
#[must_use]
pub fn rows_back(prefs: &WeatherPrefs, weather: &Weather) -> (bool, Option<Climate>) {
    let forced = weather.forced_climate().filter(|_| prefs.auto_weather);
    (prefs.auto_weather && forced.is_none(), forced)
}

/// The conditions GWToolbox ships enabled, each with
/// its own `Enabled` row (Fog and Sandstorm have theirs above).
pub const OTHER_CONDITIONS: [&str; 5] = ["Heavy Rain", "Light Rain", "Snow", "Ashfall", "Blizzard"];

/// The climate table's entries with an Options row
/// (`DefaultClimateProfiles` 214–225): the climate, the condition and the
/// default chance in tenths of a percent (GWToolbox's weight × 1000; its
/// drag shows `%.1f%%`, 1577).
pub const CHANCE_ROWS: [(Climate, &str, u32); 13] = [
    (Climate::Temperate, "Light Rain", 10),
    (Climate::Temperate, "Heavy Rain", 5),
    (Climate::Temperate, FOG, 2),
    (Climate::Tropical, "Heavy Rain", 20),
    (Climate::Tropical, "Light Rain", 10),
    (Climate::Tropical, FOG, 5),
    (Climate::Arid, "Light Rain", 10),
    (Climate::Desertous, "Light Rain", 5),
    (Climate::Desertous, SANDSTORM, 15),
    (Climate::Mountainous, "Snow", 40),
    (Climate::Mountainous, "Blizzard", 15),
    (Climate::Volcanic, "Ashfall", 40),
    (Climate::Volcanic, FOG, 5),
];

/// A chance row's most, tenths of a percent (100 %).
pub const CHANCE_MAX: u32 = 1000;

impl Default for WeatherRows {
    /// GWToolbox's defaults, the master switch off.
    fn default() -> Self {
        Self {
            enabled: false,
            auto_weather: false,
            change_minutes: CHANGE_MINUTES_ROW_DEFAULT,
            fog: false,
            sandstorm: false,
            volumetric: false,
            hide_map_own: true,
            others: [true; OTHER_CONDITIONS.len()],
            chances: CHANCE_ROWS.map(|(_, _, tenths)| tenths),
            climate: None,
        }
    }
}

/// Why a manual pick was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WeatherError {
    /// No condition at that index.
    #[error("no such weather condition")]
    NoCondition,
    /// The condition is disabled (1170: "enable it in the weather settings
    /// first").
    #[error("the weather condition is disabled")]
    Disabled,
}

/// The map the player is on, for the climate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapContext {
    /// The map id.
    pub map_id: u32,
    /// Its `AreaInfo` row (`None`: no row).
    pub area: Option<MapArea>,
}

/// What a tick reads from the session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickInput {
    /// Seconds since the last tick.
    pub dt: f32,
    /// The map (`None` before one has loaded: automatic weather waits, as
    /// `UpdateAutoWeather`'s `GetCurrentMapInfo` check, 526).
    pub map: Option<MapContext>,
    /// The map is loaded and no loading screen shows. `false` resets the
    /// cross-fade (956).
    ///
    /// No world-map input. GWToolbox hides its weather under the
    /// world map (957); the client keeps the world running under it,
    /// so a fade goes on and nothing starts again when it closes.
    pub loaded: bool,
    /// Shared wind: the map's authored wind azimuth, radians
    /// from +x, when it blows (`None`: no record or force 0): a new
    /// condition's heading is rolled near it ([`AZIMUTH_SPREAD_DEGREES`]),
    /// else over the full circle.
    pub wind_azimuth: Option<f32>,
}

/// A condition's falling particles, as the frame hands them on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Precipitation {
    /// Rain or snow.
    pub kind: Precip,
    /// Density 0..=1 (the percent / 100) × intensity.
    pub density: f32,
    /// GWToolbox's particle count at full intensity ([`Condition::drop_count`]).
    pub count: u32,
    /// Particle size.
    pub drop_size: f32,
    /// Fall speed, gwinch/s.
    pub fall_speed: f32,
    /// Tilt from straight down, degrees.
    pub tilt_degrees: f32,
    /// Lateral float, gwinch/s.
    pub drift: f32,
    /// The volume's radius.
    pub radius: f32,
    /// The column's height above the focus.
    pub column_height: f32,
    /// Tint, RGBA 0..=1; alpha × intensity.
    pub tint: [f32; 4],
    /// The floor decal.
    pub floor_decal: FloorDecal,
    /// Its chance per landing particle.
    pub decal_chance: f32,
    /// The volume is centred on the camera.
    pub center_on_camera: bool,
}

/// The fog band (GWToolbox's cloud cover).
///
/// `base` and `top` are heights **above** the focus, and the game's up is `−Z`:
/// a puff `h` above a focus at world `cz` sits at world `z = cz − h`
/// (GWToolbox `CloudPuff`, `WeatherModule.cpp` 330; `seed_cloud` 579).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogBand {
    /// Bottom, gwinch above the focus (world `z = cz − base`).
    pub base: f32,
    /// Top.
    pub top: f32,
    /// Horizontal radius.
    pub radius: f32,
    /// Density 0..=1 × intensity.
    pub density: f32,
    /// GWToolbox's puff count at full intensity.
    pub puffs: u32,
    /// Puff size.
    pub puff_size: f32,
    /// Drift speed along the wind.
    pub drift_speed: f32,
    /// Colour, RGBA 0..=1; alpha × intensity.
    pub tint: [f32; 4],
}

/// The wind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wind {
    /// Heading, degrees (rolled over the full circle when a condition
    /// starts, 986).
    pub heading_degrees: f32,
    /// The heading is relative to the camera's yaw (1017).
    pub camera_relative: bool,
    /// **OURS**: `sin(tilt)` × intensity, 0..=1.
    pub strength: f32,
}

/// During a switch (A → B), condition A, fading out
/// while the frame's own fades in. Its share and the frame's add up to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outgoing {
    /// The condition (an index into the prefs' list).
    pub condition: usize,
    /// Its share of the crossfade, `1 −` the frame's intensity.
    pub intensity: f32,
    /// Its falling particles, at its share.
    pub precipitation: Option<Precipitation>,
    /// Its fog band, at its share.
    pub fog_band: Option<FogBand>,
}

/// One tick's weather, renderer-neutral.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherFrame {
    /// The condition showing (an index into the prefs' list): the one fading
    /// in, settled, or fading out to clear.
    pub condition: Option<usize>,
    /// The cross-fade, 0..=1.
    pub intensity: f32,
    /// The overcast amount, 0..=1. Both conditions' during a switch.
    pub overcast: f32,
    /// The colour the scene dims toward, RGB 0..=1.
    pub overcast_tint: [f32; 3],
    /// Falling particles.
    pub precipitation: Option<Precipitation>,
    /// The fog band.
    pub fog_band: Option<FogBand>,
    /// The condition fading out during a switch; `None` otherwise.
    pub outgoing: Option<Outgoing>,
    /// The wind. Both conditions' during a switch (the strengths at
    /// their shares, the heading across the short arc).
    pub wind: Wind,
    /// **OURS**: the kinds of cloud the conditions bring to Day and Night's
    /// sky ([`Condition::cloud_kind`]), at their shares: they come and go
    /// within [`CLOUD_SECONDS`].
    pub clouds: CloudFamilies,
    /// **OURS**: [`Self::overcast`] as those clouds take it, no faster than
    /// their kinds change.
    pub closing: f32,
    /// Wetness, 0..=1.
    pub wetness: f32,
    /// Snow cover, 0..=1.
    pub snow_cover: f32,
    /// Dust or ash cover, 0..=1.
    pub dust: f32,
    /// A dust condition's colour, which the sun, the ambient and the haze move
    /// toward (`overcast::light`); `None` for the others (rain and fog keep the
    /// grey).
    pub light_tint: Option<LightTint>,
    /// The lightning flash now, `0..=thunder::FLASH_PEAK`
    /// (the caller's: [`thunder::Thunder::flash`]); `overcast::light`
    /// brightens the sun and the ambient by it.
    pub flash: f32,
}

/// A condition's colour on the light: its `tint` (RGB 0..=1, decoded from
/// the stored `0xAARRGGBB`) and how strongly it shows (the cross-fade).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightTint {
    /// RGB 0..=1.
    pub rgb: [f32; 3],
    /// 0..=1.
    pub amount: f32,
}

impl WeatherFrame {
    /// No weather: nothing changes the picture.
    pub const CLEAR: Self = Self {
        condition: None,
        intensity: 0.0,
        overcast: 0.0,
        overcast_tint: [1.0, 1.0, 1.0],
        precipitation: None,
        fog_band: None,
        outgoing: None,
        wind: Wind {
            heading_degrees: 0.0,
            camera_relative: false,
            strength: 0.0,
        },
        clouds: [0.0; CloudKind::ALL.len()],
        closing: 0.0,
        wetness: 0.0,
        snow_cover: 0.0,
        dust: 0.0,
        light_tint: None,
        flash: 0.0,
    };

    /// How much weather shows, `0..=1`: the frame's share plus the
    /// outgoing condition's (1 through a switch).
    #[must_use]
    pub fn presence(&self) -> f32 {
        self.intensity + self.outgoing.map_or(0.0, |o| o.intensity)
    }

    /// The outgoing condition as a frame of its own (its particles,
    /// band and share; the shared light and wind), `None` outside a switch.
    #[must_use]
    pub fn outgoing_frame(&self) -> Option<Self> {
        self.outgoing.map(|o| Self {
            condition: Some(o.condition),
            intensity: o.intensity,
            precipitation: o.precipitation,
            fog_band: o.fog_band,
            outgoing: None,
            ..*self
        })
    }

    /// Each condition showing as a frame of its own: this one's,
    /// then the outgoing one's during a switch.
    pub fn layers(&self) -> impl Iterator<Item = Self> {
        let own = Self {
            outgoing: None,
            ..*self
        };
        std::iter::once(own).chain(self.outgoing_frame())
    }
}

/// The runtime state (GWToolbox's runtime globals: `active_condition`,
/// `weather_intensity`, `ambient_strength`, `active_wind_dir`,
/// `auto_climate`, `auto_timer`, `auto_climate_override`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// The condition fading in, or shown (it lags the prefs' pick by the
    /// fade).
    shown: Option<usize>,
    /// The condition fading out as [`Self::shown`]
    /// fades in (`None`: from clear); equal to it once the fade is done.
    from: Option<usize>,
    /// The fade's linear progress from `from` to `shown`, `0..=1`;
    /// `shown`'s share is its [`onset`], `from`'s the rest.
    progress: f32,
    /// The overcast (rides the fade; eases out where nothing shows).
    overcast: f32,
    /// The overcast colour, RGB 0..=1, kept after the condition ends (1013).
    overcast_tint: [f32; 3],
    /// [`WeatherFrame::clouds`] and [`WeatherFrame::closing`].
    clouds: (CloudFamilies, f32),
    /// The wind heading of `shown`, degrees.
    wind_heading: f32,
    /// The wind heading of `from`, degrees.
    from_heading: f32,
    /// The climate last rolled for (GWToolbox starts at Temperate, 239).
    auto_climate: Option<Climate>,
    /// Minutes to the next roll; negative = roll on the next tick.
    auto_timer: f32,
    /// `/climate <name>`: forced over the map's.
    climate_override: Option<Climate>,
    /// The map last ticked on, to clear the surfaces on a change.
    map_id: Option<u32>,
    /// The surfaces.
    cover: Cover,
    /// `/weather clear` ran ([`Self::clear_now`]); taken by the frame's owner.
    cleared: bool,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            shown: None,
            from: None,
            progress: 0.0,
            overcast: 0.0,
            overcast_tint: rgb(condition::DEFAULT_OVERCAST_TINT),
            clouds: ([0.0; CloudKind::ALL.len()], 0.0),
            wind_heading: 0.0,
            from_heading: 0.0,
            auto_climate: Some(Climate::Temperate),
            auto_timer: -1.0,
            climate_override: None,
            map_id: None,
            cover: Cover::DRY,
            cleared: false,
        }
    }
}

/// The kinds of cloud `condition` brings and how far it closes them.
fn brings(condition: Option<&Condition>) -> (CloudFamilies, f32) {
    let kind = condition.map(Condition::cloud_kind);
    let kinds = CloudKind::ALL.map(|k| if Some(k) == kind { 1.0 } else { 0.0 });
    (kinds, condition.map_or(0.0, |c| c.ambient))
}

impl Weather {
    /// The climate automatic weather follows: the forced one, else the map's.
    #[must_use]
    pub fn climate(&self, map: Option<&MapContext>) -> Option<Climate> {
        self.climate_override
            .or_else(|| map.and_then(|m| climate_for_map(m.map_id, m.area.as_ref())))
    }

    /// **OURS**, a dev start (`EDEN_WEATHER`, the headless shots): condition
    /// `index` already shown, faded fully in, the overcast at its `ambient`,
    /// so a held clock (`dt` 0) draws it settled. `None` when there is no
    /// such condition. The caller makes it the prefs' active, enabled one.
    #[must_use]
    pub fn settled(prefs: &WeatherPrefs, index: usize) -> Option<Self> {
        let c = prefs.conditions.get(index)?;
        // The surfaces settled too (a held clock never builds them):
        // the condition's deposit at its level, as a long fill would leave it.
        let mut cover = Cover::DRY;
        cover.advance(f32::MAX, c.deposit, c.deposit_level);
        Some(Self {
            shown: Some(index),
            from: Some(index),
            progress: 1.0,
            overcast: c.ambient,
            overcast_tint: rgb(c.overcast_tint),
            clouds: brings(Some(c)),
            cover,
            ..Self::default()
        })
    }

    /// The forced climate, if any.
    #[must_use]
    pub const fn forced_climate(&self) -> Option<Climate> {
        self.climate_override
    }

    /// The Options rows' forced climate (GWToolbox's
    /// tickbox, 1556-1557): a change rolls on the next tick, as `/climate`.
    pub fn set_forced(&mut self, climate: Option<Climate>) {
        if self.climate_override != climate {
            self.climate_override = climate;
            self.auto_timer = -1.0;
        }
    }

    /// One tick: automatic rolls, the cross-fade, the overcast easing, the
    /// surfaces; then the frame. Off ([`WeatherPrefs::enabled`] false):
    /// [`WeatherFrame::CLEAR`], and the state starts again from clear.
    pub fn tick(
        &mut self,
        prefs: &mut WeatherPrefs,
        input: &TickInput,
        rng: &mut impl WeatherRng,
    ) -> WeatherFrame {
        if !prefs.enabled {
            *self = Self {
                climate_override: self.climate_override,
                ..Self::default()
            };
            return WeatherFrame::CLEAR;
        }
        let dt = input.dt.max(0.0);
        self.update_auto(prefs, input, dt, rng);

        let map_id = input.map.map(|m| m.map_id);
        if map_id != self.map_id {
            self.map_id = map_id;
            self.cover = Cover::DRY;
        }

        let reset = !input.loaded;
        let desired = prefs
            .active
            .filter(|&i| prefs.conditions.get(i).is_some_and(|c| c.enabled));

        if reset {
            // 956, 984: a loading screen resets the fade; the pick waits at
            // zero and nothing fades out behind it. One draw a tick, so the
            // schedule's draws stay in step.
            self.from = None;
            self.shown = desired;
            self.progress = 0.0;
            if desired.is_some() {
                self.wind_heading = roll_heading(input, rng);
            }
        } else {
            self.fade(desired, dt, input, rng);
        }
        // Behind a loading screen the clouds are there at once.
        let step = if reset {
            1.0
        } else {
            dt.min(FADE_MAX_STEP) / CLOUD_SECONDS
        };
        self.move_clouds(desired.and_then(|i| prefs.conditions.get(i)), step);

        let [own, outgoing] = if reset {
            [None, None]
        } else {
            self.layers(prefs)
        };
        // The overcast rides the fade exactly, so the sky darkens
        // with the drops (GWToolbox eases it apart, at `dt·3`). Through
        // a switch it is both conditions' at their shares, their colours
        // weighted alike. With none shown (a loading screen) it eases out as
        // before.
        if let Some(first) = own {
            let shown = [Some(first), outgoing];
            let shade: f32 = shown
                .iter()
                .flatten()
                .map(|l| l.condition.ambient * l.share)
                .sum();
            let tint = shown.iter().flatten().fold([0.0; 3], |sum, l| {
                let w = l.condition.ambient * l.share;
                let c = rgb(l.condition.overcast_tint);
                [
                    c[0].mul_add(w, sum[0]),
                    c[1].mul_add(w, sum[1]),
                    c[2].mul_add(w, sum[2]),
                ]
            });
            self.overcast = shade;
            self.overcast_tint = if shade > 0.0 {
                tint.map(|c| c / shade)
            } else {
                rgb(first.condition.overcast_tint)
            };
        } else {
            self.overcast -= self.overcast * (dt * OVERCAST_RATE).clamp(0.0, 1.0);
        }

        // Switched off (no condition, no automatic
        // weather) the surfaces clear faster; rain falling, or wet ground,
        // melts the snow faster.
        let falling_rain: f32 = own
            .iter()
            .chain(&outgoing)
            .filter(|l| l.condition.deposit == Deposit::Water)
            .map(|l| l.condition.deposit_level * l.share)
            .sum();
        let decay = cover::Decay {
            cleared: prefs.active.is_none() && !prefs.auto_weather,
            rain: falling_rain.max(self.cover.wetness),
        };
        // Through a switch, both conditions' deposits at their
        // shares.
        let mut goals = [0.0_f32; 3];
        for l in own.iter().chain(&outgoing) {
            let slot = match l.condition.deposit {
                Deposit::Water => goals.get_mut(0),
                Deposit::Snow => goals.get_mut(1),
                Deposit::Dust => goals.get_mut(2),
                Deposit::None => None,
            };
            if let Some(goal) = slot {
                *goal = l.condition.deposit_level.mul_add(l.share, *goal);
            }
        }
        self.cover.advance_toward(dt, goals, decay);

        let frame = self.frame(own, outgoing);
        if reset {
            return WeatherFrame {
                clouds: WeatherFrame::CLEAR.clouds,
                closing: 0.0,
                ..frame
            };
        }
        frame
    }

    /// The clouds, moved toward those of `condition` by at most `step`.
    fn move_clouds(&mut self, condition: Option<&Condition>, step: f32) {
        let (kinds, closing) = brings(condition);
        let toward = |held: &mut f32, goal: f32| *held += (goal - *held).clamp(-step, step);
        for (held, goal) in self.clouds.0.iter_mut().zip(kinds) {
            toward(held, goal);
        }
        toward(&mut self.clouds.1, closing);
    }

    /// (OURS): one fade for a
    /// condition starting, ending and switching (A → B, a crossfade), on
    /// [`onset`] over [`FADE_SECONDS`], every channel at the same share and
    /// none jumping at either end (GWToolbox fades out, swaps below 0.02 and
    /// fades in, 976–987).
    /// - Settled and the pick differs: a fade starts from the shown
    ///   condition (or clear) to the pick, its heading rolled.
    /// - The pick goes back to the condition fading out, or moves on to a
    ///   third while less than half way: the fade turns back where it is
    ///   (smoothstep is symmetric, so nothing jumps); a third waits for it.
    /// - A step is at most [`FADE_MAX_STEP`] seconds.
    fn fade(
        &mut self,
        desired: Option<usize>,
        dt: f32,
        input: &TickInput,
        rng: &mut impl WeatherRng,
    ) {
        if !self.at_rest() && desired != self.shown && (desired == self.from || self.progress < 0.5)
        {
            std::mem::swap(&mut self.from, &mut self.shown);
            std::mem::swap(&mut self.from_heading, &mut self.wind_heading);
            self.progress = 1.0 - self.progress;
        }
        if !self.at_rest() {
            self.progress = (self.progress + dt.min(FADE_MAX_STEP) / FADE_SECONDS).min(1.0);
            if self.progress >= 1.0 {
                self.from = self.shown;
            }
        }
        if self.at_rest() && desired != self.shown {
            self.from = self.shown;
            self.from_heading = self.wind_heading;
            self.shown = desired;
            self.progress = 0.0;
            if desired.is_some() {
                self.wind_heading = roll_heading(input, rng);
            }
        }
    }

    /// No fade under way: the shown condition (or clear) alone.
    fn at_rest(&self) -> bool {
        self.from == self.shown
    }

    /// The conditions showing and their shares: the frame's own (fading in,
    /// settled, or fading out to clear), then the one fading out during a
    /// switch.
    fn layers<'a>(&self, prefs: &'a WeatherPrefs) -> [Option<Layer<'a>>; 2] {
        let settled = self.at_rest();
        let share = if settled { 1.0 } else { onset(self.progress) };
        let layer = |index: Option<usize>, share: f32, heading: f32| {
            let index = index?;
            prefs.conditions.get(index).map(|condition| Layer {
                index,
                condition,
                share,
                heading,
            })
        };
        let fading_in = layer(self.shown, share, self.wind_heading);
        let fading_out = if settled {
            None
        } else {
            layer(self.from, 1.0 - share, self.from_heading)
        };
        match fading_in {
            Some(_) => [fading_in, fading_out],
            None => [fading_out, None],
        }
    }

    /// `UpdateAutoWeather` (523–539): while on, roll when the climate changes
    /// (and on the first tick), then every `change_minutes` (random in the
    /// range); waits while no map is loaded.
    fn update_auto(
        &mut self,
        prefs: &mut WeatherPrefs,
        input: &TickInput,
        dt: f32,
        rng: &mut impl WeatherRng,
    ) {
        if !prefs.auto_weather || input.map.is_none() {
            return;
        }
        let climate = self.climate(input.map.as_ref());
        let (lo, hi) = prefs.change_minutes;
        if climate != self.auto_climate || self.auto_timer < 0.0 {
            self.auto_climate = climate;
            prefs.active = climate::roll(&prefs.climates, &prefs.conditions, climate, rng);
            self.auto_timer = rng.range(lo, hi);
            return;
        }
        self.auto_timer -= dt / 60.0;
        if self.auto_timer <= 0.0 {
            prefs.active = climate::roll(&prefs.climates, &prefs.conditions, climate, rng);
            self.auto_timer = rng.range(lo, hi);
        }
    }

    /// The frame for the conditions showing (none: nothing drawn, but the
    /// overcast and the surfaces still ease out). Through a switch
    /// the outgoing condition's particles and band ride along at its share;
    /// the light and the wind are both conditions' at their shares.
    fn frame(&self, own: Option<Layer<'_>>, outgoing: Option<Layer<'_>>) -> WeatherFrame {
        let wind = match (own, outgoing) {
            (Some(o), Some(f)) => Wind {
                heading_degrees: short_arc(f.heading, o.heading, o.share),
                camera_relative: if o.share >= 0.5 {
                    o.condition.wind_camera_relative
                } else {
                    f.condition.wind_camera_relative
                },
                strength: o.wind_strength() + f.wind_strength(),
            },
            (Some(o), None) => Wind {
                heading_degrees: o.heading,
                camera_relative: o.condition.wind_camera_relative,
                strength: o.wind_strength(),
            },
            (None, _) => WeatherFrame::CLEAR.wind,
        };
        // A dust condition's colour on the light, at the dust's shares.
        let dusts = || {
            own.iter()
                .chain(&outgoing)
                .filter(|l| l.condition.deposit == Deposit::Dust)
        };
        let light_tint = dusts().next().map(|first| {
            let amount: f32 = dusts().map(|l| l.share).sum();
            let sum = dusts().fold([0.0; 3], |sum, l| {
                let c = rgb(l.condition.tint);
                [
                    c[0].mul_add(l.share, sum[0]),
                    c[1].mul_add(l.share, sum[1]),
                    c[2].mul_add(l.share, sum[2]),
                ]
            });
            LightTint {
                rgb: if amount > 0.0 {
                    sum.map(|c| c / amount)
                } else {
                    rgb(first.condition.tint)
                },
                amount,
            }
        });
        WeatherFrame {
            condition: own.map(|l| l.index),
            intensity: own.map_or(0.0, |l| l.share),
            overcast: self.overcast,
            overcast_tint: self.overcast_tint,
            precipitation: own.and_then(|l| precipitation(l.condition, l.share)),
            fog_band: own.and_then(|l| fog_band(l.condition, l.share)),
            outgoing: outgoing.map(|l| Outgoing {
                condition: l.index,
                intensity: l.share,
                precipitation: precipitation(l.condition, l.share),
                fog_band: fog_band(l.condition, l.share),
            }),
            wind,
            clouds: self.clouds.0,
            closing: self.clouds.1,
            wetness: self.cover.wetness,
            snow_cover: self.cover.snow,
            dust: self.cover.dust,
            light_tint,
            flash: 0.0,
        }
    }

    /// `/weather <name> on|off` (1166–1176): one condition at a time;
    /// turning one on clears the rest; a disabled one is refused.
    ///
    /// # Errors
    ///
    /// [`WeatherError::NoCondition`], [`WeatherError::Disabled`].
    pub fn set_condition(
        prefs: &mut WeatherPrefs,
        index: usize,
        on: bool,
    ) -> Result<(), WeatherError> {
        let c = prefs
            .conditions
            .get(index)
            .ok_or(WeatherError::NoCondition)?;
        if on && !c.enabled {
            return Err(WeatherError::Disabled);
        }
        prefs.active = on.then_some(index);
        Ok(())
    }

    /// `/weather clear` (`ClearWeather`, 1123–1128): no condition; automatic
    /// weather stays on and rolls again on schedule.
    pub fn clear(prefs: &mut WeatherPrefs) {
        prefs.active = None;
    }

    /// `/weather clear` (OURS beyond `ClearWeather`, which only unsets the
    /// condition): the condition unset as [`Self::clear`], and everything it
    /// left at once: no fade, no overcast or its tint, dry ground, no snow
    /// cover or dust. Automatic weather stays on, as GWToolbox's; the frame's
    /// owner also drops what is still falling and sounding
    /// ([`Self::take_cleared`]).
    pub fn clear_now(&mut self, prefs: &mut WeatherPrefs) {
        Self::clear(prefs);
        *self = Self {
            auto_climate: self.auto_climate,
            auto_timer: self.auto_timer,
            climate_override: self.climate_override,
            map_id: self.map_id,
            cleared: true,
            ..Self::default()
        };
    }

    /// A new map's ground: nothing lies on it.
    pub const fn dry(&mut self) {
        self.cover = Cover::DRY;
    }

    /// Whether [`Self::clear_now`] ran since the last call.
    pub const fn take_cleared(&mut self) -> bool {
        std::mem::replace(&mut self.cleared, false)
    }

    /// `/weather off`, `/climate off` (`StopWeather`, 1113–1119):
    /// automatic weather off and no condition.
    pub fn stop(prefs: &mut WeatherPrefs) {
        prefs.auto_weather = false;
        prefs.active = None;
    }

    /// `/weather auto`, `/climate auto` (`EnableAutoWeatherFollowMap`,
    /// 1103–1109): automatic weather on, following the map, rolling now.
    pub fn follow_map(&mut self, prefs: &mut WeatherPrefs) {
        self.climate_override = None;
        prefs.auto_weather = true;
        self.auto_timer = -1.0;
    }

    /// `/climate <name>` (1206–1214): automatic weather on, forced to
    /// `climate`, rolling now.
    pub fn force_climate(&mut self, prefs: &mut WeatherPrefs, climate: Climate) {
        self.climate_override = Some(climate);
        prefs.auto_weather = true;
        self.auto_timer = -1.0;
    }
}

/// `0xAARRGGBB` as RGBA 0..=1, alpha × `alpha_scale`.
fn rgba(argb: u32, alpha_scale: f32) -> [f32; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    let unit = |v: u8| f32::from(v) / 255.0;
    [unit(r), unit(g), unit(b), unit(a) * alpha_scale]
}

/// `0xAARRGGBB`'s RGB, 0..=1.
fn rgb(argb: u32) -> [f32; 3] {
    let [r, g, b, _] = rgba(argb, 1.0);
    [r, g, b]
}

/// A condition showing, at its share of the fade.
#[derive(Clone, Copy, Debug)]
struct Layer<'a> {
    /// Its index in the prefs' list.
    index: usize,
    condition: &'a Condition,
    /// Its share, `0..=1`.
    share: f32,
    /// Its wind heading, degrees.
    heading: f32,
}

impl Layer<'_> {
    /// **OURS**: `sin(tilt)` × its share.
    fn wind_strength(&self) -> f32 {
        self.condition.wind_tilt.to_radians().sin() * self.share
    }
}

/// `c`'s falling particles at share `i` (none for a density of 0).
fn precipitation(c: &Condition, i: f32) -> Option<Precipitation> {
    (c.density > 0).then(|| Precipitation {
        kind: c.precip,
        density: f32::from(c.density) / 100.0 * i,
        count: c.drop_count(),
        drop_size: c.drop_size,
        fall_speed: c.fall_speed,
        tilt_degrees: c.wind_tilt,
        drift: c.effective_drift(),
        radius: c.spread_radius,
        column_height: c.column(),
        tint: rgba(c.tint, i),
        floor_decal: c.effective_decal(),
        decal_chance: c.splash_chance,
        center_on_camera: c.center_on_camera,
    })
}

/// `c`'s fog band at share `i` (none while its cloud cover is off).
fn fog_band(c: &Condition, i: f32) -> Option<FogBand> {
    c.cloud.is_on().then(|| FogBand {
        base: c.cloud.base,
        top: c.cloud.top,
        radius: c.cloud.radius,
        density: f32::from(c.cloud.density) / 100.0 * i,
        puffs: c.cloud_count(),
        puff_size: c.cloud.size,
        drift_speed: c.cloud.speed,
        tint: rgba(c.cloud.tint, i),
    })
}

/// A new condition's wind heading, degrees (986): within
/// [`AZIMUTH_SPREAD_DEGREES`] of the map's azimuth where it blows, else over
/// the full circle. One draw either way.
fn roll_heading(input: &TickInput, rng: &mut impl WeatherRng) -> f32 {
    match input.wind_azimuth {
        Some(azimuth) => (azimuth.to_degrees()
            + rng.range(-AZIMUTH_SPREAD_DEGREES, AZIMUTH_SPREAD_DEGREES))
        .rem_euclid(FULL_CIRCLE_DEGREES),
        None => rng.range(0.0, FULL_CIRCLE_DEGREES),
    }
}

/// The heading `t` of the way from `from` to `to` (degrees) along
/// the short arc, in `0..360`.
fn short_arc(from: f32, to: f32, t: f32) -> f32 {
    let half = FULL_CIRCLE_DEGREES / 2.0;
    let d = (to - from + FULL_CIRCLE_DEGREES + half).rem_euclid(FULL_CIRCLE_DEGREES) - half;
    d.mul_add(t, from).rem_euclid(FULL_CIRCLE_DEGREES)
}
