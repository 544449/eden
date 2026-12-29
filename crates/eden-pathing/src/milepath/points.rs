//! The visibility graph's points, one pair per shared trapezoid edge.
//!
//! GWToolbox's two passes, in its order so point and portal ids match its
//! `ExportVisGraph` 1:1:
//!
//! 1. **Neighbours** (`GenerateTrapezoidNeighbours`): for every plane, every
//!    trapezoid, a depth-first walk from the cell through its left and right
//!    portals (into the partner's run) and its four links. Zero-height cells
//!    are walked through, never returned; a portal cell counts when the
//!    `onSegment` cross-plane test says the two side edges touch.
//! 2. **Pairs** (`GeneratePortals`): for every trapezoid in runtime-id order,
//!    every neighbour in list order, once per unordered pair,
//!    `linkTrapezoids`: the shared edge's two ends become two points (skipped
//!    when shorter than [`LINK_TOLERANCE`]), each marked viable when it is a
//!    corner a shortest path can bend round.
//!
//! GWToolbox's quirks are kept for parity: a portal's run is
//! looked up in the **walk's** plane table even for a cell reached through a
//! portal, links found from such a cell carry the walk's layer, and three
//! `isNeighbourOf` calls name `pt1`'s layer for a `pt2` cell. A flagged portal
//! ends the walk step for that cell (GWToolbox's `continue`).

use eden_assets::map::Trapezoid;

use super::MileError;
use crate::{PORTAL_FLAG_SKIP, PathMap, TrapId};

/// GWToolbox's `linkTrapezoids` tolerance: a shared edge shorter than this
/// makes no pair, and a corner's cross product must pass it to be viable.
pub const LINK_TOLERANCE: f32 = 0.1;

/// Eden's cap on neighbour entries, per trapezoid of the map. GWToolbox has
/// none; a retail cell has a handful (the points retail test prints the mean).
pub const NEIGHBOURS_PER_TRAPEZOID: usize = 64;

/// Which side of `pt1` a neighbour lies on (GWToolbox's `Edge`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

/// One entry of a trapezoid's neighbour list (GWToolbox's `Neighbour`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Neighbour {
    trap: TrapId,
    layer: u32,
    edge: Edge,
}

/// The link slots of [`Trapezoid::neighbours`] (GWToolbox's `adjacent[]`).
const TOP_LEFT: usize = 0;
const TOP_RIGHT: usize = 1;
const BOTTOM_LEFT: usize = 2;
const BOTTOM_RIGHT: usize = 3;

/// The walk's visited set and stack: generation-stamped, O(1) reset.
#[derive(Debug)]
struct Walker {
    stamp: Vec<u32>,
    generation: u32,
    stack: Vec<TrapId>,
}

impl Walker {
    fn new(trapezoids: usize) -> Self {
        Self {
            stamp: vec![0; trapezoids],
            generation: 0,
            stack: Vec::new(),
        }
    }

    fn begin(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.stamp.fill(0);
            self.generation = 1;
        }
        self.stack.clear();
    }

    /// An id past the map counts as seen: it is never walked.
    fn seen(&self, id: TrapId) -> bool {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| self.stamp.get(i))
            .is_none_or(|&s| s == self.generation)
    }

    fn mark(&mut self, id: TrapId) {
        if let Some(s) = usize::try_from(id.0)
            .ok()
            .and_then(|i| self.stamp.get_mut(i))
        {
            *s = self.generation;
        }
    }
}

