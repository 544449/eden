//! Point location and the trapezoid geometry tests the search uses, as
//! the client implements them: the exact
//! lookup ([`find_trapezoid`]), the buffered one ([`trapezoid_near`]),
//! the snapped one ([`find_trapezoid_snapped`]), the in-cell test
//! ([`point_in_trapezoid`]) and the squared distance ([`dist_to_trapezoid_sq`]).
//!
//! # The descent, and the bug it does not have
//!
//! The plane's Seidel DAG is walked with an **explicit stack**; the first sink
//! popped is the answer. On an **exact tie** the client pushes **both**
//! children, the "not-less" side last, so a point on a boundary still
//! resolves when that side dead-ends in a null child.
//! `OpenTyria`'s and GWToolbox's single descent is **not** the source here;
//! `locate_takes_both_children_on_an_exact_tie` and the `FT2` fixture fail on
//! it.
//!
//! | node | test (differences rounded to `f32`) | pushes (last is popped first) |
//! |---|---|---|
//! | Y | `dy = y − pos.y > 0` | above |
//! | Y | `dy < 0` | below |
//! | Y | `dy == 0` or NaN, `dx = x − pos.x > 0` | above |
//! | Y | … `dx < 0` or NaN | below |
//! | Y | … `dx == 0` | below, then above |
//! | X | `d = dy·dir.x − dx·dir.y > 0` | right |
//! | X | `d == 0` | left, then right |
//! | X | `d < 0` or NaN | left |
//!
//! The **buffer** variant replaces the zero with `±50` (the X-node's `d`
//! normalised by the table inverse square root of `|dir|²`), dedups nodes (the DAG
//! is not a tree), and at a sink returns a cell at distance `0` at once or
//! else keeps the nearest under `2500` (squared). The **snapped** variant
//! tries the exact descent and returns the point verbatim on a hit; on a miss
//! it projects the point onto the buffer cell's boundary, the sloped sides
//! inset by `0.01f` where the horizontal edge is at least `0.02f` wide.
//!
//! # No hint: every descent starts at the root
//!
//! The client's path point carries a trapezoid field, and it is an **output
//! only**. Every lookup starts from the plane's root. So nothing here takes a
//! starting cell, and none should be added: a "still in my last cell?" fast
//! path answers the previous cell for a point on a side two cells share, where
//! the root walk pops `right` / `above` first — a different source cell for the
//! search, the walk and the funnel.
//!
//! # Bounds
//!
//! Every descent pops at most [`LOCATE_ITERATIONS`] nodes (the client's
//! `49999`; past it the exact and buffer searches answer nothing, as the
//! client's do). Each pop pushes at most two, so a stack never exceeds
//! `LOCATE_ITERATIONS + 1` entries (8 bytes each, ≤ 400 KB) and the buffer
//! search's visited set holds at most `LOCATE_ITERATIONS` ids — reached only
//! by a hostile DAG. Every child index was range-checked by the parser.
//!
//! # Precision: `f32` per operation
//!
//! Every operation rounds to `f32`, as the client's does, so the Rust below is
//! plain `f32` arithmetic in the client's order.

#![allow(
    clippy::many_single_char_names,
    reason = "the client's geometry names: point p, edge a → b, cell t, parameter u"
)]

use std::cmp::Ordering::{Equal, Greater, Less};
use std::collections::HashSet;

use eden_assets::map::{NodeRef, Plane, Trapezoid};
use eden_compat::{table_inv, table_inv_sqrt};

use super::map::{PathMap, TrapId};
use crate::MapPoint;

/// The most DAG nodes one descent pops: it fails after 49,999 pops.
pub const LOCATE_ITERATIONS: u32 = 49_999;

/// The buffer search's slack either side of a split, world units: `50.0` and
/// `-50.0`.
pub const BUFFER_SLACK: f32 = 50.0;

/// The buffer search's reach: squared distance `2500.0f`.
pub const BUFFER_REACH_SQ: f32 = 2500.0;

/// The snap's inset of the sloped sides: `0.01f`.
pub const SNAP_INSET: f32 = 0.01;

/// The horizontal-edge width from which the inset applies: `0.02f`.
pub const SNAP_MIN_WIDTH: f32 = 0.02;

