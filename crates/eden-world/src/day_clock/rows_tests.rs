//! Every row of the Day and Night window changes what the passes are handed.

use eden_assets::material::BlendFactor;
use eden_client::day_night::lights::{
    Bearer, Burner, DrawKind, EffectPart, FlameDraw, Glow, TextureSample,
};
use eden_client::day_night::rows::{light_settings, settings, shadow_settings};
use eden_client::options::{Domain, OptionsPrefs, PrefId, spec};
use eden_render::shadow::settings::ShadowMode;
use eden_ui::game::day_night_window::{MapSky, Now, idle, shown};

use super::*;
use crate::day_lights::begin;
use crate::map_load::clock::MapClock;

/// Kamadan, a coast.
const KAMADAN: u32 = 449;
/// A map without a day.
const INDOORS: u32 = 27;

/// Two fires that burn, one nearer, and to their sides a weapon that glows and
/// a spell.
fn burn(clock: &mut MapClock) {
    let (eye, focus) = ([0.0, 0.0, -300.0], [900.0, 0.0, -100.0]);
    begin(clock, (eye, focus), (1.6, 1.0));
    let Some(fires) = clock.lights.shown() else {
        return;
    };
    let flame = FlameDraw {
        kind: DrawKind {
            blend: Some((BlendFactor::SrcAlpha, BlendFactor::One)),
            depth_write: false,
            alpha_test: false,
            bones: false,
        },
        triangles: 2,
        sample: TextureSample {
            mean: [0.5, 0.3, 0.1],
            bright: [1.0, 0.55, 0.15],
            bright_weight: 16.0,
            lit_strength: 0.6,
        },
        factor_alpha: 255,
    };
    for (i, x) in [500.0, 1500.0].into_iter().enumerate() {
        fires.see(
            (&flame, Burner::Cloud(i, 0)),
            (std::iter::once([x, 0.0, -50.0]), 20.0),
            None,
        );
    }
    fires.see_glow(Glow {
        key: 0,
        position: [900.0, 400.0, -50.0],
        size: 20.0,
        sample: flame.sample,
        fixed: false,
        bearer: Bearer::Nobody,
        worn: false,
    });
    fires.see_effect(EffectPart {
        effect: 1,
        part: 0,
        sample: flame.sample,
        tint: [1.0; 3],
        centre: [900.0, -400.0, -50.0],
        radius: 40.0,
        fill: 1.0,
    });
}

/// All that the passes are handed on the second of two frames, a second
/// apart, with the options `prefs` on `map`.
fn handed(prefs: &OptionsPrefs, map: u32) -> String {
    let own = (ShadowMode::Dynamic, 4096);
    let mut clock = MapClock::new();
    clock.water_hold = Some(1.0);
    clock.day.waits = true;
    clock.day.shadows.set(shadow_settings(prefs), false);
    clock.lights.set(light_settings(prefs));
    let mut out = String::new();
    for second in [0.0, 1.0] {
        let day = &mut clock.day;
        day.held = Some(Moment {
            utc_seconds: SHOT_SECONDS + second,
            local_hours: 4.5,
            map_sun: None,
        });
        let inputs = DayInputs {
            settings: settings(prefs),
            set: true,
            on: true,
            map,
        };
        day.set(inputs, Duration::ZERO);
        // Low: some of the night is in the sky at the map's own time.
        day.shine(Some([0.995, 0.0, 0.1]));
        day.moved(true, true, Duration::ZERO);
        let clear = WeatherFrame::CLEAR;
        let water = day.water(&clear, [0.6, 0.0, 0.8], second, None);
        out = format!(
            "{:?} {:?} {:?} {water:?} {:?} {:?} {:?} {:?}",
            day.light(),
            day.sky(&clear, [0.5; 3]),
            day.finish(&clear),
            day.shadows.under(&clear),
            day.shadows.reach([0.0; 3]),
            day.shadows.soft(),
            day.shadow_map(own, false),
        );
    }
    burn(&mut clock);
    clock.lights.finish(None);
    format!("{out} {:?}", clock.lights.drawn(1.0))
}