/// `std::max` as GWToolbox calls it: `a < b ? b : a` (a NaN `a` wins).
fn cmax(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// `std::min`: `b < a ? b : a`.
fn cmin(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

/// `MathUtil::between`: `x` within `[min, max]` in either order.
fn between(x: f32, min: f32, max: f32) -> bool {
    if min <= max {
        min <= x && x <= max
    } else {
        min >= x && x >= max
    }
}

/// `MathUtil::onSegment`: `q` inside the bounding box of `p` and `r`.
fn on_segment(p: [f32; 2], q: [f32; 2], r: [f32; 2]) -> bool {
    q[0] <= cmax(p[0], r[0])
        && q[0] >= cmin(p[0], r[0])
        && q[1] <= cmax(p[1], r[1])
        && q[1] >= cmin(p[1], r[1])
}

/// `MathUtil::Cross`.
fn cross(l: [f32; 2], r: [f32; 2]) -> f32 {
    l[0] * r[1] - l[1] * r[0]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// GWToolbox's `YB == YT` (exact; a NaN cell is not degenerate).
#[allow(clippy::float_cmp, reason = "GWToolbox's exact zero-height test")]
fn degenerate(t: &Trapezoid) -> bool {
    t.y_bottom == t.y_top
}

fn finite(t: &Trapezoid) -> bool {
    [
        t.x_top_left,
        t.x_top_right,
        t.y_top,
        t.x_bottom_left,
        t.x_bottom_right,
        t.y_bottom,
    ]
    .iter()
    .all(|v| v.is_finite())
}

/// The cell in link slot `slot` of `id`, in `id`'s own plane (GWToolbox's
/// `pt->top_left` etc., which are pointers).
fn link(map: &PathMap, id: TrapId, slot: usize) -> Option<TrapId> {
    let (plane, t) = map.trapezoid(id)?;
    let raw = *t.neighbours.get(slot)?;
    if raw == Trapezoid::NO_NEIGHBOUR {
        return None;
    }
    map.trap_id(plane, raw)
}

/// `GetTrapezoidNeighbours(m = GetMap(layer), start, layer, out)`: appends
/// `start`'s neighbours to `out`, in GWToolbox's order.
fn trapezoid_neighbours(
    map: &PathMap,
    start: TrapId,
    layer: u32,
    w: &mut Walker,
    out: &mut Vec<Neighbour>,
) {
    let Some((_, origin)) = map.trapezoid(start) else {
        return;
    };
    if degenerate(origin) {
        return;
    }
    let o = *origin;
    w.begin();
    w.stack.push(start);
    w.mark(start);
    'explore: while let Some(id) = w.stack.pop() {
        let Some((cell_plane, cell)) = map.trapezoid(id) else {
            continue;
        };
        let cell = *cell;
        for (index, edge) in [
            (cell.portals[0], Edge::Left),
            (cell.portals[1], Edge::Right),
        ] {
            // GWToolbox indexes the walk's plane table (`m`), whatever plane
            // the cell is in.
            let Some((record, Some(pair))) = map.portal(layer, index) else {
                continue;
            };
            // The source-side portal's flag (GWToolbox: the partner's).
            if record.flags & PORTAL_FLAG_SKIP != 0 {
                continue 'explore;
            }
            for other in map.portal_trapezoids(pair) {
                if w.seen(other) {
                    continue;
                }
                let Some((_, t)) = map.trapezoid(other) else {
                    continue;
                };
                if degenerate(t) {
                    if degenerate_overlaps(edge, &o, t) {
                        w.stack.push(other);
                        w.mark(other);
                    }
                } else if portal_touches(edge, &o, t) {
                    out.push(Neighbour {
                        trap: other,
                        layer: u32::from(pair.plane),
                        edge,
                    });
                    w.mark(other);
                }
            }
        }
        for (slot, edge) in [
            (TOP_LEFT, Edge::Top),
            (TOP_RIGHT, Edge::Top),
            (BOTTOM_LEFT, Edge::Bottom),
            (BOTTOM_RIGHT, Edge::Bottom),
        ] {
            let Some(raw) = cell.neighbours.get(slot).copied() else {
                continue;
            };
            if raw == Trapezoid::NO_NEIGHBOUR {
                continue;
            }
            let Some(adj) = map.trap_id(cell_plane, raw) else {
                continue;
            };
            if adj == id || w.seen(adj) {
                continue;
            }
            let Some((_, t)) = map.trapezoid(adj) else {
                continue;
            };
            if degenerate(t) {
                w.stack.push(adj);
            } else {
                // GWToolbox labels these with the walk's layer.
                out.push(Neighbour {
                    trap: adj,
                    layer,
                    edge,
                });
            }
            w.mark(adj);
        }
    }
}

/// A zero-height cell in a portal run is walked through when its x range
/// overlaps the origin's edge on that side (`between`, both ways).
fn degenerate_overlaps(edge: Edge, o: &Trapezoid, t: &Trapezoid) -> bool {
    if edge == Edge::Left {
        between(o.x_top_left, t.x_bottom_left, t.x_bottom_right)
            || between(o.x_top_right, t.x_bottom_left, t.x_bottom_right)
            || between(t.x_bottom_right, o.x_top_left, o.x_top_right)
            || between(t.x_bottom_left, o.x_top_left, o.x_top_right)
    } else {
        between(o.x_bottom_left, t.x_top_left, t.x_top_right)
            || between(o.x_bottom_right, t.x_top_left, t.x_top_right)
            || between(t.x_top_right, o.x_bottom_left, o.x_bottom_right)
            || between(t.x_top_left, o.x_bottom_left, o.x_bottom_right)
    }
}

/// The `onSegment` cross-plane test: a corner of one side edge lies in the
/// other's bounding box. GWToolbox's fourth term repeats its third; it is
/// written once here.
fn portal_touches(edge: Edge, o: &Trapezoid, t: &Trapezoid) -> bool {
    if edge == Edge::Left {
        let (ot, ob) = ([o.x_top_left, o.y_top], [o.x_bottom_left, o.y_bottom]);
        on_segment(ot, [t.x_top_right, t.y_top], ob)
            || on_segment(ot, [t.x_bottom_right, t.y_bottom], ob)
            || on_segment([t.x_top_right, t.y_top], ot, [t.x_bottom_right, t.y_bottom])
    } else {
        let (ot, ob) = ([o.x_top_right, o.y_top], [o.x_bottom_right, o.y_bottom]);
        on_segment(ot, [t.x_top_left, t.y_top], ob)
            || on_segment(ot, [t.x_bottom_left, t.y_bottom], ob)
            || on_segment([t.x_top_left, t.y_top], ot, [t.x_bottom_left, t.y_bottom])
    }
}

/// `isNeighbourOf(pt1, layer, pt2)`: `pt2` is in `pt1`'s list walked with
/// `layer`'s table. A missing `pt1` or a layer past the planes is `false`.
fn is_neighbour_of(
    map: &PathMap,
    pt1: Option<TrapId>,
    layer: u32,
    pt2: TrapId,
    w: &mut Walker,
    scratch: &mut Vec<Neighbour>,
) -> bool {
    scratch.clear();
    let Some(pt1) = pt1 else {
        return false;
    };
    if map.plane(layer).is_none() {
        return false;
    }
    trapezoid_neighbours(map, pt1, layer, w, scratch);
    scratch.iter().any(|n| n.trap == pt2)
}

/// What `linkTrapezoids` decided: the pair's two points and viabilities.
struct Link {
    a: [f32; 2],
    a_viable: bool,
    b: [f32; 2],
    b_viable: bool,
}

/// `linkTrapezoids`, without `createPortalPair`.
///
/// GWToolbox's `x < y || x > y` corner tests are written `x != y`: the
/// finite guard has already refused NaN, the only input on which they differ.
#[allow(
    clippy::too_many_lines,
    reason = "one arm per GWToolbox branch, side by side for review against the source"
)]
#[allow(
    clippy::float_cmp,
    reason = "GWToolbox's exact shared-edge (`YT != YB`) and equal-corner tests"
)]
fn link_trapezoids(
    map: &PathMap,
    pt1_id: TrapId,
    pt1_layer: u32,
    neighbour: Neighbour,
    walker: &mut Walker,
    scratch: &mut Vec<Neighbour>,
) -> Option<Link> {
    let (_, pt1) = map.trapezoid(pt1_id)?;
    let (_, pt2) = map.trapezoid(neighbour.trap)?;
    let (pt1, pt2) = (*pt1, *pt2);
    if !finite(&pt1) || !finite(&pt2) {
        return None;
    }
    let pt2_id = neighbour.trap;
    let pt2_layer = neighbour.layer;
    let mut nb = |cell: TrapId, slot: usize, layer: u32, of: TrapId| {
        is_neighbour_of(map, link(map, cell, slot), layer, of, walker, scratch)
    };
    let has_left = |t: &Trapezoid| t.portals[0] != Trapezoid::NO_PORTAL;
    let has_right = |t: &Trapezoid| t.portals[1] != Trapezoid::NO_PORTAL;
    match neighbour.edge {
        Edge::Top => {
            if pt1.y_top != pt2.y_bottom {
                return None;
            }
            let ax = cmax(pt1.x_top_left, pt2.x_bottom_left);
            let bx = cmin(pt1.x_top_right, pt2.x_bottom_right);
            if (ax - bx).abs() < LINK_TOLERANCE {
                return None;
            }
            let a = [ax, pt1.y_top];
            let b = [bx, pt1.y_top];
            let a_viable = pt1.x_top_left != pt2.x_bottom_left || {
                let dtl = sub([pt2.x_top_left, pt2.y_top], a);
                let dbl = sub([pt1.x_bottom_left, pt1.y_bottom], a);
                let turn = cross(dtl, dbl);
                (turn > LINK_TOLERANCE)
                    || (turn < -LINK_TOLERANCE && (has_left(&pt1) || has_left(&pt2)))
            };
            let b_viable = pt1.x_top_right != pt2.x_bottom_right || {
                let dtr = sub([pt2.x_top_right, pt2.y_top], b);
                let dbr = sub([pt1.x_bottom_right, pt1.y_bottom], b);
                let turn = cross(dtr, dbr);
                (turn < -LINK_TOLERANCE)
                    || (turn > LINK_TOLERANCE && (has_right(&pt1) || has_right(&pt2)))
            };
            Some(Link {
                a,
                a_viable,
                b,
                b_viable,
            })
        }
        Edge::Bottom => {
            if pt1.y_bottom != pt2.y_top {
                return None;
            }
            let ax = cmin(pt1.x_bottom_right, pt2.x_top_right);
            let bx = cmax(pt1.x_bottom_left, pt2.x_top_left);
            if (ax - bx).abs() < LINK_TOLERANCE {
                return None;
            }
            let a = [ax, pt1.y_bottom];
            let b = [bx, pt1.y_bottom];
            let a_viable = pt1.x_bottom_right != pt2.x_top_right || {
                let dtr = sub([pt1.x_top_right, pt1.y_top], a);
                let dbr = sub([pt2.x_bottom_right, pt2.y_bottom], a);
                let turn = cross(dtr, dbr);
                (turn < -LINK_TOLERANCE)
                    || (turn > LINK_TOLERANCE && (has_right(&pt1) || has_right(&pt2)))
            };
            let b_viable = pt1.x_bottom_left != pt2.x_top_left || {
                let dtl = sub([pt1.x_top_left, pt1.y_top], b);
                let dbl = sub([pt2.x_bottom_left, pt2.y_bottom], b);
                let turn = cross(dtl, dbl);
                (turn > LINK_TOLERANCE)
                    || (turn < -LINK_TOLERANCE && (has_left(&pt1) || has_left(&pt2)))
            };
            Some(Link {
                a,
                a_viable,
                b,
                b_viable,
            })
        }
        Edge::Left => {
            if pt1.y_top < pt2.y_bottom || pt1.y_bottom > pt2.y_top {
                return None;
            }
            let a = if pt1.y_bottom <= pt2.y_bottom {
                [pt2.x_bottom_right, pt2.y_bottom]
            } else {
                [pt1.x_bottom_left, pt1.y_bottom]
            };
            let b = if pt1.y_top <= pt2.y_top {
                [pt1.x_top_left, pt1.y_top]
            } else {
                [pt2.x_top_right, pt2.y_top]
            };
            let a_viable = if pt1.y_bottom < pt2.y_bottom {
                !(nb(pt2_id, BOTTOM_LEFT, pt2_layer, pt1_id)
                    || nb(pt2_id, BOTTOM_RIGHT, pt2_layer, pt1_id))
            } else if pt1.y_bottom > pt2.y_bottom {
                !(nb(pt1_id, BOTTOM_LEFT, pt1_layer, pt2_id)
                    || nb(pt1_id, BOTTOM_RIGHT, pt1_layer, pt2_id))
            } else {
                pt1_layer != pt2_layer
            };
            let b_viable = if pt1.y_top < pt2.y_top {
                !(nb(pt1_id, TOP_LEFT, pt1_layer, pt2_id)
                    || nb(pt1_id, TOP_RIGHT, pt1_layer, pt2_id))
            } else if pt1.y_top > pt2.y_top {
                // GWToolbox names pt1's layer for pt2's cells here.
                !(nb(pt2_id, TOP_LEFT, pt1_layer, pt1_id)
                    || nb(pt2_id, TOP_RIGHT, pt1_layer, pt1_id))
            } else {
                pt1_layer != pt2_layer
            };
            Some(Link {
                a,
                a_viable,
                b,
                b_viable,
            })
        }
        Edge::Right => {
            if pt1.y_top < pt2.y_bottom || pt1.y_bottom > pt2.y_top {
                return None;
            }
            let a = if pt1.y_top <= pt2.y_top {
                [pt1.x_top_right, pt1.y_top]
            } else {
                [pt2.x_top_left, pt2.y_top]
            };
            let b = if pt1.y_bottom <= pt2.y_bottom {
                [pt2.x_bottom_left, pt2.y_bottom]
            } else {
                [pt1.x_bottom_right, pt1.y_bottom]
            };
            let a_viable = if pt1.y_top < pt2.y_top {
                !(nb(pt1_id, TOP_LEFT, pt1_layer, pt2_id)
                    || nb(pt1_id, TOP_RIGHT, pt1_layer, pt2_id))
            } else if pt1.y_top > pt2.y_top {
                !(nb(pt2_id, TOP_LEFT, pt2_layer, pt1_id)
                    || nb(pt2_id, TOP_RIGHT, pt2_layer, pt1_id))
            } else {
                pt1_layer != pt2_layer
            };
            let b_viable = if pt1.y_bottom < pt2.y_bottom {
                !(nb(pt2_id, BOTTOM_LEFT, pt2_layer, pt1_id)
                    || nb(pt2_id, BOTTOM_RIGHT, pt2_layer, pt1_id))
            } else if pt1.y_bottom > pt2.y_bottom {
                !(nb(pt1_id, BOTTOM_LEFT, pt1_layer, pt2_id)
                    || nb(pt1_id, BOTTOM_RIGHT, pt1_layer, pt2_id))
            } else {
                pt1_layer != pt2_layer
            };
            Some(Link {
                a,
                a_viable,
                b,
                b_viable,
            })
        }
    }
}

