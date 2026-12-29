//! The path map builder: one plane's segments
//! trapezoidated into the trapezoid list and query DAG the client exports
//! (the client's map builder).
//!
//! # Precision
//!
//! Each operation is one IEEE `f64` rounding (Rust `f64`). The vertex snap divides
//! by `0.01`, truncates, converts back and multiplies by `0.01`.
//!
//! # Arenas
//!
//! The client's pointers are indices: trapezoids in creation order (the
//! client appends every new one to its list, so export order = creation
//! order of the live ones), query nodes, and the segment pool (capacity
//! twice the plane's segments, asserted).

use std::cmp::Ordering;
use std::collections::HashMap;

use super::bsp::Bsp;
use super::{PathBloatError, Segment};

mod clean;
mod export;

pub(super) use clean::new_portal;
pub(super) use export::export_plane;

/// The `0.01` tolerance of every `near`/`apart` test.
const NEAR: f64 = 0.01;
/// The vertex snap grid.
const SNAP: f64 = 0.01;
/// The nudge along a segment before locating its ends.
const NUDGE: f64 = 0.1;
/// The 32-bit integer range; outside it the client's result is `i32::MIN`.
const I32_SPAN: f64 = 2_147_483_648.0;
/// The segment pool holds this many segments per input segment.
const POOL_PER_SEGMENT: usize = 2;
/// Node flag: reached by the flood (the trapezoid mark).
const FLAG_FLOODED: u8 = 0x01;
/// Node flag: removable (the query-node mark).
const FLAG_REMOVABLE: u8 = 0x02;
/// Node flag: visited by the sliver prune.
const FLAG_PRUNE_VISIT: u8 = 0x04;
/// Node flag: visited by the export walk.
const FLAG_EXPORT_VISIT: u8 = 0x08;
/// Node flag: visited by the marked-node prune.
const FLAG_REMOVAL_VISIT: u8 = 0x10;

/// `|a − b| <= 0.01`; a NaN is apart.
pub(super) fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= NEAR
}

/// A trapezoid.
#[derive(Clone, Copy, Debug)]
pub(super) struct Trap {
    /// The neighbours sharing the top edge, left and right.
    pub up: [Option<usize>; 2],
    /// Below, left and right.
    pub lo: [Option<usize>; 2],
    /// Set by the portal connect.
    pub left_portal: u16,
    pub right_portal: u16,
    /// Pool segments.
    pub left: Option<usize>,
    pub right: Option<usize>,
    /// The top edge's `x`, left and right.
    pub top_x: [f64; 2],
    pub top: [f64; 2],
    /// The bottom edge's `x`, left and right.
    pub bot_x: [f64; 2],
    pub bottom: [f64; 2],
    pub sink: usize,
    pub alive: bool,
    /// The export index.
    pub export: u32,
}

impl Trap {
    const EMPTY: Self = Self {
        up: [None; 2],
        lo: [None; 2],
        left_portal: super::NO_PORTAL,
        right_portal: super::NO_PORTAL,
        left: None,
        right: None,
        top_x: [f64::NEG_INFINITY, f64::INFINITY],
        top: [f64::INFINITY; 2],
        bot_x: [f64::NEG_INFINITY, f64::INFINITY],
        bottom: [f64::NEG_INFINITY; 2],
        sink: 0,
        alive: true,
        export: 0,
    };
}

/// A query node's role.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    /// Split by a segment: `left`, `right`.
    X {
        seg: Segment,
        left: Option<usize>,
        right: Option<usize>,
    },
    /// Split at a point: `above`, `below`.
    Y {
        p: [f64; 2],
        above: Option<usize>,
        below: Option<usize>,
    },
    /// A leaf.
    Sink { trap: usize },
}

/// A query node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    pub kind: Kind,
    pub flags: u8,
    /// The typed export index.
    pub index: u32,
    pub alive: bool,
}

