//! The directional walk, walk-and-slide.
//!
//! [`path_along`] and [`direction_walk`] are its entry points.
//!
//! The slide half is the private `slide` module beside this one.
//!
//! # What a walk is
//!
//! From the (snapped) start, walk straight along `dir` for `dist`: find the
//! edge the ray leaves the current cell by, cross into the neighbour (or
//! through a portal, emitting a point), and stop when the distance is spent.
//! A wall installs a **barrier**; in slide mode the walker then follows the
//! wall polyline at full speed until it can leave it, is pressed into it, or
//! the distance runs out. Every bail answers **no points at all** — the
//! agent is then not moved.
//! # Bounds
//!
//! The caps: 500 crossings per `Walk`, 500 walk/slide rounds,
//! 500 slide advances, 500 degenerate barriers, 21 barrier steps
//! ([`WALK_CAP`], [`NEXT_BARRIER_CALLS`]); past any, no points. The output
//! holds at most the caller's `max` (≤ [`super::WAYPOINT_CAP`]) points;
//! further points are dropped silently. Eden adds
//! [`WALK_WORK_CAP`] on the total barrier steps of one walk, so a
//! hostile map cannot make the nested caps multiply.
//!
//! # Precision: `f32` per operation
//!
//! Every step rounds to `f32`, its compares included; the
//! constants are `f32`-exact.

#![allow(
    clippy::many_single_char_names,
    reason = "the client's geometry names: cell t, point p, edge e, parameters s and t"
)]

use std::cmp::Ordering;

use eden_assets::map::Trapezoid;
use eden_compat::table_inv_sqrt;
use eden_math::Vec2;

use super::WAYPOINT_CAP;
use super::locate::find_trapezoid_snapped;
use super::map::{PathMap, TrapId};
use super::search::{BlockedPlanes, Waypoint, intersect, max_of, min_of};
use crate::MapPoint;

/// The per-loop cap: 500 walk crossings, walk/slide rounds, slide
/// advances and degenerate barriers.
pub const WALK_CAP: u32 = 500;

/// The barrier steps one next-barrier search may make.
pub const NEXT_BARRIER_CALLS: u32 = 21;

/// Eden's bound on the barrier steps of one whole walk.
pub const WALK_WORK_CAP: u32 = 1 << 20;

/// The map-level walk adds half a unit to the distance.
pub const DIRECTION_SLACK: f32 = 0.5;

/// The walk's final point is emitted only within this margin of the map rect.
pub const MAP_RECT_MARGIN: f32 = 1024.0;

/// `0.001f` (`0x3A83126F`): the axis snap's threshold and its minor component.
const AXIS_SNAP_EPS: f32 = f32::from_bits(0x3A83_126F);

/// `0x3F7FFFEF` (0.99999899): the axis snap's major component.
const AXIS_SNAP_MAJOR: f32 = f32::from_bits(0x3F7F_FFEF);

/// `-0.001f` / `1.001f` (`0xBA83126F`, `0x3F8020C5`): an edge crossing's
/// parameter window.
const EDGE_T_LO: f32 = f32::from_bits(0xBA83_126F);
const EDGE_T_HI: f32 = f32::from_bits(0x3F80_20C5);

/// An edge's far end, `t = 1`: the least-error fallback measures an overshoot
/// from it.
const EDGE_T_END: f32 = 1.0;

/// `0.01f` widened: the farthest-crossing tie window.
const TIE_WINDOW: f32 = 0.01;

/// `0.01f`: a corner's per-axis reach in the corner test and the slide's side
/// steps.
pub(super) const CORNER_EPS: f32 = 0.01;

/// `-0.01f` / `1.01f` (`0xBC23D70A`, `0x3F8147AE`): the walk's portal
/// projection window.
const PORTAL_T_LO: f32 = f32::from_bits(0xBC23_D70A);
const PORTAL_T_HI: f32 = f32::from_bits(0x3F81_47AE);

/// `FLT_EPSILON` (`0x34000000`): the map-level search's same-point test.
pub const SAME_POINT_SQ: f32 = f32::EPSILON;

/// A cell edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Edge {
    Top = 0,
    Right = 1,
    Bottom = 2,
    Left = 3,
}

impl Edge {
    const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    pub(super) const fn index(self) -> usize {
        self as usize
    }