/// The points and portals of one map, as structures of arrays.
///
/// Point `p` and `p + 1` are one pair's two ends; portal `i` (on the first
/// cell's side) and `i + 1` (the second's) are its two sides, with points
/// `[p, p + 1]` and `[p + 1, p]`, as `createPortalPair` numbers them.
#[derive(Clone, Debug, Default)]
pub struct PointSet {
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// One bit per point.
    viable: Vec<u64>,
    /// Per point: the two portals of its pair.
    point_portals: Vec<[u32; 2]>,
    /// Per portal: its start and end point.
    portal_points: Vec<[u32; 2]>,
    /// Per portal: the trapezoid on its side.
    portal_trap: Vec<u32>,
    /// Per portal: that side's layer, as GWToolbox's lists carry it.
    portal_layer: Vec<u16>,
    /// Per portal: the other side.
    portal_other: Vec<u32>,
    /// Trapezoid → portals, CSR: `trap_portal_offsets[t]..[t + 1]` into
    /// `trap_portal_ids`, in creation order (GWToolbox's `pt_portal_map`).
    trap_portal_offsets: Vec<u32>,
    trap_portal_ids: Vec<u32>,
}

impl PointSet {
    /// Builds every pair of `map`, in GWToolbox's order.
    ///
    /// # Errors
    ///
    /// [`MileError::TooManyNeighbours`] past [`NEIGHBOURS_PER_TRAPEZOID`]
    /// per trapezoid; [`MileError::TooManyPoints`] past `u32` ids.
    pub fn build(map: &PathMap) -> Result<Self, MileError> {
        let count = map.trapezoid_count();
        let traps = usize::try_from(count).map_err(|_| MileError::TooManyPoints)?;
        let mut w = Walker::new(traps);

        // GenerateTrapezoidNeighbours, as CSR.
        let cap = traps.saturating_mul(NEIGHBOURS_PER_TRAPEZOID);
        let mut offsets: Vec<usize> = Vec::with_capacity(traps.saturating_add(1));
        let mut lists: Vec<Neighbour> = Vec::new();
        offsets.push(0);
        for id in 0..count {
            let id = TrapId(id);
            if let Some((plane, _)) = map.trapezoid(id) {
                trapezoid_neighbours(map, id, plane, &mut w, &mut lists);
            }
            if lists.len() > cap {
                return Err(MileError::TooManyNeighbours { cap });
            }
            offsets.push(lists.len());
        }
        let list = |id: u32| -> &[Neighbour] {
            let i = usize::try_from(id).unwrap_or(usize::MAX);
            match (offsets.get(i), offsets.get(i.saturating_add(1))) {
                (Some(&s), Some(&e)) => lists.get(s..e).unwrap_or(&[]),
                _ => &[],
            }
        };

        // GeneratePortals: each unordered pair once, at the first cell whose
        // list names the other (GWToolbox's N² `visited` matrix).
        let mut set = Self::default();
        let mut scratch = Vec::new();
        for id in 0..count {
            let Some((layer, _)) = map.trapezoid(TrapId(id)) else {
                continue;
            };
            for &n in list(id) {
                if n.trap.0 < id && list(n.trap.0).iter().any(|m| m.trap.0 == id) {
                    continue;
                }
                if let Some(l) = link_trapezoids(map, TrapId(id), layer, n, &mut w, &mut scratch) {
                    set.push_pair(TrapId(id), layer, n.trap, n.layer, &l)?;
                }
            }
        }
        set.index_traps(traps)?;
        Ok(set)
    }

