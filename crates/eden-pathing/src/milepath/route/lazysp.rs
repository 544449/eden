//! `LazySP` over the portal graph (`FindMapRoute`'s loop,
//! `DijkstraPath`, `RefineIntraEdge`; `PathfindingWindow.cpp` :1433–1546).
//!
//! Dijkstra on the current weights (optimistic straight distances for
//! unwalked intra edges); if every intra edge on the path is walked, that
//! path is optimal; else walk the **first** unwalked one, replace its weight,
//! and repeat, at most [`MAX_LAZYSP_ITERS`] times.
//!
//! A walk ([`Meshes::walk`]) gives the route's length. A walk with no route
//! costs [`UNREACHABLE_PENALTY`] × the estimate (an authored portal still
//! wins, but a route can still resolve); a map without pathing data, or not
//! loaded, keeps the estimate. A weight never drops below its estimate, and
//! the reverse edge takes the same value.

#![allow(
    clippy::many_single_char_names,
    reason = "GWToolbox's names: graph g, nodes s t u v, edge e, distance d, weight w"
)]

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::MapPoint;

use super::super::query::distance;
use super::graph::{Kind, PortalGraph};
use super::{Meshes, Walk};

/// `MAX_LAZYSP_ITERS`.
pub const MAX_LAZYSP_ITERS: usize = 512;

/// The same for a search with [`Unwalkable::Closed`], which can wander far when there is no way.
pub const MAX_AROUND_ITERS: usize = 128;

/// `portal_unreachable_penalty`.
pub const UNREACHABLE_PENALTY: f32 = 100.0;

/// What a walk with no route does to its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unwalkable {
    /// Costs [`UNREACHABLE_PENALTY`] times the estimate (GWToolbox's).
    Dearer,
    /// Takes it out, and a walk on a map that is not there too.
    Closed,
}

/// A path: `(node, edge index)` from the start to the goal.
pub(super) type PathEdges = Vec<(usize, usize)>;

/// A heap entry ordered as `std::pair<float, int>` under `std::greater`:
/// the smaller distance, then the smaller node.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry(f32, usize);

impl Eq for Entry {}

impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then_with(|| o.1.cmp(&self.1))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// `DijkstraPath`.
pub(super) fn dijkstra(g: &PortalGraph, s: usize, t: usize) -> Option<PathEdges> {
    let n = g.nodes.len();
    let mut dist = vec![f32::INFINITY; n];
    let mut from: Vec<Option<(usize, usize)>> = vec![None; n];
    let mut pq = BinaryHeap::new();
    *dist.get_mut(s)? = 0.0;
    pq.push(Entry(0.0, s));
    while let Some(Entry(d, u)) = pq.pop() {
        if d > dist.get(u).copied().unwrap_or(f32::INFINITY) {
            continue;
        }
        if u == t {
            break;
        }
        for (ei, e) in g
            .adj
            .get(u)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .enumerate()
        {
            let w = e.weight();
            if w.is_infinite() {
                continue;
            }
            let nd = d + w;
            if let Some(slot) = dist.get_mut(e.to)
                && nd < *slot
            {
                *slot = nd;
                if let Some(f) = from.get_mut(e.to) {
                    *f = Some((u, ei));
                }
                pq.push(Entry(nd, e.to));
            }
        }
    }
    if dist.get(t)?.is_infinite() {
        return None;
    }
    let mut rev = Vec::new();
    let mut v = t;
    while v != s {
        let (u, ei) = (*from.get(v)?)?;
        rev.push((u, ei));
        v = u;
        if rev.len() > n {
            return None;
        }
    }
    rev.reverse();
    Some(rev)
}

/// The length of a walk's route (`WalkDistanceOnMap`: the sum of its
/// segments).
pub(super) fn route_length(points: &[MapPoint]) -> f32 {
    points
        .windows(2)
        .map(|w| match w {
            [a, b] => distance([a.x, a.y], [b.x, b.y]),
            _ => 0.0,
        })
        .sum()
}

/// `RefineIntraEdge`.
fn refine(
    g: &mut PortalGraph,
    from: usize,
    ei: usize,
    meshes: &mut dyn Meshes,
    unwalkable: Unwalkable,
) {
    let Some(e) = g.adj.get(from).and_then(|l| l.get(ei)).copied() else {
        return;
    };
    let (Some(a), Some(b)) = (g.nodes.get(from).copied(), g.nodes.get(e.to).copied()) else {
        return;
    };
    let walk = meshes.walk(e.owner, a.point(), b.point());
    let mut real = match &walk {
        Walk::Route(r) => route_length(&r.points),
        Walk::Unreachable | Walk::Unavailable if unwalkable == Unwalkable::Closed => f32::INFINITY,
        Walk::Unreachable => e.est * UNREACHABLE_PENALTY,
        Walk::NoData | Walk::Unavailable => e.est,
    };
    g.walks.insert((from, ei), walk);
    if real < e.est {
        real = e.est;
    }
    if let Some(edge) = g.adj.get_mut(from).and_then(|l| l.get_mut(ei)) {
        edge.evaluated = true;
        edge.real = real;
    }
    if let Some(back) = g.adj.get_mut(e.to).and_then(|l| {
        l.iter_mut()
            .find(|r| r.to == from && r.kind == Kind::Intra && !r.evaluated)
    }) {
        back.evaluated = true;
        back.real = real;
    }
}

/// Why `LazySP` gave no path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoPath {
    /// Dijkstra found none.
    Disconnected,
    /// [`MAX_LAZYSP_ITERS`] refinements were not enough.
    IterCap,
}

/// `FindMapRoute`'s loop: the optimal path with every intra edge walked, and
/// how many refinements it took.
pub(super) fn lazysp(
    g: &mut PortalGraph,
    meshes: &mut dyn Meshes,
    max_iters: usize,
    unwalkable: Unwalkable,
) -> Result<(PathEdges, usize), NoPath> {
    for iter in 0..max_iters {
        let path = dijkstra(g, g.start, g.goal).ok_or(NoPath::Disconnected)?;
        let first = path.iter().copied().find(|&(u, ei)| {
            g.adj
                .get(u)
                .and_then(|l| l.get(ei))
                .is_some_and(|e| e.kind == Kind::Intra && !e.evaluated)
        });
        match first {
            None => return Ok((path, iter)),
            Some((u, ei)) => refine(g, u, ei, meshes, unwalkable),
        }
    }
    Err(NoPath::IterCap)
}
