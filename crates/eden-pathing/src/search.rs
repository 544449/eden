//! The path search: A* over trapezoids and portals, then the funnel
//! ([`super::funnel`]) — the client's path search.
//!
//! # The algorithm, as the client runs it
//!
//! 1. The source's cell is [`trapezoid_near`]'s (the source point is
//!    **not** moved); none → no path. The destination is
//!    [`find_trapezoid_snapped`]'s, point and cell. The same cell → the one
//!    waypoint, the snapped destination.
//! 2. Nodes are trapezoids, keyed by runtime id, each holding the point where
//!    the path enters it, the cost to get there, its parent, and a priority
//!    (`-estimate`, the private `heap` module). The node add:
//!    a node whose stored estimate is **lower** than the new one is left
//!    alone; otherwise it is overwritten, re-opened and re-queued. The source
//!    is added with cost and estimate `0`.
//! 3. Pop the best node and close it. The destination's cell → build the
//!    waypoints. Otherwise track the closest cell popped
//!    ([`dist_to_trapezoid_sq`] to the snapped destination, strict `<`), then
//!    consider, skipping closed nodes: `above[0]`, `above[1]`
//!    (the neighbour-above step), `below[0]`, `below[1]`, the left portal, the
//!    right portal (every cell of the **partner's** run).
//! 4. The step: step cost by the table square root;
//!    dropped unless `max_cost > cost`; `h` = the table distance from the
//!    destination to the nearer of the neighbour's two horizontal edges (the
//!    destination's `x` clamped onto each), less `0.01f` when the
//!    destination's `y` is within the neighbour's slab.
//! 5. Queue empty: if the closest cell popped contains the snapped
//!    destination ([`point_in_trapezoid`]), the chain to it is built, ending
//!    at the destination's `x, y` on **that cell's** plane
//!    ([`PathOutcome::Partial`]). Otherwise it walks straight at the **raw**
//!    destination with [`super::direction_walk`] — walk-only, for `max_cost`,
//!    the direction normalised by the table inverse square root
//!    — and answers what that walk emits ([`PathOutcome::Walked`];
//!    nothing emitted is [`NoPath::DirectionWalk`]).
//!
//! `OpenTyria`'s `GmPaths.c` has the same skeleton and differs from the client in
//! a few places, each pinned by a test here.
//!
//! # Runtime blocking
//!
//! A portal is crossed only when its `flags &` [`PORTAL_FLAG_SKIP`] is clear
//! **and** its neighbour plane is not blocked; [`BlockedPlanes`] is the set of
//! blocked planes. The client blocks them from `StoC 273` (the prop state);
//! Eden's session keeps those records (`crate::navmesh::PropStates`) and its
//! navmesh reads them into this set (`crate::navmesh::Navmesh::sync_props`),
//! ignoring plane 0 as the client does. The same message's sight state is not
//! built.
//!
//! # Bounded work
//!
//! The client bounds the search by `max_cost` alone. Eden adds caps a
//! hostile map cannot pass: at most [`SEARCH_HEAP_CAP`] queued nodes, at most
//! [`SEARCH_EXPANSION_CAP`] pops, one node (48 bytes) per distinct trapezoid
//! touched — at most the map's trapezoid count, and every node is queued at
//! most once — with a 4-byte index entry per trapezoid of the map
//! (`NodeTable`), and the funnel's caps ([`super::funnel`]). Past any of them the
//! query answers [`NoPath::WorkCap`].
//!
//! Every operation rounds to `f32`, as the client's does, and the code is plain
//! `f32` arithmetic in the client's operand order.
//!
//! Source: `OpenTyria` `code/GmPaths.c`'s structure (Unlicense).

use std::cmp::Ordering;
use std::collections::BTreeSet;

use eden_assets::map::Trapezoid;
use eden_compat::{table_inv, table_inv_sqrt, table_sqrt};
use eden_math::Vec2;

use super::funnel;
use super::heap::PathQueue;
use super::locate::{
    dist_to_trapezoid_sq, find_trapezoid_snapped, point_in_trapezoid, trapezoid_near,
};
use super::map::{PathMap, TrapId};
use super::walk::{WalkMode, direction_walk};
use crate::MapPoint;

/// The click-to-move cost budget: a click-to-move runs the map-level
/// search `(cur, dst, 10000.0, 9)`.
pub const MAX_COST: f32 = 10_000.0;

