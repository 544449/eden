//! Waypoints from a trapezoid chain: the funnel (string-pulling) pass,
//! as the client's path finder runs it (with
//! the bound-vector update, the waypoint add,
//! the terminate test, the waypoint writer,
//! the portal-touch test and the snapped cross product).
//!
//! Walking the chain from the source, two bound vectors from the current
//! start point narrow over each shared edge; when they would cross, the
//! nearer bound's point becomes a waypoint and the walk restarts there. A
//! portal crossing records a **step** (the crossing segment and the new
//! plane); when a waypoint is written, each pending step first contributes
//! the point where the new leg crosses it, so a leg that changes plane carries
//! a waypoint on the portal. A point equal to the previous one (same `x, y`)
//! overwrites it.
//!
//! # The waypoint buffer
//!
//! The caller's `max_count` is the buffer's size: once it is full nothing more
//! is written — a pending step is skipped outright, the final point only
//! updates the "last written" state — so a long path comes back as its first
//! `max_count` points.
//!
//! # Bounds
//!
//! At most [`FUNNEL_LOOPS`] iterations (the client's bound is `2999`, Eden
//! answers [`NoPath::WorkCap`]), at most one step per iteration, at most
//! `max_count` (≤ [`WAYPOINT_CAP`]) waypoints.
//!
//! # Where the client differs from `OpenTyria`'s transcription
//!
//! The cross-product snap normalises with a **real** square root and returns
//! the raw product; the terminate test clears **both** bound vectors in each
//! restart; the "last written" point starts at `(+inf, +inf)` on plane `-1`
//! (not the origin), and the final point is compared **with** its plane; a
//! step's crossing uses `-0.01 <= t <= 1.01` inclusive. A chain link that is
//! neither a neighbour nor a portal crossing ends the walk with what is
//! written.
//!
//! # Precision: `f32` per operation
//!
//! As the client's, its square root included: `f32::sqrt`.
//!
//! Source: `OpenTyria` `code/GmPaths.c`'s structure (Unlicense).

use std::cmp::Ordering;

use super::map::{PathMap, TrapId};
use super::search::{NoPath, NodeTable, Side, Waypoint, intersect, portal_edge};
use crate::MapPoint;

/// The funnel's iteration bound: the client's bound is `2999`.
pub const FUNNEL_LOOPS: u32 = 3000;

/// Eden's bound on a waypoint buffer.
pub const WAYPOINT_CAP: usize = 4096;

/// `-0.01f` and `1.01f`: a step's crossing parameter range.
const STEP_T_LO: f32 = -0.01;
const STEP_T_HI: f32 = 1.01;

/// `±0.01f`: the cross-product snap.
const SNAP: f32 = 0.01;

/// `±1.0f`: from this magnitude the cross product is returned without the
/// unit-vector re-test.
const SNAP_RETEST_BELOW: f32 = 1.0;

/// The "last written" plane before anything is written: `0xFFFFFFFF`.
const NO_PLANE: u32 = u32::MAX;

/// A point and the trapezoid it is in (`PathPoint`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Endpoint {
    pub(super) point: MapPoint,
    pub(super) trap: TrapId,
}

#[derive(Clone, Copy, Debug)]
struct Bound {
    point: Endpoint,
    step: usize,
    vec: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
struct Step {
    pos: [f32; 2],
    dir: [f32; 2],
    plane: u32,
    next_trap: TrapId,
}

struct Helper<'a> {
    map: &'a PathMap,
    left: Bound,
    right: Bound,
    start: Endpoint,
    plane: u32,
    last: MapPoint,
    steps: Vec<Step>,
    out: Vec<Waypoint>,
    cap: usize,
}

