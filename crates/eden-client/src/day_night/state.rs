//! What the day looks like now: the sun or the moon, the clouds and the
//! northern lights, computed once a frame from the settings, the map and the
//! time ([`evaluate`]).
//!
//! Directions are **Z up** and point **to** the light, as in the source; the
//! game's own Z points down.
//!
//! Source: GWToolbox++ `Windows/GwForever/Environment.cpp` (MIT):
//! `EvaluateEnvironment` and all it calls.

use std::f32::consts::PI;

use super::climate::{
    Biome, Climate, MapProfile, Region, air_palette, aurora_chance, climate, day_profile,
    sky_palette,
};
use super::clock::{CLOUD_ORBIT, CloudTravel, Moment, current_hour, cycle_hours, narrow};
use super::settings::{AuroraMode, ClockMode, CloudFamilies, CloudKind, DaySettings};
use super::smoothstep;
use crate::lerp::lerp;

/// One degree in radians.
const DEGREE: f32 = PI / 180.0;
/// When the moon hands over to the sun, and the sun to the moon.
const SWAPS: [f32; 2] = [6.0, 20.0];
/// How long before and after a swap neither lights the ground, hours: the
/// travelling sun is too low for shadows by then.
const SWAP_DARK: f32 = 10.0 / 60.0;
/// How long the one fades before that, and the other comes in after it: as
/// the shadows of the travelling sun do.
const SWAP_FADE: f32 = 40.0 / 60.0;
/// How long one cloud forecast lasts, seconds.
const CLOUD_CELL_SECONDS: f64 = 900.0;
/// Bends the cloud layer down toward the horizon: a view ray meets it at
/// `1 / (z + CLOUD_PROJECTION)`.
pub const CLOUD_PROJECTION: f32 = 0.245;
/// How much faster the clouds go in the strongest wind of the weather, as a
/// share of their speed. Eden's own.
const WIND_SPEED: f32 = 1.5;

/// How dense the clouds are at one point of their pattern: the families in
/// the sky, then `u` and `v` in repeats of the cloud texture; `0..=1`.
pub type CloudMass<'a> = &'a dyn Fn(&CloudFamilies, f32, f32) -> f32;

/// What the weather does to the clouds. Eden's own; the source has no weather.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CloudWeather {
    /// How much of each cloud type it brings, by [`CloudKind::ALL`]; what is
    /// missing to 1 stays the forecast's.
    pub kinds: CloudFamilies,
    /// Its wind, `0..=1`.
    pub wind: f32,
}

impl CloudWeather {
    /// `forecast`, a number of the forecast's clouds, moved to the number
    /// `part` of the weather's kinds by their shares; the same without any.
    fn mix(kinds: &CloudFamilies, forecast: f32, part: fn(&CloudLayer) -> f32) -> f32 {
        let (mut left, mut brought) = (1.0, 0.0);
        for (kind, share) in CloudKind::ALL.into_iter().zip(kinds) {
            left -= share;
            brought += share * part(&cloud_layer(kind));
        }
        forecast * left + brought
    }
}

