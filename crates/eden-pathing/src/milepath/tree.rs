//! The goal tree, the re-plan fast path (Eden's own; not in GWToolbox).
//!
//! GWToolbox runs a full [`find`](super::find) on every re-plan. The quest
//! path re-plans every 5 units of movement towards a goal that rarely moves,
//! so Eden builds a **shortest-path tree rooted at the goal** once per goal
//! and answers each re-plan with the start's funnel DFS and a scan.
//!
//! **[`GoalTree::build`]:** locate the goal, run its `ComputeVisibleEdges`
//! ([`super::query`]), then Dijkstra from the goal over the visibility graph
//! with the blocked planes closed. Each point keeps its cost to the goal and
//! its next hop (the goal itself, or a point).
//!
//! **[`GoalTree::route_from`]:** locate the start and run its DFS with the
//! goal test, exactly as `find` does. Line of sight answers at once; else
//! the route is the start edge minimising `edge + cost[point]`, then the next
//! hops to the goal, then `BuildPath`'s cap and plane pass.
//!
//! # Why it equals `find`
//!
//! Dijkstra from the goal gives exact shortest costs on the graph A* searches,
//! and the start's virtual edges are the same, so the optimum is the same.
//! Two details keep the graphs identical:
//!
//! - **Edge direction.** A* walks `u → v` with row `u`'s edge and its blocked
//!   set. The tree relaxes `u` from `v`, so with planes blocked it tests row
//!   `u`'s edge to `v` (the two directions' sets can differ: each row's DFS
//!   found its own chain). Lengths are equal both ways.
//! - **Summation order.** A route's cost is re-summed start → goal along the
//!   chosen hops, A*'s order, so a route both pick costs the same bits.
//!
//! Only the choice between equal-cost routes can differ, and the cost of
//! different equal-length routes can differ in the last bits (1e-4 relative is
//! the tests' tolerance).
//!
//! # A stale tree is refused
//!
//! [`GoalTree::route_from`] takes the goal and the blocked planes it is asked
//! for and answers [`Stale`] when they are not the tree's, or when the graph
//! is not the one it was built on (point, edge and trapezoid counts): never a
//! route to an old goal.
//!
//! **Allocation.** [`GoalTree::build`]: three arrays of the graph's point
//! count (12 bytes per point) and the blocked-layer table; the DFS and the
//! heap are the [`Scratch`]'s. [`GoalTree::route_from`]: the route's points.

#![allow(
    clippy::many_single_char_names,
    reason = "graph g, scratch s, tree t, edge u → v, cost c, as in query.rs"
)]

use crate::{BlockedPlanes, MapPoint, PathMap, TrapId};

use super::query::{
    End, MileOutcome, MileRoute, Scratch, VisEdge, WAYPOINT_CAP, corner, idx, locate, plane_pass,
};
use super::{MileGraph, SetId};

/// `next` for a point whose next hop is the goal.
const TO_GOAL: u32 = u32::MAX;

/// Why a tree refused a re-plan: it was built for something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Stale {
    /// Another goal.
    #[error("the goal tree was built for another goal")]
    Goal,
    /// Other blocked planes.
    #[error("the goal tree was built for other blocked planes")]
    Blocked,
    /// Another graph or map.
    #[error("the goal tree was built on another graph")]
    Graph,
}

/// Deterministic work counters of a build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeStats {
    /// The goal's DFS pops.
    pub dfs_pops: u32,
    /// The goal's virtual edges.
    pub goal_edges: u32,
    /// Dijkstra nodes settled.
    pub settled: u32,
    /// Relaxations that lowered a cost.
    pub relaxed: u32,
}

/// The shortest-path tree of one goal on one graph.
#[derive(Clone, Debug)]
pub struct GoalTree {
    /// The goal as asked for.
    goal: MapPoint,
    /// The goal as located, and its trapezoid.
    at: MapPoint,
    trap: TrapId,
    blocked: BlockedPlanes,
    blocked_layer: Vec<bool>,
    /// Points, directed edges, trapezoids of the graph built on.
    shape: (usize, usize, u32),
    /// Per point: cost to the goal (`INFINITY`: unreachable).
    cost: Vec<f32>,
    /// Per point: the next hop ([`TO_GOAL`] for the goal).
    next: Vec<u32>,
    /// Per point: the length of the hop to `next`.
    next_len: Vec<f32>,
    goal_edges: usize,
    stats: TreeStats,
}

