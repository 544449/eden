//! Path-aware range: the client's path range `(from, to, range, direct)`,
//! and the
//! [`PathDistance`] seam the world model asks it through.
//!
//! The client's:
//!
//! 1. **Order.** The search runs from the point with the higher plane (signed
//!    compare), or on one plane the higher `y`; a tie keeps the arguments'
//!    order.
//! 2. `d² = dx² + dy²`. On one plane with `d² <= 1` (ordered: a NaN
//!    searches), or when `direct != 0`: the table square root of `d²`.
//! 3. Otherwise a path search `(from, to, range + 500, 20)`. **No waypoints** →
//!    `range + 1`. Else the table length from the destination to the **last**
//!    waypoint (the table square root of 0, not zero, unless the path was cut at
//!    20) plus each leg from the source through the waypoints.
//! 4. The answer is `d < range + 1 ? d : range + 1` — a NaN becomes
//!    `range + 1`.
//!
//! A caller testing `d > range` gets the same verdict whether the path was
//! long or absent.
//!
//! **Precision:** `f32` per operation, as the client's.
//!
//! When nothing reachable holds the destination, the search walks straight at
//! it (walk-only, for `range + 500`) and the range sums those walked points
//! like any path ([`PathOutcome::Walked`]); a walk that emits nothing counts
//! as no path.

use eden_compat::table_sqrt;

use super::map::PathMap;
use super::search::{BlockedPlanes, PathOutcome, SearchLimits, Waypoint, find_path, table_dist};
use crate::MapPoint;

/// The budget inflation the path range adds before searching (`500.0`).
pub const RANGE_SEARCH_SLACK: f32 = 500.0;

/// The waypoint budget the path range passes (`0x14`).
pub const RANGE_MAX_WAYPOINTS: usize = 20;

/// What the path range adds to `range` for its cap (one): the
/// answer never exceeds `range + 1`.
pub const RANGE_CAP_MARGIN: f32 = 1.0;

/// The squared distance up to which two points on one plane are measured in a
/// straight line (`d² <= 1`, ordered).
pub const RANGE_STRAIGHT_SQ: f32 = 1.0;

/// A distance the world model can ask for: the client's
/// path range `(from, to, range, 0)`.
///
/// Implementors answer at most `range + 1` and never NaN, so `d > range` is
/// the whole of what a caller can learn beyond the in-range distance.
pub trait PathDistance {
    /// The distance from `from` to `to`, capped at `range + 1`.
    fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32;
}

/// No navmesh: the straight line, computed as the world model computed it
/// before a map was available (`f32` arithmetic, squared compare), capped
/// like the client's answer.
///
/// Never longer than the path, so it can miss a snap near walls. For tests
/// and for a world with no map loaded.
#[derive(Clone, Copy, Debug, Default)]
pub struct StraightLine;

impl PathDistance for StraightLine {
    fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32 {
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let d_sq = dx * dx + dy * dy;
        // A NaN is out of range, as the client's final compare makes it.
        if d_sq <= range * range {
            d_sq.sqrt()
        } else {
            range + RANGE_CAP_MARGIN
        }
    }
}

/// A navmesh query: the map and the live blocking state.
#[derive(Clone, Copy, Debug)]
pub struct PathQuery<'a> {
    /// The static geometry.
    pub map: &'a PathMap,
    /// The server's blocked planes.
    pub blocked: &'a BlockedPlanes,
}

impl PathDistance for PathQuery<'_> {
    fn path_distance(&self, from: MapPoint, to: MapPoint, range: f32) -> f32 {
        path_calc_range(self.map, self.blocked, from, to, range, false)
    }
}

/// The path range `(p1, p2, range, direct)`.
#[must_use]
pub fn path_calc_range(
    map: &PathMap,
    blocked: &BlockedPlanes,
    p1: MapPoint,
    p2: MapPoint,
    range: f32,
    direct: bool,
) -> f32 {
    let swap = signed(p1.plane) < signed(p2.plane) || (p1.plane == p2.plane && p1.y < p2.y);
    let (a, b) = if swap { (p2, p1) } else { (p1, p2) };
    let cap = range + RANGE_CAP_MARGIN;
    let dy = b.y - a.y;
    let dx = b.x - a.x;
    let d_sq = dx * dx + dy * dy;
    // An ordered `1 >= d²` only; a NaN searches.
    let straight = direct || (a.plane == b.plane && d_sq <= RANGE_STRAIGHT_SQ);
    let d = if straight {
        table_sqrt(d_sq)
    } else {
        let limits = SearchLimits {
            max_cost: range + RANGE_SEARCH_SLACK,
            max_count: RANGE_MAX_WAYPOINTS,
        };
        match find_path(map, blocked, a, b, limits) {
            PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => {
                sum_legs(a, b, &w).unwrap_or(cap)
            }
            PathOutcome::NoPath(_) => cap,
        }
    };
    if d < cap { d } else { cap }
}

/// The client's sum: destination to last waypoint,
/// then source through every waypoint, each leg's table root added in `f32`.
/// `None` for no waypoints.
pub(super) fn sum_legs(a: MapPoint, b: MapPoint, waypoints: &[Waypoint]) -> Option<f32> {
    let last = waypoints.last()?.point;
    let mut sum = table_dist([b.x, b.y], [last.x, last.y]);
    let mut at = [a.x, a.y];
    for wp in waypoints {
        let next = [wp.point.x, wp.point.y];
        sum += table_dist(next, at);
        at = next;
    }
    Some(sum)
}

/// A plane as the client compares it: a signed `int`.
fn signed(plane: u32) -> i32 {
    plane.cast_signed()
}
