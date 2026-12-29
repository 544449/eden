//! The static-obstacle **ray** query (path chunk tag 13): when a circle of
//! radius `r` moving from `p` along `d` first touches one of the map's
//! circular obstacles. The agents' sidestep and external-event timers
//! ask it; the point query is [`super::obstacle_at`].
//!
//! [`obstacle_ray`] and [`find_path_obstacle`] port the client's static
//! obstacle ray test and the map-level wrapper around it.
//!
//! **The rule, as the client applies it.** The grid is marched cell by cell from
//! `p` along `d` (the ray tracer in its ray mode, `eden_compat::pick::terrain::
//! RayTracer::init_ray`, limited to the cells `clip` covers). In a cell, for
//! each obstacle `o` with `b = d·(p − o) < 0` (moving toward it; NaN goes on):
//! already overlapping (`(o.r + r)² > |p − o|²`, strict) returns `0` at
//! once; else, unless `a = |d|² == 0`, the root `t = (−b − √(b² − a·c))/a`
//! (`c = |p − o|² − (o.r + r)²`) when `b² − a·c > 0` or NaN (a tangent is no
//! hit), a negative `t` none. The nearest `t` (strict `<`; NaN never) is
//! kept — **and the march stops after the first cell holding any hit**, so a
//! farther hit listed in an earlier cell wins over a nearer one in a later
//! cell. `t` is in units of `d`, not distance.
//!
//! **Precision:** `f32` per operation, as the client's.
//!
//! **The client's asserts are refusals here:** `c >= 0` (a NaN `c` trips it)
//! and the cell index are
//! [`ObstacleRayError`]s, not panics.
//!
//! # Input limits
//!
//! The input is a parsed `ObstacleGrid`: **minimum input** — an empty grid
//! or one with no obstacles answers "no hit"; **maximum allocation** — none
//! (the march holds one `RayTracer`); **invalid input** — a NaN point,
//! direction or radius and a clip rectangle outside the map are answered,
//! never a panic; a cell index or run past the parsed arrays is an error.

use eden_assets::map::ObstacleGrid;
use eden_compat::pick::terrain::RayTracer;

use super::map::PathMap;
use crate::MapPoint;

/// What the ray query found: the client's return value and its two
/// out-parameters. No hit: `t = +∞`, `centre = (+∞, +∞)`, `radius = 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObstacleHit {
    /// When the circle first touches the obstacle, in units of `d`; `0`
    /// when it already overlaps one it moves toward.
    pub t: f32,
    /// The obstacle's centre.
    pub centre: [f32; 2],
    /// The obstacle's radius.
    pub radius: f32,
}

impl ObstacleHit {
    /// No obstacle in the way.
    pub const NONE: Self = Self {
        t: f32::INFINITY,
        centre: [f32::INFINITY, f32::INFINITY],
        radius: 0.0,
    };

    /// Whether an obstacle was found.
    #[must_use]
    pub fn is_hit(&self) -> bool {
        self.t != f32::INFINITY
    }
}

/// Where the client would refuse the ray.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ObstacleRayError {
    /// `c = |p − o|² − (o.r + r)²` is negative or NaN after the overlap test
    /// passed (the client refuses it otherwise).
    #[error("obstacle ray: c = {c} is not >= 0 (the client refuses this)")]
    NegativeC {
        /// The value.
        c: f32,
    },
    /// The march reached a cell the grid's arrays do not hold (the client
    /// stops on an index past the count), or a run past the obstacles.
    #[error("obstacle ray: cell {index} is not in the grid (the client refuses this)")]
    Cell {
        /// The cell index, `width · row + col`.
        index: u32,
    },
}

/// The obstacle ray test (module docs): `grid` over the map's `rect` (`{x0, y0,
/// x1, y1}`), the circle of radius `r` at `p` moving along `d`, the march
/// limited to the cells `clip` covers.
///
/// # Errors
///
/// [`ObstacleRayError`] where the client refuses.
#[allow(
    clippy::many_single_char_names,
    reason = "the client's p, d, r and the quadratic's a, b, c, t"
)]
pub fn obstacle_ray(
    grid: &ObstacleGrid,
    rect: [f32; 4],
    p: [f32; 2],
    d: [f32; 2],
    r: f32,
    clip: [f32; 4],
) -> Result<ObstacleHit, ObstacleRayError> {
    // `d == (0, 0)` (exact; a NaN is not zero): no motion, no contact.
    #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
    if d[0] == 0.0 && d[1] == 0.0 {
        return Ok(ObstacleHit::NONE);
    }
    let width = u32::from(grid.width);
    let mut tracer = RayTracer::new(rect, [width, u32::from(grid.height)]);
    if !tracer.init_ray(p, d, clip) {
        return Ok(ObstacleHit::NONE);
    }
    let a = d[1] * d[1] + d[0] * d[0];
    let mut best = ObstacleHit::NONE;
    loop {
        let [col, row] = tracer.cell();
        let index = width.wrapping_mul(row).wrapping_add(col);
        let run = usize::try_from(index)
            .ok()
            .and_then(|i| grid.cells.get(i))
            .and_then(|cell| {
                let first = usize::from(cell.first);
                grid.obstacles
                    .get(first..first.checked_add(usize::from(cell.count))?)
            })
            .ok_or(ObstacleRayError::Cell { index })?;
        for o in run {
            let px = p[0] - o.x;
            let py = p[1] - o.y;
            let b = d[0] * px + d[1] * py;
            // On unless `b < 0` or NaN.
            if b >= 0.0 {
                continue;
            }
            let dist2 = px * px + py * py;
            let reach = o.radius + r;
            let reach2 = reach * reach;
            // Already overlapping and moving in (strict; NaN is not).
            if reach2 > dist2 {
                return Ok(ObstacleHit {
                    t: 0.0,
                    centre: [o.x, o.y],
                    radius: o.radius,
                });
            }
            let c = dist2 - reach2;
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            let t = if a == 0.0 {
                f32::INFINITY
            } else {
                // `c < 0` or NaN asserts.
                if c.is_nan() || c < 0.0 {
                    return Err(ObstacleRayError::NegativeC { c });
                }
                let disc = b * b - a * c;
                // `disc > 0` or NaN roots; a tangent misses.
                if disc <= 0.0 {
                    f32::INFINITY
                } else {
                    let t = (-b - disc.sqrt()) / a;
                    if t < 0.0 { f32::INFINITY } else { t }
                }
            };
            // Strictly nearer (NaN never).
            if t < best.t {
                best = ObstacleHit {
                    t,
                    centre: [o.x, o.y],
                    radius: o.radius,
                };
            }
        }
        // The first cell holding a hit ends the march.
        if best.is_hit() || !tracer.advance() {
            return Ok(best);
        }
    }
}

/// The map-level obstacle ray: [`obstacle_ray`] over the map's obstacle grid
/// and world rect. A map without a rect has no obstacles to ask (the client
/// always has one).
///
/// # Errors
///
/// As [`obstacle_ray`].
pub fn find_path_obstacle(
    map: &PathMap,
    p: MapPoint,
    d: [f32; 2],
    r: f32,
    clip: [f32; 4],
) -> Result<ObstacleHit, ObstacleRayError> {
    let Some(rect) = map.rect() else {
        return Ok(ObstacleHit::NONE);
    };
    obstacle_ray(
        &map.chunk().obstacles,
        [rect.min_x, rect.min_y, rect.max_x, rect.max_y],
        [p.x, p.y],
        d,
        r,
        clip,
    )
}

#[cfg(test)]
mod tests;