/// The path finder over the forward chain starting at `src.trap`.
pub(super) fn create_waypoints(
    map: &PathMap,
    nodes: &NodeTable,
    src: Endpoint,
    dst: Endpoint,
    max_count: usize,
) -> Result<Vec<Waypoint>, NoPath> {
    let bound = Bound {
        point: src,
        step: 0,
        vec: [0.0; 2],
    };
    let mut h = Helper {
        map,
        left: bound,
        right: bound,
        start: src,
        plane: src.point.plane,
        last: MapPoint::new(f32::INFINITY, f32::INFINITY, NO_PLANE),
        steps: Vec::new(),
        out: Vec::new(),
        cap: max_count.min(WAYPOINT_CAP),
    };
    let mut curr = src.trap;
    for _ in 0..FUNNEL_LOOPS {
        let node = nodes.get(curr.0).ok_or(NoPath::WorkCap)?;
        let next = match node.next {
            Some(next) if node.trap != dst.trap => next,
            _ => {
                if h.add_last(&mut curr, dst) {
                    return Ok(h.out);
                }
                continue;
            }
        };
        let next_trap = nodes.get(next).ok_or(NoPath::WorkCap)?.trap;
        let (Some((plane, ct)), Some((_, nt))) =
            (map.trapezoid(node.trap), map.trapezoid(next_trap))
        else {
            return Ok(h.out);
        };
        let is = |slot: Option<u32>| slot.and_then(|i| map.trap_id(plane, i)) == Some(next_trap);
        let [a0, a1] = ct.above();
        let [b0, b1] = ct.below();
        if is(a0) || is(a1) {
            let left = [max_of(nt.x_bottom_left, ct.x_top_left), ct.y_top];
            let right = [min_of(nt.x_bottom_right, ct.x_top_right), ct.y_top];
            h.process_next(left, right, next_trap, &mut curr, nodes);
        } else if is(b0) || is(b1) {
            let left = [max_of(nt.x_top_left, ct.x_bottom_left), ct.y_bottom];
            let right = [min_of(nt.x_top_right, ct.x_bottom_right), ct.y_bottom];
            h.process_next(right, left, next_trap, &mut curr, nodes);
        } else if let Some(neighbour) = h.portal_adjacent(ct.right_portal(), next_trap) {
            let (top, bottom) = portal_edge(ct, nt, Side::Right);
            h.cross_portal(neighbour, top, bottom, next_trap);
            h.process_next(top, bottom, next_trap, &mut curr, nodes);
        } else if let Some(neighbour) = h.portal_adjacent(ct.left_portal(), next_trap) {
            let (top, bottom) = portal_edge(ct, nt, Side::Left);
            h.cross_portal(neighbour, top, bottom, next_trap);
            h.process_next(bottom, top, next_trap, &mut curr, nodes);
        } else {
            // The next trapezoid is not found: the client keeps what it has
            // written.
            return Ok(h.out);
        }
    }
    Err(NoPath::WorkCap)
}