    /// The opposite-edge table: `{2, 3, 0, 1}`.
    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }

    /// The edge-cycle table: side 0 `{3, 0, 1, 2}`, side 1
    /// `{1, 2, 3, 0}`.
    pub(super) const fn cycle(self, side: Side) -> Self {
        match (side, self) {
            (Side::Along, Self::Top) | (Side::Against, Self::Bottom) => Self::Left,
            (Side::Along, Self::Right) | (Side::Against, Self::Left) => Self::Top,
            (Side::Along, Self::Bottom) | (Side::Against, Self::Top) => Self::Right,
            (Side::Along, Self::Left) | (Side::Against, Self::Right) => Self::Bottom,
        }
    }
}

/// A barrier's side: 0 when travel runs along its winding, 1 against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Along = 0,
    Against = 1,
}

/// Walk-and-slide, or walk only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WalkMode {
    /// Slide along walls (the keyboard walk).
    Slide,
    /// Stop at the first wall (the search's fallback,
    /// the map-level search's straight attempt, the path-around).
    WalkOnly,
}

/// One cell edge: a point and a direction.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EdgeLine {
    pub(super) p: [f32; 2],
    pub(super) d: [f32; 2],
}

/// The barrier the walker leans on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Barrier {
    pub(super) side: Side,
    pub(super) p0: [f32; 2],
    pub(super) p1: [f32; 2],
    pub(super) d: [f32; 2],
    pub(super) edge: Edge,
    pub(super) plane: u32,
    pub(super) trap: TrapId,
}

/// The walker of one directional walk.
pub(super) struct Walker<'a> {
    pub(super) map: &'a PathMap,
    pub(super) blocked: &'a BlockedPlanes,
    pub(super) bar: Option<Barrier>,
    pub(super) dist: f32,
    pub(super) dir: [f32; 2],
    pub(super) edges: [EdgeLine; 4],
    pub(super) from_edge: Option<Edge>,
    pub(super) plane: u32,
    pub(super) pos: [f32; 2],
    pub(super) trap: TrapId,
    pub(super) out: Vec<Waypoint>,
    pub(super) cap: usize,
    pub(super) work: u32,
}

/// The map-level walk `(pos, delta, mode, max)`: walk from `pos` by `delta`
/// (normalised, the distance `|delta| + 0.5`).
///
/// A zero `delta` answers `pos` itself (with the cell of its snapped lookup).
/// A non-finite `pos` is empty, as [`direction_walk`]'s start.
#[must_use]
pub fn path_along(
    map: &PathMap,
    blocked: &BlockedPlanes,
    pos: MapPoint,
    delta: Vec2,
    mode: WalkMode,
    max: usize,
) -> Vec<Waypoint> {
    if max == 0 || !pos.is_finite() {
        return Vec::new();
    }
    let len = (delta.x * delta.x + delta.y * delta.y).sqrt();
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if len == 0.0 {
        return vec![Waypoint {
            point: pos,
            trapezoid: find_trapezoid_snapped(map, pos).1,
        }];
    }
    let dir = Vec2 {
        x: delta.x / len,
        y: delta.y / len,
    };
    direction_walk(map, blocked, pos, dir, len + DIRECTION_SLACK, mode, max)
}

/// The directional walk `(start, dir, dist, mode, max)`: the walk, from the
/// **snapped** start. Empty = no points.
///
/// A non-finite `start` is empty, as [`super::find_path`] refuses one. Eden's
/// guard. Finite starts are untouched.
#[must_use]
pub fn direction_walk(
    map: &PathMap,
    blocked: &BlockedPlanes,
    start: MapPoint,
    dir: Vec2,
    dist: f32,
    mode: WalkMode,
    max: usize,
) -> Vec<Waypoint> {
    if !start.is_finite() {
        return Vec::new();
    }
    let (snapped, trap) = find_trapezoid_snapped(map, start);
    let dir = axis_snap([dir.x, dir.y]);
    let Some(trap) = trap else {
        return Vec::new();
    };
    let mut w = Walker {
        map,
        blocked,
        bar: None,
        dist,
        dir,
        edges: [EdgeLine::default(); 4],
        from_edge: None,
        plane: snapped.plane,
        pos: [snapped.x, snapped.y],
        trap,
        out: Vec::new(),
        cap: max.min(WAYPOINT_CAP),
        work: 0,
    };
    if !w.load_edges() {
        return Vec::new();
    }
    if w.run(mode) { w.out } else { Vec::new() }
}

