//! The visibility graph over [`PointSet`]'s viable points.
//!
//! GWToolbox's `VisGraphWorker` per source point, then its symmetrise pass:
//!
//! - **Seeds** (`SeedVisibilityFromPoint`): every portal of the source's two
//!   cells, funnel = the portal's own ends, empty blocked set.
//! - **DFS**: pop, roll the portal-visited set back to the node's checkpoint,
//!   skip a visited portal; a portal on a non-zero layer adds that layer to
//!   the blocked set; cull when the portal lies outside the funnel
//!   ([`FUNNEL_TOLERANCE`]); each end inside the funnel's side is an edge if
//!   viable and new, and narrows that side; then, at most
//!   [`BuildLimits::expand_cap`] times per far-side portal per source, push
//!   every unvisited portal of the far cell.
//! - **Caps** ([`BuildLimits`]): the stack ([`OPEN_CAPACITY`]), the pops
//!   (`while (sp && --cnt)`: [`POPS_PER_SOURCE`] − 1 pops at most) and the
//!   expansions ([`EXPAND_CAP`]). Kept for parity
//! - **Symmetrise**: for each source in order, each of its own edges `a → b`
//!   whose row `b` lacks `a` is appended to row `b` with `a → b`'s length and
//!   blocked set. A row is its own edges in DFS order, then the appended ones
//!   by source order — GWToolbox's rows exactly.
//!
//! Eden's layout and threading: rows are CSR
//! (`edge_off`/`edge_to`/`edge_len`/`edge_set`, 10 bytes per directed edge);
//! blocked sets are interned once per graph ([`SetId`]); sources are taken in
//! batches of [`BATCH`] by work-stealing workers and each row is placed by
//! point id, so the graph does not depend on the thread count. Set ids are
//! numbered by first use in point order, also thread-independent.
//!
//! Teleporters ([`MileGraph::build_with`]) join in GWToolbox's two steps
//! (`BuildFullGraph` :2354–2357): **before** the DFS, each enter and exit is
//! a viable point with a self-paired portal linked into its trapezoid
//! (`createSinglePointPortal` :1837), so those points are DFS sources and
//! targets and other sources' funnels pass through them; **after** the
//! symmetrise pass, the 0.01× links are appended to the rows (:2317–2328),
//! so a row may then name a target twice.
//!
//! **Allocation.** Per worker: at most `open_capacity` 28-byte stack nodes,
//! one stamp per portal (×3) and per point, and at most `pops_per_source`
//! blocked-set pool entries of `ceil(planes / 64)` words. Rows: at most one
//! edge per viable target per source (`VisitedPoints`), 10 bytes each, and
//! the symmetrise pass at most doubles them.
//!
//! Source: GWToolbox++ `Pathing.cpp` (`origin/dev` `9f86760fe`): `VisGraphWorker` (:2086),
//! `process_portal`/`SeedVisibilityFromPoint` (:1766–1835), `GenerateVisGraph` (:2231),
//! `VisitedState` (:1053), constants (:31–34).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::{PathMap, TrapId};

use super::teleports::{Link, Teleport, add_teleport_points};
use super::{MileError, PointSet};

/// GWToolbox's `OPEN_CAPACITY`: the DFS stack.
pub const OPEN_CAPACITY: usize = 2_000;

/// GWToolbox's `PATHING_COUNT`.
pub const POPS_PER_SOURCE: u32 = 20_000;

/// GWToolbox's `PATHING_PORTAL_EXPAND_CAP`.
pub const EXPAND_CAP: u16 = 8;

/// The funnel's cross-product tolerance in `VisGraphWorker`.
pub const FUNNEL_TOLERANCE: f32 = 1.0;

/// Sources per work-stealing batch.
pub const BATCH: usize = 64;

/// Workers when the machine does not say (GWToolbox's cap).
pub const MAX_THREADS: usize = 8;