/// The client's max, `a < b ? b : a`.
fn max_of(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// The client's min, `b < a ? b : a`.
fn min_of(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

impl Helper<'_> {
    /// The portal-touch test: the portal (in the current plane) leads to
    /// a partner whose run holds `trap`; answers the neighbour plane.
    fn portal_adjacent(&self, portal: Option<u16>, trap: TrapId) -> Option<u32> {
        let (record, pair) = self.map.portal(self.plane, portal?)?;
        let pair = pair?;
        self.map
            .portal_trapezoids(pair)
            .any(|t| t == trap)
            .then_some(u32::from(record.neighbour_plane))
    }

    /// The step a portal crossing leaves for the next waypoint.
    fn cross_portal(&mut self, plane: u32, top: [f32; 2], bottom: [f32; 2], next_trap: TrapId) {
        self.plane = plane;
        self.steps.push(Step {
            pos: top,
            dir: [bottom[0] - top[0], bottom[1] - top[1]],
            plane,
            next_trap,
        });
    }

    fn endpoint(&self, xy: [f32; 2], trap: TrapId) -> Endpoint {
        Endpoint {
            point: MapPoint::new(xy[0], xy[1], self.plane),
            trap,
        }
    }

    /// The bound-vector update.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn process_next(
        &mut self,
        left: [f32; 2],
        right: [f32; 2],
        next_trap: TrapId,
        curr: &mut TrapId,
        nodes: &NodeTable,
    ) {
        let s = xy(self.start.point);
        let to_left = [left[0] - s[0], left[1] - s[1]];
        let to_right = [right[0] - s[0], right[1] - s[1]];
        let c = precise_cross(to_left, self.left.vec);
        let (new_left, tl) = if c >= 0.0 {
            let b = Bound {
                point: self.endpoint(left, next_trap),
                step: self.steps.len(),
                vec: to_left,
            };
            (b, to_left)
        } else {
            (self.left, self.left.vec)
        };
        // `!(cross <= 0)` keeps the old bound: to its right, or NaN.
        let (new_right, tr) = if precise_cross(to_right, self.right.vec) <= 0.0 {
            let b = Bound {
                point: self.endpoint(right, next_trap),
                step: self.steps.len(),
                vec: to_right,
            };
            (b, to_right)
        } else {
            (self.right, self.right.vec)
        };
        // Committed only on an ordered `cross <= 0`; NaN writes a waypoint.
        let cross = precise_cross(tl, tr);
        if !is_zero(self.left.vec)
            && !matches!(
                cross.partial_cmp(&0.0),
                Some(Ordering::Less | Ordering::Equal)
            )
        {
            self.add_waypoint(xy(new_left.point.point), xy(new_right.point.point), curr);
        } else {
            self.left = new_left;
            self.right = new_right;
            if let Some(next) = nodes.get(curr.0).and_then(|n| n.next) {
                *curr = TrapId(next);
            }
        }
    }

    /// The waypoint add: the funnel closed; write the bound
    /// that closed it, or the nearer one.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn add_waypoint(&mut self, left: [f32; 2], right: [f32; 2], curr: &mut TrapId) {
        let used = if xy(self.left.point.point) == left {
            self.right.point = self.left.point;
            self.right.step = self.left.step;
            *curr = self.left.point.trap;
            self.left
        } else if xy(self.right.point.point) != right {
            let s = xy(self.start.point);
            let (lx, ly) = (left[0] - s[0], left[1] - s[1]);
            let (rx, ry) = (right[0] - s[0], right[1] - s[1]);
            if ly * ly + lx * lx < rx * rx + ry * ry {
                self.left
            } else {
                self.right
            }
        } else {
            self.left.point = self.right.point;
            self.left.step = self.right.step;
            *curr = self.right.point.trap;
            self.right
        };
        self.restart(used);
    }

    /// The common tail of a restart: drop the steps past the bound, write it,
    /// start from it with both bound vectors cleared.
    fn restart(&mut self, used: Bound) {
        self.steps.truncate(used.step);
        let from = xy(self.start.point);
        self.write(used.point, from);
        self.start = used.point;
        self.right.vec = [0.0; 2];
        self.left.vec = [0.0; 2];
        self.plane = used.point.point.plane;
    }

    /// The terminate test: `true` when the destination is
    /// visible between the bounds and has been written.
    fn add_last(&mut self, curr: &mut TrapId, dst: Endpoint) -> bool {
        let s = xy(self.start.point);
        let to_new = [dst.point.x - s[0], dst.point.y - s[1]];
        if precise_cross(to_new, self.left.vec) < 0.0 {
            self.right.point = self.left.point;
            self.right.step = self.left.step;
            *curr = self.left.point.trap;
            let used = self.left;
            self.restart(used);
            return false;
        }
        // Only a strictly positive cross restarts from the right bound; zero
        // or NaN writes the destination.
        let right = precise_cross(to_new, self.right.vec);
        if right <= 0.0 || right.is_nan() {
            self.write(dst, s);
            return true;
        }
        self.left.point = self.right.point;
        self.left.step = self.right.step;
        *curr = self.right.point.trap;
        let used = self.right;
        self.restart(used);
        false
    }

    /// The waypoint writer: every pending step's crossing of the leg `from → new`,
    /// then `new`, into the buffer while it has room.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn write(&mut self, new: Endpoint, from: [f32; 2]) {
        let target = xy(new.point);
        for step in std::mem::take(&mut self.steps) {
            if self.out.len() >= self.cap {
                continue;
            }
            let t = if is_zero(step.dir) {
                0.0
            } else {
                let to_point = [target[0] - from[0], target[1] - from[1]];
                intersect(step.pos, step.dir, from, to_point).map_or(0.0, |(t, _)| t)
            };
            let best = if (STEP_T_LO..=STEP_T_HI).contains(&t) {
                [step.dir[0] * t + step.pos[0], t * step.dir[1] + step.pos[1]]
            } else if t < STEP_T_LO {
                step.pos
            } else {
                [step.dir[0] + step.pos[0], step.dir[1] + step.pos[1]]
            };
            if xy(self.last) != best || step.plane != self.last.plane {
                self.last = MapPoint::new(best[0], best[1], step.plane);
                self.push(Waypoint {
                    point: self.last,
                    trapezoid: Some(step.next_trap),
                });
            }
        }
        if xy(self.last) != target || new.point.plane != self.last.plane {
            self.last = new.point;
            self.push(Waypoint {
                point: new.point,
                trapezoid: Some(new.trap),
            });
        }
    }

    /// Writes one waypoint over a previous one at the same `x, y`, if the
    /// buffer has room.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn push(&mut self, wp: Waypoint) {
        if self.out.len() >= self.cap {
            return;
        }
        if self
            .out
            .last()
            .is_some_and(|prev| xy(prev.point) == xy(wp.point))
        {
            self.out.pop();
        }
        self.out.push(wp);
    }
}

fn xy(p: MapPoint) -> [f32; 2] {
    [p.x, p.y]
}

#[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
fn is_zero(v: [f32; 2]) -> bool {
    v[0] == 0.0 && v[1] == 0.0
}

/// The snapped cross product `v1 × v2`, snapped to zero when it is
/// within `0.01` — of the raw vectors, or, for `0.01 <= |c| < 1`, of the
/// unit vectors (**real** square root). A non-zero answer is always the raw
/// product.
pub(super) fn precise_cross(v1: [f32; 2], v2: [f32; 2]) -> f32 {
    if is_zero(v1) || is_zero(v2) {
        return 0.0;
    }
    let c = v1[0] * v2[1] - v2[0] * v1[1];
    if -SNAP < c && c < SNAP {
        return 0.0;
    }
    if c <= -SNAP_RETEST_BELOW || SNAP_RETEST_BELOW <= c || c.is_nan() {
        return c;
    }
    let u1 = unit(v1);
    let u2 = unit(v2);
    let c2 = u2[1] * u1[0] - u2[0] * u1[1];
    if -SNAP < c2 && c2 < SNAP { 0.0 } else { c }
}

/// `v / sqrt(v·v)` (a real divide, single precision).
fn unit(v: [f32; 2]) -> [f32; 2] {
    let len = (v[1] * v[1] + v[0] * v[0]).sqrt();
    [v[0] / len, v[1] / len]
}