fn shape(g: &MileGraph, map: &PathMap) -> (usize, usize, u32) {
    (g.points().len(), g.edge_count(), map.trapezoid_count())
}

/// Whether row `u`'s edge to `v` is blocked (absent counts as blocked: A*
/// could not take it).
/// The edge is matched by target and length: a teleporter link can name a
/// target its row already has.
fn edge_blocked(g: &MileGraph, set_blocked: &[bool], u: u32, v: u32, len: f32) -> bool {
    g.edges(u)
        .find(|&(t, l, _)| t == v && l.to_bits() == len.to_bits())
        .is_none_or(|(.., set): (u32, f32, SetId)| set_blocked.get(usize::from(set)) == Some(&true))
}

/// Whether row `v`'s edge to `u` of length `len` is a one-way teleporter
/// link: it has no reverse, so `u` must not be relaxed through it.
fn one_way(g: &MileGraph, v: u32, u: u32, len: f32) -> bool {
    g.one_way_links()
        .any(|(a, b, l)| a == v && b == u && l.to_bits() == len.to_bits())
}

impl GoalTree {
    /// The tree of `goal` on `g` (built from `map`) with `blocked`'s planes
    /// closed.
    ///
    /// # Errors
    ///
    /// [`MileOutcome::OffMesh`]`(`[`End::Goal`]`)` when the goal cannot be
    /// located.
    pub fn build(
        g: &MileGraph,
        map: &PathMap,
        blocked: &BlockedPlanes,
        goal: MapPoint,
        s: &mut Scratch,
    ) -> Result<Self, MileOutcome> {
        let (at, trap) = locate(map, goal).ok_or(MileOutcome::OffMesh(End::Goal))?;
        let ps = g.points();
        let n = ps.len();
        let has_blocked = s.prepare_blocked(g, map, blocked);
        s.dfs.pops = 0;
        s.dfs.visible_edges(
            ps,
            [at.x, at.y],
            trap,
            None,
            &s.blocked_layer,
            &mut s.goal_edges,
        );
        let mut tree = Self {
            goal,
            at,
            trap,
            blocked: blocked.clone(),
            blocked_layer: s.blocked_layer.clone(),
            shape: shape(g, map),
            cost: vec![f32::INFINITY; n],
            next: vec![TO_GOAL; n],
            next_len: vec![0.0; n],
            goal_edges: s.goal_edges.len(),
            stats: TreeStats {
                dfs_pops: s.dfs.pops,
                goal_edges: u32::try_from(s.goal_edges.len()).unwrap_or(u32::MAX),
                ..TreeStats::default()
            },
        };
        s.heap.clear();
        for k in 0..s.goal_edges.len() {
            let Some(&VisEdge { to, len }) = s.goal_edges.get(k) else {
                break;
            };
            if tree.lower(to, len, TO_GOAL, len) {
                s.heap.push(len, to);
            }
        }
        while let Some(top) = s.heap.pop() {
            let v = top.id;
            let cost_v = tree.cost.get(idx(v)).copied().unwrap_or(f32::INFINITY);
            if top.priority > cost_v {
                continue;
            }
            tree.stats.settled = tree.stats.settled.saturating_add(1);
            for (u, len, _) in g.edges(v) {
                if one_way(g, v, u, len)
                    || (has_blocked && edge_blocked(g, &s.set_blocked, u, v, len))
                {
                    continue;
                }
                let c = len + cost_v;
                if tree.lower(u, c, v, len) {
                    s.heap.push(c, u);
                }
            }
            // A one-way link into `v` is in its enter's row only.
            for (u, _, len) in g.one_way_links().filter(|&(_, b, _)| b == v) {
                let c = len + cost_v;
                if tree.lower(u, c, v, len) {
                    s.heap.push(c, u);
                }
            }
        }
        Ok(tree)
    }