/// An index into [`MileGraph`]'s blocked-plane sets.
pub type SetId = u16;

/// The DFS caps and the worker count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildLimits {
    /// The DFS stack ([`OPEN_CAPACITY`]).
    pub open_capacity: usize,
    /// `PATHING_COUNT` ([`POPS_PER_SOURCE`]).
    pub pops_per_source: u32,
    /// Expansions per far-side portal per source ([`EXPAND_CAP`]).
    pub expand_cap: u16,
    /// Worker threads.
    pub threads: NonZeroUsize,
}

impl Default for BuildLimits {
    /// GWToolbox's caps; `min(available_parallelism, 8)` workers.
    fn default() -> Self {
        let threads = std::thread::available_parallelism()
            .map_or(1, NonZeroUsize::get)
            .min(MAX_THREADS);
        Self {
            open_capacity: OPEN_CAPACITY,
            pops_per_source: POPS_PER_SOURCE,
            expand_cap: EXPAND_CAP,
            threads: NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// Deterministic work counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildStats {
    /// Viable sources searched.
    pub sources: u64,
    /// DFS pops that passed the visited test, summed over sources.
    pub pops: u64,
    /// Edges the DFS found (before the symmetrise pass).
    pub own_edges: u64,
}

/// The visibility graph of one map.
#[derive(Clone, Debug)]
pub struct MileGraph {
    points: PointSet,
    edge_off: Vec<u32>,
    edge_to: Vec<u32>,
    edge_len: Vec<f32>,
    edge_set: Vec<SetId>,
    /// Each set: its planes, ascending.
    sets: Vec<Box<[u16]>>,
    stats: BuildStats,
    /// The teleporters as given.
    teleports: Vec<Teleport>,
    /// Their links, as appended.
    links: Vec<Link>,
}

/// One DFS stack entry (GWToolbox's `node`).
#[derive(Clone, Copy, Debug)]
struct Node {
    funnel: [[f32; 2]; 2],
    checkpoint: u32,
    blocked: u32,
    next: u32,
}

fn cross(l: [f32; 2], r: [f32; 2]) -> f32 {
    l[0] * r[1] - l[1] * r[0]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// `GW::GetDistance`.
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn idx(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// One worker's scratch, reused across its sources.
#[derive(Debug)]
struct Dfs {
    open: Vec<Node>,
    /// `VisitedState`: per-portal stamp, rollback history.
    visited: Vec<u32>,
    stamp: u32,
    history: Vec<u32>,
    /// `VisitedPoints`.
    seen_points: Vec<u32>,
    seen_gen: u32,
    exp_count: Vec<u16>,
    exp_gen: Vec<u32>,
    exp_cur: u32,
    /// Per-source blocked-set pool, `words` `u64`s per entry.
    pool: Vec<u64>,
    words: usize,
    /// Pool entry → local set id, `u32::MAX` until interned.
    pool_local: Vec<u32>,
    /// Worker-local set interner.
    interner: HashMap<Box<[u64]>, u32>,
    local_sets: Vec<Box<[u64]>>,
    pops: u64,
}

/// One batch of rows: lengths per source, then the edges `(to, len, local set)`.
#[derive(Debug, Default)]
struct BatchRows {
    lens: Vec<u32>,
    edges: Vec<(u32, f32, u32)>,
}

impl Dfs {
    fn new(points: usize, portals: usize, planes: usize) -> Self {
        Self {
            open: Vec::new(),
            visited: vec![0; portals],
            stamp: 0,
            history: Vec::new(),
            seen_points: vec![0; points],
            seen_gen: 0,
            exp_count: vec![0; portals],
            exp_gen: vec![0; portals],
            exp_cur: 0,
            pool: Vec::new(),
            words: planes.div_ceil(64).max(1),
            pool_local: Vec::new(),
            interner: HashMap::new(),
            local_sets: Vec::new(),
            pops: 0,
        }
    }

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

    /// `VisitedPoints::test_and_set`.
    fn first_sight(&mut self, point: u32) -> bool {
        match self.seen_points.get_mut(idx(point)) {
            Some(g) if *g != self.seen_gen => {
                *g = self.seen_gen;
                true
            }
            _ => false,
        }
    }

    fn pool_entry(&self, entry: u32) -> &[u64] {
        let start = idx(entry).saturating_mul(self.words);
        self.pool
            .get(start..start.saturating_add(self.words))
            .unwrap_or(&[])
    }

    fn alloc_empty(&mut self) -> u32 {
        let entry = u32::try_from(self.pool_local.len()).unwrap_or(u32::MAX);
        self.pool.extend(std::iter::repeat_n(0, self.words));
        self.pool_local.push(u32::MAX);
        entry
    }

    fn has_bit(&self, entry: u32, bit: u16) -> bool {
        let (w, b) = (usize::from(bit).wrapping_shr(6), u32::from(bit & 63));
        self.pool_entry(entry)
            .get(w)
            .is_some_and(|x| x & 1_u64.wrapping_shl(b) != 0)
    }

    fn alloc_with_bit(&mut self, src: u32, bit: u16) -> u32 {
        let start = idx(src).saturating_mul(self.words);
        let entry = u32::try_from(self.pool_local.len()).unwrap_or(u32::MAX);
        for k in 0..self.words {
            let word = self.pool.get(start.saturating_add(k)).copied().unwrap_or(0);
            self.pool.push(word);
        }
        self.pool_local.push(u32::MAX);
        let at = idx(entry)
            .saturating_mul(self.words)
            .saturating_add(usize::from(bit).wrapping_shr(6));
        if let Some(x) = self.pool.get_mut(at) {
            *x |= 1_u64.wrapping_shl(u32::from(bit & 63));
        }
        entry
    }

    /// The worker-local id of pool entry `entry`'s set.
    fn local_set(&mut self, entry: u32) -> u32 {
        if let Some(&id) = self.pool_local.get(idx(entry))
            && id != u32::MAX
        {
            return id;
        }
        let key: Box<[u64]> = self.pool_entry(entry).into();
        let next = u32::try_from(self.local_sets.len()).unwrap_or(u32::MAX);
        let id = match self.interner.entry(key) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                self.local_sets.push(e.key().clone());
                e.insert(next);
                next
            }
        };
        if let Some(slot) = self.pool_local.get_mut(idx(entry)) {
            *slot = id;
        }
        id
    }

    fn begin_source(&mut self) {
        self.seen_gen = self.seen_gen.wrapping_add(1);
        if self.seen_gen == 0 {
            self.seen_points.fill(0);
            self.seen_gen = 1;
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.visited.fill(0);
            self.stamp = 1;
        }
        self.exp_cur = self.exp_cur.wrapping_add(1);
        if self.exp_cur == 0 {
            self.exp_gen.fill(0);
            self.exp_cur = 1;
        }
        self.history.clear();
        self.open.clear();
        self.pool.clear();
        self.pool_local.clear();
    }

    /// `VisGraphWorker`'s body for one viable source; appends its row.
    fn source(
        &mut self,
        ps: &PointSet,
        src: u32,
        limits: &BuildLimits,
        out: &mut Vec<(u32, f32, u32)>,
    ) {
        let Some(p) = ps.pos(src) else {
            return;
        };
        self.begin_source();
        self.first_sight(src);
        self.seed(ps, src, limits);
        let mut cnt = limits.pops_per_source;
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
            let mut blocked = node.blocked;
            if layer != 0 && !self.has_bit(blocked, layer) {
                blocked = self.alloc_with_bit(blocked, layer);
            }
            let (Some(p0), Some(p1)) = (ps.pos(i0), ps.pos(i1)) else {
                continue;
            };
            let [mut f0, mut f1] = node.funnel;
            let (fl, fr) = (sub(f0, p), sub(f1, p));
            let (nl, nr) = (sub(p0, p), sub(p1, p));
            if cross(fr, nl) < -FUNNEL_TOLERANCE || cross(fl, nr) > FUNNEL_TOLERANCE {
                continue;
            }
            if cross(fl, nl) <= FUNNEL_TOLERANCE {
                if ps.is_viable(i0) && self.first_sight(i0) {
                    let set = self.local_set(blocked);
                    out.push((i0, distance(p, p0), set));
                }
                f0 = p0;
            }
            if cross(fr, nr) >= -FUNNEL_TOLERANCE {
                if ps.is_viable(i1) && self.first_sight(i1) {
                    let set = self.local_set(blocked);
                    out.push((i1, distance(p, p1), set));
                }
                f1 = p1;
            }
            let k = idx(far);
            let ec = match (self.exp_gen.get(k), self.exp_count.get(k)) {
                (Some(&g), Some(&c)) if g == self.exp_cur => c,
                _ => 0,
            };
            if ec >= limits.expand_cap {
                continue;
            }
            if let (Some(g), Some(c)) = (self.exp_gen.get_mut(k), self.exp_count.get_mut(k)) {
                *g = self.exp_cur;
                *c = ec.saturating_add(1);
            }
            let checkpoint = self.checkpoint();
            self.visit(far);
            let Some(trap) = ps.portal_trap(far) else {
                continue;
            };
            for &pid in ps.trap_portals(trap) {
                if self.is_visited(pid) {
                    continue;
                }
                if self.open.len() >= limits.open_capacity {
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

    /// `SeedVisibilityFromPoint`.
    fn seed(&mut self, ps: &PointSet, src: u32, limits: &BuildLimits) {
        let initial = self.alloc_empty();
        let Some([q0, q1]) = ps.point_portals(src) else {
            return;
        };
        let trap0 = ps.portal_trap(q0);
        let trap1 = ps.portal_trap(q1);
        self.seed_trap(ps, trap0, initial, limits);
        if trap1 != trap0 {
            self.seed_trap(ps, trap1, initial, limits);
        }
    }

    fn seed_trap(
        &mut self,
        ps: &PointSet,
        trap: Option<TrapId>,
        blocked: u32,
        limits: &BuildLimits,
    ) {
        let Some(trap) = trap else {
            return;
        };
        for &pid in ps.trap_portals(trap) {
            if self.open.len() >= limits.open_capacity {
                return;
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
                blocked,
                next: pid,
            });
        }
    }
}

/// What one worker returns: its batches and its local sets.
type WorkerOut = (Vec<(usize, BatchRows)>, Vec<Box<[u64]>>, u64);

impl MileGraph {
    /// Builds the graph of `map`.
    ///
    /// # Errors
    ///
    /// [`MileError::Cancelled`] when `cancel` is set (polled per batch; no
    /// partial graph is returned), [`MileError::TooManySets`] past
    /// `u16` set ids, and [`PointSet::build`]'s errors.
    pub fn build(
        map: &PathMap,
        limits: BuildLimits,
        cancel: &AtomicBool,
    ) -> Result<Self, MileError> {
        Self::build_with(map, &[], limits, cancel)
    }

    /// [`Self::build`] with the map's teleporters:
    /// their points join before the DFS, their links after the symmetrise
    /// pass ([`super::teleports`]).
    ///
    /// # Errors
    ///
    /// As [`Self::build`].
    pub fn build_with(
        map: &PathMap,
        teleports: &[Teleport],
        limits: BuildLimits,
        cancel: &AtomicBool,
    ) -> Result<Self, MileError> {
        let mut points = PointSet::build(map)?;
        let links = add_teleport_points(&mut points, map, teleports)?;
        // A teleporter's layer is the table's plane; the bitsets must hold it.
        let planes = teleports
            .iter()
            .flat_map(|t| [t.enter.plane, t.exit.plane])
            .map(|p| idx(p).saturating_add(1))
            .fold(map.chunk().planes.len(), usize::max);
        let mut g = Self::from_points(points, planes, limits, cancel)?;
        g.append_links(&links)?;
        g.teleports = teleports.to_vec();
        Ok(g)
    }

    /// GWToolbox's deferred links (:2317–2328): appended to the rows after
    /// the symmetrise pass, in link order, with the empty blocked set.
    fn append_links(&mut self, links: &[Link]) -> Result<(), MileError> {
        if links.is_empty() {
            return Ok(());
        }
        let empty = if let Some(i) = self.sets.iter().position(|s| s.is_empty()) {
            i
        } else {
            self.sets.push(Box::default());
            self.sets.len().saturating_sub(1)
        };
        let empty = SetId::try_from(empty).map_err(|_| MileError::TooManySets)?;
        let n = self.points.len();
        let mut added: Vec<(u32, u32, f32)> = Vec::new();
        for l in links {
            added.push((l.enter, l.exit, l.len));
            if l.both {
                added.push((l.exit, l.enter, l.len));
            }
        }
        let row = |p: usize| match (self.edge_off.get(p), self.edge_off.get(p.saturating_add(1))) {
            (Some(&s), Some(&e)) => (idx(s), idx(e)),
            _ => (0, 0),
        };
        let mut off = Vec::with_capacity(n.saturating_add(1));
        let (mut to, mut len, mut set) = (Vec::new(), Vec::new(), Vec::new());
        off.push(0_u32);
        for p in 0..n {
            let (s, e) = row(p);
            to.extend_from_slice(self.edge_to.get(s..e).unwrap_or(&[]));
            len.extend_from_slice(self.edge_len.get(s..e).unwrap_or(&[]));
            set.extend_from_slice(self.edge_set.get(s..e).unwrap_or(&[]));
            for &(_, b, d) in added.iter().filter(|&&(a, ..)| idx(a) == p) {
                to.push(b);
                len.push(d);
                set.push(empty);
            }
            off.push(u32::try_from(to.len()).map_err(|_| MileError::TooManyPoints)?);
        }
        self.edge_off = off;
        self.edge_to = to;
        self.edge_len = len;
        self.edge_set = set;
        self.links = links.to_vec();
        Ok(())
    }

    /// The map's teleporters, as given (the A* heuristic reads them).
    pub fn teleports(&self) -> &[Teleport] {
        &self.teleports
    }

    /// One-way teleporter links `(enter, exit, length)`: edges whose reverse
    /// is not in the exit's row (the goal tree relaxes them backwards).
    pub(super) fn one_way_links(&self) -> impl Iterator<Item = (u32, u32, f32)> + '_ {
        self.links
            .iter()
            .filter(|l| !l.both)
            .map(|l| (l.enter, l.exit, l.len))
    }

    /// The DFS, the merge and the symmetrise pass over built points.
    fn from_points(
        points: PointSet,
        planes: usize,
        limits: BuildLimits,
        cancel: &AtomicBool,
    ) -> Result<Self, MileError> {
        let n = points.len();
        let n32 = u32::try_from(n).map_err(|_| MileError::TooManyPoints)?;
        let batches = n.div_ceil(BATCH);
        let workers = limits.threads.get().min(batches).max(1);
        let next = AtomicUsize::new(0);
        let run = || -> WorkerOut {
            let ps = &points;
            let mut dfs = Dfs::new(n, ps.portal_count(), planes);
            let mut done = Vec::new();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let b = next.fetch_add(1, Ordering::Relaxed);
                if b >= batches {
                    break;
                }
                let mut rows = BatchRows::default();
                let start = b.saturating_mul(BATCH);
                for src in start..start.saturating_add(BATCH).min(n) {
                    let before = rows.edges.len();
                    let src = u32::try_from(src).unwrap_or(u32::MAX);
                    if ps.is_viable(src) {
                        dfs.source(ps, src, &limits, &mut rows.edges);
                    }
                    let len = rows.edges.len().saturating_sub(before);
                    rows.lens.push(u32::try_from(len).unwrap_or(u32::MAX));
                }
                done.push((b, rows));
            }
            (done, dfs.local_sets, dfs.pops)
        };
        let outs: Vec<WorkerOut> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    std::thread::Builder::new()
                        .name("milepath-visgraph".into())
                        .spawn_scoped(s, run)
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.ok()?.join().ok())
                .collect()
        });
        if cancel.load(Ordering::Relaxed) {
            return Err(MileError::Cancelled);
        }