/// The trapezoid of plane `plane` containing `(x, y)`: the exact descent.
/// `None` when the plane does not exist, the descent dead-ends, or it runs
/// past [`LOCATE_ITERATIONS`].
#[must_use]
pub fn find_trapezoid(map: &PathMap, x: f32, y: f32, plane: u32) -> Option<TrapId> {
    let p = map.plane(plane)?;
    let index = descend(p, x, y)?;
    map.trap_id(plane, index)
}

#[allow(clippy::float_cmp, reason = "the tie IS the exact comparison")]
fn descend(plane: &Plane, x: f32, y: f32) -> Option<u32> {
    let mut stack: Vec<Option<NodeRef>> = vec![Some(plane.root)];
    for _ in 0..LOCATE_ITERATIONS {
        let Some(node) = stack.pop()? else {
            continue;
        };
        match node {
            NodeRef::Sink(i) => {
                return plane
                    .sink_nodes
                    .get(usize::try_from(i).ok()?)
                    .map(|s| s.trapezoid);
            }
            NodeRef::Y(i) => {
                let n = plane.y_nodes.get(usize::try_from(i).ok()?)?;
                let dy = y - n.pos[1];
                if dy > 0.0 {
                    stack.push(n.above);
                } else if dy < 0.0 {
                    stack.push(n.below);
                } else {
                    // `dy == 0` or NaN: the tie branch.
                    let dx = x - n.pos[0];
                    if dx > 0.0 {
                        stack.push(n.above);
                    } else {
                        stack.push(n.below);
                        if dx == 0.0 {
                            stack.push(n.above);
                        }
                    }
                }
            }
            NodeRef::X(i) => {
                let n = plane.x_nodes.get(usize::try_from(i).ok()?)?;
                let d = side(n.pos, n.dir, x, y);
                if d > 0.0 {
                    stack.push(n.right);
                } else {
                    stack.push(n.left);
                    if d == 0.0 {
                        stack.push(n.right);
                    }
                }
            }
        }
    }
    None
}

/// `f32((y − pos.y)·dir.x − (x − pos.x)·dir.y)`, per-op `f32`.
fn side(pos: [f32; 2], dir: [f32; 2], x: f32, y: f32) -> f32 {
    let dx = x - pos[0];
    let dy = y - pos[1];
    dy * dir[0] - dx * dir[1]
}

/// The buffered lookup: the cell containing `(x, y)`, else the
/// nearest within 50 units, over a `±50` widened descent.
#[must_use]
pub fn trapezoid_near(map: &PathMap, x: f32, y: f32, plane: u32) -> Option<TrapId> {
    let p = map.plane(plane)?;
    let index = buffer_descend(p, x, y)?;
    map.trap_id(plane, index)
}

fn buffer_descend(plane: &Plane, x: f32, y: f32) -> Option<u32> {
    let mut stack: Vec<Option<NodeRef>> = vec![Some(plane.root)];
    let mut visited: HashSet<NodeRef> = HashSet::new();
    let mut best: Option<u32> = None;
    let mut best_d = f32::INFINITY;
    for _ in 0..LOCATE_ITERATIONS {
        let Some(slot) = stack.pop() else {
            return best;
        };
        // A null or visited pop still reaches the empty-stack test below.
        let fresh = slot.filter(|node| visited.insert(*node));
        if let Some(node) = fresh {
            match node {
                NodeRef::Y(i) => {
                    let n = plane.y_nodes.get(usize::try_from(i).ok()?)?;
                    let v = y - n.pos[1];
                    if v > BUFFER_SLACK {
                        stack.push(n.above);
                    } else {
                        stack.push(n.below);
                        if v >= -BUFFER_SLACK {
                            stack.push(n.above);
                        }
                    }
                }
                NodeRef::X(i) => {
                    let n = plane.x_nodes.get(usize::try_from(i).ok()?)?;
                    let [dx, dy] = n.dir;
                    let inv = table_inv_sqrt(dy * dy + dx * dx);
                    let v = side(n.pos, n.dir, x, y) * inv;
                    if v > BUFFER_SLACK {
                        stack.push(n.right);
                    } else {
                        stack.push(n.left);
                        if v >= -BUFFER_SLACK {
                            stack.push(n.right);
                        }
                    }
                }
                NodeRef::Sink(i) => {
                    let index = plane.sink_nodes.get(usize::try_from(i).ok()?)?.trapezoid;
                    let t = plane.trapezoids.get(usize::try_from(index).ok()?)?;
                    let d = dist_to_trapezoid_sq(x, y, t);
                    if d == 0.0 {
                        return Some(index);
                    }
                    if d < best_d && d < BUFFER_REACH_SQ {
                        best_d = d;
                        best = Some(index);
                    }
                }
            }
        }
        if stack.is_empty() {
            return best;
        }
    }
    // The client gives up with nothing, not with the best so far.
    None
}

