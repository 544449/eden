//! A route to a goal on ground the player cannot reach.
//!
//! The planner first asks for the goal itself: the direct path (`Replan`), then the route by way
//! of other maps. Only when both fail does it flood the static navmesh, from the player on the
//! goal's own map, else from the map's arrival points:
//!
//! - **The flood reaches the goal**: nothing changes, no route. A closed gate or the search's
//!   limits stopped the path, not the ground.
//! - **It does not, but it holds the goal's spot on another plane** (a bridge over the
//!   pocket the goal is in): the path ends there, right above the goal.
//! - **It does not, but the map's arrival points do** (a pocket entered from another map): the
//!   route is searched again without the walks that have none. The first search only makes those
//!   dearer, so a goal near the player but walled off kept winning over the real way.
//! - **Else** the goal is moved to the closest point of the reachable ground.
//!
//! The answer is kept with the path and used by its later requests, so they neither fail nor
//! flood again. It is for the ground the player stood on: once the player stands outside it (a
//! teleporter), the goal itself is asked for again. Every step inside that ground stays right,
//! as nothing outside can be reached from it. A gate that opens or closes also asks for the goal
//! again, but keeps the flood; a new map or new connections drop everything.
//!
//! Source: GWToolbox++ `PathfindingWindow.cpp` `SnapGoalToReachable` (MIT) for the arrival
//! points; the rest is Eden's own.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

use crate::flood::flood;
use crate::milepath::query::{MileOutcome, find, locate};
use crate::milepath::reach::{closest, links, on_level, on_own_plane};
use crate::milepath::route::ConnectionType;
use crate::{BlockedPlanes, MapPoint, PathMap, TrapId};

use super::{Leg, MapId, PathId, PlannerCore, RouteGoal, RouteOutcome, Search};

/// How a goal without a plain route is reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Way {
    /// By way of other maps, to the goal itself.
    Around,
    /// The goal moved here.
    Point(MapPoint),
}

/// One goal's flood and what came of it.
#[derive(Debug)]
pub(super) struct Reach {
    /// The goal as asked for.
    to: RouteGoal,
    /// The ground flooded, when the goal is on the player's navmesh.
    ground: Option<HashSet<TrapId>>,
    /// What to try, in order; none when the ground reaches the goal.
    ways: Vec<Way>,
    /// The way that gave a route.
    way: Option<Way>,
    /// [`Way::Around`] found nothing: not searched again.
    around_failed: bool,
}

impl Reach {
    /// Whether this is for `to` and for a player at `from` on `map`.
    fn holds(&self, to: RouteGoal, map: Option<&PathMap>, from: MapPoint) -> bool {
        self.to == to
            && self.ground.as_ref().is_none_or(|ground| {
                map.and_then(|m| locate(m, from))
                    .is_some_and(|(_, t)| ground.contains(&t))
            })
    }

    /// Where the goal was moved, for a path on the player's map.
    pub(super) fn moved(&self, to: RouteGoal, map: &PathMap, from: MapPoint) -> Option<MapPoint> {
        match self.way {
            Some(Way::Point(p)) if self.holds(to, Some(map), from) => Some(p),
            _ => None,
        }
    }

    /// The gates changed: the goal itself may have a route now.
    pub(super) fn gates_changed(&mut self) {
        self.way = None;
        self.around_failed = false;
    }
}

impl PlannerCore {
    /// One `Route` request: to the goal, else to where it was moved.
    pub(super) fn route(
        &mut self,
        path: PathId,
        from: (MapId, MapPoint),
        to: RouteGoal,
        cancel: &AtomicBool,
    ) -> RouteOutcome {
        self.stats.routes = self.stats.routes.saturating_add(1);
        let own = self.current.as_ref().filter(|c| c.map_id == from.0);
        let from = (from.0, own.map_or(from.1, |c| on_own_plane(&c.map, from.1)));
        let Some(at) = to.at else {
            return self.route_once(from, to, Search::Plain, cancel);
        };
        let mut reach = self
            .paths
            .get_mut(&path)
            .and_then(|s| s.reach.take())
            .filter(|r| r.holds(to, self.current.as_ref().map(|c| &*c.map), from.1));
        let answer = self.route_reaching(&mut reach, from, (to, at), cancel);
        if reach.is_some() {
            self.paths.entry(path).or_default().reach = reach;
        }
        answer
    }