    /// `createPortalPair`.
    fn push_pair(
        &mut self,
        pt1: TrapId,
        pt1_layer: u32,
        pt2: TrapId,
        pt2_layer: u32,
        l: &Link,
    ) -> Result<(), MileError> {
        let p = u32::try_from(self.xs.len()).map_err(|_| MileError::TooManyPoints)?;
        let id = u32::try_from(self.portal_trap.len()).map_err(|_| MileError::TooManyPoints)?;
        let (p1, id1) = (
            p.checked_add(1).ok_or(MileError::TooManyPoints)?,
            id.checked_add(1).ok_or(MileError::TooManyPoints)?,
        );
        for (pos, viable) in [(l.a, l.a_viable), (l.b, l.b_viable)] {
            let n = self.xs.len();
            self.xs.push(pos[0]);
            self.ys.push(pos[1]);
            self.point_portals.push([id, id1]);
            let word = n.wrapping_shr(6);
            if word >= self.viable.len() {
                self.viable.push(0);
            }
            if viable && let Some(bits) = self.viable.get_mut(word) {
                *bits |= 1_u64.wrapping_shl(u32::try_from(n & 63).unwrap_or(0));
            }
        }
        let layer = |l: u32| u16::try_from(l).unwrap_or(u16::MAX);
        self.portal_points.push([p, p1]);
        self.portal_points.push([p1, p]);
        self.portal_trap.push(pt1.0);
        self.portal_trap.push(pt2.0);
        self.portal_layer.push(layer(pt1_layer));
        self.portal_layer.push(layer(pt2_layer));
        self.portal_other.push(id1);
        self.portal_other.push(id);
        Ok(())
    }