/// A portal of this plane.
#[derive(Clone, Debug, Default)]
pub(super) struct Portal {
    pub target: u16,
    pub id: u16,
    pub side: u8,
    /// Per side: trapezoids collected (prepended), then the validated run.
    pub lists: [Vec<usize>; 2],
    pub n: [u32; 2],
    pub start: [u32; 2],
}

/// The cross-plane portal extents (the build state), keyed `map << 16 | id`;
/// the first record of a key is the one found.
#[derive(Default)]
pub(super) struct BuildState {
    records: HashMap<u32, PortalExtent>,
}

/// One plane's extent of a portal.
#[derive(Clone, Copy, Debug)]
pub(super) struct PortalExtent {
    pub top: [f64; 2],
    pub bottom: [f64; 2],
}

/// The vertex cache: snapped keys in first-insertion order.
#[derive(Default)]
pub(super) struct Vertices {
    pub list: Vec<[f64; 2]>,
    index: HashMap<(u64, u64), u32>,
}

/// The vertex set: each coordinate divided by `0.01`,
/// truncated, times `0.01`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client's truncation to a 32-bit integer"
)]
pub(super) fn snap(p: [f64; 2]) -> [f64; 2] {
    p.map(|v| {
        let q = v / SNAP;
        let i = if q.is_finite() && q.abs() < I32_SPAN {
            q as i32
        } else {
            i32::MIN
        };
        f64::from(i) * SNAP
    })
}

impl Vertices {
    fn key(p: [f64; 2]) -> (u64, u64) {
        (p[0].to_bits(), p[1].to_bits())
    }

    /// Added if missing.
    pub(super) fn add(&mut self, p: [f64; 2]) {
        let k = snap(p);
        let len = u32::try_from(self.list.len()).unwrap_or(u32::MAX);
        if let std::collections::hash_map::Entry::Vacant(e) = self.index.entry(Self::key(k)) {
            e.insert(len);
            self.list.push(k);
        }
    }

    /// The export index of `p`'s snapped key.
    pub(super) fn find(&self, p: [f64; 2]) -> Option<u32> {
        self.index.get(&Self::key(snap(p))).copied()
    }
}

/// One step of the left/right split create: the old trapezoid and its two halves.
#[derive(Clone, Copy, Debug)]
struct SplitDef {
    t: usize,
    l: usize,
    r: usize,
}

/// One plane's builder.
pub(super) struct Builder<'s> {
    pub map: u16,
    pub state: &'s mut BuildState,
    pub segs: Vec<Segment>,
    pool_cap: usize,
    pub traps: Vec<Trap>,
    pub nodes: Vec<Node>,
    pub root: usize,
    pub verts: Vertices,
    defs: Vec<SplitDef>,
    pub floods: Vec<[f64; 2]>,
    pub portals: Vec<Portal>,
    pub portal_traps: Vec<usize>,
    pub failed: bool,
}

/// `normalise(a, b)` after a replacement.
fn normalise(pair: &mut [Option<usize>; 2]) {
    if pair[0].is_none() && pair[1].is_some() {
        pair[0] = pair[1];
        pair[1] = None;
    } else if pair[0] == pair[1] {
        pair[1] = None;
    }
}

/// `pair` with `from` replaced by `to`, normalised.
fn replace(pair: &mut [Option<usize>; 2], from: usize, to: Option<usize>) {
    for slot in pair.iter_mut() {
        if *slot == Some(from) {
            *slot = to;
        }
    }
    normalise(pair);
}

#[allow(clippy::float_cmp, reason = "the client's exact double compares")]
fn same(a: [f64; 2], b: [f64; 2]) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

/// The segment's `x` at height `y`; a horizontal segment is a client assertion.
#[allow(clippy::float_cmp, reason = "the client's exact double compares")]
pub(super) fn x_at_y(s: &Segment, y: f64) -> Result<f64, PathBloatError> {
    if s.d[1] == 0.0 {
        return Err(PathBloatError::Build {
            reason: "a horizontal segment has no x at a height",
        });
    }
    Ok(if y == s.a[1] {
        s.a[0]
    } else if s.b[1] == y {
        s.b[0]
    } else {
        (y - s.a[1]) / s.d[1] * s.d[0] + s.a[0]
    })
}

