//! Weather state tests: exact, with scripted draws.

#![allow(clippy::float_cmp, reason = "exact literals from scripted draws")]

use std::collections::VecDeque;

use super::climate::{self, KIND_DUNGEON, MapArea, map, region};
use super::cover::{self, Cover};
use super::{
    Climate, Deposit, Lcg, MapContext, Precip, TickInput, Weather, WeatherError, WeatherFrame,
    WeatherPrefs, WeatherRng, WeatherRows,
};

/// Draws from a script of unit fractions; panics when a tick draws more than
/// the test expects (the draw count is part of GWToolbox's schedule).
struct Scripted(VecDeque<f32>);

impl Scripted {
    fn new(units: &[f32]) -> Self {
        Self(units.iter().copied().collect())
    }
}

impl WeatherRng for Scripted {
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = self.0.pop_front().expect("an unscripted draw");
        lo + u * (hi - lo)
    }
}

const HEAVY_RAIN: usize = 0;
const LIGHT_RAIN: usize = 1;
const SNOW: usize = 2;
const FOG: usize = 4;

/// A Temperate map (Kryta, region 0) with display info.
fn kryta() -> MapContext {
    MapContext {
        map_id: 28,
        area: Some(MapArea {
            region: 0,
            kind: 2,
            flags: 0,
            thumbnail: 1,
            name_id: 1,
            x: 1,
            y: 1,
        }),
    }
}

fn input(dt: f32, map: MapContext) -> TickInput {
    TickInput {
        dt,
        map: Some(map),
        loaded: true,
        wind_azimuth: None,
    }
}

/// Shared wind: on a map that blows, a new condition's heading
/// is rolled within 45 degrees of the map's azimuth (here 90: north), wrapped
/// into 0..360; on a still map, over the full circle, as before. One draw
/// either way.
///
/// Fails when the roll ignores `wind_azimuth`.
#[test]
#[allow(clippy::float_cmp, reason = "scripted draws, exact binary fractions")]
fn a_new_conditions_heading_is_rolled_near_the_maps_azimuth() {
    let start = |azimuth: Option<f32>, draw: f32| {
        let mut prefs = on();
        Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
        let mut w = Weather::default();
        let mut rng = Scripted::new(&[draw]);
        let tick = TickInput {
            wind_azimuth: azimuth,
            ..input(0.1, kryta())
        };
        let f = w.tick(&mut prefs, &tick, &mut rng);
        assert!(rng.0.is_empty(), "one draw");
        f.wind.heading_degrees
    };
    let north = Some(std::f32::consts::FRAC_PI_2);
    assert_eq!(start(north, 0.0), 45.0);
    assert_eq!(start(north, 1.0), 135.0);
    assert_eq!(start(Some(0.0), 0.0), 315.0, "wrapped into 0..360");
    assert_eq!(start(None, 0.5), 180.0, "a still map: the full circle");
}

fn on() -> WeatherPrefs {
    WeatherPrefs {
        enabled: true,
        ..WeatherPrefs::default()
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// GWToolbox's `frand` from its seed: the first three unit draws, computed
/// outside Rust (Python, the same LCG).
#[test]
fn the_lcg_is_gwtoolbox_frand() {
    let mut rng = Lcg::default();
    for want in [0.124_748_42, 0.140_899_55, 0.060_201_71] {
        assert!(close(rng.range(0.0, 1.0), want));
    }
}

/// GWToolbox's defaults: off, automatic weather off, 2–5 minutes, Fog and
/// Sandstorm disabled, the seven presets in order.
#[test]
fn the_defaults_are_gwtoolbox_s() {
    let p = WeatherPrefs::default();
    assert!(!p.enabled && !p.auto_weather);
    assert_eq!(p.change_minutes, (2.0, 5.0));
    let names: Vec<_> = p.conditions.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Heavy Rain",
            "Light Rain",
            "Snow",
            "Ashfall",
            "Fog",
            "Sandstorm",
            "Blizzard"
        ]
    );
    let disabled: Vec<_> = p
        .conditions
        .iter()
        .filter(|c| !c.enabled)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(disabled, ["Fog", "Sandstorm"]);
    assert_eq!(p.conditions[SNOW].precip, Precip::Snow);
    assert_eq!(p.find("heavy rain"), Some(HEAVY_RAIN));
}

/// `RerollAutoWeather`: each weight is a chance per roll (the draw is
/// `[0, max(Σw, 1))`), the rest is clear, a disabled condition rolls clear;
/// past Σw = 1 the draw widens to Σw.
///
/// Fails when the draw is over `[0, Σw)`.
#[test]
fn a_roll_picks_by_weight_and_the_rest_is_clear() {
    let p = WeatherPrefs::default();
    let roll = |u: f32, profiles: &[climate::ClimateProfile]| {
        climate::roll(
            profiles,
            &p.conditions,
            Some(Climate::Temperate),
            &mut Scripted::new(&[u]),
        )
    };
    // Temperate: Light Rain 0.01, Heavy Rain 0.005, Fog 0.002.
    assert_eq!(roll(0.005, &p.climates), Some(LIGHT_RAIN));
    assert_eq!(roll(0.0125, &p.climates), Some(HEAVY_RAIN));
    assert_eq!(roll(0.016, &p.climates), None, "Fog is disabled: clear");
    assert_eq!(roll(0.5, &p.climates), None, "98.3 % clear");

    let heavy = vec![climate::ClimateProfile {
        climate: Climate::Temperate,
        entries: vec![
            climate::ClimateEntry {
                condition: "Heavy Rain".to_owned(),
                weight: 0.8,
            },
            climate::ClimateEntry {
                condition: "Snow".to_owned(),
                weight: 0.6,
            },
        ],
    }];
    assert_eq!(roll(0.5, &heavy), Some(HEAVY_RAIN), "0.5 × 1.4 = 0.7 < 0.8");
    assert_eq!(roll(0.9, &heavy), Some(SNOW), "1.26 − 0.8 = 0.46 < 0.6");
    let no_table = climate::roll(&p.climates, &p.conditions, None, &mut Scripted::new(&[]));
    assert_eq!(no_table, None, "no climate: nothing drawn");
}

/// `UpdateAutoWeather`'s cadence: a roll on the first tick, then the timer
/// counts **minutes** down by `dt / 60`; a climate change rolls at once.
///
/// Fails when the timer counts down by `dt` (seconds as minutes).
#[test]
fn automatic_weather_rolls_at_start_on_schedule_and_on_a_climate_change() {
    let mut prefs = WeatherPrefs {
        auto_weather: true,
        ..on()
    };
    let mut w = Weather::default();
    // Tick 1: roll (0.5 → clear), timer 2 + 0 × 3 = 2 minutes.
    let mut rng = Scripted::new(&[0.5, 0.0]);
    w.tick(&mut prefs, &input(0.1, kryta()), &mut rng);
    assert_eq!(prefs.active, None);
    // Two 60 s ticks: the first leaves 1 minute, no draw.
    w.tick(&mut prefs, &input(60.0, kryta()), &mut Scripted::new(&[]));
    // The second reaches 0: roll (0.005 → Light Rain), timer 5 minutes, and
    // the cross-fade swaps it in at once (intensity 0): a wind draw.
    let mut rng = Scripted::new(&[0.005, 1.0, 0.25]);
    let f = w.tick(&mut prefs, &input(60.0, kryta()), &mut rng);
    assert_eq!(prefs.active, Some(LIGHT_RAIN));
    assert_eq!(f.condition, Some(LIGHT_RAIN));
    assert_eq!(f.wind.heading_degrees, 90.0);
    assert!(rng.0.is_empty());

    // A Shiverpeaks map: Mountainous, rolled now (0.01 → Snow) though the
    // timer has 5 minutes left; Light Rain never faded in (intensity 0), so
    // Snow swaps in on the same tick (a wind draw).
    let mut peaks = kryta();
    peaks.area = peaks.area.map(|a| MapArea {
        region: region::NORTHERN_SHIVERPEAKS,
        ..a
    });
    let mut rng = Scripted::new(&[0.01, 0.0, 0.0]);
    let f = w.tick(&mut prefs, &input(0.1, peaks), &mut rng);
    assert_eq!(prefs.active, Some(SNOW));
    assert_eq!(f.condition, Some(SNOW));
    assert!(rng.0.is_empty());
}

