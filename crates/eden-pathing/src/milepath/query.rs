//! The one-shot query, GWToolbox's `AStar::Search` over a [`MileGraph`].
//!
//! The steps, in GWToolbox's order:
//!
//! 1. **Locate** each end ([`locate`]): Eden's exact descent on the point's
//!    plane, else the 50-unit buffer search on every plane in
//!    order (GWToolbox's second tier, `FindClosestTrapezoid`), else the
//!    nearest trapezoid edge of the whole map, the point moved onto it
//!    (GWToolbox's third tier, `FindClosestPositionOnTrapezoid`: a quest marker
//!    off the mesh still gets a line).
//! 2. **Virtual endpoints** ([`Scratch`]'s `ComputeVisibleEdges`): a funnel DFS
//!    from the point, seeded with every portal of its trapezoid, with the
//!    visibility graph's caps but **no** point dedupe and **no** expansion
//!    cap. The start's DFS also tests the goal, so direct line of sight is an
//!    edge to the goal.
//! 3. **Line of sight**: an unblocked start → goal edge is the answer.
//! 4. **A\***: GWToolbox's binary heap (lazy deletion, its sift order, so
//!    equal-cost ties break as its do), `h` = the straight distance to the
//!    goal, and the goal reached from any point the goal sees.
//! 5. **`BuildPath`**: at most [`WAYPOINT_CAP`] + 1 interior points
//!    ([`MileOutcome::TooLong`] past them), each on the higher layer of its
//!    pair's two portals, then the plane-continuity pass: an interior point
//!    below both neighbours' plane moves up to it when a trapezoid of that
//!    plane holds it (Eden's locate).
//!
//! The route is **start → goal**, origin/dev's order.
//!
//! # Blocked planes
//!
//! GWToolbox carries a plane bitset per edge and tests it against the current
//! blocked planes per relaxation. Here the blocked planes are known before
//! the DFS, so a funnel chain carries one bool ("passed a blocked layer") and
//! a blocked virtual edge is never emitted; graph edges are tested through a
//! per-set table built once per query. Same edges usable, same costs.
//!
//! # Where Eden differs from GWToolbox
//!
//! - **Line of sight first.** GWToolbox returns no path when either end
//!   sees no viable corner, before it looks at the start → goal edge, so a
//!   goal whose cell sees no reflex corner is unreachable even in plain
//!   sight. Eden tests line of sight first; the early-out then only fires
//!   when the path cannot exist anyway.
//! - **Any unblocked chain.** When the goal sees a point through two
//!   portal chains, GWToolbox keeps the **last** chain's planes for the
//!   implicit goal edge; Eden keeps every unblocked one. Only differs when a
//!   plane is blocked, which GWToolbox never does on a DAT-loaded map.
//! - **The visited stamp.** GWToolbox's portal stamp is a `u16` it never
//!   resets, so after 65,535 searches stale marks hide portals; Eden's is a
//!   `u32` reset on wrap.
//! - **A zero-length edge.** GWToolbox's distance to a zero-length
//!   segment is `0/0`, a NaN that keeps every triangular cell (its top edge
//!   one point) out of the third locate tier; Eden measures it to the point.
//! - **The second locate tier** is the buffer search (≤ 50 units,
//!   the point not moved) on each plane, where GWToolbox walks its own ±50
//!   descent and may keep a cell farther away; past 50 units both reach the
//!   third tier.
//!
//! **Allocation.** Per query, nothing in steady state: [`Scratch`] holds the
//! DFS stack (≤ [`OPEN_CAPACITY`] nodes), one stamp per portal, the virtual
//! edges (≤ [`POPS_PER_SOURCE`] × 2 + 1 per end), per id of the graph's
//! point count + 2 a cost (`f32`), a parent and a goal-edge index (`u32`)
//! and a closed flag, reset per search (O(n), as GWToolbox's), and the heap
//! (≤ one entry per relaxation). A found route allocates its point list.
//!
//! **Speed.** The relaxation loop tests `new_cost >= cost` inline over the edge
//! slices and calls `relax` only on an improvement, and the costs are one dense
//! array; the results stay bit-identical (`bench::export_find_results`).
//!
//! Source: GWToolbox++ `Pathing.cpp` (`origin/dev` `9f86760fe`): `AStar::Search` (:2583),
//! `BuildPath` (:2503), `ComputeVisibleEdges` (:1864), `SearchBuffers` heap (:1240–1280),
//! `FindClosestTrapezoid` / `FindClosestPositionOnTrapezoid` (:769, :843); `MathUtility.cpp`
//! `getDistanceFromLine`.