    /// `createSinglePointPortal`: a viable point at `pos` with one
    /// portal paired with itself on trapezoid `trap`, carrying `layer`.
    /// Call [`Self::reindex`] after the last one.
    pub(super) fn push_single(
        &mut self,
        trap: TrapId,
        pos: [f32; 2],
        layer: u16,
    ) -> Result<u32, MileError> {
        let p = u32::try_from(self.xs.len()).map_err(|_| MileError::TooManyPoints)?;
        let id = u32::try_from(self.portal_trap.len()).map_err(|_| MileError::TooManyPoints)?;
        let n = self.xs.len();
        self.xs.push(pos[0]);
        self.ys.push(pos[1]);
        self.point_portals.push([id, id]);
        let word = n.wrapping_shr(6);
        if word >= self.viable.len() {
            self.viable.push(0);
        }
        if let Some(bits) = self.viable.get_mut(word) {
            *bits |= 1_u64.wrapping_shl(u32::try_from(n & 63).unwrap_or(0));
        }
        self.portal_points.push([p, p]);
        self.portal_trap.push(trap.0);
        self.portal_layer.push(layer);
        self.portal_other.push(id);
        Ok(p)
    }

    /// Rebuilds the trapezoid → portals index after [`Self::push_single`]:
    /// a trapezoid's single-point portals follow its pair portals, in
    /// creation order (GWToolbox's `pt_portal_map[..].push_back`).
    pub(super) fn reindex(&mut self, traps: usize) -> Result<(), MileError> {
        self.index_traps(traps)
    }

