//! The multi-map router — GWToolbox's portal graph and `LazySP`
//! (`PathfindingWindow.cpp` `BuildPortalGraph`, `FindMapRoute`,
//! `BuildCrossMapRoute`; `origin/dev` `9f86760fe`).
//!
//! - [`connections`]: the portal connections (GWToolbox's file as a
//!   user-editable default).
//! - `graph`: one query's portal graph.
//! - `lazysp`: Dijkstra with lazily walked intra-map edges.
//! - [`find_route`] (here): the leg executor.
//!
//! **The executor.** `LazySP` gives the node path; each run of intra edges
//! between two crossings is one [`Leg`] on its map, made of the walks
//! ([`Meshes::walk`]) on that map. A map with no pathing data gets a straight
//! leg (`seg_path = {from, to}`). A leg with no route blacklists the
//! crossings into and out of its map and the query runs again, at most
//! [`MAX_RETRIES`] more times (`BuildCrossMapRoute`).
//!
//! # Where Eden differs from GWToolbox (deviations)
//!
//! - **Legs stay in their own map's game coordinates** (a deliberate
//!   divergence): GWToolbox accumulates world-map coordinates,
//!   which collapse for the maps whose world-map rect is zero. Projection is
//!   the overlay's job.
//! - **The legs use the portals `LazySP` chose.** GWToolbox picks each
//!   crossing again (`FindBestPortalPair`, by A* cost from the leg's start);
//!   the `LazySP` path already holds the cheapest portal of each crossing on
//!   the refined graph. The `MapID` sequence is unchanged.
//! - **The map id → file id table is GWToolbox's**
//!   (`maps_constant_data.h`, `route/map_files.tsv`; never `area_info.file_id`),
//!   a load's own file id over it. A tabled map not loaded this session
//!   is read through the planner's `PathSource` on its first walk (GWToolbox's
//!   `LoadMapFromDAT`). A map with no file id, or nothing to read it from,
//!   still answers [`RouteOutcome::NoRoute`]. While searching, such a map's
//!   walks keep their straight-line estimate, as GWToolbox's data misses do.
//! - **No offset-nudge retry** in the walk (`RunAStarOnMap`'s second try).
//! - **No destination resolver** here: the request names the goal map
//!   ([`RouteGoal`](super::service::RouteGoal)); the world-position → map
//!   ranking belongs with the world-map transforms.

#![allow(
    clippy::many_single_char_names,
    reason = "GWToolbox's names: graph g, query q, nodes a b u, edge e"
)]

pub mod connections;
mod graph;
mod lazysp;

use std::collections::BTreeSet;

pub use connections::{Connection, ConnectionType, Connections, ConnectionsError, Endpoint};
pub use graph::{CROSSING_COST, DEDUPE};
pub use lazysp::{MAX_AROUND_ITERS, MAX_LAZYSP_ITERS, UNREACHABLE_PENALTY};

use crate::MapPoint;

use self::graph::{Ends, Kind, PortalGraph};
use self::lazysp::{Unwalkable, lazysp};
use super::query::MileRoute;
use super::service::{Leg, MapId, RouteOutcome};

/// `BuildCrossMapRoute`'s `max_retries`: runs after the first.
pub const MAX_RETRIES: usize = 3;

/// One walk on one map.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Walk {
    /// A route.
    Route(MileRoute),
    /// The map has data and no route joins the points.
    Unreachable,
    /// The map has no pathing data (an underground transit map).
    NoData,
    /// The map is not loaded (never visited, or evicted).
    Unavailable,
}

/// What the router asks about maps. The planner answers from its loaded
/// graphs; tests use a fake.
pub trait Meshes {
    /// The map's navmesh file id, when a load has named it.
    fn file_id(&self, map: MapId) -> Option<u32>;
    /// The map's continent, when known (`None`: no same-continent prune).
    fn continent(&self, map: MapId) -> Option<u32>;
    /// A walk on `map` from `from` to `to`.
    fn walk(&mut self, map: MapId, from: MapPoint, to: MapPoint) -> Walk;
}

/// One route query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteQuery {
    /// The start's map.
    pub src: MapId,
    /// The start.
    pub start: MapPoint,
    /// The goal's map.
    pub dst: MapId,
    /// The goal on it, or none (route to the map).
    pub goal: Option<MapPoint>,
}