#![allow(
    clippy::many_single_char_names,
    reason = "GWToolbox's names: graph g, scratch s, points ps, point p, edge a → b"
)]

use std::cmp::Ordering::{Equal, Less};

use crate::{
    BlockedPlanes, MapPoint, PathMap, TrapId, dist_to_trapezoid_sq, find_trapezoid, trapezoid_near,
};

use super::teleports::{has_goal_teleport, teleport_h};
use super::visgraph::{FUNNEL_TOLERANCE, OPEN_CAPACITY, POPS_PER_SOURCE};
use super::{MileGraph, PointSet};

/// `BuildPath`'s waypoint cap: `if (count++ > 256)` fails on the 258th
/// interior point, so a route has at most 257 between its ends.
pub const WAYPOINT_CAP: u32 = 256;

/// `goal_edge_idx`'s "the goal does not see this id" (`-1`).
const NO_GOAL_EDGE: u32 = u32::MAX;

/// Which end of a query could not be put on the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The start.
    Start,
    /// The goal.
    Goal,
}

/// A found path, start → goal.
#[derive(Clone, Debug, PartialEq)]
pub struct MileRoute {
    /// The start as located, the corners, the goal as located; at least two.
    /// Each point's plane is the one after the plane-continuity pass.
    pub points: Vec<MapPoint>,
    /// The length the search paid (as GWToolbox counts it).
    pub cost: f32,
}

/// What a query found.
#[derive(Clone, Debug, PartialEq)]
pub enum MileOutcome {
    /// A route.
    Found(MileRoute),
    /// Both ends located, no route under the blocked planes (GWToolbox's
    /// `FailedToFinializePath`).
    Unreachable,
    /// That end is not finite, or the map has no trapezoid.
    OffMesh(End),
    /// More interior points than [`WAYPOINT_CAP`] allows
    /// (`BuildPathLengthExceeded`).
    TooLong,
    /// The planner gave the work up.
    Cancelled,
}

/// Deterministic work counters of the last query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryStats {
    /// DFS pops that passed the visited test, both ends.
    pub dfs_pops: u32,
    /// Virtual edges emitted, start then goal.
    pub start_edges: u32,
    /// The goal's virtual edges.
    pub goal_edges: u32,
    /// A* nodes closed.
    pub expanded: u32,
    /// A* relaxations that lowered a cost.
    pub relaxed: u32,
}

/// One virtual edge: the point (or the goal's id) and the distance to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct VisEdge {
    pub(super) to: u32,
    pub(super) len: f32,
}

/// One DFS stack entry (GWToolbox's `node`).
#[derive(Clone, Copy, Debug)]
struct Node {
    funnel: [[f32; 2]; 2],
    checkpoint: u32,
    /// The chain passed a blocked layer.
    blocked: bool,
    next: u32,
}

/// One heap entry (`SearchBuffers::PQEntry`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub(super) priority: f32,
    pub(super) id: u32,
}