/// The cross-fade. The fade is [`super::onset`] of a linear
/// progress (`dt / FADE_SECONDS` a tick), and the overcast rides it exactly
/// (`ambient × intensity`). A change crossfades (GWToolbox's
/// `SyncWeather` 976–987 faded out and swapped below 0.02): the new
/// condition starts at 0 with the old one handed on at 1, on the same curve.
///
/// Fails when the intensity jumps to the target.
#[test]
fn a_change_crossfades_on_the_onset_curve() {
    use super::{FADE_SECONDS, onset};
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::default();
    let dt = 0.1;
    let step = dt / FADE_SECONDS;
    let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[0.25]));
    assert_eq!(
        (f.condition, f.intensity, f.overcast),
        (Some(HEAVY_RAIN), 0.0, 0.0)
    );
    let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
    assert!(close(f.intensity, onset(step)));
    let ambient = prefs.conditions[HEAVY_RAIN].ambient;
    assert!(
        close(f.overcast, ambient * onset(step)),
        "ambient × intensity"
    );
    let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
    assert!(close(f.intensity, onset(2.0 * step)));
    let rain = f.precipitation.expect("heavy rain falls");
    assert!(close(rain.density, 0.7 * onset(2.0 * step)));
    assert_eq!(
        rain.count,
        super::Condition::drop_count(&prefs.conditions[HEAVY_RAIN])
    );
    assert!(f.fog_band.is_some(), "its cloud band");
    for _ in 0..40 {
        w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
    }

    // Snow is picked: it starts at 0 (its heading rolled), Heavy Rain handed
    // on at 1; then a step a tick on the curve, the shares adding up to 1.
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[0.5]));
    assert_eq!((f.condition, f.intensity), (Some(SNOW), 0.0));
    let out = f.outgoing.expect("Heavy Rain fading out");
    assert_eq!((out.condition, out.intensity), (HEAVY_RAIN, 1.0));
    assert_eq!(f.precipitation.map(|p| p.kind), Some(Precip::Snow));
    for k in 1..20 {
        let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
        #[allow(clippy::cast_precision_loss, reason = "k below 20")]
        let level = onset(k as f32 * step);
        assert_eq!(f.condition, Some(SNOW));
        assert!(close(f.intensity, level), "{} vs {level}", f.intensity);
        let out = f.outgoing.expect("Heavy Rain fading out");
        assert!(close(out.intensity, 1.0 - level));
    }
    let f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
    assert_eq!(
        (f.condition, f.intensity, f.outgoing),
        (Some(SNOW), 1.0, None)
    );
    assert_eq!(f.wind.heading_degrees, 180.0);
}

/// A loading screen resets the fade to clear (956, 984).
#[test]
fn a_loading_screen_resets_the_fade() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::default();
    for draws in [&[0.0][..], &[], &[]] {
        w.tick(&mut prefs, &input(0.1, kryta()), &mut Scripted::new(draws));
    }
    let loading = TickInput {
        loaded: false,
        ..input(0.1, kryta())
    };
    let f = w.tick(&mut prefs, &loading, &mut Scripted::new(&[0.0]));
    assert_eq!(f.intensity, 0.0);
    assert!(f.precipitation.is_none());
}

/// The surfaces (OURS): wetness builds on an ease-in (a quarter at half the
/// fill time, full at the fill time) and dries by half every
/// `WET_HALF_LIFE_SECONDS`; snow stops at its level; the other kinds decay
/// meanwhile.
///
/// Fails without the cap at the target, or with a linear fill.
#[test]
fn surfaces_build_to_the_target_and_decay_by_half_lives() {
    let mut c = Cover::DRY;
    let half = cover::WET_FILL_SECONDS / 2.0;
    c.advance(half, Deposit::Water, 1.0);
    assert!(close(c.wetness, 0.25), "{}", c.wetness);
    c.advance(half, Deposit::Water, 1.0);
    assert!(close(c.wetness, 1.0));
    c.advance(cover::WET_HALF_LIFE_SECONDS, Deposit::None, 0.0);
    assert!(close(c.wetness, 0.5));
    c.advance(cover::WET_HALF_LIFE_SECONDS, Deposit::None, 0.0);
    assert!(close(c.wetness, 0.25));

    let mut c = Cover::DRY;
    c.advance(cover::SNOW_FILL_SECONDS, Deposit::Snow, 0.6);
    assert!(close(c.snow, 0.6), "capped at the target, not 1.0");
    c.advance(cover::SNOW_HALF_LIFE_SECONDS, Deposit::Dust, 1.0);
    assert!(close(c.snow, 0.3), "melting while the dust builds");
    assert!(close(c.dust, 1.0));
    // Damp from fog (0.1) dries toward 0.1, not 0, while the fog stays.
    let mut c = Cover {
        wetness: 0.9,
        ..Cover::DRY
    };
    c.advance(cover::WET_HALF_LIFE_SECONDS, Deposit::Water, 0.1);
    assert!(close(c.wetness, 0.5));
}

/// Through a tick: heavy rain wets the ground, a map change dries it.
#[test]
fn rain_wets_the_ground_and_a_new_map_starts_dry() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::default();
    w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[0.0]));
    let mut f = WeatherFrame::CLEAR;
    for _ in 0..200 {
        f = w.tick(&mut prefs, &input(0.5, kryta()), &mut Scripted::new(&[]));
    }
    assert!(f.wetness > 0.9, "{}", f.wetness);
    assert_eq!((f.snow_cover, f.dust), (0.0, 0.0));
    let other = MapContext {
        map_id: 29,
        ..kryta()
    };
    let f = w.tick(&mut prefs, &input(0.0, other), &mut Scripted::new(&[]));
    assert_eq!(f.wetness, 0.0);
}

/// Off = a neutral frame (no overcast, no wetness, no precipitation), and the
/// state starts again from clear.
///
/// Fails when the master switch is ignored.
#[test]
fn off_is_a_neutral_frame() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::default();
    w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[0.0]));
    for _ in 0..40 {
        w.tick(&mut prefs, &input(0.5, kryta()), &mut Scripted::new(&[]));
    }
    prefs.enabled = false;
    let f = w.tick(&mut prefs, &input(0.5, kryta()), &mut Scripted::new(&[]));
    assert_eq!(f, WeatherFrame::CLEAR);
    assert_eq!((f.overcast, f.wetness), (0.0, 0.0));
    assert!(f.precipitation.is_none());
    prefs.enabled = true;
    let f = w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[0.0]));
    assert_eq!((f.intensity, f.wetness), (0.0, 0.0), "from clear again");
}

/// The Options rows reach the prefs: the switches, the gap in minutes, Fog
/// and Sandstorm enabled; the defaults are GWToolbox's.
///
/// Fails when `fog` applies to Sandstorm too.
#[test]
fn the_options_rows_reach_the_prefs() {
    let mut p = WeatherPrefs::default();
    p.apply_rows(&WeatherRows::default());
    assert_eq!(p, WeatherPrefs::default(), "default rows = default prefs");
    p.apply_rows(&WeatherRows {
        enabled: true,
        auto_weather: true,
        change_minutes: (7, 3),
        fog: false,
        sandstorm: true,
        volumetric: true,
        hide_map_own: false,
        ..WeatherRows::default()
    });
    assert!(p.volumetric, "the volumetric row reaches the prefs");
    assert!(!p.hide_map_own, "and the map's own weather's");
    assert!(p.enabled && p.auto_weather);
    assert_eq!(p.change_minutes, (7.0, 7.0), "max raised to min");
    assert!(!p.conditions[FOG].enabled);
    assert!(p.conditions[p.find(super::SANDSTORM).expect("preset")].enabled);
}