/// The axis snap: a direction within `0.001f` of an axis is replaced, the
/// minor component always `+0.001f`, no renormalisation.
///
/// Both tests are strict and false for NaN; the major's sign is `0 < v`, so a
/// NaN takes the negative one.
pub(super) fn axis_snap(dir: [f32; 2]) -> [f32; 2] {
    let [x, y] = dir;
    let major = |v: f32| {
        if v > 0.0 {
            AXIS_SNAP_MAJOR
        } else {
            -AXIS_SNAP_MAJOR
        }
    };
    if y.abs() < AXIS_SNAP_EPS {
        [major(x), AXIS_SNAP_EPS]
    } else if x.abs() < AXIS_SNAP_EPS {
        [AXIS_SNAP_EPS, major(y)]
    } else {
        dir
    }
}

impl Walker<'_> {
    /// [`direction_walk`]'s body after the start is found.
    fn run(&mut self, mode: WalkMode) -> bool {
        if mode == WalkMode::WalkOnly {
            return self.walk();
        }
        if !self.walk() {
            return false;
        }
        let mut prev: Option<TrapId> = None;
        let mut rounds = 0_u32;
        loop {
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            if self.dist == 0.0 || prev == Some(self.trap) {
                return true;
            }
            prev = Some(self.trap);
            if !self.slide() {
                return false;
            }
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            if self.dist == 0.0 {
                return true;
            }
            if rounds >= WALK_CAP {
                return false;
            }
            rounds = rounds.saturating_add(1);
            if !self.walk() {
                return false;
            }
        }
    }

    pub(super) fn cell(&self, id: TrapId) -> Option<&Trapezoid> {
        self.map.trapezoid(id).map(|(_, t)| t)
    }

    /// Load the edges: the current cell's four edges, wound TOP left→right,
    /// RIGHT top→bottom, BOTTOM right→left, LEFT bottom→top; the horizontal
    /// edges' `d.y` stays 0.
    pub(super) fn load_edges(&mut self) -> bool {
        let Some(t) = self.cell(self.trap).copied() else {
            return false;
        };
        let [top, right, bottom, left] = &mut self.edges;
        top.p = [t.x_top_left, t.y_top];
        top.d[0] = t.x_top_right - t.x_top_left;
        bottom.p = [t.x_bottom_right, t.y_bottom];
        bottom.d[0] = t.x_bottom_left - t.x_bottom_right;
        left.p = [t.x_bottom_left, t.y_bottom];
        let rise = t.y_top - t.y_bottom;
        left.d = [t.x_top_left - t.x_bottom_left, rise];
        right.p = [t.x_top_right, t.y_top];
        right.d = [t.x_bottom_right - t.x_top_right, -rise];
        true
    }

    /// Emit: append the walker's point unless the buffer is full; a
    /// point at the previous one's `x, y` replaces it on a new plane and is
    /// dropped on the same plane.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    pub(super) fn emit(&mut self) {
        if self.out.len() >= self.cap {
            return;
        }
        if let Some(prev) = self.out.last()
            && prev.point.x == self.pos[0]
            && prev.point.y == self.pos[1]
        {
            if prev.point.plane == self.plane {
                return;
            }
            self.out.pop();
        }
        self.out.push(Waypoint {
            point: MapPoint::new(self.pos[0], self.pos[1], self.plane),
            trapezoid: Some(self.trap),
        });
    }

    /// The walk.
    pub(super) fn walk(&mut self) -> bool {
        self.from_edge = None;
        let mut crossings = 0_u32;
        loop {
            let Some(edge) = self.walk_to_edge() else {
                return false;
            };
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            if self.dist == 0.0 {
                break;
            }
            let blocked = match edge {
                Edge::Top | Edge::Bottom => self.walk_over_horizontal(edge),
                Edge::Left | Edge::Right => self.walk_over_side(edge),
            };
            match blocked {
                None => return false,
                Some(true) => {
                    self.emit();
                    return true;
                }
                Some(false) => {}
            }
            if !self.load_edges() || crossings >= WALK_CAP {
                return false;
            }
            crossings = crossings.saturating_add(1);
        }
        // The final point is emitted only near the map:
        // `x0 - 1024 <= x < x1 + 1024`, likewise `y`; NaN is not emitted.
        let inside = self.map.rect().is_none_or(|r| {
            let [x, y] = self.pos;
            r.min_x - MAP_RECT_MARGIN <= x
                && r.min_y - MAP_RECT_MARGIN <= y
                && x < r.max_x + MAP_RECT_MARGIN
                && y < r.max_y + MAP_RECT_MARGIN
        });
        if inside {
            self.emit();
        }
        true
    }

    /// To the edge: the edge the ray leaves by —
    /// the farthest crossing, a tie within `0.01` going to
    /// [`Walker::test_edge_corner`] — and the step to it.
    fn walk_to_edge(&mut self) -> Option<Edge> {
        let vertical = if self.dir[1] > 0.0 {
            Edge::Top
        } else {
            Edge::Bottom
        };
        let candidates = [vertical, Edge::Left, Edge::Right];
        let mut best = f32::NEG_INFINITY;
        let (mut hits, mut mask) = (0_u32, 0_u32);
        let mut exit: Option<Edge> = None;
        for e in candidates {
            if self.from_edge == Some(e.opposite()) {
                continue;
            }
            let line = self.edge(e);
            let Some((t, s)) = intersect(line.p, line.d, self.pos, self.dir) else {
                continue;
            };
            // A NaN `t` passes both compares.
            #[allow(clippy::manual_range_contains, reason = "NaN must pass")]
            if t < EDGE_T_LO || t > EDGE_T_HI || best - TIE_WINDOW > s {
                continue;
            }
            if best + TIE_WINDOW < s {
                best = s;
                hits = 1;
                mask = 1 << e.index();
                exit = Some(e);
            } else {
                hits = hits.saturating_add(1);
                mask |= 1 << e.index();
            }
        }
        if hits == 0 {
            (exit, best) = self.least_error_edge(candidates);
        } else if hits > 1 {
            self.test_edge_corner(mask, &mut exit);
        }
        let exit = exit?;
        self.from_edge = Some(exit);
        let s = best;
        let (hit, clamped) = self.edge_hit(exit, s)?;
        let step = if clamped {
            let dy = self.pos[1] - hit[1];
            let dx = self.pos[0] - hit[0];
            (dy * dy + dx * dx).sqrt()
        } else if s < 0.0 {
            0.0
        } else {
            s
        };
        if self.dist < step {
            self.pos = [
                self.dir[0] * self.dist + self.pos[0],
                self.dist * self.dir[1] + self.pos[1],
            ];
            self.dist = 0.0;
        } else {
            self.pos = hit;
            self.dist -= step;
        }
        Some(exit)
    }

    /// One of the current cell's edges.
    fn edge(&self, e: Edge) -> EdgeLine {
        let [top, right, bottom, left] = self.edges;
        match e {
            Edge::Top => top,
            Edge::Right => right,
            Edge::Bottom => bottom,
            Edge::Left => left,
        }
    }

    /// With no crossing in range, the edge whose parameter is
    /// least out of range, and its ray parameter (`-inf` if none).
    fn least_error_edge(&self, candidates: [Edge; 3]) -> (Option<Edge>, f32) {
        let (mut exit, mut best) = (None, f32::NEG_INFINITY);
        let mut err_best = f32::INFINITY;
        for e in candidates {
            if self.from_edge == Some(e.opposite()) {
                continue;
            }
            let line = self.edge(e);
            let Some((t, s)) = intersect(line.p, line.d, self.pos, self.dir) else {
                continue;
            };
            let err = if t < EDGE_T_LO {
                -t
            } else if EDGE_T_HI < t {
                t - EDGE_T_END
            } else {
                0.0
            };
            if err < err_best {
                err_best = err;
                best = s;
                exit = Some(e);
            }
        }
        (exit, best)
    }

    /// Where the ray at parameter `s` meets `exit`, clamped to the edge's end
    /// points (`true` when clamped).
    fn edge_hit(&self, exit: Edge, s: f32) -> Option<([f32; 2], bool)> {
        let t = *self.cell(self.trap)?;
        Some(match exit {
            Edge::Top | Edge::Bottom => {
                let (xl, xr, y) = if exit == Edge::Top {
                    (t.x_top_left, t.x_top_right, t.y_top)
                } else {
                    (t.x_bottom_left, t.x_bottom_right, t.y_bottom)
                };
                let xh = self.dir[0] * s + self.pos[0];
                // Only an ordered overshoot clamps; a NaN stays.
                if xh < xl {
                    ([xl, y], true)
                } else if xr < xh {
                    ([xr, y], true)
                } else {
                    ([xh, y], false)
                }
            }
            Edge::Left | Edge::Right => {
                let (x_top, x_bottom) = if exit == Edge::Left {
                    (t.x_top_left, t.x_bottom_left)
                } else {
                    (t.x_top_right, t.x_bottom_right)
                };
                let h = [self.pos[0] + self.dir[0] * s, self.pos[1] + s * self.dir[1]];
                // As above (RIGHT).
                if t.y_top < h[1] {
                    ([x_top, t.y_top], true)
                } else if h[1] < t.y_bottom {
                    ([x_bottom, t.y_bottom], true)
                } else {
                    (h, false)
                }
            }
        })
    }

    /// The corner test: at a corner, the tied
    /// edge whose direction, pointed away from the corner nearest the
    /// **current** position, best matches travel. The first maximum wins.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn test_edge_corner(&self, mask: u32, exit: &mut Option<Edge>) {
        let Some(t) = self.cell(self.trap) else {
            return;
        };
        let [px, py] = self.pos;
        // Ties and NaN go to the bottom and to the right
        // (only an ordered `>` takes the other).
        let bottom =
            (py - t.y_bottom).abs().partial_cmp(&(py - t.y_top).abs()) != Some(Ordering::Greater);
        let (xl, xr, cy) = if bottom {
            (t.x_bottom_left, t.x_bottom_right, t.y_bottom)
        } else {
            (t.x_top_left, t.x_top_right, t.y_top)
        };
        let cx = if (px - xr).abs() > (px - xl).abs() {
            xl
        } else {
            xr
        };
        let mut best = f32::NEG_INFINITY;
        for e in Edge::ALL {
            if mask & (1 << e.index()) == 0 || self.from_edge == Some(e.opposite()) {
                continue;
            }
            if matches!(e, Edge::Right | Edge::Left) && t.y_top == t.y_bottom {
                continue;
            }
            let line = self.edge(e);
            let at_corner =
                (line.p[0] - cx).abs() < CORNER_EPS && (line.p[1] - cy).abs() < CORNER_EPS;
            let d = if at_corner {
                line.d
            } else {
                [0.0 - line.d[0], 0.0 - line.d[1]]
            };
            let inv = table_inv_sqrt(d[0] * d[0] + d[1] * d[1]);
            let dot = d[0] * inv * self.dir[0] + d[1] * inv * self.dir[1];
            if best < dot {
                best = dot;
                *exit = Some(e);
            }
        }
    }

    /// Where a cell's horizontal edge `(lo, hi)` overlaps a
    /// neighbour's `(n_lo, n_hi)`.
    fn overlap(lo: f32, hi: f32, n_lo: f32, n_hi: f32) -> (f32, f32) {
        (max_of(n_lo, lo), min_of(n_hi, hi))
    }

    /// Over the top / bottom:
    /// into `above[]` / `below[]`, or a wall on the part of
    /// the edge no neighbour covers. `Some(true)` = blocked (a barrier is
    /// installed), `None` = corrupt data.
    fn walk_over_horizontal(&mut self, edge: Edge) -> Option<bool> {
        let t = *self.cell(self.trap)?;
        let top = edge == Edge::Top;
        let (links, xl, xr, y) = if top {
            (t.above(), t.x_top_left, t.x_top_right, t.y_top)
        } else {
            (t.below(), t.x_bottom_left, t.x_bottom_right, t.y_bottom)
        };
        let neighbour = |i: Option<u32>| i.and_then(|i| self.map.trap_id(self.plane, i));
        let (a, b) = (neighbour(links[0]), neighbour(links[1]));
        let span = |id: Option<TrapId>| -> Option<Option<(f32, f32)>> {
            let Some(id) = id else {
                return Some(None);
            };
            let n = self.cell(id)?;
            Some(Some(if top {
                Self::overlap(xl, xr, n.x_bottom_left, n.x_bottom_right)
            } else {
                Self::overlap(xl, xr, n.x_top_left, n.x_top_right)
            }))
        };
        let (sa, sb) = (span(a)?, span(b)?);
        let px = self.pos[0];
        // Which of: a wall on `x from..to`, or a step into a neighbour.
        let step: Result<TrapId, (f32, f32)> = match (a.zip(sa), b.zip(sb)) {
            (None, _) => Err((xl, xr)),
            (Some((a, (lo, hi))), None) => {
                if px < lo {
                    Err((xl, lo))
                } else if hi < px {
                    Err((hi, xr))
                } else {
                    Ok(a)
                }
            }
            (Some((a, (lo1, hi1))), Some((b, (lo2, hi2)))) => {
                #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
                let tie = hi1 == px && lo2 == px;
                if px < lo1 {
                    Err((xl, lo1))
                } else if hi2 < px {
                    Err((hi2, xr))
                } else if tie {
                    Ok(if self.dir[0] > 0.0 { b } else { a })
                } else if px <= hi1 {
                    Ok(a)
                } else if lo2 <= px {
                    Ok(b)
                } else {
                    Err((hi1, lo2))
                }
            }
        };
        match step {
            Ok(next) => {
                self.trap = next;
                Some(false)
            }
            Err((from, to)) => {
                // Walls run left→right on TOP, right→left on BOTTOM.
                let (p0, p1) = if top { (from, to) } else { (to, from) };
                self.barrier_create([p0, y], [p1, y], edge);
                Some(true)
            }
        }
    }

    /// Over the left / right side:
    /// through the side's portal — unless its neighbour
    /// plane is blocked (the walk does **not** test `flags & 4`) — into the
    /// first partner cell whose opposite side the position projects onto
    /// within `[-0.01f, 1.01f]`, emitting a point; else a wall.
    fn walk_over_side(&mut self, edge: Edge) -> Option<bool> {
        let t = *self.cell(self.trap)?;
        let left = edge == Edge::Left;
        let portal = if left {
            t.left_portal()
        } else {
            t.right_portal()
        };
        if let Some(pid) = portal
            && let Some((record, Some(pair))) = self.map.portal(self.plane, pid)
            && !self.blocked.contains(u32::from(record.neighbour_plane))
        {
            let candidates: Vec<TrapId> = self.map.portal_trapezoids(pair).collect();
            for c in candidates {
                let Some(n) = self.cell(c) else {
                    continue;
                };
                if self.projects_onto(n, left) {
                    self.plane = u32::from(pair.plane);
                    self.trap = c;
                    self.emit();
                    return Some(false);
                }
            }
        }
        if left {
            self.barrier_create([t.x_bottom_left, t.y_bottom], [t.x_top_left, t.y_top], edge);
        } else {
            self.barrier_create(
                [t.x_top_right, t.y_top],
                [t.x_bottom_right, t.y_bottom],
                edge,
            );
        }
        Some(true)
    }

    /// Whether the position's parameter along the candidate's side
    /// facing us (its RIGHT side, top→bottom, when we leave by our LEFT; its
    /// LEFT side, bottom→top, when we leave by our RIGHT) is within
    /// `[-0.01f, 1.01f]`. NaN and infinities are rejected.
    fn projects_onto(&self, n: &Trapezoid, left: bool) -> bool {
        let (o, d) = if left {
            (
                [n.x_top_right, n.y_top],
                [n.x_bottom_right - n.x_top_right, n.y_bottom - n.y_top],
            )
        } else {
            (
                [n.x_bottom_left, n.y_bottom],
                [n.x_top_left - n.x_bottom_left, n.y_top - n.y_bottom],
            )
        };
        let t = ((self.pos[1] - o[1]) * d[1] + (self.pos[0] - o[0]) * d[0])
            / (d[1] * d[1] + d[0] * d[0]);
        (PORTAL_T_LO..=PORTAL_T_HI).contains(&t)
    }

    /// Creates a barrier `p0 → p1` on the current cell and plane; its side is 0
    /// when travel runs along it (`dot(unit(p1 − p0), dir) > 0`, the unit
    /// through the table inverse square root), else 1 — NaN included.
    fn barrier_create(&mut self, p0: [f32; 2], p1: [f32; 2], edge: Edge) {
        let d = [p1[0] - p0[0], p1[1] - p0[1]];
        let inv = table_inv_sqrt(d[1] * d[1] + d[0] * d[0]);
        let dot = d[0] * inv * self.dir[0] + d[1] * inv * self.dir[1];
        let side = if 0.0 < dot {
            Side::Along
        } else {
            Side::Against
        };
        self.bar = Some(Barrier {
            side,
            p0,
            p1,
            d,
            edge,
            plane: self.plane,
            trap: self.trap,
        });
    }
}