/// The snapped lookup: the cell and the point to use in it.
///
/// An exact hit returns `point` unchanged. Otherwise the buffer search's cell,
/// and the nearest point of its boundary (top and bottom edges first, then the
/// right and left sides, strict `<` keeping the earlier). No cell: `point`
/// unchanged and `None`.
#[must_use]
pub fn find_trapezoid_snapped(map: &PathMap, point: MapPoint) -> (MapPoint, Option<TrapId>) {
    if let Some(id) = find_trapezoid(map, point.x, point.y, point.plane) {
        return (point, Some(id));
    }
    let Some(id) = trapezoid_near(map, point.x, point.y, point.plane) else {
        return (point, None);
    };
    let Some((_, t)) = map.trapezoid(id) else {
        return (point, None);
    };
    let p = [point.x, point.y];
    let mut best = f32::INFINITY;
    let mut out = p;
    horizontal(
        p,
        [t.x_top_left, t.y_top],
        [t.x_top_right, t.y_top],
        &mut best,
        &mut out,
    );
    horizontal(
        p,
        [t.x_bottom_left, t.y_bottom],
        [t.x_bottom_right, t.y_bottom],
        &mut best,
        &mut out,
    );
    let (mut xtl, mut xtr) = (t.x_top_left, t.x_top_right);
    if t.x_top_right - t.x_top_left >= SNAP_MIN_WIDTH {
        xtl = t.x_top_left + SNAP_INSET;
        xtr = t.x_top_right - SNAP_INSET;
    }
    let (mut xbl, mut xbr) = (t.x_bottom_left, t.x_bottom_right);
    if t.x_bottom_right - t.x_bottom_left >= SNAP_MIN_WIDTH {
        xbr = t.x_bottom_right - SNAP_INSET;
        xbl = t.x_bottom_left + SNAP_INSET;
    }
    sloped(p, [xtr, t.y_top], [xbr, t.y_bottom], &mut best, &mut out);
    sloped(p, [xtl, t.y_top], [xbl, t.y_bottom], &mut best, &mut out);
    (MapPoint::new(out[0], out[1], point.plane), Some(id))
}

/// The nearest point of a horizontal edge `a → b`, `u = ex / dx`
/// (a real divide), the result's `x` clamped into `[a.x, b.x]`.
#[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
fn horizontal(p: [f32; 2], a: [f32; 2], b: [f32; 2], best: &mut f32, out: &mut [f32; 2]) {
    let w = b[0] - a[0];
    let dy = p[1] - a[1];
    let dx = p[0] - a[0];
    if w == 0.0 {
        let d = dy * dy + dx * dx;
        if d < *best {
            *best = d;
            *out = a;
        }
        return;
    }
    let u = dx / w;
    let (qx, qy) = if u > 0.0 || u.is_nan() {
        if u < 1.0 || u.is_nan() {
            (w * u + a[0], a[1])
        } else {
            (b[0], b[1])
        }
    } else {
        (a[0], a[1])
    };
    let ex = p[0] - qx;
    let ey = p[1] - qy;
    let d = ex * ex + ey * ey;
    if d < *best || d.is_nan() || best.is_nan() {
        let x = if a[0] < qx { qx } else { a[0] };
        // `x` survives only an ordered `b.x > x`.
        *out = [if x < b[0] { x } else { b[0] }, qy];
        *best = d;
    }
}