        let mut stats = BuildStats::default();
        let (own, sets) = merge(n, batches, outs, &mut stats)?;
        let viable = (0..n32).filter(|&p| points.is_viable(p)).count();
        stats.sources = u64::try_from(viable).unwrap_or(u64::MAX);
        stats.own_edges = u64::try_from(own.to.len()).unwrap_or(u64::MAX);
        let (edge_off, edge_to, edge_len, edge_set) =
            symmetrise(n, &own.off, &own.to, &own.len, &own.set)?;
        Ok(Self {
            points,
            edge_off,
            edge_to,
            edge_len,
            edge_set,
            sets,
            stats,
            teleports: Vec::new(),
            links: Vec::new(),
        })
    }

    /// The points the graph is over.
    pub fn points(&self) -> &PointSet {
        &self.points
    }

    /// Point `p`'s edges, `(to, length, blocked set)`, in GWToolbox's row order.
    pub fn edges(&self, p: u32) -> impl Iterator<Item = (u32, f32, SetId)> + '_ {
        let i = idx(p);
        let (s, e) = match (self.edge_off.get(i), self.edge_off.get(i.saturating_add(1))) {
            (Some(&s), Some(&e)) => (idx(s), idx(e)),
            _ => (0, 0),
        };
        let to = self.edge_to.get(s..e).unwrap_or(&[]);
        let len = self.edge_len.get(s..e).unwrap_or(&[]);
        let set = self.edge_set.get(s..e).unwrap_or(&[]);
        to.iter().zip(len).zip(set).map(|((&t, &l), &s)| (t, l, s))
    }

    /// Point `p`'s edge targets and lengths, the slices [`Self::edges`]
    /// zips, for a loop that needs no blocked set (equal lengths; empty for
    /// an unknown point).
    pub(super) fn edge_targets(&self, p: u32) -> (&[u32], &[f32]) {
        let i = idx(p);
        let (s, e) = match (self.edge_off.get(i), self.edge_off.get(i.saturating_add(1))) {
            (Some(&s), Some(&e)) => (idx(s), idx(e)),
            _ => (0, 0),
        };
        match (self.edge_to.get(s..e), self.edge_len.get(s..e)) {
            (Some(to), Some(len)) => (to, len),
            _ => (&[], &[]),
        }
    }

    /// The planes of blocked set `id`, ascending; empty for the empty set or
    /// an unknown id.
    pub fn set(&self, id: SetId) -> &[u16] {
        self.sets.get(usize::from(id)).map_or(&[], |s| &s[..])
    }

    /// How many distinct blocked sets.
    pub fn set_count(&self) -> usize {
        self.sets.len()
    }

    /// Directed edges after the symmetrise pass.
    pub fn edge_count(&self) -> usize {
        self.edge_to.len()
    }

    /// The build's work counters.
    pub fn stats(&self) -> BuildStats {
        self.stats
    }

    /// Heap bytes held, by `Vec` capacity.
    pub fn heap_bytes(&self) -> usize {
        fn bytes<T>(v: &Vec<T>) -> usize {
            v.capacity().saturating_mul(size_of::<T>())
        }
        let sets = self
            .sets
            .iter()
            .map(|s| s.len().saturating_mul(size_of::<u16>()))
            .fold(bytes(&self.sets), usize::saturating_add);
        [
            self.points.heap_bytes(),
            bytes(&self.edge_off),
            bytes(&self.edge_to),
            bytes(&self.edge_len),
            bytes(&self.edge_set),
            sets,
            bytes(&self.teleports),
            bytes(&self.links),
        ]
        .into_iter()
        .fold(0, usize::saturating_add)
    }
}

