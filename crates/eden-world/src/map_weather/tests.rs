use eden_client::options::{EdenPref, OptionsPrefs, PrefId};

use super::*;

/// The Options rows reach the weather's prefs: the switches, the gap,
/// the two conditions GWToolbox ships disabled; a row that did not move
/// keeps what a command set.
///
/// Fails when [`rows`] reads `WeatherFog` for `sandstorm`: Sandstorm stays
/// disabled.
#[test]
fn the_options_rows_reach_the_weather_prefs() {
    let mut prefs = OptionsPrefs::new();
    let mut w = MapWeather::default();
    w.set_rows(rows(&prefs));
    assert_eq!(w.prefs, WeatherPrefs::default(), "the default rows: off");

    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    prefs.set(PrefId::Eden(EdenPref::WeatherChangeMin), 3);
    prefs.set(PrefId::Eden(EdenPref::WeatherChangeMax), 9);
    prefs.set(PrefId::Eden(EdenPref::WeatherSandstorm), 1);
    w.set_rows(rows(&prefs));
    assert!(w.prefs.enabled && !w.prefs.auto_weather);
    assert_eq!(w.prefs.change_minutes, (3.0, 9.0));
    let enabled = |name| w.prefs.conditions[w.prefs.find(name).expect("preset")].enabled;
    assert!(enabled(eden_client::weather::SANDSTORM));
    assert!(!enabled(eden_client::weather::FOG));

    let lines = w.command(&Command::Weather(vec!["auto".to_owned()]));
    assert_eq!(lines.len(), 1);
    w.set_rows(rows(&prefs));
    assert!(
        w.prefs.auto_weather,
        "the same rows again: the command's auto kept"
    );
    assert_eq!(w.rows_back(), (true, None), "follow map, back to its row");
}

/// The weather window's `active` box shows one condition by name and turns
/// the rest off; unticked, none; a disabled one is refused. Fails when
/// `activate` ignores `on`.
#[test]
fn the_window_s_active_box_shows_one_condition() {
    let mut w = MapWeather::default();
    w.activate("Heavy Rain", true);
    assert_eq!(w.showing().as_deref(), Some("Heavy Rain"));
    w.activate("Snow", true);
    assert_eq!(w.showing().as_deref(), Some("Snow"));
    w.activate("Snow", false);
    assert_eq!(w.showing(), None);
    w.activate(eden_client::weather::FOG, true);
    assert_eq!(w.showing(), None, "fog ships disabled");
    w.activate("no such weather", true);
    assert_eq!(w.showing(), None);
}

/// The forced-climate row forces the climate
/// (automatic weather on, the follow-map row off), `/climate off` sends both
/// rows back off, and ticking "follow map" clears the force. Fails when
/// `set_rows` does not force (`set_forced` dropped).
#[test]
fn the_forced_climate_row_drives_the_override() {
    use eden_client::weather::{Climate, climate_row};
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    prefs.set(
        PrefId::Eden(EdenPref::WeatherClimate),
        climate_row(Some(Climate::Volcanic)),
    );
    let mut w = MapWeather::default();
    w.set_rows(rows(&prefs));
    assert_eq!(w.state.forced_climate(), Some(Climate::Volcanic));
    assert!(w.prefs.auto_weather);
    assert_eq!(w.rows_back(), (false, Some(Climate::Volcanic)));

    prefs.set(PrefId::Eden(EdenPref::WeatherAuto), 1);
    w.set_rows(rows(&prefs));
    assert_eq!(w.rows_back(), (true, None), "follow map ticked: no force");

    prefs.set(PrefId::Eden(EdenPref::WeatherAuto), 0);
    prefs.set(
        PrefId::Eden(EdenPref::WeatherClimate),
        climate_row(Some(Climate::Arid)),
    );
    w.set_rows(rows(&prefs));
    let _ = w.command(&Command::Climate(vec!["off".to_owned()]));
    assert_eq!(w.rows_back(), (false, None), "/climate off");
}

/// A map the exe has no `AreaInfo` row for has no climate, so automatic
/// weather rolls nothing there; the frame stays clear.
///
/// Fails when [`map_area`] gives a missing row `Some(MapArea::default())`: it
/// reads as Temperate.
#[test]
fn a_missing_area_row_gives_no_weather() {
    let (missions, tables) = (MissionNames::empty(), MapTables::default());
    assert_eq!(map_area(&missions, &tables, 28), None);

    let mut w = MapWeather::default();
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    prefs.set(PrefId::Eden(EdenPref::WeatherAuto), 1);
    w.set_rows(rows(&prefs));
    w.set_map(Some(28), |m| map_area(&missions, &tables, m));
    assert_eq!(w.state.climate(w.map.as_ref()), None);
    let start = Instant::now();
    for s in 0..5 {
        w.tick(start + std::time::Duration::from_secs(s), true);
    }
    assert_eq!(w.prefs.active, None);
    let frame = w.applied();
    assert_eq!((frame.condition, frame.precipitation), (None, None));
    assert!(frame.overcast == 0.0 && frame.intensity == 0.0);
}

/// Off: every tick is the clear frame and the passes are never handed
/// an overcast; on, an eased overcast is handed while it moves.
///
/// Fails when every tick reports `moved`: the off ticks say moved.
#[test]
fn off_never_moves_the_overcast() {
    let mut w = MapWeather::default();
    let start = Instant::now();
    for s in 0..3 {
        assert!(!w.tick(start + std::time::Duration::from_secs(s), true));
    }
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    w.set_rows(rows(&prefs));
    w.command(&Command::Weather(vec![
        "heavy".to_owned(),
        "rain".to_owned(),
    ]));
    let at = |ms: u64| start + std::time::Duration::from_millis(3000 + ms);
    // The swap tick, then the fade and the overcast ease in.
    assert!(!w.tick(at(0), true));
    assert!(w.tick(at(100), true));
    assert!(w.applied().overcast > 0.0);
    // Frozen: no time passes, nothing moves.
    assert!(!w.tick(at(5000), false));
}