    /// The trapezoid → portals CSR, by a stable counting sort (portal order
    /// is creation order, as GWToolbox's `push_back`s).
    fn index_traps(&mut self, traps: usize) -> Result<(), MileError> {
        let mut offsets = vec![0_u32; traps.saturating_add(1)];
        for &t in &self.portal_trap {
            let i = usize::try_from(t).unwrap_or(usize::MAX).saturating_add(1);
            if let Some(c) = offsets.get_mut(i) {
                *c = c.checked_add(1).ok_or(MileError::TooManyPoints)?;
            }
        }
        let mut running = 0_u32;
        for o in &mut offsets {
            running = running.checked_add(*o).ok_or(MileError::TooManyPoints)?;
            *o = running;
        }
        let mut fill: Vec<u32> = offsets.clone();
        let mut ids = vec![0_u32; usize::try_from(running).unwrap_or(0)];
        for (portal, &t) in self.portal_trap.iter().enumerate() {
            let i = usize::try_from(t).unwrap_or(usize::MAX);
            let (Some(at), Ok(portal)) = (fill.get_mut(i), u32::try_from(portal)) else {
                continue;
            };
            if let Some(slot) = ids.get_mut(usize::try_from(*at).unwrap_or(usize::MAX)) {
                *slot = portal;
            }
            *at = at.saturating_add(1);
        }
        self.trap_portal_offsets = offsets;
        self.trap_portal_ids = ids;
        Ok(())
    }