/// The side helper: `(p.y − s.Ay)·dx − (p.x − s.Ax)·dy`.
fn side(p: [f64; 2], s: &Segment) -> f64 {
    (p[1] - s.a[1]) * s.d[0] - (p[0] - s.a[0]) * s.d[1]
}

impl<'s> Builder<'s> {
    /// The map builder's constructor and the segment build's root.
    pub(super) fn new(map: u16, state: &'s mut BuildState, segments: usize) -> Self {
        let mut b = Self {
            map,
            state,
            segs: Vec::new(),
            pool_cap: segments.saturating_mul(POOL_PER_SEGMENT),
            traps: Vec::new(),
            nodes: Vec::new(),
            root: 0,
            verts: Vertices::default(),
            defs: Vec::new(),
            floods: Vec::new(),
            portals: Vec::new(),
            portal_traps: Vec::new(),
            failed: false,
        };
        let t = b.new_trap();
        b.root = b.new_sink(t);
        b
    }

    pub(super) fn trap(&self, t: usize) -> Result<&Trap, PathBloatError> {
        self.traps.get(t).ok_or(PathBloatError::Build {
            reason: "a trapezoid link is broken",
        })
    }

    pub(super) fn trap_mut(&mut self, t: usize) -> Result<&mut Trap, PathBloatError> {
        self.traps.get_mut(t).ok_or(PathBloatError::Build {
            reason: "a trapezoid link is broken",
        })
    }

    pub(super) fn seg(&self, s: usize) -> Result<&Segment, PathBloatError> {
        self.segs.get(s).ok_or(PathBloatError::Build {
            reason: "a segment link is broken",
        })
    }

    /// The trapezoid allocation: appended to the list.
    fn new_trap(&mut self) -> usize {
        let at = self.traps.len();
        self.traps.push(Trap::EMPTY);
        at
    }

    /// A new sink node for `t`.
    fn new_sink(&mut self, t: usize) -> usize {
        let n = self.nodes.len();
        self.nodes.push(Node {
            kind: Kind::Sink { trap: t },
            flags: 0,
            index: 0,
            alive: true,
        });
        if let Some(trap) = self.traps.get_mut(t) {
            trap.sink = n;
        }
        n
    }

    /// The trapezoid free.
    pub(super) fn delete_trap(&mut self, t: usize) {
        if let Some(trap) = self.traps.get_mut(t) {
            trap.alive = false;
        }
    }

    /// The trapezoid bounds.
    fn bounds(
        &mut self,
        t: usize,
        l: Option<usize>,
        r: Option<usize>,
        top: [f64; 2],
        bottom: [f64; 2],
    ) -> Result<(), PathBloatError> {
        let at = |b: &Self, s: Option<usize>, inf: f64| -> Result<[f64; 2], PathBloatError> {
            let Some(s) = s else {
                return Ok([inf, inf]);
            };
            let seg = *b.seg(s)?;
            if near(seg.b[1], seg.a[1]) {
                Ok([top[0], bottom[0]])
            } else {
                Ok([x_at_y(&seg, top[1])?, x_at_y(&seg, bottom[1])?])
            }
        };
        let [txl, bxl] = at(self, l, f64::NEG_INFINITY)?;
        let [txr, bxr] = at(self, r, f64::INFINITY)?;
        let trap = self.trap_mut(t)?;
        trap.left = l;
        trap.right = r;
        trap.top_x = [txl, txr];
        trap.bot_x = [bxl, bxr];
        trap.top = top;
        trap.bottom = bottom;
        Ok(())
    }