/// Off, the tick hands no shared wind (every consumer
/// keeps today's path); a settled Sandstorm on a held clock hands one at
/// its own strength, the clock standing still.
/// Fails when the wind is ticked before the frame: the settled start's first
/// tick hands `None`.
#[test]
#[allow(clippy::float_cmp, reason = "a settled cross-fade, exactly 1")]
fn the_shared_wind_follows_the_shown_condition() {
    let mut w = MapWeather::default();
    w.set_client_wind(ClientWind {
        azimuth: Some(0.5),
        force: 100.0,
    });
    let start = Instant::now();
    for s in 0..3 {
        w.tick(start + std::time::Duration::from_secs(s), true);
        assert_eq!(w.wind(), None);
    }
    let mut w = MapWeather::settled("Sandstorm").expect("a preset");
    w.tick(Instant::now(), false);
    let wind = w.wind().expect("a condition shows");
    assert!(wind.weather == 1.0 && wind.strength > 0.99, "{wind:?}");
    w.tick(Instant::now(), false);
    assert_eq!(w.wind().map(|x| x.travel), Some(wind.travel), "held");
}

/// The condition's own sounds reach the audio while it shows:
/// Heavy Rain settled plays its claps (one within its 6-60 s interval
/// after the first, schedule-only, tick); the weather off, or the world
/// map up, plays nothing.
///
/// Fails when `tick` does not step the sounds: no play.
#[test]
#[allow(clippy::float_cmp, reason = "the exact default gain")]
fn the_showing_conditions_sounds_play_and_nothing_plays_while_off() {
    let start = Instant::now();
    let ticks = |w: &mut MapWeather| {
        let mut plays = Vec::new();
        for k in 0..=240_u64 {
            w.tick(start + std::time::Duration::from_millis(500 * k), true);
            plays.extend(w.take_sounds());
        }
        plays
    };
    let mut rain = MapWeather::settled("Heavy Rain").expect("a preset");
    let plays = ticks(&mut rain);
    assert!(!plays.is_empty(), "a clap within 120 s");
    assert!(
        plays.iter().all(
            |(p, gain)| eden_client::weather::thunder::CLAP_SOUNDS.contains(&p.file)
                && p.offset.is_none()
                && *gain == 1.0
        ),
        "{plays:?}"
    );
    assert!(
        ticks(&mut MapWeather::default()).is_empty(),
        "the weather off"
    );
    let mut hidden = MapWeather::settled("Heavy Rain").expect("a preset");
    hidden.set_view(true, true);
    assert!(ticks(&mut hidden).is_empty(), "under the world map");
}

/// The fog drifts on the shared wind: its time is the
/// wind's travel (the gusts integrated), not the weather's clock; its
/// heading the composed one; its strength never below the map's own
/// (Fog, tilt 0, on a map at force 400 drifts at 0.5).
///
/// Fails with `time: self.seconds`: 40 ≠ the travel at 40 s.
#[test]
#[allow(clippy::float_cmp, reason = "values copied through")]
fn the_fog_drifts_on_the_shared_winds_travel() {
    let mut w = MapWeather::settled("Fog").expect("a preset");
    w.set_client_wind(ClientWind {
        azimuth: Some(1.0),
        force: 400.0,
    });
    w.seconds = 40.0;
    w.wind_clock = WindClock::at(40.0, 0.0);
    w.tick(Instant::now(), false);
    let wind = w.wind().expect("a condition shows");
    let fog = w.fog_terms(0.0).expect("Fog has an air");
    assert_eq!(fog.time, wind.travel);
    assert!(
        (fog.time - 40.0).abs() > 0.1,
        "the gusts move it: {}",
        fog.time
    );
    let len = fog.wind[0].hypot(fog.wind[1]);
    assert!(
        (fog.wind[0] / len - wind.dir[0]).abs() < 1e-5
            && (fog.wind[1] / len - wind.dir[1]).abs() < 1e-5,
        "{:?} vs {:?}",
        fog.wind,
        wind.dir
    );
    assert!(fog.wind_strength >= 0.5 - 1e-6, "{}", fog.wind_strength);
}

/// `EDEN_WEATHER`'s settled start: on a held clock (`dt` 0) the first
/// tick hands the condition's own `ambient` as the overcast, faded fully
/// in; a second moves nothing. An unknown name gives no weather (the
/// shot stays today's).
///
/// Fails when `Weather::settled` starts with `overcast: 0.0`: the held tick
/// hands 0.
#[test]
#[allow(clippy::float_cmp, reason = "the preset's own value, copied")]
fn a_settled_start_shows_its_overcast_on_a_held_clock() {
    assert!(MapWeather::settled("drizzle").is_none());
    let mut w = MapWeather::settled("HEAVY rain").expect("a preset");
    let index = w.prefs.find("Heavy Rain").expect("a preset");
    let ambient = w.prefs.conditions[index].ambient;
    assert!(ambient > 0.0);
    assert!(w.running());
    assert!(
        w.tick(Instant::now(), false),
        "handed on the first held tick"
    );
    let frame = w.applied();
    assert_eq!(frame.overcast, ambient);
    assert_eq!((frame.condition, frame.intensity), (Some(index), 1.0));
    assert!(!w.tick(Instant::now(), false), "held: nothing moves");
    // A condition GWToolbox ships disabled is enabled by the switch.
    let fog = MapWeather::settled("fog").expect("a preset");
    assert_eq!(fog.prefs.active, fog.prefs.find("Fog"));
}