pub(super) fn idx(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

fn cross(l: [f32; 2], r: [f32; 2]) -> f32 {
    l[0] * r[1] - l[1] * r[0]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// `GW::GetDistance`.
pub(super) fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// `std::clamp(v, lo, hi)`: `v < lo ? lo : hi < v ? hi : v` (NaN passes).
fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

/// Where along segment `a1 → a2` the point nearest `p` lies, `0..=1`; `0`
/// for a zero-length segment.
pub(super) fn segment_param(a1: [f32; 2], a2: [f32; 2], p: [f32; 2]) -> f32 {
    let (ba, pa) = (sub(a2, a1), sub(p, a1));
    let len2 = dot(ba, ba);
    if len2 > 0.0 {
        clamp(dot(pa, ba) / len2, 0.0, 1.0)
    } else {
        0.0
    }
}

/// `MathUtil::getDistanceFromLine`: the distance from `p` to segment
/// `a1 → a2`; a zero-length segment is measured to its point.
fn distance_from_line(a1: [f32; 2], a2: [f32; 2], p: [f32; 2]) -> f32 {
    let (ba, pa) = (sub(a2, a1), sub(p, a1));
    let h = segment_param(a1, a2, p);
    let q = [pa[0] - h * ba[0], pa[1] - h * ba[1]];
    (q[0] * q[0] + q[1] * q[1]).sqrt()
}

/// A trapezoid's four edges in GWToolbox's order: top, right, bottom, left.
pub(super) fn edges_of(t: &eden_assets::map::Trapezoid) -> [([f32; 2], [f32; 2]); 4] {
    let tl = [t.x_top_left, t.y_top];
    let tr = [t.x_top_right, t.y_top];
    let br = [t.x_bottom_right, t.y_bottom];
    let bl = [t.x_bottom_left, t.y_bottom];
    [(tl, tr), (tr, br), (br, bl), (bl, tl)]
}

/// `std::min({d1, d2, d3, d4})`: the first of the smallest by `<` (a NaN
/// first value stays).
fn min4([d0, d1, d2, d3]: [f32; 4]) -> f32 {
    let mut m = d0;
    for v in [d1, d2, d3] {
        if v < m {
            m = v;
        }
    }
    m
}

/// Puts `p` on the mesh: the cell holding it and the point to use.
///
/// 1. [`find_trapezoid`] on `p.plane`: `p` unchanged.
/// 2. [`trapezoid_near`] on planes 0, 1, …: the first cell holding
///    `p`, else the nearest within 50 units; `p` keeps `x, y` and takes that
///    plane.
/// 3. Every trapezoid of every plane, in order: the one whose nearest edge
///    is closest (strict `<` keeps the earlier), and `p` moved onto that
///    edge.
///
/// `None` for a non-finite `p` or a map without trapezoids.
#[must_use]
pub fn locate(map: &PathMap, p: MapPoint) -> Option<(MapPoint, TrapId)> {
    if !p.is_finite() {
        return None;
    }
    locate_near(map, p).or_else(|| snap_to_nearest_edge(map, p))
}

/// [`locate`]'s first two tiers: `None` past 50 units from every cell
/// (GWToolbox's `FindClosestTrapezoid`, which the teleporter ends use).
pub(super) fn locate_near(map: &PathMap, p: MapPoint) -> Option<(MapPoint, TrapId)> {
    if !p.is_finite() {
        return None;
    }
    if let Some(t) = find_trapezoid(map, p.x, p.y, p.plane) {
        return Some((p, t));
    }
    let planes = u32::try_from(map.chunk().planes.len()).unwrap_or(u32::MAX);
    let mut best = f32::INFINITY;
    let mut near: Option<(u32, TrapId)> = None;
    for plane in 0..planes {
        let Some(t) = trapezoid_near(map, p.x, p.y, plane) else {
            continue;
        };
        let Some((_, cell)) = map.trapezoid(t) else {
            continue;
        };
        // `0.0` exactly when the cell holds the point (a squared distance).
        let d = dist_to_trapezoid_sq(p.x, p.y, cell);
        if d <= 0.0 {
            return Some((MapPoint::new(p.x, p.y, plane), t));
        }
        if d < best {
            best = d;
            near = Some((plane, t));
        }
    }
    near.map(|(plane, t)| (MapPoint::new(p.x, p.y, plane), t))
}

/// The third tier: `FindClosestPositionOnTrapezoid`'s whole-map scan.
fn snap_to_nearest_edge(map: &PathMap, p: MapPoint) -> Option<(MapPoint, TrapId)> {
    let q = [p.x, p.y];
    let mut best = f32::INFINITY;
    let mut found: Option<(u32, u32)> = None;
    for (z, plane) in map.chunk().planes.iter().enumerate() {
        let Ok(z) = u32::try_from(z) else {
            break;
        };
        for (i, t) in plane.trapezoids.iter().enumerate() {
            let d = min4(edges_of(t).map(|(a, b)| distance_from_line(a, b, q)));
            if best > d
                && let Ok(i) = u32::try_from(i)
            {
                best = d;
                found = Some((z, i));
            }
        }
    }
    let (z, i) = found?;
    let t = map.trap_id(z, i)?;
    let (_, cell) = map.trapezoid(t)?;
    // The first edge whose distance equals the best (GWToolbox re-tests in
    // order and falls back to the left side).
    let [top, right, bottom, left] = edges_of(cell);
    #[allow(clippy::float_cmp, reason = "GWToolbox re-tests the exact value")]
    let (p0, p1) = [top, right, bottom]
        .into_iter()
        .find(|&(a, b)| distance_from_line(a, b, q) == best)
        .unwrap_or(left);
    let ba = sub(p1, p0);
    let h = segment_param(p0, p1, q);
    Some((MapPoint::new(p0[0] + h * ba[0], p0[1] + h * ba[1], z), t))
}

/// The funnel DFS's reusable state.
#[derive(Debug, Default)]
pub(super) struct Dfs {
    open: Vec<Node>,
    /// `VisitedState`: per-portal stamp, rollback history.
    visited: Vec<u32>,
    stamp: u32,
    history: Vec<u32>,
    pub(super) pops: u32,
}

impl Dfs {
    fn is_visited(&self, portal: u32) -> bool {
        self.visited.get(idx(portal)) == Some(&self.stamp)
    }

    fn visit(&mut self, portal: u32) {
        if let Some(v) = self.visited.get_mut(idx(portal))
            && *v != self.stamp
        {
            *v = self.stamp;
            self.history.push(portal);
        }
    }

    fn checkpoint(&self) -> u32 {
        u32::try_from(self.history.len()).unwrap_or(u32::MAX)
    }

    fn rollback(&mut self, to: u32) {
        while self.history.len() > idx(to) {
            if let Some(p) = self.history.pop()
                && let Some(v) = self.visited.get_mut(idx(p))
            {
                *v = 0;
            }
        }
    }

    fn begin(&mut self, portals: usize) {
        if self.visited.len() != portals {
            self.visited.clear();
            self.visited.resize(portals, 0);
            self.stamp = 0;
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.visited.fill(0);
            self.stamp = 1;
        }
        self.history.clear();
        self.open.clear();
    }

    /// `ComputeVisibleEdges`: every viable point visible from `from` (in
    /// `from_trap`) through an unblocked chain, appended to `out`; and, when
    /// `extra` is `(pos, trap, id)`, an edge to `id` for each chain that sees
    /// `pos`. `blocked_layer[l]` says whether layer `l` is blocked.
    #[allow(
        clippy::too_many_lines,
        reason = "GWToolbox's ComputeVisibleEdges, one loop kept in its order"
    )]
    pub(super) fn visible_edges(
        &mut self,
        ps: &PointSet,
        from: [f32; 2],
        from_trap: TrapId,
        extra: Option<([f32; 2], TrapId, u32)>,
        blocked_layer: &[bool],
        out: &mut Vec<VisEdge>,
    ) {
        out.clear();
        self.begin(ps.portal_count());
        if let Some((pos, trap, id)) = extra
            && trap == from_trap
        {
            out.push(VisEdge {
                to: id,
                len: distance(from, pos),
            });
        }
        for &pid in ps.trap_portals(from_trap) {
            if self.open.len() >= OPEN_CAPACITY {
                break;
            }
            let Some([a, b]) = ps.portal_points(pid) else {
                continue;
            };
            let (Some(fa), Some(fb)) = (ps.pos(a), ps.pos(b)) else {
                continue;
            };
            self.open.push(Node {
                funnel: [fa, fb],
                checkpoint: 0,
                blocked: false,
                next: pid,
            });
        }
        let mut cnt = POPS_PER_SOURCE;
        while !self.open.is_empty() {
            cnt = cnt.saturating_sub(1);
            if cnt == 0 {
                break;
            }
            let Some(node) = self.open.pop() else {
                break;
            };
            self.rollback(node.checkpoint);
            if self.is_visited(node.next) {
                continue;
            }
            self.visit(node.next);
            self.pops = self.pops.saturating_add(1);
            let (Some([i0, i1]), Some(layer), Some(far)) = (
                ps.portal_points(node.next),
                ps.portal_layer(node.next),
                ps.portal_other(node.next),
            ) else {
                continue;
            };
            let blocked = node.blocked
                || (layer != 0 && blocked_layer.get(usize::from(layer)) == Some(&true));
            let (Some(p0), Some(p1)) = (ps.pos(i0), ps.pos(i1)) else {
                continue;
            };
            let [mut f0, mut f1] = node.funnel;
            let (fl, fr) = (sub(f0, from), sub(f1, from));
            let (nl, nr) = (sub(p0, from), sub(p1, from));
            if cross(fr, nl) < -FUNNEL_TOLERANCE || cross(fl, nr) > FUNNEL_TOLERANCE {
                continue;
            }
            if cross(fl, nl) <= FUNNEL_TOLERANCE {
                if ps.is_viable(i0) && !blocked {
                    out.push(VisEdge {
                        to: i0,
                        len: distance(from, p0),
                    });
                }
                f0 = p0;
            }
            if cross(fr, nr) >= -FUNNEL_TOLERANCE {
                if ps.is_viable(i1) && !blocked {
                    out.push(VisEdge {
                        to: i1,
                        len: distance(from, p1),
                    });
                }
                f1 = p1;
            }
            let far_trap = ps.portal_trap(far);
            if let Some((pos, trap, id)) = extra
                && far_trap == Some(trap)
            {
                let ng = sub(pos, from);
                if cross(sub(f0, from), ng) <= FUNNEL_TOLERANCE
                    && cross(sub(f1, from), ng) >= -FUNNEL_TOLERANCE
                    && !blocked
                {
                    out.push(VisEdge {
                        to: id,
                        len: distance(from, pos),
                    });
                }
            }
            let checkpoint = self.checkpoint();
            self.visit(far);
            let Some(trap) = far_trap else {
                continue;
            };
            for &pid in ps.trap_portals(trap) {
                if self.is_visited(pid) {
                    continue;
                }
                if self.open.len() >= OPEN_CAPACITY {
                    break;
                }
                self.open.push(Node {
                    funnel: [f0, f1],
                    checkpoint,
                    blocked,
                    next: pid,
                });
            }
        }
    }
}