    /// The locate: the trapezoid under `p`, or `None` where a
    /// pruned pointer ends the walk.
    #[allow(clippy::float_cmp, reason = "the client's exact double compares")]
    pub(super) fn locate(&self, p: [f64; 2]) -> Result<Option<usize>, PathBloatError> {
        let mut at = Some(self.root);
        while let Some(n) = at {
            let node = self.nodes.get(n).ok_or(PathBloatError::Build {
                reason: "a query node is missing",
            })?;
            at = match node.kind {
                Kind::Sink { trap } => return Ok(Some(trap)),
                Kind::Y { p: q, above, below } => {
                    // Below iff under the point, or level and left of it
                    // (`q.x > p.x`, or unordered).
                    let left_of = q[0]
                        .partial_cmp(&p[0])
                        .is_none_or(|o| o == Ordering::Greater);
                    if p[1] <= q[1] && (p[1] < q[1] || left_of) {
                        below
                    } else {
                        above
                    }
                }
                Kind::X { seg, left, right } => {
                    if 0.0 < side(p, &seg) {
                        right
                    } else {
                        left
                    }
                }
            };
        }
        Ok(None)
    }

    /// The segment-intersects-trapezoid-top test.
    fn crosses_top(&self, g: &Segment, t: usize) -> Result<bool, PathBloatError> {
        let tr = *self.trap(t)?;
        let ty = tr.top[1];
        if NEAR >= (g.b[1] - g.a[1]).abs() {
            return Ok(false);
        }
        if near(g.b[1], ty) {
            if tr.top[0] <= g.b[0] {
                return Ok(false);
            }
        } else if g.a[1] < ty {
            return Ok(false);
        }
        if near(g.a[1], ty) {
            if tr.top[0] >= g.a[0] {
                return Ok(false);
            }
        } else if ty < g.b[1] {
            return Ok(false);
        }
        let x = x_at_y(g, ty)?;
        if tr.top_x[1] < x && !near(x, tr.top_x[1]) {
            return Ok(false);
        }
        Ok(if tr.top_x[0] > x {
            near(x, tr.top_x[0])
        } else {
            true
        })
    }

    /// The segment-intersects-trapezoid-bottom test.
    fn crosses_bottom(&self, g: &Segment, t: usize) -> Result<bool, PathBloatError> {
        let tr = *self.trap(t)?;
        let by = tr.bottom[1];
        if NEAR >= (g.b[1] - g.a[1]).abs() {
            return Ok(false);
        }
        if near(g.a[1], by) {
            if tr.bottom[0] >= g.a[0] {
                return Ok(false);
            }
        } else if by > g.a[1] {
            return Ok(false);
        }
        if near(g.b[1], by) {
            if tr.bottom[0] <= g.b[0] {
                return Ok(false);
            }
        } else if by < g.b[1] {
            return Ok(false);
        }
        let x = x_at_y(g, by)?;
        if tr.bot_x[1] < x && !near(x, tr.bot_x[1]) {
            return Ok(false);
        }
        Ok(if tr.bot_x[0] > x {
            near(x, tr.bot_x[0])
        } else {
            true
        })
    }

    /// The segment-intersects-trapezoid-interior test: `g.A` inside `t`.
    fn contains_start(&self, t: usize, g: &Segment) -> Result<bool, PathBloatError> {
        let tr = *self.trap(t)?;
        let [ax, ay] = g.a;
        if ay >= tr.top[1] {
            return Ok(false);
        }
        if near(ay, tr.bottom[1]) {
            if tr.bottom[0] > ax {
                return Ok(false);
            }
        } else if tr.bottom[1] > ay {
            return Ok(false);
        }
        if let Some(l) = tr.left
            && side(g.a, self.seg(l)?) < 0.0
        {
            return Ok(false);
        }
        if let Some(r) = tr.right
            && 0.0 < side(g.a, self.seg(r)?)
        {
            return Ok(false);
        }
        Ok(true)
    }

    /// Whether `g` continues into `n` by any of the three tests, in the
    /// order a single neighbour is tried.
    fn enters(&self, g: &Segment, n: usize) -> Result<bool, PathBloatError> {
        Ok(self.crosses_top(g, n)? || self.crosses_bottom(g, n)? || self.contains_start(n, g)?)
    }

