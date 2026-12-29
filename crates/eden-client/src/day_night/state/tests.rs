//! The numbers marked "the source's" were printed by the source's own code
//! for the same input.

use super::*;
use crate::day_night::clock::set_clock;

/// A quiet moment: 4 seconds past a forecast's start (cell 1000).
const NOW: f64 = 900_004.0;

/// A made-up cloud pattern.
fn pattern(families: &CloudFamilies, u: f32, v: f32) -> f32 {
    let weights = [1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6];
    let sum: f32 = families.iter().zip(weights).map(|(f, w)| f * w).sum();
    sum * (0.5 + 0.4 * (7.0 * u + 11.0 * v).sin())
}

fn at(utc_seconds: f64) -> Moment {
    Moment {
        utc_seconds,
        local_hours: 0.0,
        map_sun: None,
    }
}

fn fixed(hour: f32) -> DaySettings {
    DaySettings {
        clock_mode: ClockMode::Fixed,
        fixed_hour: hour,
        ..DaySettings::default()
    }
}

/// One look at `map_id`, with no cloud pattern.
fn look(settings: &DaySettings, map_id: u32) -> DayState {
    let mut travel = CloudTravel::default();
    evaluate(settings, map_id, at(NOW), &mut travel, None)
}

/// The numbers of a state, in the source's order.
fn numbers(s: &DayState) -> Vec<f32> {
    let mut out = vec![s.hour, s.dawn, s.day, s.dusk, s.night];
    out.extend(s.light_direction);
    out.extend([s.light_visibility, s.cloud_cover, s.fog, s.wind]);
    out.extend(s.cloud_families);
    out.extend([s.cloud_cutoff, s.cloud_inverse_width, s.cloud_thickness]);
    out.extend([s.cloud_opacity, s.cloud_light, s.cloud_scale]);
    out.extend(s.cloud_offset);
    out.extend(s.cloud_frame);
    out.extend([s.climate_mix, s.sky_style, s.ray_gain, s.sun_gain]);
    out.extend([s.moon_gain, s.moon_transmission, s.moon_envelope]);
    out.extend([s.aurora_gain, s.aurora_seed, s.seconds]);
    out
}

/// Fails with 50 for 52 in `evaluate_sun`.
#[test]
fn the_sun_stands_where_the_source_puts_it() {
    let direction = |azimuth: f32, elevation: f32| {
        let (azimuth, elevation) = (azimuth.to_radians(), elevation.to_radians());
        [
            azimuth.cos() * elevation.cos(),
            azimuth.sin() * elevation.cos(),
            elevation.sin(),
        ]
    };
    for (hour, azimuth, elevation, visibility) in [
        (13.0, 163.0, 64.0, 1.0),
        (6.0, 83.0, -1.6, 0.0),
        (20.0, 83.0, -1.6, 0.0),
        (1.0, 163.0, 45.0, 1.0),
    ] {
        let state = look(&fixed(hour), 638);
        for (is, want) in state
            .light_direction
            .iter()
            .zip(direction(azimuth, elevation))
        {
            assert!((is - want).abs() < 1e-4, "{hour}: {state:?}");
        }
        assert!((state.light_visibility - visibility).abs() < 1e-4, "{hour}");
    }

    let placed = DaySettings {
        place_sun: true,
        ..fixed(13.0)
    };
    let state = look(&placed, 638);
    for (is, want) in state.light_direction.iter().zip(direction(200.0, 35.0)) {
        assert!((is - want).abs() < 1e-4, "{state:?}");
    }
}