/// GWToolbox's `SearchBuffers` heap: sift-up stops on `parent <= child`,
/// sift-down takes the left child on a tie, so equal priorities pop in its
/// order.
#[derive(Debug, Default)]
pub(super) struct Heap {
    data: Vec<Entry>,
}

impl Heap {
    pub(super) fn clear(&mut self) {
        self.data.clear();
    }

    pub(super) fn push(&mut self, priority: f32, id: u32) {
        let mut i = self.data.len();
        self.data.push(Entry { priority, id });
        while i > 0 {
            let parent = i.saturating_sub(1).wrapping_shr(1);
            match (self.data.get(parent), self.data.get(i)) {
                // `if (parent <= child) break;`: a NaN on either side swaps.
                (Some(p), Some(c))
                    if !matches!(p.priority.partial_cmp(&c.priority), Some(Less | Equal)) =>
                {
                    self.data.swap(parent, i);
                }
                _ => break,
            }
            i = parent;
        }
    }

    pub(super) fn pop(&mut self) -> Option<Entry> {
        let top = *self.data.first()?;
        let last = self.data.pop()?;
        if let Some(first) = self.data.first_mut() {
            *first = last;
        }
        let n = self.data.len();
        let mut i = 0_usize;
        loop {
            let left = i.wrapping_shl(1).saturating_add(1);
            let right = left.saturating_add(1);
            let mut smallest = i;
            let pr = |k: usize| self.data.get(k).map_or(f32::NAN, |e| e.priority);
            if left < n && pr(left) < pr(smallest) {
                smallest = left;
            }
            if right < n && pr(right) < pr(smallest) {
                smallest = right;
            }
            if smallest == i {
                break;
            }
            self.data.swap(i, smallest);
            i = smallest;
        }
        Some(top)
    }
}