/// The rows that change nothing that is handed on `map`, at neither end of
/// their range, from any of `starts`; and how many rows there are.
fn dead_rows(map: u32, starts: &[&[(EdenPref, u32)]]) -> (Vec<EdenPref>, usize) {
    let starts: Vec<_> = starts
        .iter()
        .map(|&set| {
            let mut prefs = OptionsPrefs::new();
            for &(pref, value) in set {
                prefs.set(PrefId::Eden(pref), value);
                assert_eq!(prefs.get(PrefId::Eden(pref)), value, "{pref:?}");
            }
            let drawn = handed(&prefs, map);
            (prefs, drawn)
        })
        .collect();
    let mut rows = 0_usize;
    let mut dead = Vec::new();
    for pref in shown(true) {
        rows = rows.saturating_add(1);
        let (low, high) = match spec(PrefId::Eden(pref)).map(|s| s.domain) {
            Some(Domain::Range(low, high)) => (low, high),
            _ => (0, 1),
        };
        let seen = starts.iter().any(|(start, drawn)| {
            [low, high].into_iter().any(|value| {
                let mut prefs = start.clone();
                prefs.set(PrefId::Eden(pref), value);
                handed(&prefs, map) != *drawn
            })
        });
        if !seen {
            dead.push(pref);
        }
    }
    (dead, rows)
}

/// Each row, at one end of its range or the other, is seen by day or by
/// night: a row that nothing reads must not show.
///
/// Fails, naming the row, when `DayLights::drawn` drops the shadows' switch or
/// `DayShadows::soft` is always `None`.
#[test]
fn every_row_shown_changes_what_is_drawn() {
    use EdenPref as P;
    let (dead, rows) = dead_rows(
        KAMADAN,
        &[
            &[(P::DayNightClockMode, 2), (P::DayNightFixedHour, 1600)],
            &[
                (P::DayNightClockMode, 2),
                (P::DayNightFixedHour, 2300),
                (P::DayNightAuroraMode, 1),
            ],
            &[(P::DayNightClockMode, 1)],
            &[(P::DayNightPlaceSun, 1)],
            // The map's own clouds show without the others.
            &[(P::DayNightClouds, 0)],
            &[(P::DayNightReplaceSky, 1)],
        ],
    );
    assert!(rows > 50, "{rows} rows");
    assert_eq!(dead, [], "rows that change nothing");
}

/// The rows the window greys are those that change nothing, no more and no
/// fewer: on a map without a day, at the map's own time, there without clouds
/// and a sun, and there under a replaced sky. Indoors the two rows that may bring a day elsewhere stay.
///
/// Fails when a row's `needs` is dropped or changed in the window's table.
#[test]
fn the_rows_greyed_are_the_idle_ones() {
    use EdenPref as P;
    let kept = [(P::DayNightChangeTime, 0)];
    let bare = [
        (P::DayNightChangeTime, 0),
        (P::DayNightClouds, 0),
        (P::DayNightSunAndMoon, 0),
    ];
    let replaced = [(P::DayNightChangeTime, 0), (P::DayNightReplaceSky, 1)];
    let cases: [(_, _, &[_], &[_]); 4] = [
        (
            INDOORS,
            MapSky::Own,
            &[],
            &[P::DayNightChangeTime, P::DayNightRegion],
        ),
        (KAMADAN, MapSky::Day, &kept, &[]),
        (KAMADAN, MapSky::Day, &replaced, &[]),
        (KAMADAN, MapSky::Day, &bare, &[P::DayNightRegion]),
    ];
    for (map, sky, set, stay) in cases {
        let with = |more: &[_]| [set, more].concat();
        let (mut dead, _) = dead_rows(
            map,
            &[
                &with(&[(P::DayNightClockMode, 1)]),
                &with(&[
                    (P::DayNightClockMode, 2),
                    (P::DayNightFixedHour, 2300),
                    (P::DayNightAuroraMode, 1),
                ]),
                // A sun under the horizon takes the highlights with it.
                &with(&[(P::DayNightPlaceSun, 1), (P::DayNightSunElevation, 0)]),
            ],
        );
        dead.retain(|pref| !stay.contains(pref));
        let mut prefs = OptionsPrefs::new();
        for &(pref, value) in set {
            prefs.set(PrefId::Eden(pref), value);
        }
        let now = Now {
            map: sky,
            canopy: true,
            ..Now::default()
        };
        assert_eq!(
            dead,
            idle(&prefs, &now, true).collect::<Vec<_>>(),
            "{set:?}"
        );
    }
}