/// The state of the day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayState {
    /// Whether the hour, the sky and the haze change here. Without, only the
    /// light's direction and [`Self::sun_gain`] mean anything.
    pub cycle: bool,
    /// The map it is for.
    pub map_id: u32,
    /// Its region and biome, a forced region included.
    pub profile: MapProfile,
    /// The hour, `0..24`.
    pub hour: f32,
    /// How much it is dawn.
    pub dawn: f32,
    /// How much it is day.
    pub day: f32,
    /// How much it is dusk.
    pub dusk: f32,
    /// How much it is night.
    pub night: f32,
    /// Toward the sun, or the moon from 20 to 6; Z up, length 1.
    pub light_direction: [f32; 3],
    /// How much of it is in the sky: 0 while it is under the horizon, and
    /// for one placed by hand while the sun and the moon swap.
    pub light_visibility: f32,
    /// How much of it reaches the ground, the clouds not counted. It fades
    /// before the sun and the moon swap, and comes in after.
    pub light_share: f32,
    /// Strength of its shadows, for a light well over the horizon. Not less
    /// while the light fades: a shadow that goes first brightens the ground.
    pub shadow_gain: f32,
    /// How much of the sky is clouded.
    pub cloud_cover: f32,
    /// Fog of the hour.
    pub fog: f32,
    /// Wind.
    pub wind: f32,
    /// The cloud types in the sky.
    pub cloud_families: CloudFamilies,
    /// The density at which a cloud begins.
    pub cloud_cutoff: f32,
    /// One over the density range from no cloud to a full one.
    pub cloud_inverse_width: f32,
    /// How thick the clouds are.
    pub cloud_thickness: f32,
    /// How opaque a full cloud is.
    pub cloud_opacity: f32,
    /// Added to the clouds' brightness.
    pub cloud_light: f32,
    /// Size of the cloud pattern.
    pub cloud_scale: f32,
    /// How far the pattern has moved.
    pub cloud_offset: [f32; 2],
    /// Turns and stretches it: a 2x2 matrix by rows.
    pub cloud_frame: [f32; 4],
    /// How far the map takes its climate.
    pub climate_mix: f32,
    /// The map's sky is replaced ([`DaySettings::replace_sky`]).
    pub replaced: bool,
    /// How far the sky takes its region's colours; 0 over the map's own.
    pub sky_style: f32,
    /// Strength of the light shafts.
    pub ray_gain: f32,
    /// Strength of the sun through the clouds.
    pub sun_gain: f32,
    /// Strength of the moonlight.
    pub moon_gain: f32,
    /// How much of the moon the clouds let through.
    pub moon_transmission: f32,
    /// The moonlight before the clouds.
    pub moon_envelope: f32,
    /// Strength of the northern lights.
    pub aurora_gain: f32,
    /// Their shape tonight, `0..1`.
    pub aurora_seed: f32,
    /// Seconds within the hour, for what moves.
    pub seconds: f32,
}

impl Default for DayState {
    fn default() -> Self {
        Self {
            cycle: false,
            map_id: 0,
            profile: MapProfile::default(),
            hour: 13.0,
            dawn: 0.0,
            day: 1.0,
            dusk: 0.0,
            night: 0.0,
            light_direction: [0.0; 3],
            light_visibility: 0.0,
            light_share: 0.0,
            shadow_gain: 0.0,
            cloud_cover: 0.0,
            fog: 0.0,
            wind: 0.0,
            cloud_families: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            cloud_cutoff: 0.645,
            cloud_inverse_width: 5.2,
            cloud_thickness: 1.0,
            cloud_opacity: 1.0,
            cloud_light: 0.0,
            cloud_scale: 1.0,
            cloud_offset: [0.0; 2],
            cloud_frame: [1.0, 0.0, 0.0, 1.0],
            climate_mix: 0.0,
            replaced: false,
            sky_style: 0.0,
            ray_gain: 0.0,
            sun_gain: 0.0,
            moon_gain: 0.0,
            moon_transmission: 1.0,
            moon_envelope: 0.0,
            aurora_gain: 0.0,
            aurora_seed: 0.0,
            seconds: 0.0,
        }
    }
}

impl DayState {
    /// This state for what the sky draws while the weather brings `kinds` of
    /// clouds ([`CloudWeather::kinds`]): their look, at their shares. The
    /// pattern keeps its size, or it would zoom as they come. Not for the
    /// light, which the weather dims itself.
    ///
    /// Eden's own; the source has no weather.
    #[must_use]
    pub fn with_kinds(mut self, kinds: &CloudFamilies) -> Self {
        if kinds.iter().all(|&share| share <= 0.0) {
            return self;
        }
        let (cover, own) = (self.cloud_cover, self.cloud_families);
        let left = 1.0 - kinds.iter().sum::<f32>();
        for ((family, own), brought) in self.cloud_families.iter_mut().zip(own).zip(kinds) {
            *family = own * left + brought;
        }
        let mix = |own, part| CloudWeather::mix(kinds, own, part);
        self.cloud_opacity =
            mix(self.cloud_opacity / cover_opacity(cover), |l| l.opacity) * cover_opacity(cover);
        self.cloud_light = mix(self.cloud_light, |l| l.light);
        self.cloud_thickness = mix(self.cloud_thickness, |l| l.thickness);
        self.cloud_cutoff =
            mix(self.cloud_cutoff + cover_drop(cover), |l| l.base) - cover_drop(cover);
        self.cloud_inverse_width = 1.0 / mix(1.0 / self.cloud_inverse_width, |l| l.width);
        self
    }