/// A found route.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRoute {
    /// The legs, each in its map's game coordinates.
    pub legs: Vec<Leg>,
    /// The path's cost (walks + crossings).
    pub cost: f32,
    /// GWToolbox's `MapID` sequence (`FindMapRoute`'s return): the source, the
    /// map after each crossing, the destination.
    pub maps: Vec<MapId>,
}

/// Work counters of one query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteStats {
    /// Graph builds (one per attempt).
    pub attempts: u32,
    /// `LazySP` refinements, all attempts.
    pub refinements: u32,
}

/// Why no route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoRoute {
    /// The graph does not join the maps.
    Disconnected,
    /// `LazySP`'s iteration cap.
    IterCap,
    /// A leg crosses a map with no known file id
    Unavailable,
    /// Every attempt hit a leg with no route.
    Retries,
}

impl From<lazysp::NoPath> for NoRoute {
    fn from(e: lazysp::NoPath) -> Self {
        match e {
            lazysp::NoPath::Disconnected => Self::Disconnected,
            lazysp::NoPath::IterCap => Self::IterCap,
        }
    }
}

impl From<Result<MapRoute, NoRoute>> for RouteOutcome {
    fn from(r: Result<MapRoute, NoRoute>) -> Self {
        match r {
            Ok(m) => Self::Found {
                legs: m.legs,
                cost: m.cost,
                moved: None,
            },
            Err(_) => Self::NoRoute,
        }
    }
}

/// A leg being built.
struct Building {
    map: MapId,
    points: Vec<MapPoint>,
}

impl Building {
    fn push_all(&mut self, pts: &[MapPoint]) {
        let skip = usize::from(self.points.last().is_some_and(|l| pts.first() == Some(l)));
        self.points.extend(pts.iter().skip(skip));
    }

    fn finish(mut self, at: [f32; 2]) -> Leg {
        while self.points.len() < 2 {
            self.points.push(MapPoint::new(at[0], at[1], 0));
        }
        Leg {
            map: self.map,
            points: self.points,
            rect: None,
        }
    }
}

/// A leg with no route: its index among the legs.
struct LegFailed(usize);

/// `BuildCrossMapRoute`: the route from `q.start` to `q.goal` over `conns`.
///
/// # Errors
///
/// [`NoRoute`] (see its variants).
pub fn find_route(
    conns: &Connections,
    meshes: &mut dyn Meshes,
    q: &RouteQuery,
    stats: &mut RouteStats,
) -> Result<MapRoute, NoRoute> {
    find_route_capped(conns, meshes, q, stats, MAX_LAZYSP_ITERS)
}

/// [`find_route`] with another `LazySP` cap (tests).
pub(super) fn find_route_capped(
    conns: &Connections,
    meshes: &mut dyn Meshes,
    q: &RouteQuery,
    stats: &mut RouteStats,
    max_iters: usize,
) -> Result<MapRoute, NoRoute> {
    let ends = Ends {
        src: q.src,
        start: Some(q.start),
        dst: q.dst,
        goal: q.goal,
    };
    let mut blacklist: BTreeSet<(MapId, MapId)> = BTreeSet::new();
    for _ in 0..=MAX_RETRIES {
        stats.attempts = stats.attempts.saturating_add(1);
        let mut g = PortalGraph::build(conns, meshes, ends, &blacklist);
        let (path, iters) = lazysp(&mut g, meshes, max_iters, Unwalkable::Dearer)?;
        stats.refinements = stats
            .refinements
            .saturating_add(u32::try_from(iters).unwrap_or(u32::MAX));
        match legs(&g, &path, meshes, q) {
            Ok(route) => {
                if route.legs.iter().any(|l| meshes.file_id(l.map).is_none()) {
                    return Err(NoRoute::Unavailable);
                }
                return Ok(route);
            }
            Err(LegFailed(k)) => {
                let maps = leg_maps(&g, &path, q);
                let Some(&m) = maps.get(k) else {
                    return Err(NoRoute::Retries);
                };
                let before = blacklist.len();
                if let Some(&p) = k.checked_sub(1).and_then(|i| maps.get(i)) {
                    blacklist.insert((p, m));
                    blacklist.insert((m, p));
                }
                if let Some(&n) = maps.get(k.saturating_add(1)) {
                    blacklist.insert((m, n));
                    blacklist.insert((n, m));
                }
                if blacklist.len() == before {
                    // Nothing new to avoid: another attempt builds the same
                    // graph and fails the same leg.
                    return Err(NoRoute::Retries);
                }
            }
        }
    }
    Err(NoRoute::Retries)
}