/// Whole states against the source's, one after the other so that the
/// clouds move: a jungle morning, a night with northern lights, and a set
/// cycle under a strong coast climate with one cloud type.
///
/// Fails with 0.8 for 0.84 in `light_through_clouds`.
#[test]
#[allow(clippy::approx_constant, reason = "a printed number, not 1 / pi")]
fn the_state_is_the_sources() {
    let aurora = DaySettings {
        aurora_mode: AuroraMode::Always,
        ..fixed(23.0)
    };
    let mut cycle = DaySettings {
        ambience: 0.8,
        cloud_kind: Some(CloudKind::Cirrus),
        ..DaySettings::default()
    };
    let start = 1_798_000_102.0;
    set_clock(&mut cycle, ClockMode::Cycle, 18.5, start + 4.0);
    let cases: [(u32, DaySettings, [f32; 41]); 3] = [
        (
            638,
            fixed(8.0),
            [
                8.0, 0.36102, 1.0, 0.0, 0.0, -0.22504, 0.79225, 0.56718, 1.0, 0.46890, 0.15976,
                0.27750, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.48057, 5.78035, 1.0, 1.00389, -0.19,
                1.13632, 0.0, 0.0, 0.89521, 0.44564, -0.58033, 1.16577, 0.3, 0.57024, 0.32334,
                0.63717, 0.0, 1.0, 0.0, 0.0, 0.0, 1702.0,
            ],
        ),
        (
            650,
            aurora,
            [
                23.0, 0.0, 0.0, 0.0, 1.0, -0.51203, 0.58902, 0.62521, 1.0, 0.42300, 0.06360,
                0.31800, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.48618, 5.37634, 1.0, 0.92302, 0.01,
                1.30784, 0.01363, 0.00516, 0.98340, -0.18147, 0.14939, 0.80956, 0.3, 0.57024,
                0.17700, 0.0, 0.35560, 0.66641, 0.97020, 0.82872, 0.90257, 1704.0,
            ],
        ),
        (
            449,
            cycle,
            [
                18.5, 0.0, 0.80175, 0.89600, 0.0, -0.62021, -0.63905, 0.45491, 1.0, 0.36360, 0.0,
                0.34560, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.44638, 3.07692, 0.08, 0.62867, 0.17,
                0.95760, 0.02263, 0.00861, 0.94461, -0.32820, 0.25889, 0.74511, 0.8, 0.88, 0.40063,
                0.81614, 0.0, 1.0, 0.0, 0.0, 0.0, 1706.0,
            ],
        ),
    ];
    let mut travel = CloudTravel::default();
    let mut now = start;
    for (map_id, settings, want) in cases {
        // The source's sky was its own then: its clouds were turned.
        let settings = DaySettings {
            replace_sky: true,
            ..settings
        };
        let state = evaluate(&settings, map_id, at(now), &mut travel, Some(&pattern));
        now += 2.0;
        for (i, (is, want)) in numbers(&state).into_iter().zip(want).enumerate() {
            assert!((is - want).abs() < 2e-4, "{map_id}, {i}: {is} not {want}");
        }
    }
}

/// **Clouds over the map's own sky stand as they are**; a sky that replaces
/// it turns them its region's way.
///
/// Fails when `sky_style` or the frame does not ask `replace_sky`.
#[test]
fn a_region_turns_the_clouds_of_its_own_sky_only() {
    let own = look(&fixed(8.0), 638);
    assert!(own.cycle && !own.replaced);
    assert_eq!(own.cloud_frame, DayState::default().cloud_frame);
    assert!(own.sky_style.abs() < f32::EPSILON);
    let replaced = look(
        &DaySettings {
            replace_sky: true,
            ..fixed(8.0)
        },
        638,
    );
    assert!(replaced.replaced && replaced.sky_style > 0.0);
    assert_ne!(replaced.cloud_frame, own.cloud_frame);
}

/// The hash wraps as the source's does, and the forecast it picks is the
/// source's for six cells in a row.
///
/// Fails when one digit of either factor in `mix_bits` is changed.
#[test]
fn the_same_time_gives_the_same_sky() {
    use CloudKind::{Altocumulus, Altostratus, Cirrus, Cumulonimbus, Cumulus, Stratus};

    for (value, want) in [
        (0, 0),
        (1, 0x6889_90C0),
        (1000, 0x53DF_6D52),
        (u32::MAX, 0x6768_824A),
    ] {
        assert_eq!(mix_bits(value), want, "{value}");
    }

    let of = |biome, front| [1000, 1001, 1002, 1003, 1004, 1005].map(|c| forecast(biome, c, front));
    assert_eq!(
        of(Biome::Snow, Region::Shiverpeaks),
        [
            Altocumulus,
            Altostratus,
            Stratus,
            Stratus,
            Stratus,
            Altostratus
        ]
    );
    assert_eq!(
        of(Biome::Jungle, Region::Maguuma),
        [
            Cumulus,
            Cumulus,
            Cumulus,
            Altocumulus,
            Cumulonimbus,
            Cumulonimbus
        ]
    );
    assert_eq!(
        of(Biome::Desert, Region::CrystalDesert),
        [
            Altocumulus,
            Cirrus,
            Cirrus,
            Cirrus,
            Altocumulus,
            Altocumulus
        ]
    );

    let settings = DaySettings::default();
    assert_eq!(look(&settings, 638), look(&settings, 638));
}