    /// The segment-start find.
    fn find_start(&self, g: &Segment) -> Result<usize, PathBloatError> {
        let probe = [g.d[0] * NUDGE + g.a[0], g.d[1] * NUDGE + g.a[1]];
        let mut t = self.locate(probe)?.ok_or(PathBloatError::Build {
            reason: "no trapezoid under a segment's start",
        })?;
        loop {
            let tr = *self.trap(t)?;
            let n = match (tr.up[0], tr.up[1]) {
                (Some(l), None) => {
                    if !self.enters(g, l)? {
                        break;
                    }
                    l
                }
                (None, _) => break,
                (Some(l), Some(r)) => {
                    if self.crosses_bottom(g, l)? {
                        l
                    } else if self.crosses_bottom(g, r)? {
                        r
                    } else if self.crosses_top(g, l)? {
                        l
                    } else if self.crosses_top(g, r)? {
                        r
                    } else if self.contains_start(l, g)? {
                        l
                    } else if self.contains_start(r, g)? {
                        r
                    } else {
                        break;
                    }
                }
            };
            let nb = self.trap(n)?.bottom;
            let above = if near(nb[1], g.a[1]) {
                nb[0] >= g.a[0]
            } else {
                g.a[1] < nb[1]
            };
            if above {
                break;
            }
            t = n;
        }
        Ok(t)
    }

    /// The segment-end find: the walk down, tests in the opposite
    /// order.
    fn find_end(&self, g: &Segment) -> Result<usize, PathBloatError> {
        let probe = [g.b[0] - g.d[0] * NUDGE, g.b[1] - g.d[1] * NUDGE];
        let mut t = self.locate(probe)?.ok_or(PathBloatError::Build {
            reason: "no trapezoid under a segment's end",
        })?;
        loop {
            let tr = *self.trap(t)?;
            let n = match (tr.lo[0], tr.lo[1]) {
                (Some(l), None) => {
                    if !self.enters(g, l)? {
                        break;
                    }
                    l
                }
                (None, _) => break,
                (Some(l), Some(r)) => {
                    if self.crosses_top(g, l)? {
                        l
                    } else if self.crosses_top(g, r)? {
                        r
                    } else if self.crosses_bottom(g, l)? {
                        l
                    } else if self.crosses_bottom(g, r)? {
                        r
                    } else if self.contains_start(l, g)? {
                        l
                    } else if self.contains_start(r, g)? {
                        r
                    } else {
                        break;
                    }
                }
            };
            let nt = self.trap(n)?.top;
            let below = if near(nt[1], g.b[1]) {
                nt[0] <= g.b[0]
            } else {
                nt[1] < g.b[1]
            };
            if below {
                break;
            }
            t = n;
        }
        Ok(t)
    }

    /// The trapezoid split: `t` cut at `p`'s height into an upper
    /// and a lower trapezoid; its sink becomes a Y node. Returns the upper.
    pub(super) fn split(&mut self, p: [f64; 2], t: usize) -> Result<usize, PathBloatError> {
        let old = *self.trap(t)?;
        let u = self.new_trap();
        let d = self.new_trap();
        self.bounds(u, old.left, old.right, old.top, p)?;
        self.bounds(d, old.left, old.right, p, old.bottom)?;
        {
            let tu = self.trap_mut(u)?;
            tu.up = old.up;
            tu.lo = [Some(d), None];
        }
        {
            let td = self.trap_mut(d)?;
            td.up = [Some(u), None];
            td.lo = old.lo;
        }
        for n in old.up.into_iter().flatten() {
            let nt = self.trap_mut(n)?;
            replace(&mut nt.lo, t, Some(u));
        }
        for n in old.lo.into_iter().flatten() {
            let nt = self.trap_mut(n)?;
            replace(&mut nt.up, t, Some(d));
        }
        let su = self.new_sink(u);
        let sd = self.new_sink(d);
        self.delete_trap(t);
        let node = self.nodes.get_mut(old.sink).ok_or(PathBloatError::Build {
            reason: "a split trapezoid has no sink node",
        })?;
        node.kind = Kind::Y {
            p,
            above: Some(su),
            below: Some(sd),
        };
        Ok(u)
    }

