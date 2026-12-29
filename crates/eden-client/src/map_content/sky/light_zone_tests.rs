// Exact: every expected value is a byte or an exactly representable
// weighted mean of the fixtures' own literals.
#![allow(clippy::float_cmp)]

use eden_assets::map::sky::{
    EnvironmentChunk, GlobalRecord, LightRecord, Selectors, UndecodedCounts, ZoneRecord,
};

use super::{LightZones, MapTerrainLight};

/// The defaults' light (record 0).
const DEFAULTS: LightRecord = LightRecord {
    ambient_bgr: [200, 100, 120],
    ambient_intensity: 0.5,
    color_bgr: [40, 80, 160],
    intensity: 0.75,
};
/// A zone's light (record 1): every scalar different from the defaults'.
const ZONE: LightRecord = LightRecord {
    ambient_bgr: [100, 80, 60],
    ambient_intensity: 0.25,
    color_bgr: [20, 40, 80],
    intensity: 0.25,
};

/// A volume selecting `selectors`, with no polygon.
pub(super) fn zone_of(
    selectors: Selectors,
    centre: [f32; 2],
    inner: u32,
    outer: u32,
) -> ZoneRecord {
    ZoneRecord {
        selectors,
        centre_x: centre[0],
        centre_y: centre[1],
        inner_radius: inner,
        outer_radius: outer,
    }
}

/// An environment chunk holding `zones` and no records; a fixture fills in
/// the lists it reads.
pub(super) fn chunk(zones: Vec<ZoneRecord>) -> EnvironmentChunk {
    EnvironmentChunk {
        version: 0x0001_0010,
        skies: Vec::new(),
        clouds: Vec::new(),
        hazes: Vec::new(),
        lights: Vec::new(),
        waters: Vec::new(),
        winds: Vec::new(),
        effects: Vec::new(),
        undecoded: UndecodedCounts::default(),
        defaults: GlobalRecord {
            selectors: Selectors::default(),
            sun_angle_raw: 0,
        },
        zone_polygons: vec![Vec::new(); zones.len()],
        zone_disabled: vec![false; zones.len()],
        zone_tags: Vec::new(),
        zones,
        consumed_bytes: 0,
    }
}

fn zone(light: u16, centre: [f32; 2], inner: u32, outer: u32) -> ZoneRecord {
    let selectors = Selectors {
        light,
        ..Selectors::default()
    };
    zone_of(selectors, centre, inner, outer)
}

fn env(zones: Vec<ZoneRecord>) -> EnvironmentChunk {
    EnvironmentChunk {
        lights: vec![DEFAULTS, ZONE],
        ..chunk(zones)
    }
}

fn light_of(record: LightRecord, env: &EnvironmentChunk) -> MapTerrainLight {
    MapTerrainLight {
        sun_bgr: record.color_bgr,
        sun_intensity: record.intensity,
        ambient_bgr: record.ambient_bgr,
        ambient_intensity: record.ambient_intensity,
        sun_direction: env.defaults.sun_direction(),
    }
}

/// The per-frame claim: one map's light at two look-at points differs as
/// the volume's weight does -- the zone's in its core, the defaults' on
/// open ground, their mean where the annulus weighs one half. **Fails
/// if** the light is taken once (every point would answer alike) or the
/// defaults are not folded in for the uncovered weight.
#[test]
fn the_light_follows_the_look_at_point_through_the_volume() {
    let env = env(vec![zone(1, [0.0, 0.0], 3000, 5000)]);
    let zones = LightZones::new(&env);
    assert!(zones.varies());
    assert_eq!(zones.at([0.0, 0.0]), Some(light_of(ZONE, &env)));
    assert_eq!(zones.at([6000.0, 0.0]), Some(light_of(DEFAULTS, &env)));
    // d² = (9e6 + 25e6) / 2 = 17e6 -> w = 0.5.
    let half = zones.at([4000.0, 1000.0]).expect("the defaults resolve");
    assert_eq!(half.ambient_bgr, [150, 90, 90]);
    assert_eq!(half.ambient_intensity, 0.375);
    assert_eq!(half.sun_bgr, [30, 60, 120]);
    assert_eq!(half.sun_intensity, 0.5);
}