/// Fails without the early return for a map without a day.
#[test]
fn a_forced_region_never_lifts_an_indoor_map() {
    let forced = DaySettings {
        region: Region::Elona,
        ..fixed(23.0)
    };
    let profile = MapProfile {
        region: Region::Elona,
        biome: Biome::Steppe,
    };
    for (map_id, biome) in [(27, Biome::Indoor), (0, Biome::Native)] {
        let state = look(&forced, map_id);
        assert!(!state.cycle);
        assert_eq!(state.profile.biome, biome);
        assert!((state.hour - 13.0).abs() < 1e-6);
        assert!((state.sun_gain - 1.0).abs() < 1e-6);
    }
    // Listed, and not listed.
    for map_id in [638, 75] {
        let lifted = look(&forced, map_id);
        assert!(lifted.cycle && lifted.night > 0.9, "{map_id}");
        assert_eq!(lifted.profile, profile);
    }
    assert!(!look(&fixed(23.0), 75).cycle);
}

/// Without "Change the time of day" a map with a day has its own time: the
/// hour its sun shows, the light from there. With nothing drawn on its sky
/// either, it is as a map without a day.
///
/// Fails when `evaluate_sun` leaves out the map's own sun, or `evaluate` asks
/// `change_time` alone.
#[test]
fn the_time_of_day_can_be_left_alone() {
    // 30 degrees up.
    let sun = [-0.6, -0.624_5, 0.5];
    let now = Moment {
        map_sun: Some(sun),
        ..at(NOW)
    };
    let look =
        |settings: &DaySettings| evaluate(settings, 638, now, &mut CloudTravel::default(), None);
    let mut kept = DaySettings {
        change_time: false,
        ..fixed(23.0)
    };
    let state = look(&kept);
    assert!(state.cycle && state.night < 0.01, "{state:?}");
    assert!((14.0..20.0).contains(&state.hour), "{state:?}");
    assert_eq!(state.light_direction, sun);
    assert!((state.light_visibility - 1.0).abs() < 1e-6);
    // A chosen place still wins.
    kept.place_sun = true;
    assert_ne!(look(&kept).light_direction, sun);
    kept.place_sun = false;

    for (clouds, sun_and_moon) in [(true, false), (false, true)] {
        let one = DaySettings {
            clouds,
            sun_and_moon,
            ..kept
        };
        assert!(look(&one).cycle, "{clouds} {sun_and_moon}");
    }
    (kept.clouds, kept.sun_and_moon) = (false, false);
    let state = look(&kept);
    assert!(!state.cycle && look(&fixed(23.0)).cycle);
    assert!((state.hour - 13.0).abs() < 1e-6 && state.night <= 0.0);
    assert!((state.sun_gain - 1.0).abs() < 1e-6);
}

/// Until the textures are made no single cloud dims the sun, the cloud
/// cover does; without clouds nothing does.
///
/// Fails with 0 for 0.73 in `light_through_clouds`.
#[test]
fn the_cloud_cover_dims_the_sun_without_a_pattern() {
    let mut settings = DaySettings {
        haze: false,
        ..fixed(13.0)
    };
    let covered = look(&settings, 638);
    let expected = 1.0 - 0.73 * smoothstep(0.12, 0.9, covered.cloud_cover);
    assert!((covered.sun_gain - expected).abs() < 1e-6 && expected < 0.9);
    settings.clouds = false;
    assert!((look(&settings, 638).sun_gain - 1.0).abs() < 1e-6);
}

/// The weather closes the drawn clouds as far as it is overcast, and takes
/// nothing from the light.
///
/// Fails when `closed` lacks its test of the cover or any of its four lines.
#[test]
fn the_weather_closes_the_clouds_and_leaves_the_light() {
    let settings = DaySettings {
        cloud_kind: Some(CloudKind::Cumulus),
        aurora_mode: AuroraMode::Always,
        ..fixed(1.0)
    };
    let open = look(&settings, 638);
    assert!((0.1..0.6).contains(&open.cloud_cover) && open.aurora_gain > 0.0);
    for less in [
        f32::NAN,
        -1.0,
        0.0,
        0.5 * open.cloud_cover,
        open.cloud_cover,
    ] {
        assert_eq!(open.closed(less), open, "{less}");
    }

    let closed = open.closed(1.0);
    assert_eq!(open.closed(7.0), closed, "no further than closed");
    let clearness = |cover: f32| 1.0 - 0.86 * smoothstep(0.25, 0.97, cover);
    let left = 0.14 / clearness(open.cloud_cover);
    for (got, want) in [
        (closed.cloud_cover, 1.0),
        (closed.cloud_opacity, 1.03),
        (closed.cloud_cutoff, 0.63 - 0.34),
        (closed.aurora_gain, open.aurora_gain * left),
    ] {
        assert!((got - want).abs() < 1e-5, "{got} {want}");
    }
    let others = DayState {
        cloud_cover: open.cloud_cover,
        cloud_opacity: open.cloud_opacity,
        cloud_cutoff: open.cloud_cutoff,
        aurora_gain: open.aurora_gain,
        ..closed
    };
    assert_eq!(others, open);
}