    /// This state for what the sky draws while the weather is overcast by
    /// `overcast`: its clouds close at least that far, and the northern lights
    /// go with them. Not for the light, which the weather dims itself.
    ///
    /// Eden's own; the source has no weather.
    #[must_use]
    pub fn closed(mut self, overcast: f32) -> Self {
        let old = self.cloud_cover;
        if overcast > old {
            let cover = overcast.min(1.0);
            self.cloud_cover = cover;
            self.cloud_opacity *= cover_opacity(cover) / cover_opacity(old);
            self.cloud_cutoff -= cover_drop(cover) - cover_drop(old);
            self.aurora_gain *= cover_clearness(cover) / cover_clearness(old);
        }
        self
    }
}

/// How opaque `cover` makes the clouds, as a share of their type's opacity.
const fn cover_opacity(cover: f32) -> f32 {
    0.82 + 0.18 * cover
}

/// How far `cover` lowers the density at which a cloud begins.
const fn cover_drop(cover: f32) -> f32 {
    0.34 * cover
}

/// How much of the northern lights `cover` leaves.
fn cover_clearness(cover: f32) -> f32 {
    1.0 - 0.86 * smoothstep(0.25, 0.97, cover)
}

/// The state of the day on `map_id` at `moment`.
///
/// A map without a day ([`day_profile`], [`MapProfile::has_day`]) gets the sun
/// of 13:00 and nothing else; so does every map while the settings change
/// nothing ([`DaySettings::has_effect`]). `cloud_mass` is `None` until the
/// cloud textures are made: then no single cloud dims the light, the cloud
/// cover still does.
#[must_use]
pub fn evaluate(
    settings: &DaySettings,
    map_id: u32,
    moment: Moment,
    travel: &mut CloudTravel,
    cloud_mass: Option<CloudMass<'_>>,
) -> DayState {
    let mut state = DayState {
        map_id,
        profile: day_profile(map_id, settings.region),
        ..DayState::default()
    };
    if !settings.has_effect() || !state.profile.has_day() {
        evaluate_sun(settings, None, &mut state);
        state.sun_gain = state.light_visibility;
        return state;
    }

    state.cycle = true;
    state.hour = current_hour(settings, moment);
    state.seconds = narrow(moment.utc_seconds % 3600.0);
    state.climate_mix = settings.ambience.clamp(0.0, 1.0);
    state.replaced = settings.replace_sky;
    if state.replaced {
        state.sky_style =
            settings.sky_style.clamp(0.0, 1.0) * smoothstep(0.0, 0.5, state.climate_mix);
        let palette = sky_palette(state.profile, map_id);
        let (sin, cos) = (palette.azimuth * state.sky_style).sin_cos();
        let stretch = lerp(1.0, palette.stretch, state.sky_style);
        state.cloud_frame = [cos, -sin, sin * stretch, cos * stretch];
    }

    let climate = climate(state.profile, map_id);
    let own = moment.map_sun.filter(|_| settings.own_time());
    let over_horizon = evaluate_sun(settings, own, &mut state);
    evaluate_clouds(settings, &climate, moment.utc_seconds, travel, &mut state);
    // The map's own clouds do not grey its light.
    if !settings.clouds {
        state.cloud_cover = 0.0;
    }
    if over_horizon > 0.0 {
        evaluate_light(settings, &climate, cloud_mass, over_horizon, &mut state);
    }
    evaluate_aurora(settings, moment.utc_seconds, &mut state);
    state
}

/// Whether the moon is the light at `hour`.
fn is_night(hour: f32) -> bool {
    let [morning, evening] = SWAPS;
    !(morning..evening).contains(&hour)
}

/// What the swaps leave of the light on the ground at `hour`: 0 around one,
/// all of it 50 minutes away.
///
/// Eden's own. In the source the travelling sun goes out within 6 minutes,
/// and one placed by hand turns into the moon in one frame.
fn swap_share(hour: f32) -> f32 {
    let away = SWAPS.map(|swap| (hour - swap).abs());
    let nearest = away.into_iter().fold(f32::MAX, f32::min);
    smoothstep(SWAP_DARK, SWAP_DARK + SWAP_FADE, nearest)
}

/// How high the sun stands, degrees, `progress` (`0..=1`) of the way from 6:00
/// to 20:00.
pub(super) fn day_elevation(progress: f32) -> f32 {
    elevation(progress, 52.0)
}

/// The height of a light that climbs `height` degrees over 12.
fn elevation(progress: f32, height: f32) -> f32 {
    let arc = (PI * progress).sin().max(0.0);
    12.0 + height * arc - 13.6 * (1.0 - smoothstep(0.0, 0.44, arc))
}