/// Eden's bound on queued nodes.
pub const SEARCH_HEAP_CAP: usize = 1 << 18;

/// Eden's bound on popped nodes.
pub const SEARCH_EXPANSION_CAP: u32 = 1 << 20;

/// A portal record's flag bit that makes the search skip it. Its meaning is
/// unknown; `0` on disk in every retail portal.
pub const PORTAL_FLAG_SKIP: u8 = 0x4;

/// `h`'s discount inside the neighbour's slab: `0.01f` widened.
const IN_SLAB_DISCOUNT: f32 = 0.01;

/// The entry-point blend weights (`f32` `0x3F666666` and `0x3DCCCCD0` — the
/// second is **not** `0.1f`): the current point's share and the destination's.
const BLEND_HERE: f32 = f32::from_bits(0x3F66_6666);
const BLEND_THERE: f32 = f32::from_bits(0x3DCC_CCD0);

/// The next-cell point's parameter when the leg is horizontal: `-1.0`.
const NO_CROSSING: f32 = -1.0;

/// The planes the server has blocked. Runtime state, empty by default, never
/// baked into [`PathMap`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockedPlanes(pub BTreeSet<u32>);

impl BlockedPlanes {
    /// Whether plane `plane` is blocked.
    #[must_use]
    pub fn contains(&self, plane: u32) -> bool {
        self.0.contains(&plane)
    }
}

/// One point of a found path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    /// The point, on its plane.
    pub point: MapPoint,
    /// The trapezoid the client records with the point. `None` only where the
    /// client copies a caller's point whose cell field Eden's [`MapPoint`] does
    /// not carry and no cell holds it. From the slide it is the walker's last
    /// cell, not always the one holding the point (the trap is set only on a
    /// corner or an exit); locate the point if that matters.
    pub trapezoid: Option<TrapId>,
}

/// The caller's budget: the search's `max_cost` and `max_count`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchLimits {
    /// Steps whose accumulated cost reaches this are not taken.
    pub max_cost: f32,
    /// The waypoint buffer's size: waypoints past it are not written, so a
    /// longer path comes back truncated to its first `max_count`.
    pub max_count: usize,
}

impl SearchLimits {
    /// The full movement budget: [`MAX_COST`], and [`funnel::WAYPOINT_CAP`].
    pub const MOVEMENT: Self = Self {
        max_cost: MAX_COST,
        max_count: funnel::WAYPOINT_CAP,
    };
}

/// Why no path came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoPath {
    /// `max_count` is zero (the client refuses it).
    ZeroCapacity,
    /// A point is not finite (Eden's check; the client has none).
    NotFinite,
    /// No cell within 50 units of the source.
    SourceOffMesh,
    /// Nothing reached, the closest cell reached does not hold the
    /// destination, and the fallback straight walk at it emitted no point.
    DirectionWalk,
    /// Eden's work caps were reached.
    WorkCap,
}

/// What a search found.
#[derive(Clone, Debug, PartialEq)]
pub enum PathOutcome {
    /// The path, ending at the (snapped) destination.
    Found(Vec<Waypoint>),
    /// The destination's cell was not reached, but the closest cell reached
    /// holds the destination's `x, y` (on another plane): the path to it.
    Partial(Vec<Waypoint>),
    /// Nothing reached: the points of the fallback straight walk towards the
    /// destination (walk-only, for `max_cost`), which stops at the first wall.
    Walked(Vec<Waypoint>),
    /// Nothing.
    NoPath(NoPath),
}

/// A search node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    pub(super) closed: bool,
    pub(super) cost: f32,
    /// `-estimate`, as the client stores it.
    pub(super) prio: f32,
    /// The node's slot in the queue, while queued.
    pub(super) slot: Option<usize>,
    /// Where the path enters this trapezoid.
    pub(super) pos: [f32; 2],
    pub(super) plane: u32,
    pub(super) trap: TrapId,
    /// Before [`reverse`]: the parent. After: the next trapezoid on the path.
    pub(super) next: Option<u32>,
}

/// The search's nodes by runtime trapezoid id, as one index per id into the
/// nodes touched, so a lookup is an index, not a hash (the hashing was most of
/// a search's time). It answers every lookup as the map it replaced did;
/// nothing iterates it.
#[derive(Debug, Default)]
pub(super) struct NodeTable {
    /// Per runtime id: its node's place in `nodes`, or [`NodeTable::NONE`].
    index: Vec<u32>,
    nodes: Vec<Node>,
}