/// The DFS's own rows, CSR, before the symmetrise pass.
#[derive(Debug, Default)]
struct OwnRows {
    off: Vec<u32>,
    to: Vec<u32>,
    len: Vec<f32>,
    set: Vec<SetId>,
}

/// The interned blocked-plane sets, each its planes ascending.
type Sets = Vec<Box<[u16]>>;

/// The workers' batches placed by point id, with one global set id per
/// distinct set (whichever workers interned it), numbered by first use in
/// point order. Adds the workers' pops to `stats`.
fn merge(
    points: usize,
    batches: usize,
    outs: Vec<WorkerOut>,
    stats: &mut BuildStats,
) -> Result<(OwnRows, Sets), MileError> {
    let mut by_batch: Vec<Option<(usize, BatchRows)>> = (0..batches).map(|_| None).collect();
    let mut local_sets = Vec::with_capacity(outs.len());
    for (worker, (done, sets, pops)) in outs.into_iter().enumerate() {
        stats.pops = stats.pops.saturating_add(pops);
        for (batch, rows) in done {
            if let Some(slot) = by_batch.get_mut(batch) {
                *slot = Some((worker, rows));
            }
        }
        local_sets.push(sets);
    }
    let mut remap: Vec<Vec<u32>> = local_sets.iter().map(|s| vec![u32::MAX; s.len()]).collect();
    let mut sets: Vec<Box<[u16]>> = Vec::new();
    let mut global_ids: HashMap<Box<[u64]>, u32> = HashMap::new();
    let mut own = OwnRows {
        off: Vec::with_capacity(points.saturating_add(1)),
        ..OwnRows::default()
    };
    own.off.push(0);
    for slot in by_batch {
        // A missing batch means a worker panicked or none could spawn.
        let (worker, rows) = slot.ok_or(MileError::WorkerFailed)?;
        let mut at = 0_usize;
        for &count in &rows.lens {
            let end = at.saturating_add(idx(count));
            for &(to, dist, local) in rows.edges.get(at..end).unwrap_or(&[]) {
                let global = match remap.get(worker).and_then(|r| r.get(idx(local))) {
                    Some(&g) if g != u32::MAX => g,
                    _ => {
                        let words = local_sets
                            .get(worker)
                            .and_then(|s| s.get(idx(local)))
                            .map_or(&[][..], |w| &w[..]);
                        let g = *global_ids.entry(words.into()).or_insert_with(|| {
                            let g = u32::try_from(sets.len()).unwrap_or(u32::MAX);
                            sets.push(planes_of(words));
                            g
                        });
                        if let Some(r) = remap.get_mut(worker).and_then(|r| r.get_mut(idx(local))) {
                            *r = g;
                        }
                        g
                    }
                };
                own.to.push(to);
                own.len.push(dist);
                own.set
                    .push(SetId::try_from(global).map_err(|_| MileError::TooManySets)?);
            }
            at = end;
            own.off
                .push(u32::try_from(own.to.len()).map_err(|_| MileError::TooManyPoints)?);
        }
    }
    Ok((own, sets))
}