/// The phases of the day and where the light stands: toward `own`, the map's
/// own sun at its own time, unless one is placed by hand. Returns how much of
/// it is over the horizon.
///
/// The source has the light of a map's own time from one direction on every
/// map; Eden has each map's own, which its shade is drawn from.
fn evaluate_sun(settings: &DaySettings, own: Option<[f32; 3]>, state: &mut DayState) -> f32 {
    let hour = state.hour;
    let evening = smoothstep(19.1, 21.5, hour);
    state.day = smoothstep(5.0, 8.0, hour) * (1.0 - smoothstep(17.5, 21.0, hour));
    state.night = (1.0 - smoothstep(4.8, 6.6, hour)) + evening;
    state.dawn = smoothstep(4.8, 6.1, hour) * (1.0 - smoothstep(6.1, 9.3, hour));
    state.dusk = smoothstep(16.1, 19.1, hour) * (1.0 - evening);

    let toward = |azimuth: f32, height: f32| {
        let (sin, cos) = (azimuth * DEGREE).sin_cos();
        let (up, level) = (height * DEGREE).sin_cos();
        ([cos * level, sin * level, up], height)
    };
    let (direction, height) = match own {
        _ if settings.place_sun => toward(settings.sun_azimuth, settings.sun_elevation),
        Some([x, y, up]) => ([x, y, up], up.clamp(-1.0, 1.0).asin() / DEGREE),
        None => {
            let (progress, climb) = if hour < 6.0 {
                ((hour + 4.0) / 10.0, 33.0)
            } else if hour >= 20.0 {
                ((hour - 20.0) / 10.0, 33.0)
            } else {
                ((hour - 6.0) / 14.0, 52.0)
            };
            toward(83.0 + 160.0 * progress, elevation(progress, climb))
        }
    };
    let over_horizon = smoothstep(-1.6, -0.55, height);
    // The map's own sun does not hand over to a moon.
    let swap = if own.is_some() { 1.0 } else { swap_share(hour) };
    state.light_share = over_horizon * swap;
    // One placed by hand does not set.
    state.light_visibility = if settings.place_sun {
        state.light_share
    } else {
        over_horizon
    };
    state.light_direction = direction;
    over_horizon
}

/// How one cloud type looks.
struct CloudLayer {
    opacity: f32,
    light: f32,
    scale: f32,
    speed: f32,
    base: f32,
    width: f32,
    thickness: f32,
}

/// The look of `kind`.
const fn cloud_layer(kind: CloudKind) -> CloudLayer {
    let [opacity, light, scale, speed, base, width, thickness] = match kind {
        CloudKind::Cumulus => [1.03, 0.01, 1.34, 1.18, 0.63, 0.186, 1.0],
        CloudKind::Cirrus => [0.71, 0.17, 1.05, 0.70, 0.57, 0.325, 0.08],
        CloudKind::Stratus => [1.08, -0.08, 1.12, 1.42, 0.55, 0.240, 0.35],
        CloudKind::Altocumulus => [0.99, 0.04, 1.26, 1.06, 0.64, 0.190, 0.76],
        CloudKind::Lenticular => [1.00, 0.05, 1.15, 0.65, 0.62, 0.209, 0.52],
        CloudKind::Cumulonimbus => [1.11, -0.19, 1.06, 1.39, 0.64, 0.173, 1.0],
        CloudKind::Altostratus => [0.88, 0.02, 0.94, 0.88, 0.51, 0.368, 0.14],
    };
    CloudLayer {
        opacity,
        light,
        scale,
        speed,
        base,
        width,
        thickness,
    }
}

/// Scatters `value` over all 32 bits.
fn mix_bits(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^ (value >> 16)
}

