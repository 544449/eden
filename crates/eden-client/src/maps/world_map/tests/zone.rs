//! **A/B rects** and **Instance mode**.

use crate::maps::transform::{Rect4f, Rect4u, WorldMapPos};

use super::super::{
    WorldMapError, WorldMapView, ZoneMapData, inset_rect, mission_icon_position, resolve_alias,
    zone_placement,
};
use super::{Fixture, HERE};

/// World 3 (the Battle Isles): `416, 256, 1632, 1280`.
const BATTLE_ISLES: Rect4u = Rect4u {
    x0: 416,
    y0: 256,
    x1: 1632,
    y1: 1280,
};

/// World 4 (Elona): `0, 0, 6144, 4608`.
const ELONA: Rect4u = Rect4u {
    x0: 0,
    y0: 0,
    x1: 6144,
    y1: 4608,
};

fn ab(a: Rect4u, b: Rect4u) -> ZoneMapData {
    ZoneMapData {
        rect_a: a,
        rect_b: b,
        ..ZoneMapData::default()
    }
}

/// Mission 135: A `y 4096–4608`, B `y 1024–1536`, same `x`; the `x` span here
/// is synthetic. Map 0 picks A, 1 picks B, `Δy = −3072`. Fails when picked by
/// `x0 != 0`, as GWToolbox does.
#[test]
fn mission_135_picks_its_rect_by_the_instance() {
    let a = Rect4u {
        x0: 2048,
        y0: 4096,
        x1: 2560,
        y1: 4608,
    };
    let b = Rect4u {
        x0: 2048,
        y0: 1024,
        x1: 2560,
        y1: 1536,
    };
    let md = ab(a, b);
    let tyria = super::TYRIA;
    assert_eq!(zone_placement(&md, 0, tyria).rect, a);
    assert_eq!(zone_placement(&md, 1, tyria).rect, b);
    assert_eq!(i64::from(b.y0) - i64::from(a.y0), -3072);

    let mut fx = Fixture::new();
    fx.zones[HERE as usize] = md;
    fx.mission_map = 1;
    assert_eq!(fx.open().zone_rect(), b);
}

/// Mission 435: A `(4352, 800)–(4928, 1248)`, B `(3200, 5120)–(3776,
/// 5568)`, below Elona's `4608`: instance mode follows the selected rect.
#[test]
fn instance_mode_follows_the_selected_rect() {
    let md = ZoneMapData {
        icon: [4600, 1000],
        ..ab(
            Rect4u {
                x0: 4352,
                y0: 800,
                x1: 4928,
                y1: 1248,
            },
            Rect4u {
                x0: 3200,
                y0: 5120,
                x1: 3776,
                y1: 5568,
            },
        )
    };
    assert!(!zone_placement(&md, 0, ELONA).instance_mode);
    let b = zone_placement(&md, 1, ELONA);
    assert!(b.instance_mode);
    assert!(b.offer_inset);
    let no_icon = ZoneMapData { icon: [0, 0], ..md };
    let b = zone_placement(&no_icon, 1, ELONA);
    assert!(b.instance_mode && !b.offer_inset, "no icon: no inset");
}

/// Mission 254's A starts at `y0 == bounds.y1` (1280, world 3) and is not
/// instance mode; one unit lower is. Only `y0` is tested: a rect east of
/// the bounds is not. (`y1` is synthetic.)
#[test]
fn mission_254_a_is_not_instance_mode() {
    let a = Rect4u {
        x0: 6784,
        y0: 1280,
        x1: 7264,
        y1: 1632,
    };
    assert!(!zone_placement(&ab(a, a), 0, BATTLE_ISLES).instance_mode);
    let lower = Rect4u { y0: 1281, ..a };
    assert!(zone_placement(&ab(lower, lower), 0, BATTLE_ISLES).instance_mode);
}

/// A zone with no rect is never in instance mode, even with its icon below
/// the continent: tests the selected rect's `y0` (0)
/// before the `{icon, icon}` replacement. Fails when the replaced rect is
/// tested.
#[test]
fn a_zero_rect_zone_is_never_instance_mode() {
    let md = ZoneMapData {
        icon: [1000, 2000],
        ..ZoneMapData::default()
    };
    let p = zone_placement(&md, 0, BATTLE_ISLES);
    assert_eq!(
        p.rect,
        Rect4u {
            x0: 1000,
            y0: 2000,
            x1: 1000,
            y1: 2000,
        }
    );
    assert!(!p.instance_mode);
    assert!(!p.offer_inset);
}

/// The inset rect: `±28` against **half the extent**. World 3: half
/// `x` = 608, centre 1024; an icon at `x = 800` lies past the half and
/// before the centre, so the inset goes left: `800 − 100 − 28`. In `y`
/// (half 512, centre 768) an icon at 500 is below both. World 0 is the
/// control where half and centre coincide. Fails when compared with the centre.
#[test]
fn the_inset_tests_half_the_extent() {
    let map = Rect4f {
        x0: -4800.0,
        y0: -2400.0,
        x1: 4800.0,
        y1: 2400.0,
    };
    let r = inset_rect([800, 500], map, BATTLE_ISLES);
    assert_eq!(
        r,
        Rect4f {
            x0: 672.0,
            y0: 528.0,
            x1: 772.0,
            y1: 578.0,
        }
    );
    let r0 = inset_rect([5000, 500], map, super::TYRIA);
    assert_eq!((r0.x0, r0.y0), (5000.0 - 100.0 - 28.0, 528.0));
}

/// The mission icon position: the icon unless `(0, 0)`, else the
/// selected rect's centre (`u32` sums `* 0.5`), else `(0, 0)`.
#[test]
fn mission_icon_position_falls_back_to_the_rect_centre() {
    let mut zones = vec![ZoneMapData::default(); 4];
    let r = Rect4u {
        x0: 101,
        y0: 200,
        x1: 300,
        y1: 400,
    };
    zones[1] = ZoneMapData {
        icon: [7, 9],
        ..ab(r, r)
    };
    zones[2] = ab(Rect4u::default(), r);
    assert_eq!(
        mission_icon_position(&zones, 1, 0),
        Some(WorldMapPos { x: 7.0, y: 9.0 })
    );
    assert_eq!(
        mission_icon_position(&zones, 2, 0),
        Some(WorldMapPos { x: 200.5, y: 300.0 })
    );
    assert_eq!(
        mission_icon_position(&zones, 3, 1),
        Some(WorldMapPos::default())
    );
    assert_eq!(mission_icon_position(&zones, 4, 0), None);
    assert!(resolve_alias(&zones, 4).is_none());
}

/// Malformed: the current mission has no zone row → an error, no panic.
#[test]
fn an_unknown_mission_is_an_error() {
    let mut fx = Fixture::new();
    fx.mission = 5000;
    let err = WorldMapView::open(0, fx.bounds, WorldMapPos::default(), &fx.inputs());
    assert_eq!(err.unwrap_err(), WorldMapError::UnknownMission(5000));
}