/// A bitset's planes, ascending.
fn planes_of(words: &[u64]) -> Box<[u16]> {
    let mut out = Vec::new();
    for (w, &word) in words.iter().enumerate() {
        for b in 0..64_usize {
            if word & 1_u64.wrapping_shl(u32::try_from(b).unwrap_or(0)) != 0
                && let Ok(plane) = u16::try_from(w.saturating_mul(64).saturating_add(b))
            {
                out.push(plane);
            }
        }
    }
    out.into_boxed_slice()
}

/// CSR rows of the symmetric graph.
type Csr = (Vec<u32>, Vec<u32>, Vec<f32>, Vec<SetId>);

/// GWToolbox's symmetrise pass (`GenerateVisGraph`, :2296): own rows, then
/// per row the reverse edges it lacked, in source order. Membership by
/// binary search on a sorted copy of each own row.
fn symmetrise(
    n: usize,
    own_off: &[u32],
    own_to: &[u32],
    own_len: &[f32],
    own_set: &[SetId],
) -> Result<Csr, MileError> {
    let row = |p: usize| -> (usize, usize) {
        match (own_off.get(p), own_off.get(p.saturating_add(1))) {
            (Some(&s), Some(&e)) => (idx(s), idx(e)),
            _ => (0, 0),
        }
    };
    let mut sorted = own_to.to_vec();
    for p in 0..n {
        let (s, e) = row(p);
        if let Some(r) = sorted.get_mut(s..e) {
            r.sort_unstable();
        }
    }
    // (target, src, len, set) in source order.
    let mut added: Vec<(u32, u32, f32, SetId)> = Vec::new();
    for src in 0..n {
        let src32 = u32::try_from(src).map_err(|_| MileError::TooManyPoints)?;
        let (start, end) = row(src);
        for edge in start..end {
            let (Some(&target), Some(&length), Some(&set)) =
                (own_to.get(edge), own_len.get(edge), own_set.get(edge))
            else {
                continue;
            };
            if target == src32 || idx(target) >= n {
                continue;
            }
            let (row_start, row_end) = row(idx(target));
            let has = sorted
                .get(row_start..row_end)
                .is_some_and(|r| r.binary_search(&src32).is_ok());
            if !has {
                added.push((target, src32, length, set));
            }
        }
    }
    let mut extra = vec![0_u32; n];
    for &(b, ..) in &added {
        if let Some(c) = extra.get_mut(idx(b)) {
            *c = c.saturating_add(1);
        }
    }
    let mut off = Vec::with_capacity(n.saturating_add(1));
    off.push(0_u32);
    let mut total = 0_u32;
    for p in 0..n {
        let (s, e) = row(p);
        let own = u32::try_from(e.saturating_sub(s)).map_err(|_| MileError::TooManyPoints)?;
        total = total
            .checked_add(own)
            .and_then(|t| t.checked_add(extra.get(p).copied().unwrap_or(0)))
            .ok_or(MileError::TooManyPoints)?;
        off.push(total);
    }
    let len = idx(total);
    let mut to = vec![0_u32; len];
    let mut lens = vec![0_f32; len];
    let mut sets: Vec<SetId> = vec![0; len];
    // Own edges first, then the appended ones in source order.
    let mut fill: Vec<u32> = off.iter().take(n).copied().collect();
    let mut put = |p: usize, t: u32, d: f32, s: SetId| {
        if let Some(at) = fill.get_mut(p) {
            let i = idx(*at);
            if let (Some(x), Some(y), Some(z)) = (to.get_mut(i), lens.get_mut(i), sets.get_mut(i)) {
                (*x, *y, *z) = (t, d, s);
            }
            *at = at.saturating_add(1);
        }
    };
    for p in 0..n {
        let (s, e) = row(p);
        for k in s..e {
            if let (Some(&t), Some(&d), Some(&set)) =
                (own_to.get(k), own_len.get(k), own_set.get(k))
            {
                put(p, t, d, set);
            }
        }
    }
    for &(b, a, d, set) in &added {
        put(idx(b), a, d, set);
    }
    Ok((off, to, lens, sets))
}

#[cfg(test)]
mod tests;