/// `EDEN_WEATHER_WET`'s start: the surfaces settle at the level asked
/// for, not the condition's own, and a held tick keeps it.
/// Fails when `settled_at` ignores the level: the preset's level.
#[test]
fn a_settled_start_takes_the_wetness_asked_for() {
    let mut w = MapWeather::settled_at("heavy rain", Some(0.5)).expect("a preset");
    w.tick(Instant::now(), false);
    w.tick(Instant::now(), false);
    assert!(
        (w.frame.wetness - 0.5).abs() < 1e-4,
        "wetness {}",
        w.frame.wetness
    );
}

/// GWToolbox's no-sky maps take no weather, the manual
/// condition included: a dungeon and the Depths of Tyria show nothing; the
/// Domain of Anguish (no climate, but a sky) shows the rain.
///
/// Fails when `weathered` leaves out `sheltered`: the dungeon rains.
#[test]
fn a_dungeon_takes_no_weather_but_the_domain_of_anguish_does() {
    use eden_client::weather::climate::{KIND_DUNGEON, region};
    let rain_in = |area: MapArea| {
        let mut w = MapWeather::settled("heavy rain").expect("a preset");
        w.set_map(Some(9_999), |_| Some(area));
        w.tick(Instant::now(), false);
        w.applied().precipitation.is_some() && w.wants_occlusion()
    };
    assert!(!rain_in(MapArea {
        kind: KIND_DUNGEON,
        ..MapArea::default()
    }));
    assert!(!rain_in(MapArea {
        region: region::DEPTHS_OF_TYRIA,
        ..MapArea::default()
    }));
    assert!(rain_in(MapArea {
        region: region::DOMAIN_OF_ANGUISH,
        ..MapArea::default()
    }));
    assert!(rain_in(MapArea::default()));
}

/// On a map with no sky a settled Heavy Rain shows nothing: no rain falls, no
/// occlusion map, no surface level, no fog; the same weather outdoors shows all
/// of them.
///
/// Fails when the tick has `loaded: self.loaded` (the sky ignored): the rain
/// falls indoors.
#[test]
fn a_map_with_no_sky_is_never_weathered() {
    let mut indoor = MapWeather::settled("heavy rain").expect("a preset");
    indoor.set_outdoors(false);
    indoor.tick(Instant::now(), false);
    let f = indoor.applied();
    assert!(f.precipitation.is_none() && f.condition.is_none(), "{f:?}");
    assert!(!indoor.wants_occlusion());
    assert!(!indoor.surface_terms().live());
    assert!(indoor.fog_terms(0.0).is_none());

    let mut outdoor = MapWeather::settled("heavy rain").expect("a preset");
    outdoor.tick(Instant::now(), false);
    assert!(outdoor.applied().precipitation.is_some());
    assert!(outdoor.wants_occlusion() && outdoor.surface_terms().live());
}

/// A ramp's rows are its `v` 0.5, 0.25 and 0 rows (row 0 the
/// zenith), averaged over the azimuth and premultiplied by alpha.
///
/// Fails when the rows are read bottom-up: the zenith is the horizon's.
#[test]
fn the_mirrored_sky_reads_the_ramp_by_elevation() {
    // 2 wide, 5 tall: row y holds grey 50 * y; the second column half
    // transparent.
    let mut rgba = Vec::new();
    for y in 0..5_u8 {
        rgba.extend_from_slice(&[50 * y, 50 * y, 50 * y, 255]);
        rgba.extend_from_slice(&[50 * y, 50 * y, 50 * y, 0]);
    }
    let rows = ramp_rows(2, 5, &rgba).expect("rows");
    let grey = |y: f32| 50.0 * y / 255.0 * 0.5;
    for (got, y) in rows.iter().zip([2.0, 1.0, 0.0]) {
        assert!(
            got.iter().all(|c| (c - grey(y)).abs() < 1e-5),
            "{got:?} at row {y}"
        );
    }
    assert!(ramp_rows(2, 5, &rgba[..8]).is_none());
    assert!(ramp_rows(0, 5, &rgba).is_none());
    // The clouds' mean, premultiplied: one white opaque texel, one clear.
    let mean = premultiplied_mean(&[255, 255, 255, 255, 255, 255, 255, 0]).expect("a mean");
    assert!(mean.iter().all(|c| (c - 0.5).abs() < 1e-6), "{mean:?}");
    assert!(premultiplied_mean(&[]).is_none());
}

/// The weather source: off asks
/// for no occlusion map and puts nothing on a surface; a settled Heavy
/// Rain wets and ripples, a settled Snow covers and frosts.
///
/// Fails when `wants_occlusion` returns `true` while off.
#[test]
fn surface_terms_follow_the_condition_and_off_puts_none() {
    let mut off = MapWeather::default();
    off.tick(Instant::now(), true);
    assert!(!off.wants_occlusion());
    assert!(!off.surface_terms().live());

    let mut rain = MapWeather::settled("heavy rain").expect("a preset");
    rain.tick(Instant::now(), false);
    let t = rain.surface_terms();
    assert!(rain.wants_occlusion());
    assert!(t.wet > 0.0 && t.rain > 0.0, "{t:?}");
    assert!(t.snow == 0.0 && t.frost == 0.0, "{t:?}");

    let mut snow = MapWeather::settled("snow").expect("a preset");
    snow.tick(Instant::now(), false);
    let t = snow.surface_terms();
    assert!(t.snow > 0.0 && t.frost > 0.0 && t.rain == 0.0, "{t:?}");
}