impl NodeTable {
    const NONE: u32 = u32::MAX;

    /// An empty table indexed for ids below `count` (others grow it).
    pub(super) fn with_ids(count: u32) -> Self {
        Self {
            index: vec![Self::NONE; usize::try_from(count).unwrap_or(0)],
            nodes: Vec::new(),
        }
    }

    /// Node `id`, if it has one.
    pub(super) fn get(&self, id: u32) -> Option<&Node> {
        let at = *self.index.get(usize::try_from(id).ok()?)?;
        self.nodes.get(usize::try_from(at).ok()?)
    }

    /// Node `id`, mutably.
    pub(super) fn get_mut(&mut self, id: u32) -> Option<&mut Node> {
        let at = *self.index.get(usize::try_from(id).ok()?)?;
        self.nodes.get_mut(usize::try_from(at).ok()?)
    }

    /// Sets node `id` to `node`. A table of `u32::MAX - 1` nodes takes no
    /// more (past any map's trapezoid count).
    pub(super) fn insert(&mut self, id: u32, node: Node) {
        if let Some(slot) = self.get_mut(id) {
            *slot = node;
            return;
        }
        let (Ok(i), Ok(at)) = (usize::try_from(id), u32::try_from(self.nodes.len())) else {
            return;
        };
        if at == Self::NONE {
            return;
        }
        if self.index.len() <= i {
            self.index.resize(i.saturating_add(1), Self::NONE);
        }
        if let Some(slot) = self.index.get_mut(i) {
            *slot = at;
            self.nodes.push(node);
        }
    }

    /// How many ids have a node.
    pub(super) fn len(&self) -> usize {
        self.nodes.len()
    }
}

/// Searches `map` from `from` to `to`.
#[must_use]
pub fn find_path(
    map: &PathMap,
    blocked: &BlockedPlanes,
    from: MapPoint,
    to: MapPoint,
    limits: SearchLimits,
) -> PathOutcome {
    if limits.max_count == 0 {
        return PathOutcome::NoPath(NoPath::ZeroCapacity);
    }
    if !from.is_finite() || !to.is_finite() {
        return PathOutcome::NoPath(NoPath::NotFinite);
    }
    let Some(src_trap) = trapezoid_near(map, from.x, from.y, from.plane) else {
        return PathOutcome::NoPath(NoPath::SourceOffMesh);
    };
    let (dst, dst_trap) = find_trapezoid_snapped(map, to);
    if dst_trap == Some(src_trap) {
        return PathOutcome::Found(vec![Waypoint {
            point: dst,
            trapezoid: Some(src_trap),
        }]);
    }
    let mut search = Search {
        map,
        blocked,
        dst: [dst.x, dst.y],
        max_cost: limits.max_cost,
        nodes: NodeTable::with_ids(map.trapezoid_count()),
        queue: PathQueue::new(SEARCH_HEAP_CAP),
        overflow: false,
    };
    search.add_node(None, src_trap, [from.x, from.y], from.plane, 0.0, 0.0);
    let src = funnel::Endpoint {
        point: from,
        trap: src_trap,
    };

    let (mut closest, mut closest_plane, mut closest_d) = (None, 0, f32::INFINITY);
    let mut pops = 0_u32;
    while let Some(top) = search.queue.top() {
        search.queue.remove(&mut search.nodes, 0);
        pops = pops.saturating_add(1);
        if pops > SEARCH_EXPANSION_CAP || search.overflow {
            return PathOutcome::NoPath(NoPath::WorkCap);
        }
        let Some(node) = search.nodes.get_mut(top) else {
            continue;
        };
        node.closed = true;
        let node = *node;
        if Some(node.trap) == dst_trap {
            if !reverse(&mut search.nodes, node.trap.0) {
                return PathOutcome::NoPath(NoPath::WorkCap);
            }
            let end = funnel::Endpoint {
                point: dst,
                trap: node.trap,
            };
            return wrap(
                funnel::create_waypoints(map, &search.nodes, src, end, limits.max_count),
                true,
            );
        }
        let Some((_, trap)) = map.trapezoid(node.trap) else {
            continue;
        };
        let d = dist_to_trapezoid_sq(dst.x, dst.y, trap);
        if d < closest_d {
            closest_d = d;
            closest = Some(node.trap);
            closest_plane = node.plane;
        }
        search.expand(&node, trap);
    }
    if search.overflow {
        return PathOutcome::NoPath(NoPath::WorkCap);
    }
    let reached = closest.and_then(|id| map.trapezoid(id).map(|(_, t)| (id, t)));
    match reached {
        Some((id, t)) if point_in_trapezoid(dst.x, dst.y, t) => {
            if !reverse(&mut search.nodes, id.0) {
                return PathOutcome::NoPath(NoPath::WorkCap);
            }
            let end = funnel::Endpoint {
                point: MapPoint::new(dst.x, dst.y, closest_plane),
                trap: id,
            };
            wrap(
                funnel::create_waypoints(map, &search.nodes, src, end, limits.max_count),
                false,
            )
        }
        _ => fallback_walk(map, blocked, from, to, limits),
    }
}