/// A query's reusable scratch. Keep one per planner thread.
#[derive(Debug, Default)]
pub struct Scratch {
    pub(super) dfs: Dfs,
    pub(super) blocked_layer: Vec<bool>,
    pub(super) set_blocked: Vec<bool>,
    pub(super) start_edges: Vec<VisEdge>,
    pub(super) goal_edges: Vec<VisEdge>,
    /// Per point + start + goal, reset per search as GWToolbox's
    /// `SearchBuffers::reset` does: the relaxation loop reads only `cost`, a
    /// dense `f32` array (79 KB on the largest map), where a per-id
    /// generation stamp beside it doubled the hot bytes. A finite cost means
    /// "reached this search", so `came_from` needs no reset.
    cost: Vec<f32>,
    came_from: Vec<u32>,
    closed: Vec<bool>,
    /// The goal edge index per id, [`NO_GOAL_EDGE`] when the goal does not
    /// see it.
    goal_edge: Vec<u32>,
    pub(super) heap: Heap,
    rev: Vec<MapPoint>,
    /// `TeleporterHeuristic`'s `tg` exists for this query's goal.
    goal_teleport: bool,
    stats: QueryStats,
}

impl Scratch {
    /// Empty scratch; it grows to the first graph it searches.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The last query's work counters.
    #[must_use]
    pub fn stats(&self) -> QueryStats {
        self.stats
    }

