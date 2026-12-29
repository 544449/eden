// Exact: every expected value is a byte or an exactly representable
// weighted mean of the fixtures' own literals.
#![allow(clippy::float_cmp)]

use eden_assets::map::sky::{EnvironmentChunk, HazeRecord, Selectors, ZoneRecord};

use super::HazeZones;
use super::light_zone_tests::{chunk, zone_of};

/// The defaults' haze: purple-ish, B, G, R on disk.
const DEFAULTS: HazeRecord = HazeRecord {
    color_bgr: [200, 100, 120],
    start: 2000.0,
    end: 6000.0,
    height_0: 200.0,
    height_1: -1800.0,
};
/// A zone's haze: every scalar different from the defaults'.
const ZONE: HazeRecord = HazeRecord {
    color_bgr: [100, 80, 60],
    start: 3000.0,
    end: 12000.0,
    height_0: 400.0,
    height_1: -1600.0,
};

fn zone(haze: u16, centre: [f32; 2], inner: u32, outer: u32) -> ZoneRecord {
    let selectors = Selectors {
        haze,
        ..Selectors::default()
    };
    zone_of(selectors, centre, inner, outer)
}

fn env(zones: Vec<ZoneRecord>) -> EnvironmentChunk {
    EnvironmentChunk {
        hazes: vec![DEFAULTS, ZONE],
        ..chunk(zones)
    }
}

/// Inside the inner radius the zone's haze is the whole answer; past the
/// outer radius the defaults are. **Fails if** the weight is read off the
/// wrong radius, or the defaults are not folded in for open ground.
#[test]
fn the_core_takes_the_zones_haze_and_open_ground_the_defaults() {
    let zones = HazeZones::new(&env(vec![zone(1, [100.0, -50.0], 1000, 3000)]));
    assert_eq!(zones.at([100.0, -50.0]), Some(ZONE));
    assert_eq!(zones.at([100.0, 2950.0 - 50.0 + 100.0]), Some(DEFAULTS));
}

/// The annulus is linear in the SQUARED distance: at `d² = (inner² +
/// outer²) / 2` the weight is one half, and the colour is the bytes'
/// mean. **Fails if** the weight is linear in `d`, or the colour is
/// blended after the B, G, R reversal rather than per stored byte.
#[test]
fn the_annulus_is_linear_in_the_squared_distance() {
    let zones = HazeZones::new(&env(vec![zone(1, [0.0, 0.0], 3000, 5000)]));
    // d² = (9e6 + 25e6) / 2 = 17e6 -> w = 0.5 (x² + y² = 17e6 exactly).
    let at = [4000.0, 1000.0];
    let haze = zones.at(at).expect("the zone overrides the haze");
    assert_eq!(haze.color_bgr, [150, 90, 90]);
    assert_eq!(haze.start, 2500.0);
    assert_eq!(haze.end, 9000.0);
    assert_eq!(haze.height_0, 300.0);
    assert_eq!(haze.height_1, -1700.0);
}

/// Two overlapping cores sum past 1 and are averaged, and a volume that
/// overrides nothing still adds the DEFAULTS at its weight. **Fails if**
/// a non-overriding volume is skipped (the zone's haze would win
/// outright) or the sum is not normalised.
#[test]
fn overlapping_volumes_are_normalised_and_a_bare_one_adds_the_defaults() {
    let zones = HazeZones::new(&env(vec![
        zone(1, [0.0, 0.0], 1000, 2000),
        zone(0, [0.0, 0.0], 1000, 2000),
    ]));
    let haze = zones.at([0.0, 0.0]).expect("the zone overrides the haze");
    assert_eq!(haze.color_bgr, [150, 90, 90]);
    assert_eq!(haze.end, 9000.0);
}

/// A map whose volumes select no haze blends nothing: `None`, so the
/// caller keeps the load-time haze. **Fails if** an empty override set
/// still builds volumes.
#[test]
fn no_haze_override_means_no_blend() {
    let zones = HazeZones::new(&env(vec![zone(0, [0.0, 0.0], 1000, 2000)]));
    assert_eq!(zones.at([0.0, 0.0]), None);
    assert_eq!(HazeZones::default().at([0.0, 0.0]), None);
}

/// Malformed radii (outer below inner, as on the polygon records): no
/// division by a non-positive span, no NaN. Inside the outer radius the
/// core rule answers; beyond it the volume is rejected.
#[test]
fn an_inverted_radius_pair_neither_divides_by_zero_nor_poisons_the_blend() {
    let zones = HazeZones::new(&env(vec![zone(1, [10.0, 11.0], 300, 13)]));
    assert_eq!(zones.at([10.0, 11.0]), Some(ZONE));
    assert_eq!(zones.at([10.0, 211.0]), Some(DEFAULTS));
    let equal = HazeZones::new(&env(vec![zone(1, [0.0, 0.0], 500, 500)]));
    let at_rim = equal.at([500.0, 0.0]).expect("blended");
    assert!(at_rim.start.is_finite() && at_rim.end.is_finite());
}