/// The cloud type of forecast `cell`.
fn forecast(biome: Biome, cell: u32, front: Region) -> CloudKind {
    let salt = (front as u32).wrapping_add(11).wrapping_mul(0x7F4A_7C15);
    let roll = mix_bits(cell ^ salt) % 100;
    match biome {
        Biome::Volcanic => CloudKind::Cumulonimbus,
        Biome::Snow => match roll {
            0..32 => CloudKind::Altostratus,
            32..53 => CloudKind::Lenticular,
            53..73 => CloudKind::Altocumulus,
            73..88 => CloudKind::Cirrus,
            _ => CloudKind::Stratus,
        },
        Biome::Desert if roll < 55 => CloudKind::Altocumulus,
        Biome::Desert => CloudKind::Cirrus,
        Biome::Jungle => match roll {
            0..46 => CloudKind::Cumulus,
            46..78 => CloudKind::Cumulonimbus,
            _ => CloudKind::Altocumulus,
        },
        Biome::Urban if roll < 50 => CloudKind::Stratus,
        Biome::Coast if roll < 62 => CloudKind::Cumulus,
        Biome::Urban | Biome::Coast => CloudKind::Altocumulus,
        _ => match roll {
            0..58 => CloudKind::Cumulus,
            58..85 => CloudKind::Altocumulus,
            _ => CloudKind::Stratus,
        },
    }
}

/// The clouds: the forecast of this cell, faded in from the last one's over
/// its first 14 %, and how far the wind has carried them.
fn evaluate_clouds(
    settings: &DaySettings,
    climate: &Climate,
    utc_seconds: f64,
    travel: &mut CloudTravel,
    state: &mut DayState,
) {
    let front = utc_seconds / CLOUD_CELL_SECONDS;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "quarter hours since 1970 fit 32 bits; a time before it reads as 0"
    )]
    let cell = front.floor() as u32;
    let blend = smoothstep(0.0, 0.14, narrow(front - front.floor()));
    let mix = state.climate_mix;
    let humidity = lerp(0.65, climate.mist, mix);
    let gusts = lerp(1.0, climate.wind, mix);
    state.cloud_cover = (0.45 * lerp(1.0, climate.cloud_coverage, mix)).clamp(0.0, 1.0);
    if settings.haze {
        state.fog = (humidity * (0.52 * state.dawn + 0.12 * state.night)).clamp(0.0, 1.0);
    }
    state.wind = (0.3 * gusts).clamp(0.0, 1.0);

    let biome = state.profile.biome;
    let kind_of = |cell| {
        settings
            .cloud_kind
            .unwrap_or_else(|| forecast(biome, cell, climate.weather_front))
    };
    let from = kind_of(cell.wrapping_sub(1));
    let to = kind_of(cell);
    state.cloud_families = CloudKind::ALL.map(|kind| {
        let leaving = if kind == from { 1.0 - blend } else { 0.0 };
        let coming = if kind == to { blend } else { 0.0 };
        leaving + coming
    });

    let (old, new) = (cloud_layer(from), cloud_layer(to));
    let layer = |part: fn(&CloudLayer) -> f32| lerp(part(&old), part(&new), blend);
    state.cloud_opacity = layer(|l| l.opacity) * cover_opacity(state.cloud_cover);
    state.cloud_light = layer(|l| l.light);
    state.cloud_thickness = layer(|l| l.thickness);
    state.cloud_cutoff = layer(|l| l.base) - cover_drop(state.cloud_cover);
    state.cloud_inverse_width = 1.0 / layer(|l| l.width);
    state.cloud_scale = lerp(1.0, climate.cloud_scale, mix) * layer(|l| l.scale);

    let weather = travel.weather;
    let mut speed = layer(|l| l.speed);
    if settings.cloud_kind.is_none() {
        speed = CloudWeather::mix(&weather.kinds, speed, |l| l.speed);
    }
    let rate = settings.cloud_speed
        * gusts
        * speed
        * (0.96 + 1.27 * state.wind)
        * (1.0 + WIND_SPEED * weather.wind);
    let radius = CLOUD_ORBIT / (2.0 * PI);
    let (sin, cos) = (travel.advance(utc_seconds, rate) / radius).sin_cos();
    let (dx, dy) = (sin * radius, (1.0 - cos) * radius);
    state.cloud_offset = [0.004 * dx - 0.0015 * dy, 0.0015 * dx + 0.004 * dy];
}

