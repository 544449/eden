//! Where a goal on unreachable ground is moved: the closest point of the reachable ground.
//!
//! Source: GWToolbox++ `Pathing.cpp` `MilePath::SnapToReachable` (MIT). Eden's differences: a
//! teleporter is taken only from ground already reached and only its way, and a point the queries
//! would put on other ground (two pieces that touch or overlap) or in a cell without height is
//! passed over.

use std::collections::HashSet;

use eden_assets::map::Trapezoid;

use crate::{MapPoint, PathMap, TrapId, find_trapezoid, find_trapezoid_snapped};

use super::query::{edges_of, locate, locate_near, segment_param};
use super::teleports::{Direction, Teleport};

/// How far the point is moved from the edge into its cell: a search can fail for a goal exactly on
/// a corner of the mesh.
const INSET: f32 = 5.0;

/// The teleporters as steps between trapezoids, for [`flood`](crate::flood::flood).
pub(super) fn links(map: &PathMap, teleports: &[Teleport]) -> Vec<(TrapId, TrapId)> {
    let mut out = Vec::new();
    for t in teleports {
        let (Some((_, a)), Some((_, b))) = (locate_near(map, t.enter), locate_near(map, t.exit))
        else {
            continue;
        };
        out.push((a, b));
        if t.direction == Direction::BothWays {
            out.push((b, a));
        }
    }
    out
}

/// A cell without height: ground is walked through it, but no path starts or ends in one.
#[allow(clippy::float_cmp, reason = "exactly zero height")]
fn flat_cell(t: &Trapezoid) -> bool {
    t.y_bottom == t.y_top
}

/// `p` moved `by` units toward `cell`'s centre, or to the centre when that is nearer.
fn toward_centre(cell: &Trapezoid, p: [f32; 2], by: f32) -> [f32; 2] {
    let centre = [
        (cell.x_top_left + cell.x_top_right + cell.x_bottom_left + cell.x_bottom_right) * 0.25,
        f32::midpoint(cell.y_top, cell.y_bottom),
    ];
    let (dx, dy) = (centre[0] - p[0], centre[1] - p[1]);
    let k = by / dx.hypot(dy).max(by);
    [p[0] + k * dx, p[1] + k * dy]
}

/// The point of `ground` closest to `goal`, [`INSET`] units in from its cell's edge (or the cell's
/// centre when that is nearer), and the edge's distance.
///
/// [`locate`] puts the answer back on `ground`.
pub(super) fn closest(
    map: &PathMap,
    ground: &HashSet<TrapId>,
    goal: MapPoint,
) -> Option<(f32, MapPoint)> {
    let q = [goal.x, goal.y];
    let mut near: Vec<(f32, TrapId, [f32; 2])> = ground
        .iter()
        .filter_map(|&id| {
            let (_, cell) = map.trapezoid(id).filter(|(_, t)| !flat_cell(t))?;
            edges_of(cell)
                .into_iter()
                .map(|(a, b)| {
                    let h = segment_param(a, b, q);
                    let p = [a[0] + h * (b[0] - a[0]), a[1] + h * (b[1] - a[1])];
                    ((p[0] - q[0]).hypot(p[1] - q[1]), id, p)
                })
                .filter(|(d, ..)| d.is_finite())
                .min_by(|a, b| a.0.total_cmp(&b.0))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.into_iter().find_map(|(d, id, p)| {
        let (plane, cell) = map.trapezoid(id)?;
        [toward_centre(cell, p, INSET), p]
            .into_iter()
            .find_map(|[x, y]| {
                let (at, on) = locate(map, MapPoint::new(x, y, plane))?;
                let (_, cell) = map.trapezoid(on)?;
                (ground.contains(&on) && !flat_cell(cell)).then_some((d, at))
            })
    })
}

/// The point of `ground` right above or below `goal`, if any: the closest there can be. A goal is a
/// spot on the map without a plane, looked for on the terrain first.
pub(super) fn on_level(
    map: &PathMap,
    ground: &HashSet<TrapId>,
    goal: MapPoint,
) -> Option<MapPoint> {
    (0..)
        .take(map.chunk().planes.len())
        .find(|&plane| {
            find_trapezoid(map, goal.x, goal.y, plane).is_some_and(|t| ground.contains(&t))
        })
        .map(|plane| MapPoint::new(goal.x, goal.y, plane))
}

/// The player's point on its own plane. A point just beside that plane's cells would be looked for
/// on every plane, the ground below a bridge first: it is moved onto the nearest cell of its own.
pub(super) fn on_own_plane(map: &PathMap, player: MapPoint) -> MapPoint {
    if player.plane == 0 || !player.is_finite() {
        return player;
    }
    let (at, cell) = find_trapezoid_snapped(map, player);
    if at == player {
        return player;
    }
    // The cell's own edge can still count as outside it.
    let Some((_, cell)) = cell.and_then(|t| map.trapezoid(t)) else {
        return player;
    };
    let [x, y] = toward_centre(cell, [at.x, at.y], 1.0);
    MapPoint::new(x, y, player.plane)
}

#[cfg(test)]
mod tests;