/// The search's last resort: walk-only, straight at the
/// **raw** destination, for `max_cost`, the direction scaled by the table
/// inverse square root (not renormalised otherwise).
fn fallback_walk(
    map: &PathMap,
    blocked: &BlockedPlanes,
    from: MapPoint,
    to: MapPoint,
    limits: SearchLimits,
) -> PathOutcome {
    let v = [to.x - from.x, to.y - from.y];
    let inv = table_inv_sqrt(v[0] * v[0] + v[1] * v[1]);
    let dir = Vec2 {
        x: v[0] * inv,
        y: inv * v[1],
    };
    let walked = direction_walk(
        map,
        blocked,
        from,
        dir,
        limits.max_cost,
        WalkMode::WalkOnly,
        limits.max_count,
    );
    if walked.is_empty() {
        PathOutcome::NoPath(NoPath::DirectionWalk)
    } else {
        PathOutcome::Walked(walked)
    }
}

/// The node add's gate: a node already holding priority `stored`
/// (`-estimate`) is overwritten unless `-estimate < stored` — i.e. unless its
/// stored estimate is strictly lower. Equal, better, or NaN: overwrite.
pub(super) fn replaces(stored: f32, estimate: f32) -> bool {
    let prio = -estimate;
    prio >= stored || prio.is_nan() || stored.is_nan()
}

fn wrap(built: Result<Vec<Waypoint>, NoPath>, found: bool) -> PathOutcome {
    match built {
        Err(why) => PathOutcome::NoPath(why),
        Ok(w) if found => PathOutcome::Found(w),
        Ok(w) => PathOutcome::Partial(w),
    }
}

/// Turns the parent chain ending at `head` into a forward chain. `false` if
/// it is longer than the node table (a cycle, impossible by construction: a
/// parent is closed before a child names it, and a closed node is never
/// considered again).
fn reverse(nodes: &mut NodeTable, head: u32) -> bool {
    let mut prev: Option<u32> = None;
    let mut at = Some(head);
    let mut steps = 0_usize;
    while let Some(id) = at {
        steps = steps.saturating_add(1);
        if steps > nodes.len() {
            return false;
        }
        let Some(node) = nodes.get_mut(id) else {
            break;
        };
        at = node.next;
        node.next = prev;
        prev = Some(id);
    }
    true
}

struct Search<'a> {
    map: &'a PathMap,
    blocked: &'a BlockedPlanes,
    dst: [f32; 2],
    max_cost: f32,
    nodes: NodeTable,
    queue: PathQueue,
    overflow: bool,
}