/// `ClimateForMap`: the overrides first, then no weather without display
/// info off the world map, in a dungeon, and in the sky-less regions.
///
/// Fails when the Fissure of Woe maps to Temperate.
#[test]
fn the_climate_of_a_map() {
    let a = |region, kind| MapArea {
        region,
        kind,
        thumbnail: 1,
        name_id: 1,
        x: 1,
        ..MapArea::default()
    };
    let c = |id, area: MapArea| climate::climate_for_map(id, Some(&area));
    assert_eq!(c(map::DRY_TOP, a(0, 2)), Some(Climate::Arid));
    assert_eq!(c(map::THE_DEEP, a(0, 2)), None);
    assert_eq!(c(1, a(region::FISSURE_OF_WOE, 2)), Some(Climate::Volcanic));
    assert_eq!(
        c(1, a(region::FAR_SHIVERPEAKS, 2)),
        Some(Climate::Mountainous)
    );
    assert_eq!(c(1, a(region::ISTAN, 2)), Some(Climate::Desertous));
    assert_eq!(c(1, a(region::VAABI, 2)), Some(Climate::Arid));
    assert_eq!(c(1, a(region::KURZICK, 2)), Some(Climate::Tropical));
    assert_eq!(c(1, a(region::DEPTHS_OF_TYRIA, 2)), None);
    assert_eq!(c(1, a(0, KIND_DUNGEON)), None);
    assert_eq!(c(1, a(0, 2)), Some(Climate::Temperate));
    let hidden = MapArea {
        thumbnail: 0,
        flags: climate::FLAG_NOT_ON_WORLD_MAP,
        ..a(0, 2)
    };
    assert_eq!(c(1, hidden), None);
    assert_eq!(climate::climate_for_map(1, None), None);
    assert_eq!(
        Climate::from_name("mountainous"),
        Some(Climate::Mountainous)
    );
}

/// `/weather` and `/climate`: one condition, a disabled one refused, clear
/// keeps automatic weather, stop ends it, forcing a climate rolls it now.
#[test]
fn the_commands() {
    let mut prefs = on();
    assert_eq!(
        Weather::set_condition(&mut prefs, FOG, true),
        Err(WeatherError::Disabled)
    );
    assert_eq!(
        Weather::set_condition(&mut prefs, 99, true),
        Err(WeatherError::NoCondition)
    );
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    Weather::set_condition(&mut prefs, LIGHT_RAIN, true).expect("enabled");
    assert_eq!(prefs.active, Some(LIGHT_RAIN), "one at a time");
    let mut w = Weather::default();
    w.force_climate(&mut prefs, Climate::Volcanic);
    assert!(prefs.auto_weather);
    // Rolled now for Volcanic (0.01 → Ashfall), whatever the map's climate.
    w.tick(
        &mut prefs,
        &input(0.1, kryta()),
        &mut Scripted::new(&[0.01, 0.0, 0.0]),
    );
    assert_eq!(prefs.active, Some(3));
    Weather::clear(&mut prefs);
    assert!(prefs.auto_weather && prefs.active.is_none());
    Weather::stop(&mut prefs);
    assert!(!prefs.auto_weather);
    w.follow_map(&mut prefs);
    assert_eq!(w.forced_climate(), None);

    // `OnSettingsLoaded`: a disabled active condition is cleared.
    let mut loaded = WeatherPrefs {
        active: Some(FOG),
        change_minutes: (0.0, -1.0),
        ..WeatherPrefs::default()
    };
    loaded.sanitize();
    assert_eq!(loaded.active, None);
    assert_eq!(loaded.change_minutes, (0.1, 0.1));
}

/// A zone light with a coloured sun (B, G, R on disk).
fn zone_light() -> crate::map_content::sky::MapTerrainLight {
    crate::map_content::sky::MapTerrainLight {
        sun_bgr: [40, 160, 250],
        sun_intensity: 0.9,
        ambient_bgr: [90, 80, 70],
        ambient_intensity: 0.4,
        sun_direction: [0.6, 0.0, 0.8],
    }
}

/// A zone haze: a warm colour, fog from 2000 to 10000 (`x = −1/8000`,
/// `y = 10000/8000`), a height term.
const ZONE_HAZE: super::overcast::Haze = ([0.8, 0.6, 0.3], [-1.0 / 8000.0, 1.25, 1.0 / 500.0, 3.0]);

fn overcast_frame(overcast: f32) -> WeatherFrame {
    WeatherFrame {
        overcast,
        ..WeatherFrame::CLEAR
    }
}

/// Overcast off is exact: at overcast 0 (the clear frame, and a negative or NaN
/// one) the light, the haze, the sky's haze colour and haze scale (the authored
/// clear sky's `1e8` included) come back bit for bit, the shadow scale is `1.0`
/// and the PCF taps stay one texel apart.
///
/// Fails when `overcast::amount` tests `!(overcast <= 0.0)` (a NaN would pass),
/// or `shadow_scale` or `pcf_spacing` has no gate.
#[test]
fn overcast_zero_is_exact() {
    use super::overcast;
    let bits = |(c, p): super::overcast::Haze| (c.map(f32::to_bits), p.map(f32::to_bits));
    for frame in [
        WeatherFrame::CLEAR,
        overcast_frame(0.0),
        overcast_frame(-1.0),
        overcast_frame(f32::NAN),
    ] {
        let at = frame.overcast;
        let light = overcast::light(&frame, zone_light());
        assert_eq!(light, zone_light(), "light at {at}");
        assert_eq!(
            (
                light.sun_intensity.to_bits(),
                light.ambient_intensity.to_bits()
            ),
            (
                zone_light().sun_intensity.to_bits(),
                zone_light().ambient_intensity.to_bits()
            ),
            "intensities at {at}"
        );
        assert_eq!(
            bits(overcast::haze(&frame, ZONE_HAZE)),
            bits(ZONE_HAZE),
            "haze at {at}"
        );
        let colour = overcast::haze_colour(&frame, ZONE_HAZE.0);
        assert_eq!(
            colour.map(f32::to_bits),
            ZONE_HAZE.0.map(f32::to_bits),
            "haze colour at {at}"
        );
        assert_eq!(
            overcast::shadow_scale(&frame).to_bits(),
            1.0_f32.to_bits(),
            "shadow scale at {at}"
        );
        for scale in [[2.5e-7, -0.25], [1e8, 0.0], [0.0, 1.0]] {
            let out = overcast::sky_haze_scale(&frame, scale);
            assert_eq!(
                out.map(f32::to_bits),
                scale.map(f32::to_bits),
                "sky haze scale at {at}"
            );
        }
        assert_eq!(
            overcast::pcf_spacing(&frame).to_bits(),
            1.0_f32.to_bits(),
            "PCF spacing at {at}"
        );
    }
}