/// The water rings under rain as the puddles do, under a
/// snow-depositing condition at [`SNOW_ON_WATER`] of it, and not under
/// ash or dust, nor with the weather off. The puddles keep no rain under
/// snow.
///
/// Fails on rings from rain only (the blizzard's 0).
#[test]
fn the_water_rings_under_rain_and_snow_but_not_ash() {
    let mut off = MapWeather::default();
    off.tick(Instant::now(), true);
    assert_eq!(off.water_rings(), 0.0);

    let mut rain = MapWeather::settled("heavy rain").expect("a preset");
    rain.tick(Instant::now(), false);
    assert!(rain.water_rings() > 0.0);
    assert_eq!(rain.water_rings(), rain.surface_terms().rain);

    let mut blizzard = MapWeather::settled("blizzard").expect("a preset");
    blizzard.tick(Instant::now(), false);
    let rings = blizzard.water_rings();
    assert!(rings > 0.0, "a blizzard rings the water");
    assert_eq!(rings, SNOW_ON_WATER * blizzard.frame.intensity);
    assert!(
        blizzard.surface_terms().rain == 0.0,
        "no puddle rain under snow"
    );

    let mut ash = MapWeather::settled("ashfall").expect("a preset");
    ash.tick(Instant::now(), false);
    assert!(ash.water_rings() == 0.0, "ash does not ring the water");
}

/// The client keeps its world running under the opaque map, so the weather does
/// too: a fade under way goes on while the map is up and, when it closes, every
/// frame is the one a twin that never opened the map shows (no re-onset, no
/// snap); a settled condition's overcast never leaves.
///
/// Fails when the map hides the condition, eases the overcast out and it snaps
/// back at `ambient` on close.
#[test]
#[allow(clippy::float_cmp, reason = "a settled share, exactly 1; held values")]
fn the_world_map_neither_hides_nor_restarts_the_weather() {
    let start = Instant::now();
    let at = |ms: u64| start + std::time::Duration::from_millis(ms);
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    let pick = |w: &mut MapWeather| {
        w.set_rows(rows(&prefs));
        w.tick(at(0), true);
        w.command(&Command::Weather(vec![
            "heavy".to_owned(),
            "rain".to_owned(),
        ]));
    };
    let (mut seen, mut twin) = (MapWeather::default(), MapWeather::default());
    pick(&mut seen);
    pick(&mut twin);
    // 0.5 s into the 2 s onset the map opens; it closes at 1.5 s.
    for k in 1..=200_u64 {
        seen.set_view(true, (30..90).contains(&k));
        seen.tick(at(16 * k), true);
        twin.tick(at(16 * k), true);
        assert_eq!(seen.frame, twin.frame, "tick {k}");
    }
    let settled = seen.applied();
    assert!(settled.intensity == 1.0 && settled.overcast > 0.0);
    seen.set_view(true, true);
    for k in 201..=400_u64 {
        seen.tick(at(16 * k), true);
        assert_eq!(seen.applied().overcast, settled.overcast, "under the map");
    }
    seen.set_view(true, false);
    seen.tick(at(16 * 401), true);
    assert_eq!(
        seen.applied().overcast,
        settled.overcast,
        "closed: no re-onset"
    );
}

/// Through switches (Heavy Rain → Blizzard →
/// Ashfall) every channel the passes read moves without a jump: the
/// overcast, the water's rings, the puddles' rain, the frost and the
/// air's fog; each step at 60 Hz is under 5 % of that channel's range
/// over the run.
///
/// Fails on a switch that hands only the incoming condition on (the rings drop
/// from 1 to 0 on the first frame of the switch).
#[test]
#[allow(clippy::float_cmp, reason = "a settled share, exactly 1")]
fn a_switch_moves_every_pass_channel_without_a_jump() {
    let start = Instant::now();
    let at = |k: u64| start + std::time::Duration::from_millis(16 * k);
    let mut w = MapWeather::settled("heavy rain").expect("a preset");
    let sample = |w: &MapWeather| {
        let t = w.surface_terms();
        [
            w.frame.overcast,
            w.water_rings(),
            t.rain,
            t.frost,
            w.fog_terms(0.0).map_or(0.0, |f| f.density),
        ]
    };
    let mut rows = Vec::new();
    w.tick(at(0), true);
    rows.push(sample(&w));
    let mut k = 1;
    for next in ["blizzard", "ashfall"] {
        w.command(&Command::Weather(vec![next.to_owned()]));
        for _ in 0..180 {
            w.tick(at(k), true);
            rows.push(sample(&w));
            k += 1;
        }
        let f = w.applied();
        assert!(f.outgoing.is_none() && f.intensity == 1.0, "{next} settled");
    }
    for channel in 0..5 {
        let range = rows
            .iter()
            .map(|r| r[channel].abs())
            .fold(0.0_f32, f32::max);
        for (i, pair) in rows.windows(2).enumerate() {
            let step = (pair[1][channel] - pair[0][channel]).abs();
            assert!(
                step <= 0.05 * range + 1e-6,
                "channel {channel}, frame {i}: {step} of {range}"
            );
        }
    }
}