    /// The blocked-layer and blocked-set tables for this query. Returns
    /// whether anything is blocked.
    pub(super) fn prepare_blocked(
        &mut self,
        g: &MileGraph,
        map: &PathMap,
        blocked: &BlockedPlanes,
    ) -> bool {
        let planes = map.chunk().planes.len();
        self.blocked_layer.clear();
        self.blocked_layer.resize(planes, false);
        let mut any = false;
        for &plane in &blocked.0 {
            if let Some(b) = self.blocked_layer.get_mut(idx(plane)) {
                *b = true;
                any = true;
            }
        }
        self.set_blocked.clear();
        let layers = &self.blocked_layer;
        self.set_blocked.extend((0..g.set_count()).map(|s| {
            let s = u16::try_from(s).unwrap_or(u16::MAX);
            g.set(s)
                .iter()
                .any(|&l| layers.get(usize::from(l)) == Some(&true))
        }));
        any
    }

    /// Fresh A* arrays for `n` ids: GWToolbox's `SearchBuffers::reset` (every
    /// cost infinite, nothing closed, no goal edge), O(n) per search.
    fn begin_search(&mut self, n: usize) {
        self.cost.clear();
        self.cost.resize(n, f32::INFINITY);
        self.came_from.resize(n, 0);
        self.closed.clear();
        self.closed.resize(n, false);
        self.goal_edge.clear();
        self.goal_edge.resize(n, NO_GOAL_EDGE);
        self.heap.clear();
    }

    fn cost_of(&self, id: u32) -> f32 {
        self.cost.get(idx(id)).copied().unwrap_or(f32::INFINITY)
    }

    fn set_cost(&mut self, id: u32, cost: f32, from: u32) {
        let i = idx(id);
        if let (Some(c), Some(f)) = (self.cost.get_mut(i), self.came_from.get_mut(i)) {
            *c = cost;
            *f = from;
        }
    }

    /// `id`'s parent, when the search reached it (a finite cost: only a
    /// strictly lower cost is ever stored, so a stored cost is finite).
    fn parent(&self, id: u32) -> Option<u32> {
        match self.cost.get(idx(id)) {
            Some(c) if c.is_finite() => self.came_from.get(idx(id)).copied(),
            _ => None,
        }
    }

    /// Marks `id` closed; false when it already was.
    fn close(&mut self, id: u32) -> bool {
        match self.closed.get_mut(idx(id)) {
            Some(c) if !*c => {
                *c = true;
                true
            }
            _ => false,
        }
    }

    /// The goal's edge from point `id`, when the goal sees it.
    fn goal_edge_of(&self, id: u32) -> Option<VisEdge> {
        match self.goal_edge.get(idx(id)) {
            Some(&k) if k != NO_GOAL_EDGE => self.goal_edges.get(idx(k)).copied(),
            _ => None,
        }
    }
}