    fn route_reaching(
        &mut self,
        reach: &mut Option<Reach>,
        from: (MapId, MapPoint),
        (to, at): (RouteGoal, MapPoint),
        cancel: &AtomicBool,
    ) -> RouteOutcome {
        if let Some(way) = reach.as_ref().and_then(|r| r.way) {
            let answer = self.route_by(way, from, to, cancel);
            if answer != RouteOutcome::NoRoute {
                return answer;
            }
        }
        let answer = self.route_once(from, to, Search::Plain, cancel);
        if answer != RouteOutcome::NoRoute {
            return answer;
        }
        if reach.is_none() {
            *reach = self.reach(from, to, at, cancel);
        }
        let Some(reach) = reach.as_mut() else {
            return RouteOutcome::NoRoute;
        };
        reach.way = None;
        for &way in &reach.ways {
            if way == Way::Around && reach.around_failed {
                continue;
            }
            let answer = self.route_by(way, from, to, cancel);
            match answer {
                RouteOutcome::Found { .. } => {
                    reach.way = Some(way);
                    return answer;
                }
                RouteOutcome::Cancelled => return answer,
                RouteOutcome::NoRoute => reach.around_failed |= way == Way::Around,
            }
        }
        RouteOutcome::NoRoute
    }

    fn route_by(
        &mut self,
        way: Way,
        from: (MapId, MapPoint),
        to: RouteGoal,
        cancel: &AtomicBool,
    ) -> RouteOutcome {
        let point = match way {
            Way::Around => return self.route_once(from, to, Search::Around, cancel),
            Way::Point(p) => p,
        };
        if to.map == from.0 {
            return self.walk_here(from, point);
        }
        let to = RouteGoal {
            map: to.map,
            at: Some(point),
        };
        match self.route_once(from, to, Search::Plain, cancel) {
            RouteOutcome::Found { legs, cost, .. } => RouteOutcome::Found {
                legs,
                cost,
                moved: Some(point),
            },
            other => other,
        }
    }

    /// The direct path to a moved goal on the player's map.
    fn walk_here(&mut self, from: (MapId, MapPoint), to: MapPoint) -> RouteOutcome {
        let Some(cur) = self.current.as_ref() else {
            return RouteOutcome::NoRoute;
        };
        let Some(g) = cur.graph.as_ref() else {
            return RouteOutcome::NoRoute;
        };
        match find(g, &cur.map, &self.blocked, from.1, to, &mut self.scratch) {
            MileOutcome::Found(r) => RouteOutcome::Found {
                legs: vec![Leg {
                    map: from.0,
                    points: r.points,
                    rect: self.rect_of(from.0),
                }],
                cost: r.cost,
                moved: Some(to),
            },
            _ => RouteOutcome::NoRoute,
        }
    }

    /// The flood for `to`. `None`: the map's navmesh is not there, or an end is not on it.
    fn reach(
        &mut self,
        from: (MapId, MapPoint),
        to: RouteGoal,
        at: MapPoint,
        cancel: &AtomicBool,
    ) -> Option<Reach> {
        let (graph, map, current) = self.mesh(to.map, cancel)?;
        self.stats.floods = self.stats.floods.saturating_add(1);
        let links = links(&map, graph.teleports());
        let ground_from =
            |seeds: &[TrapId]| flood(&map, seeds, &links, &BlockedPlanes::default(), |_, _| true);
        let here = to.map == from.0;
        let arrivals: Vec<TrapId> = self
            .arrivals(to.map)
            .into_iter()
            .filter_map(|p| Some(locate(&map, p)?.1))
            .collect();
        let start = if current {
            Some(locate(&map, from.1)?.1)
        } else {
            None
        };
        let (_, goal) = locate(&map, at)?;
        let mut reach = Reach {
            to,
            ground: None,
            ways: Vec::new(),
            way: None,
            around_failed: false,
        };
        let mut ground: HashSet<TrapId> = HashSet::new();
        let mut points = Vec::new();
        let mut reached = false;
        for seed in start
            .into_iter()
            .chain(arrivals.iter().copied().filter(|_| !here))
        {
            if ground.contains(&seed) {
                continue;
            }
            let part = ground_from(&[seed]);
            reached |= part.contains(&goal);
            points.extend(closest(&map, &part, at));
            ground.extend(part);
        }
        if !reached {
            reach
                .ways
                .extend(on_level(&map, &ground, at).map(Way::Point));
            if here && ground_from(&arrivals).contains(&goal) {
                reach.ways.push(Way::Around);
            }
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            reach
                .ways
                .extend(points.into_iter().map(|(_, p)| Way::Point(p)));
        }
        reach.ground = current.then_some(ground);
        Some(reach)
    }

    /// Where a player arrives on `map`: the enabled connections' ends there, one-way ones only
    /// where they lead. Maps sharing its navmesh count, as the router walks between them.
    fn arrivals(&self, map: MapId) -> Vec<MapPoint> {
        let file = self.map_files.get(&map);
        let same = |m: MapId| m == map || (file.is_some() && self.map_files.get(&m) == file);
        let mut out = Vec::new();
        for c in self.connections.rows() {
            if [&c.from, &c.to]
                .iter()
                .any(|e| e.kind == ConnectionType::Disabled || e.map.0 == 0)
            {
                continue;
            }
            let back = (!c.one_way).then_some(&c.from);
            out.extend(
                std::iter::once(&c.to)
                    .chain(back)
                    .filter(|e| same(e.map))
                    .map(|e| MapPoint::new(e.pos[0], e.pos[1], 0)),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests;