/// The overcast light: the more overcast, the dimmer and greyer the sun, the dimmer the
/// ambient (it lifted before), the nearer the fog and the
/// flatter the haze; a disabled fog
/// stays disabled and the height terms are kept.
///
/// Fails when the sun brightens.
#[test]
fn dimming_rises_monotonically_with_overcast() {
    use super::overcast;
    let spread = |c: [f32; 3]| {
        let max = c.iter().copied().fold(f32::MIN, f32::max);
        let min = c.iter().copied().fold(f32::MAX, f32::min);
        max - min
    };
    let mut last: Option<(f32, f32, i32, f32, f32)> = None;
    for step in 0..=10_u8 {
        let frame = overcast_frame(f32::from(step) / 10.0);
        let light = overcast::light(&frame, zone_light());
        let (colour, [slope, rest @ ..]) = overcast::haze(&frame, ZONE_HAZE);
        assert_eq!(rest, [ZONE_HAZE.1[1], ZONE_HAZE.1[2], ZONE_HAZE.1[3]]);
        assert_eq!(light.sun_direction, zone_light().sun_direction);
        let [blue, _, red] = light.sun_bgr;
        let now = (
            light.sun_intensity,
            light.ambient_intensity,
            i32::from(red) - i32::from(blue),
            -slope,
            spread(colour),
        );
        if let Some(prev) = last {
            assert!(now.0 < prev.0, "sun dims at {step}");
            assert!(now.1 < prev.1, "ambient dims at {step}");
            assert!(now.2 <= prev.2, "sun greys at {step}");
            assert!(now.3 > prev.3, "fog nearer at {step}");
            assert!(now.4 < prev.4, "haze flattens at {step}");
        }
        last = Some(now);
    }
    let (sun, _, sat, ..) = last.expect("ran");
    assert!(close(sun, 0.9 * (1.0 - overcast::SUN_DIM)));
    assert!(
        sat < i32::from(250_u8) - 40,
        "the sun is greyer at full overcast"
    );
    let off = ([0.5; 3], [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(
        overcast::haze(&overcast_frame(1.0), off).1,
        off.1,
        "no fog stays none"
    );
}

fn typed(line: &str) -> super::command::Command {
    let units: Vec<u16> = line.encode_utf16().collect();
    match crate::qol::chat_commands::parse(&units) {
        Some(crate::qol::chat_commands::ChatCommand::Weather(c)) => c,
        other => panic!("{line}: {other:?}"),
    }
}

/// `/weather` and `/climate` typed: parsed into the chat command list, then
/// acted on (GWToolbox's `CmdWeather` / `CmdClimate`): a multi-word name with
/// a state word, a toggle, a disabled condition refused with its line, the
/// three keywords, a forced climate, an unknown one refused.
///
/// Fails without the `Disabled` refusal in `Weather::set_condition`.
#[test]
fn weather_and_climate_commands_parse_and_act() {
    let mut prefs = on();
    let mut w = Weather::default();
    let map = kryta();
    let run = |w: &mut Weather, prefs: &mut WeatherPrefs, line: &str| {
        w.command(prefs, &typed(line), Some(&map))
    };

    assert_eq!(
        run(&mut w, &mut prefs, "/weather heavy rain on"),
        ["Heavy Rain: on"]
    );
    assert_eq!(prefs.active, Some(HEAVY_RAIN));
    assert_eq!(
        run(&mut w, &mut prefs, "/weather Heavy Rain"),
        ["Heavy Rain: off"]
    );
    assert_eq!(prefs.active, None, "no state word: a toggle");
    run(&mut w, &mut prefs, "/weather snow 1");
    assert_eq!(prefs.active, Some(SNOW));

    let refused = run(&mut w, &mut prefs, "/weather fog on");
    assert_eq!(
        refused,
        ["Fog is disabled; enable it in the weather settings first."]
    );
    assert_eq!(prefs.active, Some(SNOW), "refused: nothing changed");
    assert_eq!(
        run(&mut w, &mut prefs, "/weather drizzle"),
        ["No weather condition named 'drizzle'"]
    );
    assert_eq!(
        run(&mut w, &mut prefs, "/weather").len(),
        9,
        "the list: heading, 7, usage"
    );

    assert_eq!(
        run(&mut w, &mut prefs, "/weather auto"),
        ["Automatic weather on (by map): Temperate"]
    );
    assert!(prefs.auto_weather);
    run(&mut w, &mut prefs, "/weather clear");
    assert!(prefs.auto_weather && prefs.active.is_none());
    run(&mut w, &mut prefs, "/weather off");
    assert!(!prefs.auto_weather);

    assert_eq!(
        run(&mut w, &mut prefs, "/climate volcanic"),
        ["Climate forced to Volcanic"]
    );
    assert_eq!(
        (prefs.auto_weather, w.forced_climate()),
        (true, Some(Climate::Volcanic))
    );
    assert_eq!(
        run(&mut w, &mut prefs, "/climate"),
        [
            "Automatic weather: on (forced climate)",
            "Current climate: Volcanic",
            "Usage: /climate [auto|off|<climate>] - climates: Temperate, Arid, Desertous, \
             Tropical, Mountainous, Volcanic",
        ]
    );
    assert_eq!(
        run(&mut w, &mut prefs, "/climate polar"),
        ["Unknown climate 'polar'. Use 'auto', 'off', or a climate name."]
    );
    assert_eq!(w.forced_climate(), Some(Climate::Volcanic), "refused: kept");
    run(&mut w, &mut prefs, "/climate auto");
    assert_eq!(w.forced_climate(), None);
    run(&mut w, &mut prefs, "/climate off");
    assert!(!prefs.auto_weather);
}

/// The overcast shadows: the more overcast, the weaker the sun's shadows (never below
/// `1 − SHADOW_WEAKEN`), the deeper the sky sits in the haze (its fog
/// factor `r·x + y` falls at every height) and the wider the PCF taps spread,
/// never below one texel, to `PCF_SPACING_FULL` at full overcast.
///
/// Fails when the shadows strengthen or the spacing never grows.
#[test]
fn shadows_weaken_soften_and_the_sky_flattens_monotonically() {
    use super::overcast;
    let sky = [2.0, -0.2];
    let fog = |[x, y]: [f32; 2], height: f32| height.mul_add(x, y);
    let mut last: Option<(f32, f32, f32)> = None;
    let mut last_spacing = 0.0_f32;
    for step in 0..=10_u8 {
        let frame = overcast_frame(f32::from(step) / 10.0);
        let shadow = overcast::shadow_scale(&frame);
        let scaled = overcast::sky_haze_scale(&frame, sky);
        let now = (shadow, fog(scaled, 0.3), fog(scaled, 0.5));
        assert!(shadow > 0.0 && shadow <= 1.0);
        if let Some(prev) = last {
            assert!(now.0 < prev.0, "shadows weaken at {step}");
            assert!(now.1 < prev.1 && now.2 < prev.2, "sky flattens at {step}");
        }
        last = Some(now);
        let spacing = overcast::pcf_spacing(&frame);
        assert!(spacing >= 1.0);
        if step > 0 {
            assert!(spacing > last_spacing, "the taps spread at {step}");
        }
        last_spacing = spacing;
    }
    let (shadow, ..) = last.expect("ran");
    assert!(close(shadow, 1.0 - overcast::SHADOW_WEAKEN));
    assert!(close(last_spacing, overcast::PCF_SPACING_FULL));
}

/// Switched off, the surfaces clear
/// `CLEARED_SPEEDUP` times faster than at a natural stop; rain (or wet
/// ground) melts snow up to `RAIN_MELT_SPEEDUP` times faster.
///
/// Fails when `advance_in` ignores `Decay::cleared` or `Decay::rain`.
#[test]
fn switched_off_clears_faster_and_rain_melts_snow() {
    let off = cover::Decay {
        cleared: true,
        rain: 0.0,
    };
    let mut c = Cover {
        wetness: 1.0,
        snow: 1.0,
        dust: 1.0,
    };
    c.advance_in(
        cover::WET_HALF_LIFE_SECONDS / cover::CLEARED_SPEEDUP,
        (Deposit::None, 0.0),
        off,
    );
    assert!(close(c.wetness, 0.5), "{}", c.wetness);
    let mut c = Cover {
        snow: 1.0,
        ..Cover::DRY
    };
    let rain = cover::Decay {
        cleared: false,
        rain: 1.0,
    };
    c.advance_in(
        cover::SNOW_HALF_LIFE_SECONDS / cover::RAIN_MELT_SPEEDUP,
        (Deposit::Water, 0.0),
        rain,
    );
    assert!(close(c.snow, 0.5), "{}", c.snow);
    // Through a tick: `/weather off` (no condition, no automatic weather).
    let mut prefs = on();
    let mut w = Weather::default();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    for _ in 0..400 {
        w.tick(&mut prefs, &input(0.5, kryta()), &mut Scripted::new(&[0.0]));
    }
    Weather::stop(&mut prefs);
    let mut f = WeatherFrame::CLEAR;
    // The 2 s fade-out at 10 Hz (a step is at most 0.1 s), then
    // 38 s more.
    for k in 0..96 {
        let dt = if k < 20 { 0.1 } else { 0.5 };
        f = w.tick(&mut prefs, &input(dt, kryta()), &mut Scripted::new(&[]));
    }
    assert!(f.wetness < 0.25, "40 s after `/weather off`: {}", f.wetness);
}

/// Under a dust condition (Sandstorm) the sun, the
/// ambient and the haze move toward its tan; under Heavy Rain they still go
/// toward grey; with no weather they are untouched.
///
/// Fails when `overcast::light` ignores `light_tint`.
#[test]
fn a_dust_condition_tints_the_light_and_rain_keeps_the_grey() {
    use super::overcast;
    let mut prefs = on();
    let sand = prefs.find(super::SANDSTORM).expect("a preset");
    prefs.conditions[sand].enabled = true;
    let state = Weather::settled(&prefs, sand).expect("settled");
    let mut w = state;
    prefs.active = Some(sand);
    let f = w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[0.0]));
    let tint = f.light_tint.expect("a dust condition tints");
    assert!(tint.amount > 0.9 && tint.rgb[0] > tint.rgb[2], "{tint:?}");
    // A cool blue-white sun and ambient, on disk B, G, R.
    let zone = crate::map_content::sky::MapTerrainLight {
        sun_bgr: [240, 220, 200],
        sun_intensity: 1.0,
        ambient_bgr: [120, 100, 90],
        ambient_intensity: 0.5,
        sun_direction: [0.0, 0.0, 1.0],
    };
    let lit = overcast::light(&f, zone);
    let warmth = |bgr: [u8; 3]| i32::from(bgr[2]) - i32::from(bgr[0]);
    assert!(
        warmth(lit.sun_bgr) > warmth(zone.sun_bgr) + 20,
        "{:?}",
        lit.sun_bgr
    );
    assert!(
        warmth(lit.ambient_bgr) > warmth(zone.ambient_bgr),
        "{:?}",
        lit.ambient_bgr
    );
    let haze = overcast::haze_colour(&f, [0.5, 0.6, 0.8]);
    assert!(haze[0] - haze[2] > 0.5 - 0.8 + 0.2, "{haze:?}");

    // Heavy Rain: no tint, the sun toward its grey.
    let mut prefs = on();
    let rain = Weather::settled(&prefs, HEAVY_RAIN).expect("settled");
    let mut w = rain;
    prefs.active = Some(HEAVY_RAIN);
    let f = w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[0.0]));
    assert!(f.light_tint.is_none());
    let lit = overcast::light(&f, zone);
    assert!(
        warmth(lit.sun_bgr).abs() <= warmth(zone.sun_bgr).abs(),
        "{:?}",
        lit.sun_bgr
    );
    // No weather: the light bit for bit.
    assert_eq!(overcast::light(&WeatherFrame::CLEAR, zone), zone);
}