/// The shortest route from `from` to `to` over `g` (built from `map`), with
/// `blocked`'s planes closed.
pub fn find(
    g: &MileGraph,
    map: &PathMap,
    blocked: &BlockedPlanes,
    from: MapPoint,
    to: MapPoint,
    s: &mut Scratch,
) -> MileOutcome {
    s.stats = QueryStats::default();
    s.dfs.pops = 0;
    let Some((start, start_trap)) = locate(map, from) else {
        return MileOutcome::OffMesh(End::Start);
    };
    let Some((goal, goal_trap)) = locate(map, to) else {
        return MileOutcome::OffMesh(End::Goal);
    };
    let ps = g.points();
    let Ok(n_real) = u32::try_from(ps.len()) else {
        return MileOutcome::Unreachable;
    };
    let (start_id, goal_id) = (n_real, n_real.saturating_add(1));
    let has_blocked = s.prepare_blocked(g, map, blocked);
    s.goal_teleport = has_goal_teleport(g.teleports(), [goal.x, goal.y]);
    let (sp, gp) = ([start.x, start.y], [goal.x, goal.y]);

    s.dfs.visible_edges(
        ps,
        sp,
        start_trap,
        Some((gp, goal_trap, goal_id)),
        &s.blocked_layer,
        &mut s.start_edges,
    );
    s.dfs
        .visible_edges(ps, gp, goal_trap, None, &s.blocked_layer, &mut s.goal_edges);
    s.stats.dfs_pops = s.dfs.pops;
    s.stats.start_edges = u32::try_from(s.start_edges.len()).unwrap_or(u32::MAX);
    s.stats.goal_edges = u32::try_from(s.goal_edges.len()).unwrap_or(u32::MAX);

    // Line of sight (before the empty test).
    if let Some(e) = s.start_edges.iter().find(|e| e.to == goal_id) {
        return MileOutcome::Found(MileRoute {
            points: vec![start, goal],
            cost: e.len,
        });
    }
    if s.start_edges.is_empty() || s.goal_edges.is_empty() {
        return MileOutcome::Unreachable;
    }

    let n = idx(n_real).saturating_add(2);
    s.begin_search(n);
    for k in 0..s.goal_edges.len() {
        let Some(e) = s.goal_edges.get(k) else {
            break;
        };
        if let Some(slot) = s.goal_edge.get_mut(idx(e.to)) {
            *slot = u32::try_from(k).unwrap_or(NO_GOAL_EDGE);
        }
    }
    s.set_cost(start_id, 0.0, start_id);
    s.heap.push(0.0, start_id);
    let mut current = start_id;
    while let Some(top) = s.heap.pop() {
        current = top.id;
        if current == goal_id {
            break;
        }
        if !s.close(current) {
            continue;
        }
        s.stats.expanded = s.stats.expanded.saturating_add(1);
        let cost_current = s.cost_of(current);
        if current == start_id {
            for k in 0..s.start_edges.len() {
                let Some(&e) = s.start_edges.get(k) else {
                    break;
                };
                relax(s, g, current, cost_current, e.to, e.len, gp, goal_id);
            }
        } else {
            if has_blocked {
                for (to, len, set) in g.edges(current) {
                    if s.set_blocked.get(usize::from(set)) == Some(&true) {
                        continue;
                    }
                    relax(s, g, current, cost_current, to, len, gp, goal_id);
                }
            } else {
                // The hot loop: most edges fail `new_cost >= cost_so_far`, so
                // that test runs here over the two slices it needs, and only
                // an improvement calls `relax`.
                let (tos, lens) = g.edge_targets(current);
                for (&to, &len) in tos.iter().zip(lens) {
                    // `relax`'s own first test, so a NaN behaves as there.
                    if cost_current + len >= s.cost_of(to) {
                        continue;
                    }
                    relax(s, g, current, cost_current, to, len, gp, goal_id);
                }
            }
            if let Some(e) = s.goal_edge_of(current) {
                let new_cost = cost_current + e.len;
                if new_cost < s.cost_of(goal_id) {
                    s.set_cost(goal_id, new_cost, current);
                    s.stats.relaxed = s.stats.relaxed.saturating_add(1);
                    s.heap.push(new_cost, goal_id);
                }
            }
        }
    }
    if current != goal_id {
        return MileOutcome::Unreachable;
    }
    let cost = s.cost_of(goal_id);
    build_path(s, ps, map, start, start_id, goal, goal_id, cost)
}

