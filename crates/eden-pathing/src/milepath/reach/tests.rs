//! The moved point and the teleporter steps, on synthetic maps.

#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "fixtures")]

use super::*;
use crate::BlockedPlanes;
use crate::flood::flood;
use crate::milepath::query::tests::pt;
use crate::testing::{map, plane, rect};

fn ground(m: &PathMap, at: MapPoint, links: &[(TrapId, TrapId)]) -> HashSet<TrapId> {
    let (_, t) = locate(m, at).unwrap();
    flood(m, &[t], links, &BlockedPlanes::default(), |_, _| true)
}

/// A one-way teleporter carries the flood its way only; a two-way one both ways.
#[test]
fn a_teleporter_joins_the_ground_its_way_only() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(400.0, 500.0, 0.0, 100.0)],
        &[],
    )]);
    let (a, b) = (pt(50.0, 50.0, 0), pt(450.0, 50.0, 0));
    let steps = |direction| {
        links(
            &m,
            &[Teleport {
                enter: a,
                exit: b,
                direction,
            }],
        )
    };
    let one = steps(Direction::OneWay);
    assert_eq!(ground(&m, a, &one).len(), 2);
    assert_eq!(ground(&m, b, &one).len(), 1);
    assert_eq!(ground(&m, b, &steps(Direction::BothWays)).len(), 2);
    assert_eq!(ground(&m, a, &[]).len(), 1);
}

/// Two pieces side by side without a link: the shared edge can locate on the wrong one, the point
/// moved into the reachable cell does not.
///
/// Fails when the point stays on the edge: it is on the other piece, and no path leads there.
#[test]
fn the_point_locates_on_the_reachable_ground() {
    for (main, goal) in [(50.0, 150.0), (150.0, 50.0)] {
        let m = map(vec![plane(
            &[rect(0.0, 100.0, 0.0, 100.0), rect(100.0, 200.0, 0.0, 100.0)],
            &[],
        )]);
        let ground = ground(&m, pt(main, 50.0, 0), &[]);
        let (d, p) = closest(&m, &ground, pt(goal, 50.0, 0)).unwrap();
        assert_eq!(d, 50.0);
        assert!((p.x - 100.0).abs() == INSET && p.y == 50.0, "{p:?}");
        assert!(ground.contains(&locate(&m, p).unwrap().1));
    }
}

/// Reachable ground on a plane above unreachable ground: the point keeps the upper plane.
#[test]
fn a_point_above_other_ground_keeps_its_plane() {
    let m = map(vec![
        plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]),
        plane(&[rect(0.0, 150.0, 0.0, 100.0)], &[]),
    ]);
    let ground = ground(&m, pt(20.0, 50.0, 1), &[]);
    let (_, p) = closest(&m, &ground, pt(180.0, 50.0, 0)).unwrap();
    assert_eq!((p.x, p.plane), (145.0, 1));
    assert_eq!(
        on_level(&m, &ground, pt(120.0, 50.0, 0)),
        Some(pt(120.0, 50.0, 1))
    );
    assert_eq!(on_level(&m, &ground, pt(180.0, 50.0, 0)), None);
}

/// A player a hair past a bridge's edge stays on the bridge, with other ground below.
///
/// Fails when the point is left as it is: it locates on the ground below.
#[test]
fn a_player_beside_the_bridges_cell_stays_on_its_plane() {
    let m = map(vec![
        plane(&[rect(0.0, 300.0, 0.0, 300.0)], &[]),
        plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[]),
    ]);
    let upper = locate(&m, pt(150.0, 50.0, 1)).unwrap().1;
    for (x, y) in [(150.0, 100.5), (200.5, 50.0), (99.5, -0.5)] {
        let p = pt(x, y, 1);
        assert_ne!(locate(&m, p).unwrap().1, upper);
        assert_eq!(locate(&m, on_own_plane(&m, p)).unwrap().1, upper, "{p:?}");
    }
    for same in [pt(150.0, 50.0, 1), pt(150.0, 50.0, 0), pt(290.0, 290.0, 1)] {
        assert_eq!(on_own_plane(&m, same), same);
    }
}

/// Retail ends some ground in a cell without height, which the searches walk through but cannot
/// end in: the point goes to the cell beside it.
///
/// Fails when such a cell counts: the point lies in it.
#[test]
fn a_cell_without_height_holds_no_point() {
    let m = map(vec![plane(
        &[rect(0.0, 100.0, 0.0, 100.0), rect(0.0, 100.0, 100.0, 100.0)],
        &[],
    )]);
    let ground = ground(&m, pt(50.0, 50.0, 0), &[]);
    assert_eq!(ground.len(), 2);
    let (_, p) = closest(&m, &ground, pt(50.0, 300.0, 0)).unwrap();
    assert_eq!(locate(&m, p).unwrap().1, TrapId(0), "{p:?}");
}