/// Through a switch (Sandstorm → Fog) and the clear's fade-out, 1000 s into the
/// wind's travel, the noise offsets both fogs scroll by
/// (`eden_render::fog::volume::FogDrift`, carried as the fog pass carries them)
/// move each 60 Hz frame by at most the fastest drift's rate times the frame's
/// travel, ~15 world units (the noise scale is 420).
///
/// **Fails if** each frame takes the closed form (`rate × travel`): the heading
/// and strength moving with the cross-fade make it leap. The run checks that
/// leap is there.
#[test]
fn the_fog_noise_scrolls_smoothly_through_a_ramp() {
    use eden_render::fog::volume::FogDrift;
    let start = Instant::now();
    let at = |k: u64| start + std::time::Duration::from_millis(16 * k);
    let mut w = MapWeather::settled("Sandstorm").expect("a preset");
    w.set_client_wind(ClientWind {
        azimuth: Some(2.5),
        force: 100.0,
    });
    w.seconds = 1000.0;
    w.wind_clock = WindClock::at(1000.0, 1.0);
    let offsets = |d: &FogDrift| [d.analytic, [d.volume[0], d.volume[1]]];
    let (mut carried, mut held): (Option<FogDrift>, Option<FogDrift>) = (None, None);
    let (mut worst, mut closed_worst, mut frames, mut faded) = (0.0_f32, 0.0_f32, 0, false);
    let mut step = |w: &mut MapWeather, k: u64| {
        w.tick(at(k), true);
        let Some(terms) = w.fog_terms(0.0) else {
            (carried, held, faded) = (None, None, true);
            return;
        };
        let now = carried.map_or_else(|| FogDrift::settled(&terms), |d| d.next(&terms));
        let closed = FogDrift::settled(&terms);
        if let (Some(before), Some(closed_before)) = (carried, held) {
            for (a, b) in offsets(&before).iter().zip(offsets(&now)) {
                worst = worst.max((b[0] - a[0]).hypot(b[1] - a[1]));
            }
            for (a, b) in offsets(&closed_before).iter().zip(offsets(&closed)) {
                closed_worst = closed_worst.max((b[0] - a[0]).hypot(b[1] - a[1]));
            }
            frames += 1;
        }
        (carried, held) = (Some(now), Some(closed));
    };
    let mut k = 0;
    for _ in 0..240 {
        step(&mut w, k);
        k += 1;
    }
    w.command(&Command::Weather(vec!["fog".to_owned()]));
    for _ in 0..240 {
        step(&mut w, k);
        k += 1;
    }
    w.command(&Command::Weather(vec!["off".to_owned()]));
    for _ in 0..600 {
        step(&mut w, k);
        k += 1;
    }
    // Sandstorm's drift 220 a second at the volume's top factor 4, with
    // the gusts' 1.4 on a 16 ms frame.
    let bound = 220.0 * 4.0 * 1.4 * 0.016;
    println!(
        "fogramp: {frames} frames, faded out {faded}: worst step {worst} (bound {bound}), \
         closed form {closed_worst}"
    );
    assert!(frames > 400, "the fog showed through the run: {frames}");
    assert!(worst <= bound, "worst step {worst} > {bound}");
    assert!(
        closed_worst > 4.0 * bound,
        "the run moves the rates: {closed_worst}"
    );
}

/// What the occlusion maps and the sheltered surfaces are handed
/// (`surface_terms`, all of it) is the same under Heavy Rain whatever the map's
/// wind and the fall's tilt. The maps themselves look straight down
/// (`occlusion` test `the_shelter_is_straight_below_its_roof`).
///
/// **Fails if** a lean along the fall is fed back into the terms (tilt 60
/// then leans the maps `tan 60` per unit of fall).
#[test]
fn the_shelter_ignores_the_wind_and_the_tilt() {
    let start = Instant::now();
    let at = |k: u64| start + std::time::Duration::from_millis(16 * k);
    let terms = |azimuth: f32, force: f32, tilt: f32| {
        let mut w = MapWeather::settled("heavy rain").expect("a preset");
        let i = w.prefs.active.expect("active");
        w.prefs
            .conditions
            .get_mut(i)
            .expect("the condition")
            .wind_tilt = tilt;
        w.set_client_wind(ClientWind {
            azimuth: Some(azimuth),
            force,
        });
        for k in 0..30 {
            w.tick(at(k), true);
        }
        (w.surface_terms(), w.wants_occlusion())
    };
    let still = terms(0.0, 0.0, 0.0);
    assert!(still.1 && still.0.rain > 0.0, "raining: {still:?}");
    for (azimuth, force, tilt) in [(1.0, 400.0, 0.0), (2.5, 100.0, 60.0), (4.0, 800.0, 85.0)] {
        assert_eq!(
            terms(azimuth, force, tilt),
            still,
            "wind {azimuth} at {force}, tilt {tilt}"
        );
    }
}

/// **The puddles' and the water's ring rate follows the rain's drop density**.
/// Settled: Heavy Rain 1, Light Rain 1/14, Fog's drizzle 1/35. Through the
/// fade-out of `/weather off` it only falls, to 0. The rings a rate makes per
/// area per second follow it (`surface` test
/// `ripples_per_second_follow_the_rain_rate`).
///
/// **Fails if** the rate is the condition's share (every settled rain rings at
/// 1).
#[test]
fn the_puddles_ring_as_hard_as_it_rains() {
    let rate = |name: &str| {
        let mut w = MapWeather::settled(name).expect("a preset");
        w.tick(Instant::now(), false);
        (w.rain_rate(), w.surface_terms().rain)
    };
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    let heavy = rate("heavy rain");
    let light = rate("light rain");
    let fog = rate("fog");
    assert!(close(heavy.0, 1.0) && close(heavy.1, 1.0), "{heavy:?}");
    assert!(close(light.0, 0.05 / 0.7), "{light:?}");
    assert!(close(fog.0, 0.02 / 0.7), "{fog:?}");
    assert!(fog.0 < light.0 && light.0 < heavy.0);
    assert!(close(rate("blizzard").0, 0.0), "snow is no rain");
    let start = Instant::now();
    let at = |k: u64| start + std::time::Duration::from_millis(16 * k);
    let mut w = MapWeather::settled("heavy rain").expect("a preset");
    w.tick(at(0), true);
    w.command(&Command::Weather(vec!["off".to_owned()]));
    let mut last = w.rain_rate();
    for k in 1..=1200 {
        w.tick(at(k), true);
        let now = w.rain_rate();
        assert!(now <= last + 1e-6, "frame {k}: {now} after {last}");
        last = now;
    }
    assert!(last < 1e-3, "faded out: {last}");
}