/// One relaxation: `h` = the straight distance to the goal (0 for the goal),
/// on a teleporter map `min(h, TeleporterHeuristic)`.
#[allow(
    clippy::too_many_arguments,
    reason = "the A* loop's locals, kept out of a struct for the hot path"
)]
fn relax(
    s: &mut Scratch,
    g: &MileGraph,
    current: u32,
    cost_current: f32,
    to: u32,
    len: f32,
    goal: [f32; 2],
    goal_id: u32,
) {
    let new_cost = cost_current + len;
    if new_cost >= s.cost_of(to) {
        return;
    }
    s.set_cost(to, new_cost, current);
    s.stats.relaxed = s.stats.relaxed.saturating_add(1);
    let h = if to == goal_id {
        0.0
    } else if let Some(p) = g.points().pos(to) {
        let h = distance(p, goal);
        let teleports = g.teleports();
        if teleports.is_empty() {
            h
        } else {
            // `std::min(h, tp_cost)`.
            let tp = teleport_h(teleports, s.goal_teleport, p);
            if tp < h { tp } else { h }
        }
    } else {
        0.0
    };
    s.heap.push(new_cost + h, to);
}

/// `BuildPath`: the parent chain, each corner on its pair's higher layer,
/// then the plane-continuity pass.
#[allow(clippy::too_many_arguments, reason = "BuildPath's own parameter list")]
fn build_path(
    s: &mut Scratch,
    ps: &PointSet,
    map: &PathMap,
    start: MapPoint,
    start_id: u32,
    goal: MapPoint,
    goal_id: u32,
    cost: f32,
) -> MileOutcome {
    s.rev.clear();
    let mut curr = s.parent(goal_id);
    let mut count = 0_u32;
    while let Some(c) = curr {
        if c == start_id {
            break;
        }
        if count > WAYPOINT_CAP {
            return MileOutcome::TooLong;
        }
        count = count.saturating_add(1);
        let Some(p) = corner(ps, c) else {
            return MileOutcome::Unreachable;
        };
        s.rev.push(p);
        curr = s.parent(c);
    }
    if curr.is_none() {
        return MileOutcome::Unreachable;
    }
    let mut points = Vec::with_capacity(s.rev.len().saturating_add(2));
    points.push(start);
    points.extend(s.rev.iter().rev());
    points.push(goal);
    plane_pass(map, &mut points);
    MileOutcome::Found(MileRoute { points, cost })
}

/// Point `c` as a route corner: on the higher layer of its pair's two
/// portals (`BuildPath`'s `zplane`).
pub(super) fn corner(ps: &PointSet, c: u32) -> Option<MapPoint> {
    let (p, [q0, q1]) = (ps.pos(c)?, ps.point_portals(c)?);
    let layer = ps
        .portal_layer(q0)
        .unwrap_or(0)
        .max(ps.portal_layer(q1).unwrap_or(0));
    Some(MapPoint::new(p[0], p[1], u32::from(layer)))
}

/// `BuildPath`'s plane-continuity pass: an interior point below the higher
/// of its neighbours' planes takes that plane when a trapezoid there holds
/// it. In order, so a lifted point lifts the next comparison.
pub(super) fn plane_pass(map: &PathMap, wp: &mut [MapPoint]) {
    for i in 1..wp.len().saturating_sub(1) {
        let (Some(prev), Some(next)) = (wp.get(i.saturating_sub(1)), wp.get(i.saturating_add(1)))
        else {
            continue;
        };
        let hi = prev.plane.max(next.plane);
        if let Some(p) = wp.get_mut(i)
            && p.plane < hi
            && find_trapezoid(map, p.x, p.y, hi).is_some()
        {
            p.plane = hi;
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