impl Search<'_> {
    /// The node add.
    fn add_node(
        &mut self,
        parent: Option<u32>,
        trap: TrapId,
        pos: [f32; 2],
        plane: u32,
        cost: f32,
        estimate: f32,
    ) {
        let prio = -estimate;
        let fresh = Node {
            closed: false,
            cost: 0.0,
            prio: 0.0,
            slot: None,
            pos,
            plane,
            trap,
            next: None,
        };
        let existing = self.nodes.get(trap.0).copied();
        if let Some(old) = existing {
            if !replaces(old.prio, estimate) {
                return;
            }
            if let Some(slot) = old.slot {
                self.queue.remove(&mut self.nodes, slot);
            }
        } else {
            self.nodes.insert(trap.0, fresh);
        }
        if let Some(n) = self.nodes.get_mut(trap.0) {
            n.closed = false;
            n.cost = cost;
            #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
            if n.prio != prio {
                n.prio = prio;
            }
            n.next = parent;
            n.pos = pos;
            n.plane = plane;
        }
        if !self.queue.enqueue(&mut self.nodes, trap.0) {
            self.overflow = true;
        }
    }

    fn open(&self, trap: TrapId) -> bool {
        self.nodes.get(trap.0).is_none_or(|n| !n.closed)
    }

    /// The six considerations of one popped node, in the client's order.
    fn expand(&mut self, node: &Node, trap: &Trapezoid) {
        let map = self.map;
        for (i, neighbour) in trap.above().into_iter().chain(trap.below()).enumerate() {
            let Some(id) = neighbour.and_then(|n| map.trap_id(node.plane, n)) else {
                continue;
            };
            if !self.open(id) {
                continue;
            }
            let Some((_, next)) = map.trapezoid(id) else {
                continue;
            };
            let cross = if i < 2 {
                // The neighbour above: our top, its bottom.
                let lo = max_of(next.x_bottom_left, trap.x_top_left);
                let hi = min_of(next.x_bottom_right, trap.x_top_right);
                find_point_on_next_trap(lo, hi, next.y_bottom, node.pos, self.dst)
            } else {
                // The neighbour below.
                let lo = max_of(next.x_top_left, trap.x_bottom_left);
                let hi = min_of(next.x_top_right, trap.x_bottom_right);
                find_point_on_next_trap(lo, hi, next.y_top, node.pos, self.dst)
            };
            self.consider_step(node, id, next, cross, node.plane);
        }
        if let Some(portal) = trap.left_portal() {
            self.visit_portal(node, trap, portal, Side::Left);
        }
        if let Some(portal) = trap.right_portal() {
            self.visit_portal(node, trap, portal, Side::Right);
        }
    }

    /// The step to a neighbour.
    fn consider_step(
        &mut self,
        node: &Node,
        id: TrapId,
        next: &Trapezoid,
        cross: [f32; 2],
        plane: u32,
    ) {
        let cost = node.cost + table_dist(node.pos, cross);
        let [dx, dy] = self.dst;
        // The cell's bound is the operand a tie or NaN keeps.
        let bx = max_of(next.x_bottom_left, min_of(next.x_bottom_right, dx));
        let tx = max_of(next.x_top_left, min_of(next.x_top_right, dx));
        let below = table_dist([dx, dy], [bx, next.y_bottom]);
        let above = table_dist([dx, dy], [tx, next.y_top]);
        let mut best = if above > below { below } else { above };
        if next.y_bottom <= dy && dy <= next.y_top {
            best -= IN_SLAB_DISCOUNT;
        }
        // `!(max_cost > cost)`: reached the budget, or NaN.
        if self.max_cost <= cost || cost.is_nan() || self.max_cost.is_nan() {
            return;
        }
        let estimate = cost + best;
        self.add_node(Some(node.trap.0), id, cross, plane, cost, estimate);
    }

    /// The portal step: every cell of the partner's run.
    fn visit_portal(&mut self, node: &Node, trap: &Trapezoid, portal: u16, side: Side) {
        let map = self.map;
        let Some((record, Some(pair))) = map.portal(node.plane, portal) else {
            return;
        };
        if record.flags & PORTAL_FLAG_SKIP != 0
            || self.blocked.contains(u32::from(record.neighbour_plane))
        {
            return;
        }
        let partner_plane = u32::from(pair.plane);
        for id in map.portal_trapezoids(pair) {
            if !self.open(id) {
                continue;
            }
            let Some((_, next)) = map.trapezoid(id) else {
                continue;
            };
            let (top, bottom) = portal_edge(trap, next, side);
            // Skipped only on an ordered `bottom > top`.
            if bottom[1].partial_cmp(&top[1]) != Some(Ordering::Greater) {
                let cross = pick_next_point(top, bottom, node.pos, self.dst);
                self.consider_step(node, id, next, cross, partner_plane);
            }
        }
    }
}

/// Which side of the current trapezoid a portal is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Left,
    Right,
}