/// Every air and veil is the
/// zone haze, no tint over it (the client's only air colour is the haze).
///
/// **Fails if** any condition's fog mixes a tint over the haze.
#[test]
fn every_air_and_veil_takes_the_zone_haze() {
    for name in [
        "Fog",
        "Sandstorm",
        "Blizzard",
        "Ashfall",
        "Heavy Rain",
        "Light Rain",
        "Snow",
    ] {
        let mut w = MapWeather::settled(name).expect("a preset");
        w.tick(Instant::now(), false);
        let fog = w.fog_terms(0.0).expect("an air or a veil");
        assert!(
            fog.tint_mix.abs() < f32::EPSILON,
            "{name}: {}",
            fog.tint_mix
        );
    }
}

/// **Rain and snow take a light veil**. None while dry; Heavy Rain's settled
/// veil is under half Fog's density, Light Rain's under Heavy Rain's; through
/// the clear's fade-out it only thins, to nothing, and through the onset back
/// it only thickens; through switches (Heavy Rain -> Snow -> Blizzard) no 60 Hz
/// step passes 5 % of the run's most.
///
/// **Fails if** the rain has no fog (`air` alone), or the veil
/// ignores the drops' density (Light Rain as thick as Heavy).
#[test]
fn rain_and_snow_veil_lightly_and_smoothly() {
    let density = |w: &MapWeather| w.fog_terms(0.0).map_or(0.0, |f| f.density);
    let settled = |name: &str| {
        let mut w = MapWeather::settled(name).expect("a preset");
        w.tick(Instant::now(), false);
        density(&w)
    };
    let mut dry = MapWeather::default();
    dry.tick(Instant::now(), true);
    assert!(dry.fog_terms(0.0).is_none(), "dry: no veil");
    let (heavy, light, fog) = (settled("heavy rain"), settled("light rain"), settled("fog"));
    assert!(heavy > 0.0 && light > 0.0, "{heavy} {light}");
    assert!(
        light < heavy && heavy < 0.5 * fog,
        "{light} < {heavy} < {fog} / 2"
    );
    let start = Instant::now();
    let at = |k: u64| start + std::time::Duration::from_millis(16 * k);
    let mut w = MapWeather::settled("heavy rain").expect("a preset");
    w.tick(at(0), true);
    let mut k = 1;
    let run = |w: &mut MapWeather, frames: u64, k: &mut u64| {
        let mut rows = Vec::new();
        for _ in 0..frames {
            w.tick(at(*k), true);
            rows.push(density(w));
            *k += 1;
        }
        rows
    };
    w.command(&Command::Weather(vec!["clear".to_owned()]));
    let out = run(&mut w, 1200, &mut k);
    assert!(out.windows(2).all(|p| p[1] <= p[0] + 1e-9), "thins only");
    assert!(
        out.last().is_some_and(|d| *d < 1e-6),
        "gone: {:?}",
        out.last()
    );
    w.command(&Command::Weather(vec!["heavy rain".to_owned()]));
    let back = run(&mut w, 1200, &mut k);
    assert!(
        back.windows(2).all(|p| p[1] + 1e-9 >= p[0]),
        "thickens only"
    );
    let mut rows = back;
    for next in ["snow", "blizzard"] {
        w.command(&Command::Weather(vec![next.to_owned()]));
        rows.extend(run(&mut w, 240, &mut k));
    }
    let most = rows.iter().copied().fold(0.0_f32, f32::max);
    for (i, p) in rows.windows(2).enumerate() {
        assert!(
            (p[1] - p[0]).abs() <= 0.05 * most + 1e-9,
            "frame {i}: {p:?} of {most}"
        );
    }
}

/// The window's edited lists replace the map's,
/// the rows still over them, the showing condition kept by name though its
/// place moved. Fails when `set_document` does not re-apply the rows: the
/// list's Sandstorm stays as sent.
#[test]
fn the_window_lists_replace_the_maps() {
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::WeatherSandstorm), 1);
    let mut w = MapWeather::default();
    w.set_rows(rows(&prefs));
    let snow = w.prefs.find("Snow").expect("preset");
    w.prefs.active = Some(snow);
    let mut conditions = w.prefs.conditions.clone();
    conditions.insert(0, eden_client::weather::condition::Condition::default());
    for c in &mut conditions {
        c.enabled = false;
    }
    let climates = w.prefs.climates.clone();
    w.set_document(conditions, climates);
    assert_eq!(w.prefs.conditions.len(), 8);
    assert_eq!(w.prefs.active, Some(snow.saturating_add(1)), "Snow, moved");
    let enabled = |name| w.prefs.conditions[w.prefs.find(name).expect("preset")].enabled;
    assert!(enabled(eden_client::weather::SANDSTORM), "its row wins");
}