/// The nearest point of a side `a` (top) `→ b` (bottom), a real
/// divide, the result's `y` clamped into `[b.y, a.y]`.
#[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
fn sloped(p: [f32; 2], a: [f32; 2], b: [f32; 2], best: &mut f32, out: &mut [f32; 2]) {
    let sx = b[0] - a[0];
    let sy = b[1] - a[1];
    let vx = p[0] - a[0];
    let vy = p[1] - a[1];
    if sx == 0.0 && sy == 0.0 {
        let d = vx * vx + vy * vy;
        if d < *best {
            *best = d;
            *out = a;
        }
        return;
    }
    let u = (vx * sx + vy * sy) / (sx * sx + sy * sy);
    let q = if u > 0.0 || u.is_nan() {
        if u < 1.0 || u.is_nan() {
            [u * sx + a[0], u * sy + a[1]]
        } else {
            b
        }
    } else {
        a
    };
    let ex = p[0] - q[0];
    let ey = p[1] - q[1];
    let d = ex * ex + ey * ey;
    if d < *best || d.is_nan() || best.is_nan() {
        let y = if q[1] < a[1] { q[1] } else { a[1] };
        // `y` survives only an ordered `b.y < y`.
        *out = [q[0], if b[1] < y { y } else { b[1] }];
        *best = d;
    }
}

/// The in-cell test: strictly between the horizontal edges, on or inside both
/// sloped sides — NaN-accepting throughout, as the client's tests are.
#[must_use]
pub fn point_in_trapezoid(x: f32, y: f32, t: &Trapezoid) -> bool {
    let left = edge_side(x, y, [t.x_top_left, t.y_top], [t.x_bottom_left, t.y_bottom]);
    let right = edge_side(
        x,
        y,
        [t.x_top_right, t.y_top],
        [t.x_bottom_right, t.y_bottom],
    );
    // `!(YT <= y) && !(YB >= y) && !(left < 0) && !(right > 0)`.
    !matches!(t.y_top.partial_cmp(&y), Some(Less | Equal))
        && !matches!(t.y_bottom.partial_cmp(&y), Some(Greater | Equal))
        && !matches!(left.partial_cmp(&0.0), Some(Less))
        && !matches!(right.partial_cmp(&0.0), Some(Greater))
}

/// The side test: `(p.y − a.y)(b.x − a.x) − (p.x − a.x)(b.y − a.y)`, per-op
/// `f32`.
fn edge_side(x: f32, y: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    (y - a[1]) * (b[0] - a[0]) - (x - a[0]) * (b[1] - a[1])
}

/// The squared distance to a trapezoid: `0.0` when
/// [`point_in_trapezoid`], else the least squared distance to the four edges
/// TL→TR→BR→BL→TL (the edge parameter through the table
/// [`table_inv`]; outside `[0, 1]` the exact endpoint, inside — `1` included —
/// the interpolated point; strict `<` keeps the earlier edge).
#[must_use]
pub fn dist_to_trapezoid_sq(x: f32, y: f32, t: &Trapezoid) -> f32 {
    if point_in_trapezoid(x, y, t) {
        return 0.0;
    }
    let tl = [t.x_top_left, t.y_top];
    let tr = [t.x_top_right, t.y_top];
    let br = [t.x_bottom_right, t.y_bottom];
    let bl = [t.x_bottom_left, t.y_bottom];
    let mut best = f32::INFINITY;
    for (a, b) in [(tl, tr), (tr, br), (br, bl), (bl, tl)] {
        edge_dist(x, y, a, b, &mut best);
    }
    best
}

#[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
fn edge_dist(x: f32, y: f32, a: [f32; 2], b: [f32; 2], best: &mut f32) {
    let sx = b[0] - a[0];
    let sy = b[1] - a[1];
    let vx = x - a[0];
    let vy = y - a[1];
    let q = if sx == 0.0 && sy == 0.0 {
        a
    } else {
        let inv = table_inv(sx * sx + sy * sy);
        let dot = vy * sy + vx * sx;
        let u = dot * inv;
        if u < 0.0 {
            a
        } else if 1.0 < u {
            b
        } else {
            [u * sx + a[0], u * sy + a[1]]
        }
    };
    let dx = x - q[0];
    let dy = y - q[1];
    let d = dx * dx + dy * dy;
    if d < *best {
        *best = d;
    }
}