/// How much of the light the clouds let through: five samples of the clouds
/// in front of it, and the cloud cover.
fn light_through_clouds(state: &DayState, cloud_mass: Option<CloudMass<'_>>) -> f32 {
    let [toward_x, toward_y, up] = state.light_direction;
    let height = up.max(0.0);
    let projection = state.cloud_scale / (height + CLOUD_PROJECTION);
    let [offset_x, offset_y] = state.cloud_offset;
    let x = 1.83 * projection * toward_x + offset_x;
    let y = 1.83 * projection * toward_y + offset_y;
    let [xx, xy, yx, yy] = state.cloud_frame;
    let opacity_at = |dx: f32, dy: f32| {
        let (px, py) = (x + dx, y + dy);
        cloud_mass.map_or(0.0, |mass| {
            let across = xx * px + xy * py;
            let along = yx * px + yy * py;
            let mass = mass(&state.cloud_families, across * 0.125, along * 0.125);
            let depth = (mass - state.cloud_cutoff) * state.cloud_inverse_width;
            (smoothstep(0.0, 1.0, depth) * state.cloud_opacity).clamp(0.0, 1.0)
        })
    };
    let radius = 0.027 * projection;
    let around = opacity_at(radius, 0.0)
        + opacity_at(-radius, 0.0)
        + opacity_at(0.0, radius)
        + opacity_at(0.0, -radius);
    let opacity = 0.5 * opacity_at(0.0, 0.0) + 0.125 * around;
    (1.0 - 0.84 * opacity * smoothstep(0.003, 0.128, height))
        * (1.0 - 0.73 * smoothstep(0.12, 0.9, state.cloud_cover))
}

/// The strength of the sun or the moon, `over_horizon`, and of its rays.
fn evaluate_light(
    settings: &DaySettings,
    climate: &Climate,
    cloud_mass: Option<CloudMass<'_>>,
    over_horizon: f32,
    state: &mut DayState,
) {
    let share = state.light_share;
    let transmission = if settings.clouds {
        light_through_clouds(state, cloud_mass)
    } else {
        1.0
    };
    let shafts = air_palette(climate.air).shafts * climate.rays;
    let rays = lerp(1.0, shafts, state.climate_mix);
    if !is_night(state.hour) {
        let low_sun = state.dawn.max(state.dusk);
        let clear = transmission * (1.0 - 0.5 * state.fog);
        state.shadow_gain = over_horizon * clear;
        state.sun_gain = share * clear;
        state.ray_gain = settings.sun_rays
            * rays
            * share
            * (0.37 + 0.63 * low_sun)
            * transmission
            * (0.85 + 0.28 * state.fog);
        return;
    }
    if !settings.moonlight {
        return;
    }
    let [_, _, up] = state.light_direction;
    let height = state.night * (0.55 + 0.45 * smoothstep(0.17, 0.71, up));
    let envelope = share * height;
    state.moon_envelope = state.light_visibility * height * (settings.moon_strength * 2.0).min(1.0);
    state.moon_transmission = (transmission * (1.0 - 0.38 * state.fog)).clamp(0.0, 1.0);
    state.moon_gain = (settings.moon_strength * envelope * state.moon_transmission).clamp(0.0, 1.0);
    // The moon's shadows take away the moonlight alone, which is as faint as
    // `moon_gain` already; the source darkens the whole pixel by .55 of that.
    state.shadow_gain = if settings.moon_strength > 0.0 {
        1.0
    } else {
        0.0
    };
    state.ray_gain = settings.moon_rays * rays * state.moon_gain * (0.76 + 0.36 * state.fog);
}

/// The northern lights: one roll for each night, which begins at noon.
fn evaluate_aurora(settings: &DaySettings, utc_seconds: f64, state: &mut DayState) {
    let chance = aurora_chance(state.map_id);
    let possible = match settings.aurora_mode {
        AuroraMode::Automatic => chance > 0,
        AuroraMode::Always => true,
        AuroraMode::Never => false,
    };
    if !possible || state.night <= 0.3 {
        return;
    }
    let hours = if settings.clock_mode == ClockMode::Cycle {
        cycle_hours(settings, utc_seconds)
    } else {
        utc_seconds / 3600.0
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "only the low 32 bits of the day's number go into the hash"
    )]
    let night = ((hours - 12.0) / 24.0).floor() as i64 as u32;
    let seed = mix_bits(night ^ 0x62A7_12B5);
    if settings.aurora_mode == AuroraMode::Automatic && seed % 100 >= chance {
        return;
    }
    let clarity = cover_clearness(state.cloud_cover) * (1.0 - 0.83 * state.fog);
    state.aurora_gain = settings.aurora_strength * smoothstep(0.3, 0.985, state.night) * clarity;
    #[allow(clippy::cast_precision_loss, reason = "16 bits fit an f32 exactly")]
    let shape = ((seed >> 9) & 0xFFFF) as f32;
    state.aurora_seed = shape / 65536.0;
}

#[cfg(test)]
mod tests;