/// Shared wind: a frame showing a condition at cross-fade `i`, heading
/// `degrees`, the condition's strength `s` (the frame carries `s · i`).
fn windy(i: f32, degrees: f32, s: f32) -> WeatherFrame {
    WeatherFrame {
        condition: Some(0),
        intensity: i,
        wind: super::Wind {
            heading_degrees: degrees,
            camera_relative: false,
            strength: s * i,
        },
        ..WeatherFrame::CLEAR
    }
}

/// Off (the clear frame): no shared wind, so every consumer keeps its own
/// path; the clock still passes.
/// Fails when `frame.condition?` is dropped.
#[test]
fn the_shared_wind_is_none_while_the_weather_is_off() {
    use super::wind::{ClientWind, WindClock};
    let mut clock = WindClock::default();
    let client = ClientWind {
        azimuth: Some(1.0),
        force: 300.0,
    };
    assert_eq!(clock.step(0.5, &WeatherFrame::CLEAR, client), None);
    assert_eq!(clock.time, 0.5);
    assert!(clock.step(0.5, &windy(1.0, 90.0, 1.0), client).is_some());
}

/// The travel is the gusty speed's integral: pinned against an independent
/// f64 midpoint sum of `(1 + g) dt` over a minute, at the start and ten
/// hours in (past where an f32 clock quantises), and every 60 Hz step ten
/// hours in stays within 5 % of `(1 + g) dt`.
/// Fails when `travel` is `t` or `t + g`, or the time is an f32.
#[test]
fn the_shared_winds_travel_is_the_gusty_speeds_integral() {
    use super::wind::{GUSTS, gust, travel};
    let g = |t: f64| -> f64 {
        GUSTS.iter().fold(0.0, |s, &(a, p)| {
            s + f64::from(a) * (std::f64::consts::TAU * t / f64::from(p)).sin()
        })
    };
    let h = 1.0 / 600.0;
    for start in [0.0, 36_007.0] {
        let mut integral = 0.0;
        for k in 0..(60 * 600) {
            integral += (1.0 + g(start + (f64::from(k) + 0.5) * h)) * h;
        }
        let got = f64::from(travel(start + 60.0)) - f64::from(travel(start));
        assert!(
            (got - integral).abs() < 2e-3,
            "from {start}: {got} vs {integral}"
        );
    }
    let dt = 1.0 / 60.0;
    let late = 36_007.0;
    for k in 0..600 {
        let t = late + f64::from(k) * dt;
        let step = f64::from(travel(t + dt)) - f64::from(travel(t));
        let want = (1.0 + f64::from(gust(t))) * dt;
        assert!((step - want).abs() < 0.05 * want, "t {t}: {step} vs {want}");
    }
}

/// The heading turns from the map's azimuth to the condition's the short
/// way, across 0/360.
/// Fails when the raw angles are lerped.
#[test]
fn the_shared_wind_heading_takes_the_short_arc() {
    use super::wind::heading;
    let (from, to) = (350_f32.to_radians(), 10_f32.to_radians());
    let half = heading(Some(from), to, 0.5).to_degrees().rem_euclid(360.0);
    assert!(
        (half - 0.0).abs() < 1e-3 || (half - 360.0).abs() < 1e-3,
        "{half}"
    );
    let back = heading(Some(to), from, 0.5).to_degrees().rem_euclid(360.0);
    assert!(back < 1e-3 || back > 360.0 - 1e-3, "{back}");
    assert_eq!(heading(Some(from), to, 0.0), from);
    assert!((heading(Some(from), to, 1.0) - (to + std::f32::consts::TAU)).abs() < 1e-5);
    assert_eq!(heading(None, to, 0.3), to);
}

/// At cross-fade 0 the cloth and the sheet take the client's vectors bit
/// for bit (negative zero included); at 1 the cloth force runs along the
/// heading.
/// Fails without the `i <= 0` branch: `-0.0` comes back `+0.0`.
#[test]
fn the_shared_wind_hands_the_client_force_through_at_no_weather() {
    use super::wind::{ClientWind, WindClock};
    let client = ClientWind {
        azimuth: Some(0.3),
        force: 200.0,
    };
    let force = [-0.0, 123.456_79, -7.25e-3];
    let mut clock = WindClock::at(12.5, 1.0);
    let w = clock
        .step(0.0, &windy(0.0, 200.0, 1.0), client)
        .expect("a condition shows");
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    assert_eq!(bits(w.cloth_force(force, [500.0, -800.0])), bits(force));
    assert_eq!(bits(w.sheet_dir(force)), bits(force));
    let sway = w.sway();
    assert_eq!((sway.rate, sway.amplitude_scale), (1.0, 1.0));

    let w = clock
        .step(0.0, &windy(1.0, 200.0, 1.0), client)
        .expect("on");
    let f = w.cloth_force(force, [500.0, -800.0]);
    let cross = f[0] * w.dir[1] - f[1] * w.dir[0];
    let along = f[0] * w.dir[0] + f[1] * w.dir[1];
    assert!(
        cross.abs() < 1e-2 && along > 0.0 && f[2] == 0.0,
        "{f:?} {:?}",
        w.dir
    );
    let want = 200_f32.to_radians();
    assert!((w.dir[0] - want.cos()).abs() < 1e-6 && (w.dir[1] - want.sin()).abs() < 1e-6);

    // Full strength at the gusts' and the front's peak stays
    // within the largest authored force, at every point along the wind.
    let peak = super::wind::SharedWind {
        gust: 0.4,
        front: [0.0, w.front[1], 0.5],
        ..w
    };
    let mut highest = 0.0_f32;
    for k in 0..400_u16 {
        let d = f32::from(k) * 10.0;
        let f = peak.cloth_force([0.0; 3], [w.dir[0] * d, w.dir[1] * d]);
        highest = highest.max(f.iter().map(|c| c * c).sum::<f32>().sqrt());
    }
    let max = super::wind::FORCE_AUTHORED_MAX;
    assert!(
        highest <= max * (1.0 + 1e-6) && highest > max * 0.999,
        "{highest}"
    );
}

/// A held clock started at `t` (`EDEN_WEATHER_T`) seeds the front where a
/// steady wind would have carried it, so held frames a third of a second
/// apart show it move.
/// Fails when `at` starts the front at 0.
#[test]
fn a_held_wind_clock_seeds_the_front_from_its_time() {
    use super::wind::{
        ClientWind, FRONT_SPEED_CALM, FRONT_SPEED_PER_STRENGTH, FRONT_WAVELENGTH, WindClock,
    };
    let phase = |t: f64| {
        WindClock::at(t, 1.0)
            .step(0.0, &windy(1.0, 0.0, 1.0), ClientWind::default())
            .expect("on")
            .front[0]
    };
    let speed = f64::from(FRONT_SPEED_CALM + FRONT_SPEED_PER_STRENGTH);
    let want = (10.25 * speed / f64::from(FRONT_WAVELENGTH)).fract();
    assert!((f64::from(phase(10.25)) - want).abs() < 1e-6);
    assert!((phase(10.25) - phase(10.583)).abs() > 0.05);
}