/// `/weather clear` after rain leaves nothing on the next tick: no
/// overcast handed to the passes, no wet ground or rain on the surfaces,
/// no shared wind, no flash, and no thunder or rain sound queued or due.
///
/// **Fails if** `clear` only unsets the condition (the overcast and the
/// wet ground fade over seconds to minutes; queued claps still play).
#[test]
#[allow(clippy::float_cmp, reason = "exactly none")]
fn weather_clear_after_rain_leaves_nothing_behind() {
    let start = Instant::now();
    let mut w = MapWeather::settled("Heavy Rain").expect("a preset");
    // Rain long enough for a clap to be queued (not taken).
    for k in 0..=240_u64 {
        w.tick(start + std::time::Duration::from_millis(500 * k), true);
    }
    assert!(w.applied().overcast > 0.0 && w.surface_terms().live());
    assert!(
        !w.claps.is_empty() || !w.sound_plays.is_empty(),
        "something queued"
    );
    let lines = w.command(&Command::Weather(vec!["clear".to_owned()]));
    assert_eq!(lines, ["Weather cleared"]);
    assert!(w.tick(start + std::time::Duration::from_millis(120_050), true));
    assert_eq!(w.applied().overcast, 0.0);
    let t = w.surface_terms();
    assert!(t.wet == 0.0 && t.rain == 0.0 && t.snow == 0.0, "{t:?}");
    assert!(w.wind.is_none() && w.voices.flash() == 0.0);
    assert!(w.take_sounds().is_empty(), "nothing sounds after clear");
    assert!(
        w.take_silence() && !w.take_silence(),
        "the playing sounds stop, once"
    );
}

/// A condition showing when another map loads starts there as one just
/// picked, though no tick ran behind the loading screen: nothing falls on the
/// first tick, the ground is dry, it fades in, and its heading is rolled near
/// the new map's wind. A settled shot's weather, never ticked, stays.
///
/// Fails when the first tick after a load is taken as any other.
#[test]
fn a_showing_condition_starts_again_on_a_new_map() {
    let start = Instant::now();
    let at = |ms: u64| start + std::time::Duration::from_millis(ms);
    let wind = |azimuth: f32| ClientWind {
        azimuth: Some(azimuth),
        force: 400.0,
    };
    let off = |w: &MapWeather, azimuth: f32| {
        let turned = w.frame.wind.heading_degrees - azimuth.to_degrees();
        ((turned + 180.0).rem_euclid(360.0) - 180.0).abs()
    };
    let spread = eden_client::weather::AZIMUTH_SPREAD_DEGREES;
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    let mut w = MapWeather::default();
    w.set_rows(rows(&prefs));
    w.set_client_wind(wind(0.0));
    w.command(&Command::Weather(vec!["heavy rain".to_owned()]));
    for k in 0..=600_u64 {
        w.tick(at(16 * k), true);
    }
    assert!(w.frame.intensity > 0.99 && w.frame.wetness > 0.0);
    assert!(off(&w, 0.0) <= spread + 0.01);

    w.forget_precipitation();
    w.set_client_wind(wind(std::f32::consts::PI));
    let loaded = 30_000;
    w.tick(at(loaded), true);
    assert_eq!(w.frame.precipitation, None);
    assert!(w.frame.wetness == 0.0 && w.frame.overcast == 0.0);
    w.tick(at(loaded + 16), true);
    let first = w.frame.intensity;
    assert!(first > 0.0 && first < 0.1, "{first}");
    assert!(off(&w, std::f32::consts::PI) <= spread + 0.01);
    for k in 2..=200_u64 {
        w.tick(at(loaded + 16 * k), true);
    }
    assert!(w.frame.intensity > 0.99, "settled again");

    let mut shot = MapWeather::settled("Heavy Rain").expect("a preset");
    shot.forget_precipitation();
    shot.tick(at(0), false);
    assert!(shot.frame.precipitation.is_some(), "a shot's stays");
}

/// A map load forgets the mirrored sky's rows: they are keyed on the old
/// sky ramp's address, which a later map's ramp may reuse. **Fails if** the
/// rows outlive the map.
#[test]
fn a_map_load_forgets_the_mirrored_sky_rows() {
    let mut weather = MapWeather {
        sky_rows: Some((
            (eden_client::map_content::sky::SkySource::Defaults, 1),
            None,
        )),
        ..MapWeather::default()
    };
    weather.forget_precipitation();
    assert!(weather.sky_rows.is_none());
}