    /// How many points.
    pub fn len(&self) -> usize {
        self.xs.len()
    }

    /// Whether the map made no pair.
    pub fn is_empty(&self) -> bool {
        self.xs.is_empty()
    }

    /// How many points are viable (GWToolbox's `viable_points`).
    pub fn viable_count(&self) -> usize {
        self.viable
            .iter()
            .map(|w| usize::try_from(w.count_ones()).unwrap_or(0))
            .sum()
    }

    /// Point `p`'s position.
    pub fn pos(&self, p: u32) -> Option<[f32; 2]> {
        let i = usize::try_from(p).ok()?;
        Some([*self.xs.get(i)?, *self.ys.get(i)?])
    }

    /// Whether point `p` is a corner a shortest path can bend round.
    pub fn is_viable(&self, p: u32) -> bool {
        let Ok(i) = usize::try_from(p) else {
            return false;
        };
        i < self.xs.len()
            && self
                .viable
                .get(i.wrapping_shr(6))
                .is_some_and(|w| w & 1_u64.wrapping_shl(u32::try_from(i & 63).unwrap_or(0)) != 0)
    }

    /// Point `p`'s pair's two portals.
    pub fn point_portals(&self, p: u32) -> Option<[u32; 2]> {
        self.point_portals.get(usize::try_from(p).ok()?).copied()
    }

    /// How many portals (twice the pairs).
    pub fn portal_count(&self) -> usize {
        self.portal_trap.len()
    }

    /// Portal `i`'s start and end point.
    pub fn portal_points(&self, i: u32) -> Option<[u32; 2]> {
        self.portal_points.get(usize::try_from(i).ok()?).copied()
    }

    /// The trapezoid on portal `i`'s side.
    pub fn portal_trap(&self, i: u32) -> Option<TrapId> {
        self.portal_trap
            .get(usize::try_from(i).ok()?)
            .map(|&t| TrapId(t))
    }

    /// Portal `i`'s layer, as GWToolbox's neighbour lists carry it.
    pub fn portal_layer(&self, i: u32) -> Option<u16> {
        self.portal_layer.get(usize::try_from(i).ok()?).copied()
    }

    /// Portal `i`'s other side.
    pub fn portal_other(&self, i: u32) -> Option<u32> {
        self.portal_other.get(usize::try_from(i).ok()?).copied()
    }

    /// The portals on trapezoid `t`, in creation order.
    pub fn trap_portals(&self, t: TrapId) -> &[u32] {
        let i = usize::try_from(t.0).unwrap_or(usize::MAX);
        match (
            self.trap_portal_offsets.get(i),
            self.trap_portal_offsets.get(i.saturating_add(1)),
        ) {
            (Some(&s), Some(&e)) => self
                .trap_portal_ids
                .get(usize::try_from(s).unwrap_or(0)..usize::try_from(e).unwrap_or(0))
                .unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Heap bytes held, by `Vec` capacity.
    pub fn heap_bytes(&self) -> usize {
        fn bytes<T>(v: &Vec<T>) -> usize {
            v.capacity().saturating_mul(size_of::<T>())
        }
        [
            bytes(&self.xs),
            bytes(&self.ys),
            bytes(&self.viable),
            bytes(&self.point_portals),
            bytes(&self.portal_points),
            bytes(&self.portal_trap),
            bytes(&self.portal_layer),
            bytes(&self.portal_other),
            bytes(&self.trap_portal_offsets),
            bytes(&self.trap_portal_ids),
        ]
        .into_iter()
        .fold(0, usize::saturating_add)
    }
}

#[cfg(test)]
mod tests;