/// The weather only strengthens the map's wind. A still condition
/// (Fog, tilt 0) keeps the map's strength at every cross-fade; a stronger one
/// rises to its own.
/// Fails with `mix(s_map, s_condition, i)`: Fog calms the map.
#[test]
fn the_shared_wind_never_calms_the_map() {
    use super::wind::{FORCE_FULL, strength};
    let force = FORCE_FULL * 0.4;
    for k in 0..=10_u8 {
        let i = f32::from(k) / 10.0;
        let calm = strength(force, 0.0 * i, i);
        assert!((calm - 0.4).abs() < 1e-6, "i {i}: {calm}");
        let storm = strength(force, 1.0 * i, i);
        assert!(storm >= 0.4 - 1e-6, "i {i}: {storm}");
    }
    assert!((strength(force, 1.0, 1.0) - 1.0).abs() < 1e-6);
    assert_eq!(strength(FORCE_FULL * 3.0, 0.0, 0.0), 1.0);
}

/// Shared wind: with the weather fully in, the cloud sheet's UV moves
/// along the shared heading over a held second, whatever the map's own
/// direction; at no weather it moves along the map's, bit for bit.
/// Fails when the sky takes the map's direction under weather.
#[test]
fn the_cloud_sheet_scrolls_along_the_shared_heading() {
    use super::wind::{ClientWind, WindClock};
    use crate::map_content::sky::SkyScroll;
    let client = ClientWind {
        azimuth: Some(0.0),
        force: 100.0,
    };
    let map_dir = [1.0, 0.0, 0.0];
    let delta = |dir: [f32; 3]| {
        let mut scroll = SkyScroll::default();
        scroll.advance(1.0, ([0.0; 2], 2.0), dir);
        scroll.sheet()
    };
    let w = WindClock::at(5.0, 1.0)
        .step(0.0, &windy(1.0, 120.0, 1.0), client)
        .expect("on");
    let [u, v] = delta(w.sheet_dir(map_dir));
    assert!((u * w.dir[1] - v * w.dir[0]).abs() < 1e-6 && u * w.dir[0] + v * w.dir[1] > 0.0);
    let calm = WindClock::at(5.0, 1.0)
        .step(0.0, &windy(0.0, 120.0, 1.0), client)
        .expect("a condition shows");
    assert_eq!(delta(calm.sheet_dir(map_dir)), delta(map_dir));
}

/// Heavy Rain from clear at 60 Hz, one hitch
/// frame (`HITCH`) at 0.1 s: each channel's level per frame. Asserted: every
/// channel starts from about 0, rises without a step, and the channels ramp
/// together.
#[test]
fn the_onset_ramps_every_channel_from_zero_without_a_step() {
    const FRAME: f32 = 1.0 / 60.0;
    const HITCH: usize = 6;
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let ambient = prefs.conditions[HEAVY_RAIN].ambient;
    let mut w = Weather::default();
    let mut rng = Lcg::default();
    println!("frame,t,intensity,overcast_share,precip_density_share,fog_band_share,wind_share");
    let (mut t, mut rows) = (0.0_f32, Vec::new());
    for frame in 0..240 {
        let dt = if frame == HITCH { 0.1 } else { FRAME };
        t += dt;
        let f = w.tick(&mut prefs, &input(dt, kryta()), &mut rng);
        let c = &prefs.conditions[HEAVY_RAIN];
        let precip = f
            .precipitation
            .map_or(0.0, |p| p.density / (f32::from(c.density) / 100.0));
        let band = f
            .fog_band
            .map_or(0.0, |b| b.density / (f32::from(c.cloud.density) / 100.0));
        // A condition with no tilt has no wind to ramp: its share is n/a.
        let tilt = c.wind_tilt.to_radians().sin();
        let wind = if tilt > 0.0 {
            f.wind.strength / tilt
        } else {
            f.intensity
        };
        let row = [f.intensity, f.overcast / ambient, precip, band, wind];
        println!(
            "{frame},{t},{},{},{},{},{}",
            row[0], row[1], row[2], row[3], row[4]
        );
        rows.push(row);
    }
    for channel in 0..5 {
        let first = rows[1][channel];
        assert!(first < 0.01, "channel {channel} starts near 0: {first}");
        for pair in rows.windows(2) {
            let step = pair[1][channel] - pair[0][channel];
            assert!(step >= -1e-6, "channel {channel} never falls");
            assert!(step < 0.06, "channel {channel} steps by {step}");
        }
        assert!(rows[239][channel] > 0.99, "channel {channel} arrives");
    }
    for row in &rows {
        assert!(
            row.iter().all(|&c| (c - row[0]).abs() < 0.02),
            "the channels ramp together: {row:?}"
        );
    }
}

/// Condition `k`'s share in each channel of `f`
/// (`[intensity, precipitation, fog band]`), from whichever layer holds it;
/// zeros where it does not show.
fn shares(f: &WeatherFrame, prefs: &WeatherPrefs, k: usize) -> [f32; 3] {
    let c = &prefs.conditions[k];
    f.layers()
        .find(|l| l.condition == Some(k))
        .map_or([0.0; 3], |l| {
            [
                l.intensity,
                l.precipitation
                    .map_or(0.0, |p| p.density / (f32::from(c.density) / 100.0)),
                l.fog_band
                    .map_or(0.0, |b| b.density / (f32::from(c.cloud.density) / 100.0)),
            ]
        })
}

/// 60 Hz, with one 0.5 s hitch frame at `hitch`.
fn frame_dt(frame: usize, hitch: usize) -> f32 {
    if frame == hitch { 0.5 } else { 1.0 / 60.0 }
}

/// A condition ending fades out
/// on the onset's curve over 2 s, every channel together (intensity, drops,
/// cloud band, overcast), never rising, no step (a 0.5 s hitch advances
/// 0.1 s), to exactly nothing: no 0.02 pop at the end.
///
/// Fails on a swap below 0.02 (the last shown frame at 0.02, the overcast then
/// easing at `dt·3`, apart from the drops).
#[test]
fn a_condition_ends_on_the_same_curve_to_exactly_nothing() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let ambient = prefs.conditions[HEAVY_RAIN].ambient;
    let mut w = Weather::settled(&prefs, HEAVY_RAIN).expect("a preset");
    Weather::clear(&mut prefs);
    let mut rng = Scripted::new(&[]);
    let mut last = 1.0_f32;
    let mut ended = None;
    for frame in 0..200 {
        let f = w.tick(&mut prefs, &input(frame_dt(frame, 30), kryta()), &mut rng);
        let [i, precip, band] = shares(&f, &prefs, HEAVY_RAIN);
        let channels = [i, precip, band, f.overcast / ambient];
        assert!(
            channels.iter().all(|c| (c - i).abs() < 1e-5),
            "frame {frame}: the channels fade together: {channels:?}"
        );
        assert!(i <= last + 1e-6, "frame {frame}: never rises");
        assert!(last - i < 0.08, "frame {frame}: a step of {}", last - i);
        if f.condition.is_none() && ended.is_none() {
            ended = Some(frame);
            assert!(last < 1e-3, "the last shown frame was at {last}");
            assert_eq!((f.intensity, f.overcast), (0.0, 0.0));
            assert!(f.precipitation.is_none() && f.fog_band.is_none());
        }
        last = i;
    }
    // 2 s at 60 Hz, the hitch counting 0.1 s: about 115 frames.
    let ended = ended.expect("the condition ended");
    assert!((110..=120).contains(&ended), "ended at frame {ended}");
}

