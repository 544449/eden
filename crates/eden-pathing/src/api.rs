//! The map-level path requests over the search and the walk, and the static
//! obstacle point test they need.
//!
//! The map-level path search ([`path_to_point`]), the walkable test
//! ([`path_walkable`]) and the obstacle point test ([`obstacle_at`]) match
//! the client's results.
//!
//! The map-level search tries a **straight walk first** — walk-only, towards `b`,
//! for `|b − a| + 0.5` — and keeps it when it reaches `b`'s distance on `b`'s
//! plane and `b` itself is walkable (on the mesh exactly, in no static
//! obstacle); otherwise it runs the A* search.
//!
//! **Precision:** `f32` per operation, as the client's.

use std::cmp::Ordering;

use eden_assets::map::ObstacleGrid;
use eden_math::Vec2;

use super::locate::find_trapezoid_snapped;
use super::map::{PathMap, TrapId};
use super::search::{BlockedPlanes, NoPath, PathOutcome, SearchLimits, find_path};
use super::walk::{DIRECTION_SLACK, SAME_POINT_SQ, WalkMode, direction_walk};
use crate::MapPoint;

/// The obstacle point query's fixed cell size, world units.
pub const OBSTACLE_CELL: f32 = 1024.0;

/// The map-level search `(a, b, max_cost, max_count)`: a straight walk if it reaches a
/// walkable `b`, else [`find_path`].
#[must_use]
pub fn path_to_point(
    map: &PathMap,
    blocked: &BlockedPlanes,
    a: MapPoint,
    b: MapPoint,
    limits: SearchLimits,
) -> PathOutcome {
    if limits.max_count == 0 {
        return PathOutcome::NoPath(NoPath::ZeroCapacity);
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let d_sq = dy * dy + dx * dx;
    if d_sq <= SAME_POINT_SQ {
        return PathOutcome::Found(vec![super::Waypoint {
            point: b,
            trapezoid: find_trapezoid_snapped(map, b).1,
        }]);
    }
    let len = d_sq.sqrt();
    let dir = Vec2 {
        x: dx / len,
        y: dy / len,
    };
    let mut out = direction_walk(
        map,
        blocked,
        a,
        dir,
        len + DIRECTION_SLACK,
        WalkMode::WalkOnly,
        limits.max_count,
    );
    if let Some(last) = out.last().copied() {
        let ex = last.point.x - a.x;
        let ey = last.point.y - a.y;
        let reached = (ex * ex + ey * ey).sqrt();
        if reached >= len
            && last.point.plane == b.plane
            && let Some(cell) = path_walkable(map, b)
        {
            if let Some(end) = out.last_mut() {
                *end = super::Waypoint {
                    point: b,
                    trapezoid: Some(cell),
                };
            }
            // Earlier points at `b`'s `x, y` fold into it.
            #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
            while out
                .len()
                .checked_sub(2)
                .and_then(|i| out.get(i))
                .is_some_and(|p| p.point.x == b.x && p.point.y == b.y)
            {
                out.pop();
                if let Some(end) = out.last_mut() {
                    end.point.plane = b.plane;
                }
            }
            return PathOutcome::Found(out);
        }
    }
    find_path(map, blocked, a, b, limits)
}

/// The walkable test: the snapped lookup finds a cell, the
/// snapped point **is** `p` exactly, and no static obstacle holds `p`. The
/// cell, when walkable.
#[must_use]
#[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
pub fn path_walkable(map: &PathMap, p: MapPoint) -> Option<TrapId> {
    let (snapped, cell) = find_trapezoid_snapped(map, p);
    let cell = cell?;
    if snapped.x != p.x || snapped.y != p.y || obstacle_at(map, p) {
        return None;
    }
    Some(cell)
}

/// The static obstacle point test: is `p`
/// strictly inside a static obstacle? The map rect is required (none → no
/// obstacle); `p` must be strictly inside it (NaN passes); cells are a fixed
/// 1024 units, row 0 at the **top**; inside is `(o − p)² < r²`, strict.
#[must_use]
pub fn obstacle_at(map: &PathMap, p: MapPoint) -> bool {
    let Some(rect) = map.rect() else {
        return false;
    };
    let (x, y) = (p.x, p.y);
    // Out only on an ordered `x0 >= x` or `x1 <= x`, likewise `y`: a NaN on
    // either side passes.
    let beyond = |lo: f32, v: f32, hi: f32| {
        matches!(
            lo.partial_cmp(&v),
            Some(Ordering::Greater | Ordering::Equal)
        ) || matches!(hi.partial_cmp(&v), Some(Ordering::Less | Ordering::Equal))
    };
    if beyond(rect.min_x, x, rect.max_x) || beyond(rect.min_y, y, rect.max_y) {
        return false;
    }
    let grid = &map.chunk().obstacles;
    let col = floor_u32((x - rect.min_x) * (1.0 / OBSTACLE_CELL));
    let row = floor_u32((rect.max_y - y) * (1.0 / OBSTACLE_CELL));
    cell_holds(grid, col, row, x, y)
}

fn cell_holds(grid: &ObstacleGrid, col: u32, row: u32, x: f32, y: f32) -> bool {
    let (w, h) = (u32::from(grid.width), u32::from(grid.height));
    if col >= w || row >= h {
        return false;
    }
    let Some(index) = w.checked_mul(row).and_then(|r| r.checked_add(col)) else {
        return false;
    };
    let Some(cell) = usize::try_from(index).ok().and_then(|i| grid.cells.get(i)) else {
        return false;
    };
    let first = usize::from(cell.first);
    let end = first.saturating_add(usize::from(cell.count));
    grid.obstacles
        .get(first..end)
        .unwrap_or(&[])
        .iter()
        .any(|o| {
            let dx = o.x - x;
            let dy = o.y - y;
            dx * dx + dy * dy < o.radius * o.radius
        })
}

/// The client's float-to-unsigned floor: `floor`, then a 64-bit
/// truncation, keeping the low dword. NaN or past the `i64` range gives 0; a
/// negative value wraps.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the low dword, as the client keeps it"
)]
fn floor_u32(v: f32) -> u32 {
    const I64_RANGE: f32 = 9_223_372_036_854_775_808.0;
    let f = v.floor();
    if (-I64_RANGE..I64_RANGE).contains(&f) {
        f as i64 as u32
    } else {
        0
    }
}