/// The weather document is written whole through a temp file renamed over
/// it: the new text lands and no temp file is left beside it. **Fails if**
/// the document is written in place again (a write cut short leaves a
/// truncated file the next load refuses).
#[test]
fn the_weather_document_is_written_atomically() {
    let dir = std::env::temp_dir().join(format!("eden-weather-doc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temp folder");
    let path = dir.join(eden_client::weather::doc::FILE);
    std::fs::write(&path, b"old").expect("an old document");
    let prefs = WeatherPrefs::default();
    save_document_to(&path, &prefs, &mut Held::default());
    let text = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(text, eden_client::weather::doc::write(&prefs));
    let left: Vec<_> = std::fs::read_dir(&dir).expect("listed").collect();
    assert_eq!(left.len(), 1, "no temp file left");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Catches the player's conditions replaced by the defaults because
/// `weather.json` was there but did not read, at the load or at the window's
/// next edit, also once the file reads again.
///
/// It fails if any failed read is taken as a missing file.
#[test]
fn an_unreadable_weather_document_is_not_written_over() {
    let path = std::env::temp_dir().join(format!("eden-weather-held-{}.json", std::process::id()));
    let good = eden_client::weather::doc::write(&WeatherPrefs::default());
    for bad in [&b"{ \"conditions\": "[..], b"\xff\xfe{\0}\0"] {
        std::fs::write(&path, bad).expect("write");
        let (mut prefs, mut held) = (WeatherPrefs::default(), Held::default());
        load_document_from(&path, &mut prefs, &mut held);
        save_document_to(&path, &prefs, &mut held);
        assert_eq!(std::fs::read(&path).expect("read"), bad);
        std::fs::write(&path, "{}").expect("write");
        save_document_to(&path, &prefs, &mut held);
        assert_eq!(std::fs::read(&path).expect("read"), b"{}");
        std::fs::remove_file(&path).expect("remove");
        load_document_from(&path, &mut prefs, &mut held);
        assert_eq!(std::fs::read_to_string(&path).expect("written"), good);
    }
    let _ = std::fs::remove_file(&path);
}

/// What the player turns on or off is in the file for the next start: by the
/// window's box, by `/weather` and `/climate`, by an Options row that takes
/// the condition away, and the one left showing when automatic weather is
/// turned off. A roll and a map change write nothing.
///
/// Fails when `save_choice` does not save: Sandstorm is back after "off".
#[test]
fn the_players_weather_is_saved_and_a_roll_is_not() {
    let file =
        std::env::temp_dir().join(format!("eden-weather-choice-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    prefs.set(PrefId::Eden(EdenPref::WeatherSandstorm), 1);
    let start = |prefs: &OptionsPrefs| {
        let mut w = MapWeather {
            file: Some(file.clone()),
            ..MapWeather::default()
        };
        w.set_rows(rows(prefs));
        w
    };
    let words = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let next = |prefs: &OptionsPrefs| start(prefs).showing();

    let mut w = start(&prefs);
    w.activate("Sandstorm", true);
    assert_eq!(next(&prefs).as_deref(), Some("Sandstorm"), "the box");
    w.activate("Sandstorm", false);
    assert_eq!(next(&prefs), None, "the box unticked");
    for off in ["off", "clear", "sandstorm off"] {
        w.command(&Command::Weather(words("sandstorm on")));
        assert_eq!(next(&prefs).as_deref(), Some("Sandstorm"), "/weather");
        w.command(&Command::Weather(words(off)));
        assert_eq!(next(&prefs), None, "/weather {off}");
    }
    w.command(&Command::Weather(words("sandstorm on")));
    w.command(&Command::Climate(words("off")));
    assert_eq!(next(&prefs), None, "/climate off");

    // The condition's own row off, then on again.
    w.activate("Sandstorm", true);
    prefs.set(PrefId::Eden(EdenPref::WeatherSandstorm), 0);
    w.set_rows(rows(&prefs));
    prefs.set(PrefId::Eden(EdenPref::WeatherSandstorm), 1);
    w.set_rows(rows(&prefs));
    assert_eq!(next(&prefs), None, "its row");

    // Automatic weather: rolls and maps leave the file alone; turned off, the
    // condition left showing is the player's.
    w.activate("Snow", true);
    let mut auto = prefs.clone();
    auto.set(PrefId::Eden(EdenPref::WeatherAuto), 1);
    w.set_rows(rows(&auto));
    let before = std::fs::read(&file).expect("the file");
    let at = Instant::now();
    for map in 1..40 {
        w.set_map(Some(map), |_| None);
        w.tick(at + std::time::Duration::from_secs(u64::from(map)), true);
        w.command(&Command::Weather(Vec::new()));
    }
    assert_eq!(w.showing(), None, "the roll took the snow");
    assert_eq!(std::fs::read(&file).expect("the file"), before);
    w.set_rows(rows(&prefs));
    assert_eq!(next(&prefs), None, "automatic weather turned off");

    // A file that does not read is not written over.
    std::fs::write(&file, "{ broken").expect("written");
    let mut w = start(&prefs);
    w.activate("Snow", true);
    assert_eq!(std::fs::read(&file).expect("the file"), b"{ broken");
    let _ = std::fs::remove_file(&file);
}

/// The map's own rain and snow stop exactly while a condition shows, also
/// one that lets nothing fall, unless the row is off.
///
/// Fails when `hides_map_own` leaves out its condition, or the row.
#[test]
fn the_maps_own_weather_stops_while_a_condition_shows() {
    let start = Instant::now();
    let mut clear = MapWeather::default();
    clear.tick(start, true);
    assert!(!clear.hides_map_own(), "no condition: today's picture");
    for name in ["Snow", "Sandstorm"] {
        let mut w = MapWeather::settled(name).expect("a preset");
        w.tick(start, false);
        assert!(w.hides_map_own(), "{name}");
        w.prefs.hide_map_own = false;
        assert!(!w.hides_map_own(), "{name}, the row off");
    }
    let mut w = MapWeather::default();
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::Weather), 1);
    w.set_rows(rows(&prefs));
    assert!(w.prefs.hide_map_own, "on by default");
    w.activate("Snow", true);
    let at = |s: u64| start + std::time::Duration::from_secs(s);
    for s in 0..60 {
        w.tick(at(s), true);
    }
    assert!(w.hides_map_own());
    w.activate("Snow", false);
    for s in 60..180 {
        w.tick(at(s), true);
    }
    assert!(!w.hides_map_own(), "cleared: the map's own falls again");
    prefs.set(PrefId::Eden(EdenPref::WeatherHideMapOwn), 0);
    w.set_rows(rows(&prefs));
    assert!(!w.prefs.hide_map_own);
}