/// A switch (Heavy Rain →
/// Snow) crossfades over 2 s: Snow rises on the onset's curve while Heavy
/// Rain falls by the same amount (the shares add up to 1), every channel of
/// each on its share, the overcast and the wind both conditions' at their
/// shares; the first frame shows Heavy Rain whole and the last Snow whole
/// (no jump at either end); one heading draw.
///
/// Fails with a fade out, swap below 0.02 and fade in (the overcast falls to
/// 0.02 between them and Snow's channels are 0 for 2 s).
#[test]
fn a_switch_crossfades_every_channel_without_a_jump() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let (rain, snow) = (&prefs.conditions[HEAVY_RAIN], &prefs.conditions[SNOW]);
    let (rain_ambient, snow_ambient) = (rain.ambient, snow.ambient);
    let (rain_tilt, snow_tilt) = (
        rain.wind_tilt.to_radians().sin(),
        snow.wind_tilt.to_radians().sin(),
    );
    let mut w = Weather::settled(&prefs, HEAVY_RAIN).expect("a preset");
    let settled = w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[]));
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    let mut rng = Scripted::new(&[0.5]);
    let mut last: Option<WeatherFrame> = None;
    println!("frame,t,rain_share,snow_share,overcast,wind_strength,wind_heading");
    let mut t = 0.0_f32;
    for frame in 0..140 {
        t += frame_dt(frame, 60);
        let f = w.tick(&mut prefs, &input(frame_dt(frame, 60), kryta()), &mut rng);
        let rain_share = shares(&f, &prefs, HEAVY_RAIN);
        let snow_share = shares(&f, &prefs, SNOW);
        println!(
            "{frame},{t},{},{},{},{},{}",
            rain_share[0], snow_share[0], f.overcast, f.wind.strength, f.wind.heading_degrees
        );
        assert!(
            close(rain_share[0] + snow_share[0], 1.0),
            "frame {frame}: {rain_share:?} {snow_share:?}"
        );
        for (k, layer) in [rain_share, snow_share].iter().enumerate() {
            assert!(
                layer.iter().all(|c| (c - layer[0]).abs() < 1e-5),
                "frame {frame}, layer {k}: its channels together: {layer:?}"
            );
        }
        let overcast = rain_ambient.mul_add(rain_share[0], snow_ambient * snow_share[0]);
        assert!(close(f.overcast, overcast), "frame {frame}: the overcast");
        let wind = rain_tilt.mul_add(rain_share[0], snow_tilt * snow_share[0]);
        assert!(close(f.wind.strength, wind), "frame {frame}: the wind");
        if frame == 0 {
            let out = f.outgoing.expect("Heavy Rain handed on");
            assert_eq!(out.precipitation, settled.precipitation, "no jump in");
            assert_eq!(
                (f.overcast, f.overcast_tint),
                (settled.overcast, settled.overcast_tint)
            );
        }
        if let Some(prev) = last {
            let before = shares(&prev, &prefs, SNOW)[0];
            assert!(
                snow_share[0] >= before - 1e-6,
                "frame {frame}: Snow never falls"
            );
            assert!(snow_share[0] - before < 0.08, "frame {frame}: a step");
            assert!((f.overcast - prev.overcast).abs() < 0.05, "frame {frame}");
        }
        last = Some(f);
    }
    let f = last.expect("frames");
    assert_eq!(
        (f.condition, f.intensity, f.outgoing),
        (Some(SNOW), 1.0, None)
    );
    let want = Weather::settled(&prefs, SNOW).expect("a preset").tick(
        &mut prefs,
        &input(0.0, kryta()),
        &mut Scripted::new(&[]),
    );
    assert_eq!(
        (f.overcast, f.overcast_tint),
        (want.overcast, want.overcast_tint)
    );
    assert!(rng.0.is_empty(), "one heading draw");
}

/// Picking the condition that is fading out turns
/// the fade back where it stands (no jump, no draw); a third pick while
/// less than half way turns back too, then crossfades to it once settled.
///
/// Fails when a reversal restarts the fade from 0.
#[test]
fn a_fade_turns_back_where_it_stands() {
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::settled(&prefs, HEAVY_RAIN).expect("a preset");
    let mut rng = Scripted::new(&[0.5, 0.25]);
    let rain = std::cell::Cell::new(1.0_f32);
    let mut step = |prefs: &mut WeatherPrefs, rng: &mut Scripted, frames: usize| {
        let mut f = WeatherFrame::CLEAR;
        for _ in 0..frames {
            f = w.tick(prefs, &input(0.1, kryta()), rng);
            let (was, now) = (rain.get(), shares(&f, prefs, HEAVY_RAIN)[0]);
            assert!((now - was).abs() < 0.08, "a step: {was} → {now}");
            rain.set(now);
        }
        f
    };
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    step(&mut prefs, &mut rng, 7);
    assert!(rain.get() < 0.8 && rain.get() > 0.6, "{}", rain.get());
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let f = step(&mut prefs, &mut rng, 30);
    assert_eq!(
        (f.condition, f.intensity, f.outgoing),
        (Some(HEAVY_RAIN), 1.0, None)
    );
    assert_eq!(rng.0.len(), 1, "no draw on the reversal");

    // Light Rain while Snow is under half way: back to Heavy Rain, then on.
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    step(&mut prefs, &mut Scripted::new(&[0.0]), 5);
    Weather::set_condition(&mut prefs, LIGHT_RAIN, true).expect("enabled");
    let f = step(&mut prefs, &mut rng, 1);
    assert_eq!(f.condition, Some(HEAVY_RAIN), "turned back");
    let f = step(&mut prefs, &mut rng, 40);
    assert_eq!(
        (f.condition, f.intensity, f.outgoing),
        (Some(LIGHT_RAIN), 1.0, None)
    );
    assert!(rng.0.is_empty(), "Light Rain's heading drawn");
}

/// The default chance rows are GWToolbox's table
/// (`DefaultClimateProfiles`, weight × 1000) and each names an entry; a row
/// at 25.0 % sets that entry's weight to 0.25 and only it; a condition's
/// `Enabled` row turns it off. Fails when the chances are matched by condition
/// only.
#[test]
fn the_chance_and_enabled_rows_reach_the_table() {
    use super::{CHANCE_ROWS, OTHER_CONDITIONS};
    let defaults = WeatherPrefs::default();
    for &(climate, name, tenths) in &CHANCE_ROWS {
        let w = defaults
            .climates
            .iter()
            .filter(|p| p.climate == climate)
            .flat_map(|p| &p.entries)
            .find(|e| e.condition == name)
            .map(|e| e.weight);
        #[allow(clippy::cast_precision_loss, reason = "a few tenths")]
        let want = tenths as f32 / 1000.0;
        assert_eq!(w, Some(want), "{climate:?} {name}");
    }
    let entries: usize = defaults.climates.iter().map(|p| p.entries.len()).sum();
    assert_eq!(entries, CHANCE_ROWS.len(), "a row per entry");

    let mut rows = WeatherRows::default();
    rows.chances[0] = 250; // Temperate Light Rain.
    rows.others[0] = false; // Heavy Rain.
    let mut p = WeatherPrefs::default();
    p.apply_rows(&rows);
    let weight = |p: &WeatherPrefs, climate, name: &str| {
        p.climates
            .iter()
            .filter(|c| c.climate == climate)
            .flat_map(|c| &c.entries)
            .find(|e| e.condition == name)
            .map(|e| e.weight)
    };
    assert_eq!(weight(&p, Climate::Temperate, "Light Rain"), Some(0.25));
    assert_eq!(weight(&p, Climate::Tropical, "Light Rain"), Some(0.01));
    let heavy = p.find(OTHER_CONDITIONS[0]).expect("preset");
    assert!(!p.conditions[heavy].enabled);
}

/// GWToolbox's climate boxes on the rows: a picked
/// climate is forced (automatic weather on), "follow map" newly ticked
/// clears it, an unrelated change keeps it; the rows read back "follow map"
/// only without a force, and no force while automatic weather is off (a
/// `/climate off`). Fails when `rows_back` drops the `auto_weather` filter.
#[test]
fn the_forced_climate_row_follows_gwtoolbox_s_boxes() {
    use super::{climate_row, row_climate, rows_back, rows_forced};
    for (i, c) in super::climate::CLIMATES.into_iter().enumerate() {
        let v = climate_row(Some(c));
        assert_eq!(v, u32::try_from(i).unwrap_or(0).saturating_add(1));
        assert_eq!(row_climate(v), Some(c));
    }
    assert_eq!(
        (climate_row(None), row_climate(0), row_climate(99)),
        (0, None, None)
    );

    let base = WeatherRows::default();
    let forced = WeatherRows {
        climate: Some(Climate::Arid),
        ..base
    };
    assert_eq!(rows_forced(Some(&base), &forced, None), Some(Climate::Arid));
    let follow = WeatherRows {
        auto_weather: true,
        ..forced
    };
    assert_eq!(
        rows_forced(Some(&forced), &follow, Some(Climate::Arid)),
        None
    );
    let other = WeatherRows {
        fog: true,
        ..forced
    };
    assert_eq!(
        rows_forced(Some(&forced), &other, Some(Climate::Arid)),
        Some(Climate::Arid)
    );

    let mut p = WeatherPrefs::default();
    p.apply_rows(&forced);
    assert!(p.auto_weather, "forced: automatic weather");
    let mut w = Weather::default();
    w.set_forced(Some(Climate::Arid));
    assert_eq!(rows_back(&p, &w), (false, Some(Climate::Arid)));
    Weather::stop(&mut p);
    assert_eq!(rows_back(&p, &w), (false, None), "/climate off");
    p.auto_weather = true;
    w.set_forced(None);
    assert_eq!(rows_back(&p, &w), (true, None), "following the map");
}