    /// Sets point `p`'s cost to `c` via `next` when that is lower.
    fn lower(&mut self, p: u32, c: f32, next: u32, len: f32) -> bool {
        let i = idx(p);
        match (
            self.cost.get_mut(i),
            self.next.get_mut(i),
            self.next_len.get_mut(i),
        ) {
            (Some(cost), Some(n), Some(l)) if c < *cost => {
                *cost = c;
                *n = next;
                *l = len;
                self.stats.relaxed = self.stats.relaxed.saturating_add(1);
                true
            }
            _ => false,
        }
    }

    /// The goal the tree was built for, as asked.
    pub fn goal(&self) -> MapPoint {
        self.goal
    }

    /// The build's work counters.
    pub fn stats(&self) -> TreeStats {
        self.stats
    }

    /// Point `p`'s cost to the goal (`INFINITY` when it has no route).
    pub fn cost(&self, p: u32) -> f32 {
        self.cost.get(idx(p)).copied().unwrap_or(f32::INFINITY)
    }

    /// Heap bytes held, by `Vec` capacity.
    pub fn heap_bytes(&self) -> usize {
        self.cost
            .capacity()
            .saturating_mul(size_of::<f32>())
            .saturating_add(self.next.capacity().saturating_mul(size_of::<u32>()))
            .saturating_add(self.next_len.capacity().saturating_mul(size_of::<f32>()))
            .saturating_add(self.blocked_layer.capacity())
    }

    /// The route from `from` to `to`, which must be the tree's goal, with
    /// `blocked` the tree's blocked planes, on the graph and map it was built
    /// on. The same answer as [`find`](super::find) up to equal-cost choices.
    ///
    /// # Errors
    ///
    /// [`Stale`] when the goal, the blocked planes or the graph are not the
    /// tree's: rebuild it.
    pub fn route_from(
        &self,
        g: &MileGraph,
        map: &PathMap,
        blocked: &BlockedPlanes,
        from: MapPoint,
        to: MapPoint,
        s: &mut Scratch,
    ) -> Result<MileOutcome, Stale> {
        let same_goal = to.x.to_bits() == self.goal.x.to_bits()
            && to.y.to_bits() == self.goal.y.to_bits()
            && to.plane == self.goal.plane;
        if !same_goal {
            return Err(Stale::Goal);
        }
        if *blocked != self.blocked {
            return Err(Stale::Blocked);
        }
        if shape(g, map) != self.shape {
            return Err(Stale::Graph);
        }
        Ok(self.route(g, map, from, s))
    }

    fn route(&self, g: &MileGraph, map: &PathMap, from: MapPoint, s: &mut Scratch) -> MileOutcome {
        let Some((start, start_trap)) = locate(map, from) else {
            return MileOutcome::OffMesh(End::Start);
        };
        let ps = g.points();
        s.dfs.visible_edges(
            ps,
            [start.x, start.y],
            start_trap,
            Some(([self.at.x, self.at.y], self.trap, TO_GOAL)),
            &self.blocked_layer,
            &mut s.start_edges,
        );
        if let Some(e) = s.start_edges.iter().find(|e| e.to == TO_GOAL) {
            return MileOutcome::Found(MileRoute {
                points: vec![start, self.at],
                cost: e.len,
            });
        }
        if s.start_edges.is_empty() || self.goal_edges == 0 {
            return MileOutcome::Unreachable;
        }
        let mut best: Option<VisEdge> = None;
        let mut best_cost = f32::INFINITY;
        for e in &s.start_edges {
            let c = e.len + self.cost(e.to);
            if c < best_cost {
                best_cost = c;
                best = Some(*e);
            }
        }
        let Some(first) = best else {
            return MileOutcome::Unreachable;
        };
        let mut points = vec![start];
        let mut cost = first.len;
        let mut p = first.to;
        let mut count = 0_u32;
        loop {
            if count > WAYPOINT_CAP {
                return MileOutcome::TooLong;
            }
            count = count.saturating_add(1);
            let (Some(c), Some(&next), Some(&len)) = (
                corner(ps, p),
                self.next.get(idx(p)),
                self.next_len.get(idx(p)),
            ) else {
                return MileOutcome::Unreachable;
            };
            points.push(c);
            cost += len;
            if next == TO_GOAL {
                break;
            }
            p = next;
        }
        points.push(self.at);
        plane_pass(map, &mut points);
        MileOutcome::Found(MileRoute { points, cost })
    }
}

#[cfg(test)]
pub(super) mod tests;