/// [`find_route`] over the walks that have a route only, so a goal walled off from the start is
/// still reached by way of other maps however near it is (Eden's own). One search of at most
/// [`MAX_AROUND_ITERS`] walks.
///
/// # Errors
///
/// [`NoRoute`] (see its variants).
pub fn find_route_around(
    conns: &Connections,
    meshes: &mut dyn Meshes,
    q: &RouteQuery,
) -> Result<MapRoute, NoRoute> {
    let ends = Ends {
        src: q.src,
        start: Some(q.start),
        dst: q.dst,
        goal: q.goal,
    };
    let mut g = PortalGraph::build(conns, meshes, ends, &BTreeSet::new());
    let (path, _) = lazysp(&mut g, meshes, MAX_AROUND_ITERS, Unwalkable::Closed)?;
    legs(&g, &path, meshes, q).map_err(|LegFailed(_)| NoRoute::Retries)
}

/// Each leg's map, in order: the source, then each crossing's target.
fn leg_maps(g: &PortalGraph, path: &[(usize, usize)], q: &RouteQuery) -> Vec<MapId> {
    let mut maps = vec![q.src];
    for &(u, ei) in path {
        if let Some(e) = g.adj.get(u).and_then(|l| l.get(ei))
            && e.kind == Kind::Crossing
            && let Some(n) = g.nodes.get(e.to)
        {
            maps.push(n.map);
        }
    }
    maps
}

/// `FindMapRoute`'s emitted sequence: the source, each crossing's (or free
/// join's) target map without repeats, the destination.
fn route_maps(g: &PortalGraph, path: &[(usize, usize)], q: &RouteQuery) -> Vec<MapId> {
    let mut maps = vec![q.src];
    for &(u, ei) in path {
        let Some(e) = g.adj.get(u).and_then(|l| l.get(ei)) else {
            continue;
        };
        if e.kind != Kind::Intra
            && let Some(n) = g.nodes.get(e.to)
            && maps.last() != Some(&n.map)
        {
            maps.push(n.map);
        }
    }
    if maps.last() != Some(&q.dst) {
        maps.push(q.dst);
    }
    maps
}

/// The legs of a `LazySP` path: one per map in [`route_maps`]' order, built
/// from the walks between its crossings.
fn legs(
    g: &PortalGraph,
    path: &[(usize, usize)],
    meshes: &mut dyn Meshes,
    q: &RouteQuery,
) -> Result<MapRoute, LegFailed> {
    let maps = route_maps(g, path, q);
    let mut done: Vec<Leg> = Vec::new();
    let mut cur = Building {
        map: q.src,
        points: Vec::new(),
    };
    let mut at = [q.start.x, q.start.y];
    let mut cost = 0.0_f32;
    for &(u, ei) in path {
        let (Some(e), Some(a)) = (g.adj.get(u).and_then(|l| l.get(ei)), g.nodes.get(u)) else {
            continue;
        };
        let Some(b) = g.nodes.get(e.to) else {
            continue;
        };
        cost += e.weight();
        match e.kind {
            Kind::Intra => {
                let (from, to) = (a.point(), b.point());
                // The walk `LazySP` already made for this edge, if any.
                let walk = match g.walks.get(&(u, ei)) {
                    Some(walk) => walk.clone(),
                    None => meshes.walk(e.owner, from, to),
                };
                match walk {
                    Walk::Route(r) => cur.push_all(&r.points),
                    Walk::NoData | Walk::Unavailable => cur.push_all(&[from, to]),
                    Walk::Unreachable => return Err(LegFailed(done.len())),
                }
                at = b.pos;
            }
            Kind::Free => {}
            Kind::Crossing => {
                let next = Building {
                    map: b.map,
                    points: Vec::new(),
                };
                done.push(std::mem::replace(&mut cur, next).finish(at));
                at = b.pos;
            }
        }
    }
    done.push(cur.finish(at));
    if let Some(last) = done.last_mut()
        && last.map != q.dst
        && maps.last() == Some(&q.dst)
        && meshes.file_id(last.map) == meshes.file_id(q.dst)
        && meshes.file_id(q.dst).is_some()
    {
        // The goal was reached on the same mesh under the destination's id.
        last.map = q.dst;
    }
    Ok(MapRoute {
        legs: done,
        cost,
        maps,
    })
}

#[cfg(test)]
mod tests;