/// A portal crossing's overlap: `(top point, bottom point)`. Left portal: the
/// partner cell's right side against our left side; right portal: its left
/// side against our right side; the lower top and the higher bottom bound it.
pub(super) fn portal_edge(cur: &Trapezoid, next: &Trapezoid, side: Side) -> ([f32; 2], [f32; 2]) {
    let (next_top_x, next_bottom_x, cur_top_x, cur_bottom_x) = match side {
        Side::Left => (
            next.x_top_right,
            next.x_bottom_right,
            cur.x_top_left,
            cur.x_bottom_left,
        ),
        Side::Right => (
            next.x_top_left,
            next.x_bottom_left,
            cur.x_top_right,
            cur.x_bottom_right,
        ),
    };
    // `cur`'s corner only on an ordered `next.YT > cur.YT`.
    let top = if cur.y_top < next.y_top {
        [cur_top_x, cur.y_top]
    } else {
        [next_top_x, next.y_top]
    };
    // `!(next.YB < cur.YB)`: NaN takes the partner's corner.
    let bottom = if next.y_bottom >= cur.y_bottom || next.y_bottom.is_nan() || cur.y_bottom.is_nan()
    {
        [next_bottom_x, next.y_bottom]
    } else {
        [cur_bottom_x, cur.y_bottom]
    };
    (top, bottom)
}

/// `a < b ? b : a` — the client's max (NaN keeps `a`).
pub(super) fn max_of(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// `b < a ? b : a` — the client's min (NaN keeps `a`).
pub(super) fn min_of(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

/// The table square root of the squared distance, per-op `f32`.
pub(super) fn table_dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    table_sqrt(dx * dx + dy * dy)
}

/// The next-cell point: where the line toward the
/// destination crosses `y = next_y`, clamped to `[lo, hi]` (`lo` first, so
/// `hi` wins an inverted range); when it points away or is horizontal, a
/// `0.9 : 0.1000000238` blend of the clamped current and destination `x`.
#[allow(clippy::float_cmp, reason = "the client tests the exact equality")]
pub(super) fn find_point_on_next_trap(
    lo: f32,
    hi: f32,
    next_y: f32,
    here: [f32; 2],
    dst: [f32; 2],
) -> [f32; 2] {
    let t = if here[1] == dst[1] {
        NO_CROSSING
    } else {
        (next_y - here[1]) * table_inv(dst[1] - here[1])
    };
    let clamp = |v: f32| {
        let v = if v < lo { lo } else { v };
        // `hi` only on an ordered `v > hi`; NaN stays.
        if hi < v { hi } else { v }
    };
    let x = if t < 0.0 {
        let s = clamp(here[0]);
        let d = clamp(dst[0]);
        d * BLEND_THERE + s * BLEND_HERE
    } else {
        clamp((dst[0] - here[0]) * t + here[0])
    };
    [x, next_y]
}

/// The next point on a portal: where the line toward the destination
/// crosses the portal segment `p1 → p2`, clamped to `p2`; failing that
/// (parallel, or behind `p1`), a `0.9 : 0.1000000238` blend of the two
/// endpoints' projections onto the segment direction through the table
/// inverse — **absolute** endpoints, as the client computes it.
pub(super) fn pick_next_point(
    p1: [f32; 2],
    p2: [f32; 2],
    here: [f32; 2],
    dst: [f32; 2],
) -> [f32; 2] {
    let seg = [p2[0] - p1[0], p2[1] - p1[1]];
    let to_dst = [dst[0] - here[0], dst[1] - here[1]];
    let t = match intersect(here, to_dst, p1, seg) {
        Some((_, t)) if t >= 0.0 || t.is_nan() => {
            if 1.0 < t {
                1.0
            } else {
                t
            }
        }
        _ => {
            let inv = table_inv(seg[0] * seg[0] + seg[1] * seg[1]);
            let t1 = (p1[0] * seg[0] + p1[1] * seg[1]) * inv;
            let t2 = inv * (p2[1] * seg[1] + p2[0] * seg[0]);
            let t1 = if t1 < 0.0 { 0.0 } else { t1 };
            let t2 = if t2 < 0.0 { 0.0 } else { t2 };
            let t2 = if 1.0 < t2 { 1.0 } else { t2 };
            let t1 = if 1.0 < t1 { 1.0 } else { t1 };
            t1 * BLEND_HERE + t2 * BLEND_THERE
        }
    };
    [seg[0] * t + p1[0], seg[1] * t + p1[1]]
}

/// The line intersection: `p0 + t0·d0 = p1 + t1·d1`, or
/// `None` when the determinant is exactly zero. The one copy is
/// [`eden_compat::intersect_lines`].
pub(super) use eden_compat::intersect_lines as intersect;