/// `kind` alone, at `share`.
fn brings(kind: CloudKind, share: f32) -> CloudFamilies {
    CloudKind::ALL.map(|k| if k == kind { share } else { 0.0 })
}

/// Without a share of the weather every number is as it was, to the bit; at a
/// full share the look is that of the weather's kind, whatever the forecast,
/// and only the size of the pattern stays.
///
/// Fails with a look that is not moved (`cloud_thickness`), the cover left out
/// of `cloud_cutoff`, or no early return in `with_kinds`.
#[test]
fn the_weather_brings_its_kind_of_cloud() {
    let same = |a: &DayState, b: &DayState| {
        numbers(a)
            .into_iter()
            .zip(numbers(b))
            .all(|(a, b)| a.to_bits() == b.to_bits())
    };
    for map in [638, 650, 449] {
        let own = look(&fixed(13.0), map);
        for overcast in (0..=20u8).map(|step| f32::from(step) / 20.0) {
            let own = own.closed(overcast);
            let without = own.with_kinds(&[0.0; 7]);
            assert!(same(&own, &without), "{map}, overcast {overcast}");
        }
        let kind = CloudKind::Cumulonimbus;
        let chosen = DaySettings {
            cloud_kind: Some(kind),
            ..fixed(13.0)
        };
        let want = DayState {
            cloud_scale: own.cloud_scale,
            cloud_offset: own.cloud_offset,
            ..look(&chosen, map)
        };
        // The light is not the weather's.
        let want = DayState {
            sun_gain: own.sun_gain,
            ..want
        };
        let full = own.with_kinds(&brings(kind, 1.0));
        for (i, (is, want)) in numbers(&full).into_iter().zip(numbers(&want)).enumerate() {
            assert!((is - want).abs() < 1e-4, "{map}, {i}: {is} not {want}");
        }
        let half = own.with_kinds(&brings(kind, 0.5));
        let between = f32::midpoint(own.cloud_thickness, full.cloud_thickness);
        assert!((half.cloud_thickness - between).abs() < 1e-5, "{map}");
        let between = f32::midpoint(own.cloud_cutoff, full.cloud_cutoff);
        assert!(
            (half.cloud_cutoff - between).abs() < 1e-5,
            "{map}: the cover"
        );
        assert!((half.cloud_families.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }
}

/// The weather's wind and its kind's own speed move the clouds faster from
/// where they are: no step when it comes, and none without it. One kind for
/// all skies keeps its speed, not the wind's.
///
/// Fails with the wind on the offset instead of the rate, `WIND_SPEED` 0, or
/// the weather's kind before the chosen one.
#[test]
fn the_weathers_wind_drives_the_clouds() {
    // How far the clouds go in the second after `weather` comes.
    let way = |settings: &DaySettings, weather: CloudWeather| {
        let mut travel = CloudTravel::default();
        let mut offset = |second: f64, weather| {
            travel.weather = weather;
            let now = at(NOW + 300.0 + second);
            evaluate(settings, 638, now, &mut travel, None).cloud_offset
        };
        offset(0.0, CloudWeather::default());
        let before = offset(1.0, CloudWeather::default());
        assert_eq!(before, offset(1.0, weather), "a step");
        let after = offset(2.0, weather);
        (after[0] - before[0]).hypot(after[1] - before[1])
    };
    let weather = |kind, share, wind| CloudWeather {
        kinds: brings(kind, share),
        wind,
    };
    let chosen = DaySettings {
        cloud_kind: Some(CloudKind::Cumulus),
        ..fixed(13.0)
    };
    let calm = way(&chosen, CloudWeather::default());
    assert!(calm > 0.0);
    let near = |a: f32, b: f32| (a / b - 1.0).abs() < 0.01;
    let blown = way(&chosen, weather(CloudKind::Stratus, 1.0, 1.0));
    assert!(near(blown, 2.5 * calm), "{blown} {calm}");
    let stratus = way(&fixed(13.0), weather(CloudKind::Stratus, 1.0, 0.0));
    assert!(near(stratus, 1.42 / 1.18 * calm), "{stratus} {calm}");
}