/// **`/weather clear` leaves nothing behind**: settled heavy
/// rain with wet ground and a darkened sky, then `/weather clear`: the very
/// next tick shows no condition, no overcast, the default tint, dry ground,
/// no snow or dust, at once; automatic weather stays on (GWToolbox's
/// `ClearWeather`) and the clear is reported once to the frame's owner.
/// `/weather off` still fades.
///
/// **Fails if** `clear` only unsets the condition (the rain fades over
/// 2 s and the ground dries over minutes), or turns automatic weather off.
#[test]
fn weather_clear_resets_every_lasting_effect_at_once() {
    use super::command::Command;
    let mut prefs = on();
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let mut w = Weather::settled(&prefs, HEAVY_RAIN).expect("a preset");
    // On the map (a new map starts dry), then a minute of rain: full wet.
    w.tick(&mut prefs, &input(0.0, kryta()), &mut Scripted::new(&[]));
    let wet = w.tick(&mut prefs, &input(60.0, kryta()), &mut Scripted::new(&[]));
    assert!(wet.wetness > 0.5 && wet.overcast > 0.0, "{wet:?}");
    prefs.auto_weather = true;
    let lines = w.command(
        &mut prefs,
        &Command::Weather(vec!["CLEAR".to_owned()]),
        None,
    );
    assert_eq!(lines, ["Weather cleared"]);
    assert!(
        prefs.active.is_none() && prefs.auto_weather,
        "auto stays on"
    );
    assert!(w.take_cleared() && !w.take_cleared(), "reported once");
    // No roll on the next tick (it would pick a new condition to fade in).
    prefs.auto_weather = false;
    let f = w.tick(
        &mut prefs,
        &input(1.0 / 30.0, kryta()),
        &mut Scripted::new(&[]),
    );
    assert_eq!(
        (f.condition, f.intensity, f.overcast),
        (None, 0.0, 0.0),
        "{f:?}"
    );
    assert_eq!((f.wetness, f.snow_cover, f.dust), (0.0, 0.0, 0.0));
    assert!(f.precipitation.is_none() && f.fog_band.is_none());
}

/// A hand-edited `weather.json` condition is brought back into range: a fall
/// speed of 0 falls, an overflowing cloud radius is the largest one, and an
/// interval maximum near 0 is at least a second (0 stays off). Unsanitised,
/// the drops never land, the puffs are NaN and a sound plays every tick.
#[test]
fn a_condition_out_of_range_is_sanitised() {
    use super::condition::{MAX_RADIUS, MIN_FALL_SPEED, MIN_INTERVAL};
    let mut c = super::Condition {
        fall_speed: 0.0,
        ..Default::default()
    };
    c.cloud.radius = f32::INFINITY;
    c.sound_interval = (0.0, 0.001);
    c.thunder_interval = (0.0, 0.0);
    c.sanitize();
    assert_eq!(c.fall_speed, MIN_FALL_SPEED);
    assert_eq!(c.cloud.radius, MAX_RADIUS);
    assert_eq!(c.sound_interval, (0.0, MIN_INTERVAL));
    assert_eq!(c.thunder_interval, (0.0, 0.0), "off stays off");
}

/// Each preset's kind of cloud, from its fields, and the shares through a
/// switch: Heavy Rain's towers go as Snow's sheet comes, always 1 together,
/// and nothing is left once the weather ends. All of it, and how far the sky
/// closes, takes its own long while; only behind a loading screen it is there
/// at once, and an end by `/weather clear` leaves nothing.
///
/// Fails when `cloud_kind` ignores the thunder, `step` goes by
/// [`FADE_SECONDS`], `step` is 1 only without a loading screen, or a loading
/// screen's frame has `clouds`.
#[test]
fn a_condition_brings_its_kind_of_cloud() {
    use crate::day_night::settings::CloudKind;
    let mut prefs = on();
    let kinds: Vec<CloudKind> = prefs
        .conditions
        .iter()
        .map(super::Condition::cloud_kind)
        .collect();
    let want = [
        CloudKind::Cumulonimbus, // Heavy Rain
        CloudKind::Stratus,      // Light Rain
        CloudKind::Altostratus,  // Snow
        CloudKind::Stratus,      // Ashfall
        CloudKind::Stratus,      // Fog
        CloudKind::Altostratus,  // Sandstorm
        CloudKind::Stratus,      // Blizzard
    ];
    assert_eq!(kinds, want);

    let mut w = Weather::default();
    let share = |clouds: [f32; 7], kind: CloudKind| {
        let all = CloudKind::ALL.iter().zip(clouds);
        all.filter(|(k, _)| **k == kind)
            .map(|(_, s)| s)
            .sum::<f32>()
    };
    let tick = |w: &mut Weather, prefs: &mut WeatherPrefs, loaded: bool| {
        let input = TickInput {
            loaded,
            ..input(0.1, kryta())
        };
        w.tick(prefs, &input, &mut Scripted::new(&[0.0; 8]))
    };
    // Seconds until nothing moves any more, and the last frame.
    let run = |w: &mut Weather, prefs: &mut WeatherPrefs, whole: bool| {
        let mut held = tick(w, prefs, true);
        for ticks in 1..400_u16 {
            let now = tick(w, prefs, true);
            let sum: f32 = now.clouds.iter().sum();
            assert!(!whole || close(sum, 1.0), "{sum}");
            let ways = now.clouds.iter().chain([&now.closing]);
            let steps = ways.zip(held.clouds.iter().chain([&held.closing]));
            let step = steps.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(step < 0.0051, "a step of {step}");
            if step <= 0.0 {
                return (f32::from(ticks) / 10.0, held);
            }
            held = now;
        }
        panic!("it never ends")
    };
    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let (seconds, rain) = run(&mut w, &mut prefs, false);
    assert!((19.0..21.0).contains(&seconds), "{seconds}");
    assert!(close(share(rain.clouds, CloudKind::Cumulonimbus), 1.0));
    assert!(close(rain.closing, rain.overcast) && rain.closing > 0.1);
    Weather::set_condition(&mut prefs, SNOW, true).expect("enabled");
    let (_, snow) = run(&mut w, &mut prefs, true);
    assert!(close(share(snow.clouds, CloudKind::Altostratus), 1.0));
    Weather::set_condition(&mut prefs, SNOW, false).expect("known");
    let (seconds, none) = run(&mut w, &mut prefs, false);
    assert!((19.0..21.0).contains(&seconds), "{seconds}");
    assert_eq!((none.clouds, none.closing), ([0.0; 7], 0.0));

    // A change half way goes on from what is drawn.
    let mut drawn = none.clouds;
    for (pick, ticks) in [(HEAVY_RAIN, 100), (SNOW, 60), (LIGHT_RAIN, 60), (SNOW, 30)] {
        Weather::set_condition(&mut prefs, pick, true).expect("enabled");
        for _ in 0..ticks {
            let now = tick(&mut w, &mut prefs, true).clouds;
            let step = now.iter().zip(drawn).map(|(a, b)| (a - b).abs());
            assert!(step.fold(0.0, f32::max) < 0.0051, "{pick}: a jump");
            drawn = now;
        }
    }
    assert!(drawn.iter().filter(|&&share| share > 0.1).count() > 1);

    Weather::set_condition(&mut prefs, HEAVY_RAIN, true).expect("enabled");
    let loading = tick(&mut w, &mut prefs, false);
    assert_eq!((loading.clouds, loading.closing), ([0.0; 7], 0.0));
    let arrived = tick(&mut w, &mut prefs, true);
    assert_eq!(
        (arrived.clouds, arrived.closing),
        (rain.clouds, rain.closing)
    );
    w.clear_now(&mut prefs);
    assert_eq!(tick(&mut w, &mut prefs, true).clouds, [0.0; 7]);
}