    /// The segment add.
    fn add_segment(&mut self, bsp: &mut Bsp, seg: &Segment) -> Result<(), PathBloatError> {
        let Some((trimmed, list)) = bsp.insert(seg) else {
            return Ok(());
        };
        let pts: Vec<[f64; 2]> = list
            .iter()
            .map(|e| [e.t * seg.d[0] + seg.a[0], e.t * seg.d[1] + seg.a[1]])
            .collect();
        for (split, &at) in list.iter().zip(&pts) {
            if split.vertex {
                self.verts.add(at);
            }
        }
        for pair in pts.windows(2) {
            let (Some(&from), Some(&to)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            if self.segs.len() >= self.pool_cap {
                return Err(PathBloatError::Build {
                    reason: "too many split segments",
                });
            }
            let g = Segment {
                a: from,
                b: to,
                d: [to[0] - from[0], to[1] - from[1]],
                map: trimmed.map,
                portal: trimmed.portal,
            };
            let gi = self.segs.len();
            self.segs.push(g);
            let start = self.find_start(&g)?;
            if !same(g.a, self.trap(start)?.top) {
                self.split(g.a, start)?;
            }
            let mut end = self.find_end(&g)?;
            if !same(g.b, self.trap(end)?.bottom) {
                end = self.split(g.b, end)?;
            }
            self.create_splits(&trimmed, &g, end)?;
            self.process_splits(gi)?;
            self.merge_splits(&trimmed)?;
        }
        Ok(())
    }

    /// The left/right split create: from `e` up through every
    /// trapezoid the segment crosses, each with a new left and right half.
    fn create_splits(
        &mut self,
        trimmed: &Segment,
        g: &Segment,
        end: usize,
    ) -> Result<(), PathBloatError> {
        self.defs.clear();
        let mut next = Some(end);
        while let Some(at) = next {
            let left = self.new_trap();
            let right = self.new_trap();
            self.defs.push(SplitDef {
                t: at,
                l: left,
                r: right,
            });
            let top = self.trap(at)?.top;
            if near(g.a[1], top[1]) && g.a[0] <= top[0] {
                return Ok(());
            }
            let up = self.trap(at)?.up;
            let upl = up[0].ok_or(PathBloatError::Build {
                reason: "a split trapezoid has no upper neighbour",
            })?;
            next = if self.crosses_bottom(trimmed, upl)? {
                Some(upl)
            } else {
                up[1]
            };
        }
        Ok(())
    }

    /// The left/right split process: the halves' bounds, sinks and
    /// neighbours.
    fn process_splits(&mut self, g: usize) -> Result<(), PathBloatError> {
        let defs = self.defs.clone();
        let last = defs.len().saturating_sub(1);
        for (i, def) in defs.iter().enumerate() {
            let SplitDef { t, l, r } = *def;
            let old = *self.trap(t)?;
            self.bounds(l, old.left, Some(g), old.top, old.bottom)?;
            self.bounds(r, Some(g), old.right, old.top, old.bottom)?;
            self.new_sink(l);
            self.new_sink(r);
            if i == last {
                self.top_fixup(t, l, r)?;
            } else {
                let next = defs
                    .get(i.saturating_add(1))
                    .copied()
                    .ok_or(PathBloatError::Build {
                        reason: "a split has no next trapezoid",
                    })?;
                if old.up[0] == Some(next.t) {
                    self.trap_mut(l)?.up = [Some(next.l), None];
                    self.trap_mut(r)?.up = [Some(next.r), old.up[1]];
                    if let Some(n) = old.up[1] {
                        self.trap_mut(n)?.lo[0] = Some(r);
                    }
                } else {
                    if old.up[1] != Some(next.t) {
                        return Err(PathBloatError::Build {
                            reason: "split trapezoids are not neighbours",
                        });
                    }
                    self.trap_mut(l)?.up = [old.up[0], Some(next.l)];
                    self.trap_mut(r)?.up = [Some(next.r), None];
                    if let Some(n) = old.up[0] {
                        self.trap_mut(n)?.lo[0] = Some(l);
                    }
                }
            }
            if i == 0 {
                self.bottom_fixup(t, l, r)?;
            } else {
                let prev = defs
                    .get(i.wrapping_sub(1))
                    .copied()
                    .ok_or(PathBloatError::Build {
                        reason: "a split has no previous trapezoid",
                    })?;
                if old.lo[0] == Some(prev.t) {
                    self.trap_mut(l)?.lo = [Some(prev.l), None];
                    self.trap_mut(r)?.lo = [Some(prev.r), old.lo[1]];
                    if let Some(n) = old.lo[1] {
                        self.trap_mut(n)?.up[0] = Some(r);
                    }
                } else {
                    if old.lo[1] != Some(prev.t) {
                        return Err(PathBloatError::Build {
                            reason: "split trapezoids are not neighbours",
                        });
                    }
                    self.trap_mut(l)?.lo = [old.lo[0], Some(prev.l)];
                    self.trap_mut(r)?.lo = [Some(prev.r), None];
                    if let Some(n) = old.lo[0] {
                        self.trap_mut(n)?.up[0] = Some(l);
                    }
                }
            }
        }
        Ok(())
    }

    /// The top fix-up of the last split: which halves inherit
    /// `t`'s upper neighbours, by whether each half's top is degenerate.
    fn top_fixup(&mut self, t: usize, l: usize, r: usize) -> Result<(), PathBloatError> {
        let old = *self.trap(t)?;
        let lx = self.trap(l)?.top_x;
        let rx = self.trap(r)?.top_x;
        let l0 = near(lx[0], lx[1]);
        let r0 = near(rx[0], rx[1]);
        let (lu, ru) = match (l0, r0) {
            (true, true) => ([None, None], [None, None]),
            (true, false) => ([None, None], [old.up[0], old.up[1]]),
            (false, true) => ([old.up[0], old.up[1]], [None, None]),
            (false, false) => ([old.up[0], None], [old.up[1].or(old.up[0]), None]),
        };
        self.trap_mut(l)?.up = lu;
        self.trap_mut(r)?.up = ru;
        let r_or_none = if r0 { None } else { Some(r) };
        if old.up[1].is_none() {
            if let Some(u) = old.up[0] {
                let un = *self.trap(u)?;
                if un.lo[0].is_none() {
                    return Err(PathBloatError::Build {
                        reason: "an upper neighbour has no lower link",
                    });
                }
                if un.lo[1].is_none() {
                    if un.lo[0] != Some(t) {
                        return Err(PathBloatError::Build {
                            reason: "an upper neighbour does not link back",
                        });
                    }
                    if l0 {
                        self.trap_mut(u)?.lo = [r_or_none, None];
                        return Ok(());
                    }
                    self.trap_mut(u)?.lo[0] = Some(l);
                } else if un.lo[0] == Some(t) {
                    let ut = self.trap_mut(u)?;
                    if l0 {
                        ut.lo = [un.lo[1], None];
                    } else {
                        ut.lo[0] = Some(l);
                    }
                    return Ok(());
                } else if un.lo[1] != Some(t) {
                    return Err(PathBloatError::Build {
                        reason: "an upper neighbour does not link back",
                    });
                }
                self.trap_mut(u)?.lo[1] = r_or_none;
            }
        } else {
            for (half, ups) in [(l, lu), (r, ru)] {
                for n in ups.into_iter().flatten() {
                    self.trap_mut(n)?.lo[0] = Some(half);
                }
            }
        }
        Ok(())
    }

    /// The bottom fix-up of the first split.
    fn bottom_fixup(&mut self, t: usize, l: usize, r: usize) -> Result<(), PathBloatError> {
        let old = *self.trap(t)?;
        let lx = self.trap(l)?.bot_x;
        let rx = self.trap(r)?.bot_x;
        let l0 = near(lx[0], lx[1]);
        let r0 = near(rx[0], rx[1]);
        let (ll, rl) = match (l0, r0) {
            (true, true) => ([None, None], [None, None]),
            (true, false) => ([None, None], [old.lo[0], old.lo[1]]),
            (false, true) => ([old.lo[0], old.lo[1]], [None, None]),
            (false, false) => ([old.lo[0], None], [old.lo[1].or(old.lo[0]), None]),
        };
        self.trap_mut(l)?.lo = ll;
        self.trap_mut(r)?.lo = rl;
        let r_or_none = if r0 { None } else { Some(r) };
        if old.lo[1].is_none() {
            if let Some(d) = old.lo[0] {
                let dn = *self.trap(d)?;
                if dn.up[0].is_none() {
                    return Err(PathBloatError::Build {
                        reason: "a lower neighbour has no upper link",
                    });
                }
                if dn.up[1].is_none() {
                    if l0 {
                        self.trap_mut(d)?.up = [r_or_none, None];
                        return Ok(());
                    }
                    self.trap_mut(d)?.up[0] = Some(l);
                } else if dn.up[0] == Some(t) {
                    let dt = self.trap_mut(d)?;
                    if l0 {
                        dt.up = [dn.up[1], None];
                    } else {
                        dt.up[0] = Some(l);
                    }
                    return Ok(());
                } else if dn.up[1] != Some(t) {
                    return Err(PathBloatError::Build {
                        reason: "a lower neighbour does not link back",
                    });
                }
                self.trap_mut(d)?.up[1] = r_or_none;
            }
        } else {
            for (half, los) in [(l, ll), (r, rl)] {
                for n in los.into_iter().flatten() {
                    self.trap_mut(n)?.up[0] = Some(half);
                }
            }
        }
        Ok(())
    }

    /// The left/right split merge: every crossed trapezoid's sink
    /// becomes an X node; vertically adjacent halves bounded by the same
    /// segments merge.
    fn merge_splits(&mut self, tr: &Segment) -> Result<(), PathBloatError> {
        let defs = self.defs.clone();
        let first = defs.first().copied().ok_or(PathBloatError::Build {
            reason: "there is no split to merge",
        })?;
        let (mut l, mut r) = (first.l, first.r);
        for (i, def) in defs.iter().enumerate() {
            let node = self.trap(def.t)?.sink;
            self.delete_trap(def.t);
            let (ls, rs) = (self.trap(l)?.sink, self.trap(r)?.sink);
            let n = self.nodes.get_mut(node).ok_or(PathBloatError::Build {
                reason: "a split trapezoid has no sink node",
            })?;
            n.kind = Kind::X {
                seg: *tr,
                left: Some(ls),
                right: Some(rs),
            };
            let Some(next) = defs.get(i.saturating_add(1)) else {
                return Ok(());
            };
            let (lt, nl) = (*self.trap(l)?, *self.trap(next.l)?);
            if lt.left == nl.left && lt.right == nl.right {
                self.merge_traps(l, next.l)?;
            } else {
                l = next.l;
            }
            let (rt, nr) = (*self.trap(r)?, *self.trap(next.r)?);
            if rt.left == nr.left && rt.right == nr.right {
                self.merge_traps(r, next.r)?;
            } else {
                r = next.r;
            }
        }
        Ok(())
    }

    /// The trapezoid merge: `drop` folded into `keep` from above.
    fn merge_traps(&mut self, keep: usize, drop: usize) -> Result<(), PathBloatError> {
        let d = *self.trap(drop)?;
        {
            let k = self.trap_mut(keep)?;
            k.up = d.up;
            k.top_x = d.top_x;
            k.top = d.top;
        }
        for n in d.up.into_iter().flatten() {
            let nt = self.trap_mut(n)?;
            replace(&mut nt.lo, drop, Some(keep));
        }
        if let Some(node) = self.nodes.get_mut(d.sink) {
            node.alive = false;
        }
        self.delete_trap(drop);
        Ok(())
    }

    /// The segment build: every segment of the plane, in order.
    pub(super) fn build_segments(&mut self, segs: &[Segment]) -> Result<(), PathBloatError> {
        let mut bsp = Bsp::default();
        for s in segs {
            self.add_segment(&mut bsp, s)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