/// A disabled volume never moves the light, and a map with no volume
/// does not vary (the frame loop then skips the blend). **Fails if** a
/// tagged-disabled volume is weighed.
#[test]
fn a_disabled_volume_never_moves_the_light() {
    let mut env = env(vec![zone(1, [0.0, 0.0], 3000, 5000)]);
    env.zone_disabled = vec![true];
    let zones = LightZones::new(&env);
    assert!(!zones.varies());
    assert_eq!(zones.at([0.0, 0.0]), Some(light_of(DEFAULTS, &env)));
    assert_eq!(LightZones::default().at([0.0, 0.0]), None);
}

/// Gadd's (287493), retail: the light at the start point is record 1
/// at zone 2's centre (a circle selecting record 2, inside zone 0's polygon)
/// the byte mean of records 1 and 2, and off zone 0's polygon the green
/// defaults. Two look-at points, three lights: what the frame loop re-blends.
/// **Fails if** the polygon is weighed as a circle or the overlap is not
/// normalised.
#[test]
fn gadds_light_changes_between_two_look_at_points() {
    /// Gadd's records 0, 1 and 2 as decoded (`EnvironmentChunk::lights`).
    const GREEN: LightRecord = LightRecord {
        ambient_bgr: [148, 119, 159],
        ambient_intensity: 0.386_718_75,
        color_bgr: [107, 174, 35],
        intensity: 0.703_125,
    };
    const LIGHT_1: LightRecord = LightRecord {
        ambient_bgr: [146, 123, 99],
        ambient_intensity: 0.445_312_5,
        color_bgr: [83, 152, 179],
        intensity: 0.593_75,
    };
    const LIGHT_2: LightRecord = LightRecord {
        ambient_bgr: [131, 124, 98],
        ambient_intensity: 0.406_25,
        color_bgr: [100, 133, 69],
        intensity: 0.4375,
    };
    const GADDS: u32 = 287_493;
    const START: [f32; 2] = [-8727.0, -21797.0];
    const ZONE_2_CENTRE: [f32; 2] = [-10629.0, -2408.0];
    const OFF_POLYGON: [f32; 2] = [-20000.0, -20000.0];
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let maps =
        crate::map_content::geometry::MapLoader::open_legacy_archive(std::path::Path::new(&dat))
            .expect("Gw.dat opens");
    let zones = maps.light_zones(GADDS).expect("Gadd's environment decodes");
    let at = |point| zones.at(point).expect("the defaults resolve");
    let start = at(START);
    assert_eq!(
        (start.sun_bgr, start.sun_intensity),
        (LIGHT_1.color_bgr, LIGHT_1.intensity)
    );
    assert_eq!(
        (start.ambient_bgr, start.ambient_intensity),
        (LIGHT_1.ambient_bgr, LIGHT_1.ambient_intensity)
    );
    // Zone 2 weighs 1 there and zone 0 (its polygon's feather band) a
    // part, so the total passes 1 and no defaults fill: every sun byte
    // and the intensity lie strictly between records 2 and 1.
    let mixed = at(ZONE_2_CENTRE);
    for ((byte, two), one) in mixed
        .sun_bgr
        .iter()
        .zip(LIGHT_2.color_bgr)
        .zip(LIGHT_1.color_bgr)
    {
        assert!(two.min(one) < *byte && *byte < two.max(one), "{mixed:?}");
    }
    assert!(LIGHT_2.intensity < mixed.sun_intensity && mixed.sun_intensity < LIGHT_1.intensity);
    let green = at(OFF_POLYGON);
    assert_eq!(
        (green.sun_bgr, green.ambient_bgr),
        (GREEN.color_bgr, GREEN.ambient_bgr)
    );
}
