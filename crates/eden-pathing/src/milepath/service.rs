//! The planner service — one `milepath-planner` thread that owns the
//! graphs.
//!
//! The main thread talks to it through [`Planner`] and never blocks:
//! [`Planner::send`] queues a [`Request`] on an `mpsc` channel,
//! [`Planner::poll`] drains the response channel with `try_recv`. The thread
//! blocks on its queue, drains everything queued, and serves the batch
//! ([`PlannerCore`]):
//!
//! - **Latest-wins per path.** Only the newest `Replan`/`Route` of a path in
//!   a batch is served; older ones get no response. A `Cancel` drops the
//!   path's requests queued before it. The controller matches a response by
//!   `seq` (origin/dev's `calculation_id`).
//! - **Order.** Everything else applies in send order. Of several
//!   `MapLoaded` in one batch only the last is built.
//! - **Builds on load.** `MapLoaded` builds the visibility graph on this
//!   thread (GWToolbox builds on the first search; same graph, earlier). A
//!   newer `MapLoaded` or `Shutdown` sets the running build's cancel flag
//!   **from the sending thread** ([`MilePlanner::send`]), so the build stops
//!   at its next batch and no partial graph escapes. The graph carries the
//!   teleporters of the loaded map id ([`teleports_for`]). GWToolbox
//!   adds those of every map id sharing the file; Eden has no map id → file
//!   id table yet, so an outpost sharing a teleporter map's file gets
//!   none unless its file's graph is reused from the cache.
//! - **LRU.** Up to [`MAX_CACHED_MAPS`] earlier maps keep their graphs, keyed
//!   by file id; the least recently used is evicted. The current map is
//!   held apart, so it is never evicted.
//! - **Goal trees.** Each path's [`GoalTree`] is built on its first `Replan`
//!   after a `SetGoal`, `MapLoaded` or `Blocked` and reused until one of
//!   those; a stale tree is rebuilt, never answered from.
//!
//! **No shared mutable state**: the graphs live on the thread
//! (`Arc<MileGraph>`, immutable), the channels carry owned values, and the
//! only shared value is each build's cancel flag (`Arc<AtomicBool>`). No
//! `Mutex`.
//!
//! `Route` runs the cross-map router ([`super::route`]) on this thread: its walks
//! are [`find`] on the loaded graphs (the current map with its blocked
//! planes, the cached ones with none), and a map with no loaded graph is
//! "route unavailable". A goal on ground that cannot be reached is moved
//! ([`unreachable`]).
//!
//! **Allocation.** Per request: none in steady state, beyond the answered
//! route's points. Per map: the graph and its map, at most
//! `1 + MAX_CACHED_MAPS` of each; per path with a goal, one tree (12 bytes
//! per graph point).
//!
//! Source: GWToolbox++ `QuestModule.cpp` (`origin/dev`): the `seq` / latest-wins contract is its
//! `CalculatedQuestPath::calculation_id`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

use crate::{BlockedPlanes, MapPoint, PathMap};

use super::MileError;
use super::query::{End, MileOutcome, Scratch, find};
use super::reach::on_own_plane;
use super::route::{
    Connections, Meshes, RouteQuery, RouteStats, Walk, find_route, find_route_around,
};
use super::teleports::teleports_for;
use super::tree::GoalTree;
use super::visgraph::{BuildLimits, MileGraph};

mod unreachable;

use unreachable::Reach;

/// Earlier maps whose graphs stay built.
pub const MAX_CACHED_MAPS: usize = 12;

/// The planner thread's name.
pub const THREAD_NAME: &str = "milepath-planner";

/// One drawn path: a quest, or the custom marker. Opaque to the planner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathId(pub u32);

impl PathId {
    /// The custom map marker's path.
    pub const MARKER: Self = Self(u32::MAX);
}

/// A game map id (`MapID`), not a file id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MapId(pub u32);

/// Where a cross-map route ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteGoal {
    /// The map.
    pub map: MapId,
    /// A point on it when known; else the map itself.
    pub at: Option<MapPoint>,
}

/// What the controller asks the planner.
#[derive(Debug)]
#[non_exhaustive]
pub enum Request {
    /// The current map's navmesh: builds its graph (cancels a build running).
    MapLoaded {
        /// The game map id.
        map_id: MapId,
        /// The navmesh's file id (the LRU key).
        file_id: u32,
        /// The navmesh.
        map: Arc<PathMap>,
    },
    /// The current map's blocked planes; `version` grows by one per change.
    Blocked {
        /// The change counter.
        version: u64,
        /// The planes.
        planes: BlockedPlanes,
    },
    /// Sets (`Some`) or clears (`None`) a path's goal on the current map.
    SetGoal {
        /// The path.
        path: PathId,
        /// Its goal.
        goal: Option<MapPoint>,
    },
    /// Re-plans a path from `from` to its goal. Latest-wins per path.
    Replan {
        /// The path.
        path: PathId,
        /// The controller's request number, strictly increasing per path.
        seq: u64,
        /// The player's position.
        from: MapPoint,
    },
    /// A cross-map route. Latest-wins per path, sharing `Replan`'s slot.
    Route {
        /// The path.
        path: PathId,
        /// The request number.
        seq: u64,
        /// The player's map and position.
        from: (MapId, MapPoint),
        /// Where to.
        to: RouteGoal,
    },
    /// Forgets a path: its queued request and its tree; no response.
    Cancel {
        /// The path.
        path: PathId,
    },
    /// Replaces the router's portal connections (a user's file;
    /// default: GWToolbox's set).
    SetConnections {
        /// The connections.
        connections: Arc<Connections>,
    },
    /// Stops the thread.
    Shutdown,
}

/// The answer to one `Replan` or `Route`.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    /// The path.
    pub path: PathId,
    /// The `seq` of the request answered.
    pub seq: u64,
    /// The answer.
    pub answer: Answer,
}

/// A `Replan`'s or a `Route`'s answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// A route on the current map, in its game coordinates.
    Path(MileOutcome),
    /// A cross-map route.
    Route(RouteOutcome),
}

/// A cross-map route's outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum RouteOutcome {
    /// Legs in travel order, each in its own map's game coordinates.
    Found {
        /// The legs.
        legs: Vec<Leg>,
        /// The total cost.
        cost: f32,
        /// The goal is on ground nobody can reach: the route ends here instead, the closest
        /// point that can be.
        moved: Option<MapPoint>,
    },
    /// No portal chain connects the maps, or the router is not there.
    NoRoute,
    /// The planner gave the work up.
    Cancelled,
}

/// One map's part of a cross-map route.
#[derive(Clone, Debug, PartialEq)]
pub struct Leg {
    /// The map.
    pub map: MapId,
    /// Start → end on `map`, at least two points.
    pub points: Vec<MapPoint>,
    /// The map's game rect (the rect, the map container's
    /// parameters: `x0, y0, x1, y1`), for the world-map projection; `None`
    /// when the planner never read the map's container.
    pub rect: Option<[f32; 4]>,
}

/// A map's navmesh and game rect by its file id, read out of the
/// archive on the planner thread (GWToolbox's `LoadMapFromDAT` for a map not
/// visited this session).
#[derive(Clone)]
pub struct PathSource(pub Arc<PathLoad>);

/// [`PathSource`]'s loader.
pub type PathLoad = dyn Fn(u32) -> Option<(PathMap, [f32; 4])> + Send + Sync;

impl std::fmt::Debug for PathSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PathSource")
    }
}

/// GWToolbox's `constant_maps_info` (`maps_constant_data.h`): map id
/// → map file id, the default for a map not loaded this session (a load's
/// `StoC 405` file id replaces it, GWToolbox's "the client-loaded file is
/// ground truth"). Hand-maintained upstream.
const MAP_FILES: &str = include_str!("route/map_files.tsv");

/// The most rows [`default_map_files`] reads (the table has 459).
const MAP_FILES_MAX: usize = 4096;

/// `MAP_FILES` parsed: the first file per map; comment, header and
/// malformed lines are skipped.
#[must_use]
pub fn default_map_files() -> BTreeMap<MapId, u32> {
    let mut out = BTreeMap::new();
    for line in MAP_FILES.lines().take(MAP_FILES_MAX) {
        if line.starts_with('#') {
            continue;
        }
        let mut f = line.split('\t');
        let (Some(Ok(map)), Some(Ok(file))) = (
            f.next().map(str::parse::<u32>),
            f.next().map(str::parse::<u32>),
        ) else {
            continue;
        };
        if file != 0 {
            out.entry(MapId(map)).or_insert(file);
        }
    }
    out
}

/// The controller's seam: [`MilePlanner`], or a fake in tests.
pub trait Planner {
    /// Queues a request. Never blocks.
    fn send(&mut self, r: Request);
    /// Appends every response that arrived since the last call. Never blocks.
    fn poll(&mut self, out: &mut Vec<Response>);
}

/// How the planner builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannerConfig {
    /// The visibility-graph build's caps and workers.
    pub limits: BuildLimits,
    /// Earlier maps kept built.
    pub max_cached_maps: usize,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            limits: BuildLimits::default(),
            max_cached_maps: MAX_CACHED_MAPS,
        }
    }
}

/// A request and the cancel flag of the build it may start.
#[derive(Debug)]
pub(super) struct Envelope {
    pub(super) req: Request,
    pub(super) cancel: Arc<AtomicBool>,
}

/// Work counters (tests and the bench read them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceStats {
    /// Graph builds started.
    pub graph_builds: u64,
    /// Graph builds that came back cancelled.
    pub cancelled_builds: u64,
    /// Goal trees built.
    pub tree_builds: u64,
    /// Re-plans searched (`route_from` calls).
    pub searches: u64,
    /// Drains served.
    pub batches: u64,
    /// Cross-map routes served.
    pub routes: u64,
    /// Floods for a goal without a route.
    pub floods: u64,
}

/// One built map.
#[derive(Debug)]
struct Loaded {
    map_id: MapId,
    file_id: u32,
    map: Arc<PathMap>,
    /// `None` when the build failed or was cancelled.
    graph: Option<Arc<MileGraph>>,
}

/// An earlier map in the LRU.
#[derive(Debug)]
struct Cached {
    file_id: u32,
    /// Kept for the router's walks on foreign maps.
    map: Arc<PathMap>,
    graph: Arc<MileGraph>,
    used: u64,
}

/// One path's goal and tree.
#[derive(Debug, Default)]
struct PathState {
    goal: Option<MapPoint>,
    /// To the goal, or to where `reach` moved it.
    tree: Option<GoalTree>,
    /// What is known of a goal that had no route.
    reach: Option<Reach>,
}

/// The planner thread's state and batch logic, synchronous so tests can drive
/// it without a thread.
#[derive(Debug)]
pub struct PlannerCore {
    cfg: PlannerConfig,
    current: Option<Loaded>,
    cache: Vec<Cached>,
    clock: u64,
    blocked: BlockedPlanes,
    blocked_version: u64,
    paths: BTreeMap<PathId, PathState>,
    scratch: Scratch,
    stats: ServiceStats,
    /// Map id → navmesh file id: GWToolbox's table ([`default_map_files`]),
    /// each `MapLoaded` this session over it.
    map_files: BTreeMap<MapId, u32>,
    /// File id → the map's game rect, as read.
    map_rects: BTreeMap<u32, [f32; 4]>,
    /// Reads a map not loaded this session; `None`: such a map is
    /// `Unavailable`.
    source: Option<PathSource>,
    /// Files the source could not read or build this session: not read
    /// again on every walk of a route.
    failed_files: BTreeSet<u32>,
    /// The router's portal connections.
    connections: Arc<Connections>,
    /// Graph builds started, shared with the [`MilePlanner`] that runs this
    /// core, so a caller can see a build running without a sleep.
    builds_started: Arc<AtomicU64>,
}

/// How a route is searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// [`find_route`].
    Plain,
    /// [`find_route_around`].
    Around,
}

/// What [`PlannerCore::serve`] decided for one request of a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Apply,
    Skip,
}

impl PlannerCore {
    /// An empty planner: no map, no goals.
    #[must_use]
    pub fn new(cfg: PlannerConfig) -> Self {
        Self {
            cfg,
            current: None,
            cache: Vec::new(),
            clock: 0,
            blocked: BlockedPlanes::default(),
            blocked_version: 0,
            paths: BTreeMap::new(),
            scratch: Scratch::new(),
            stats: ServiceStats::default(),
            map_files: default_map_files(),
            map_rects: BTreeMap::new(),
            source: None,
            failed_files: BTreeSet::new(),
            connections: Arc::new(Connections::default_set()),
            builds_started: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The work counters.
    #[must_use]
    pub fn stats(&self) -> ServiceStats {
        self.stats
    }

    /// File ids of the earlier maps kept built, least recently used first.
    #[must_use]
    pub fn cached_file_ids(&self) -> Vec<u32> {
        let mut c: Vec<(u64, u32)> = self.cache.iter().map(|m| (m.used, m.file_id)).collect();
        c.sort_unstable();
        c.into_iter().map(|(_, f)| f).collect()
    }

    /// The current map's file id.
    #[must_use]
    pub fn current_file_id(&self) -> Option<u32> {
        self.current.as_ref().map(|c| c.file_id)
    }

    /// Which requests of a batch run: the newest `Replan`/`Route` per path
    /// not followed by a `Cancel` of that path, the last `MapLoaded`, and
    /// every other request.
    fn fates(batch: &[Envelope]) -> Vec<Fate> {
        let mut fates = vec![Fate::Apply; batch.len()];
        let mut decided: BTreeSet<PathId> = BTreeSet::new();
        let mut map_seen = false;
        for (fate, e) in fates.iter_mut().zip(batch).rev() {
            match &e.req {
                Request::Replan { path, .. } | Request::Route { path, .. } => {
                    if !decided.insert(*path) {
                        *fate = Fate::Skip;
                    }
                }
                Request::Cancel { path } => {
                    decided.insert(*path);
                }
                Request::MapLoaded { .. } => {
                    if map_seen {
                        *fate = Fate::Skip;
                    }
                    map_seen = true;
                }
                Request::Blocked { .. }
                | Request::SetGoal { .. }
                | Request::SetConnections { .. }
                | Request::Shutdown => {}
            }
        }
        fates
    }

    /// Serves one drained batch in order, appending responses to `out`.
    /// Returns `false` once a `Shutdown` was served (the rest is dropped).
    pub(super) fn serve(&mut self, batch: Vec<Envelope>, out: &mut Vec<Response>) -> bool {
        self.stats.batches = self.stats.batches.saturating_add(1);
        let fates = Self::fates(&batch);
        for (e, fate) in batch.into_iter().zip(fates) {
            if fate == Fate::Skip {
                continue;
            }
            match e.req {
                Request::MapLoaded {
                    map_id,
                    file_id,
                    map,
                } => self.load(map_id, file_id, map, &e.cancel),
                Request::Blocked { version, planes } => {
                    self.blocked = planes;
                    self.blocked_version = version;
                    self.drop_trees();
                    for reach in self.paths.values_mut().filter_map(|s| s.reach.as_mut()) {
                        reach.gates_changed();
                    }
                }
                Request::SetGoal { path, goal } => {
                    let state = self.paths.entry(path).or_default();
                    state.goal = goal;
                    state.tree = None;
                    state.reach = None;
                }
                Request::Replan { path, seq, from } => {
                    let answer = Answer::Path(self.replan(path, from));
                    out.push(Response { path, seq, answer });
                }
                Request::Route {
                    path,
                    seq,
                    from,
                    to,
                } => {
                    let answer = Answer::Route(self.route(path, from, to, &e.cancel));
                    out.push(Response { path, seq, answer });
                }
                Request::SetConnections { connections } => {
                    self.connections = connections;
                    self.drop_reaches();
                }
                Request::Cancel { path } => {
                    self.paths.remove(&path);
                }
                Request::Shutdown => return false,
            }
        }
        true
    }

    fn drop_trees(&mut self) {
        for state in self.paths.values_mut() {
            state.tree = None;
        }
    }

    fn drop_reaches(&mut self) {
        for state in self.paths.values_mut() {
            state.reach = None;
        }
    }

    /// Makes `file_id` current: the current map moves to the LRU, a cached
    /// graph is reused, else the graph is built (cancellable).
    fn load(&mut self, map_id: MapId, file_id: u32, map: Arc<PathMap>, cancel: &AtomicBool) {
        self.drop_trees();
        self.drop_reaches();
        // The map id → file id table is built from loads only.
        self.map_files.insert(map_id, file_id);
        if let Some(cur) = self.current.as_mut()
            && cur.file_id == file_id
            && cur.graph.is_some()
        {
            cur.map_id = map_id;
            cur.map = map;
            return;
        }
        self.clock = self.clock.saturating_add(1);
        if let Some(old) = self.current.take()
            && let Some(graph) = old.graph
        {
            self.cache.retain(|c| c.file_id != old.file_id);
            self.cache.push(Cached {
                file_id: old.file_id,
                map: old.map,
                graph,
                used: self.clock,
            });
        }
        let graph = if let Some(i) = self.cache.iter().position(|c| c.file_id == file_id) {
            Some(self.cache.swap_remove(i).graph)
        } else {
            self.stats.graph_builds = self.stats.graph_builds.saturating_add(1);
            self.builds_started.fetch_add(1, Ordering::Release);
            let teleports = teleports_for(map_id);
            match MileGraph::build_with(&map, teleports, self.cfg.limits, cancel) {
                Ok(g) => Some(Arc::new(g)),
                Err(MileError::Cancelled) => {
                    self.stats.cancelled_builds = self.stats.cancelled_builds.saturating_add(1);
                    None
                }
                Err(error) => {
                    tracing::warn!(file_id, %error, "milepath: the map's graph would not build");
                    None
                }
            }
        };
        while self.cache.len() > self.cfg.max_cached_maps {
            let Some(oldest) = self
                .cache
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| c.used)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.cache.swap_remove(oldest);
        }
        self.current = Some(Loaded {
            map_id,
            file_id,
            map,
            graph,
        });
    }

    /// One `Replan`: the path's tree (built or rebuilt when missing or
    /// stale), then `route_from`.
    fn replan(&mut self, path: PathId, from: MapPoint) -> MileOutcome {
        let Some(cur) = self.current.as_ref() else {
            return MileOutcome::OffMesh(End::Start);
        };
        let Some(g) = cur.graph.as_ref() else {
            return MileOutcome::OffMesh(End::Start);
        };
        let Some(state) = self.paths.get_mut(&path) else {
            return MileOutcome::OffMesh(End::Goal);
        };
        let Some(goal) = state.goal else {
            return MileOutcome::OffMesh(End::Goal);
        };
        let from = on_own_plane(&cur.map, from);
        let asked = RouteGoal {
            map: cur.map_id,
            at: Some(goal),
        };
        let goal = state
            .reach
            .as_ref()
            .and_then(|r| r.moved(asked, &cur.map, from))
            .unwrap_or(goal);
        for _ in 0..2 {
            let tree = if let Some(t) = state.tree.take() {
                t
            } else {
                self.stats.tree_builds = self.stats.tree_builds.saturating_add(1);
                match GoalTree::build(g, &cur.map, &self.blocked, goal, &mut self.scratch) {
                    Ok(t) => t,
                    Err(outcome) => return outcome,
                }
            };
            self.stats.searches = self.stats.searches.saturating_add(1);
            // `Err(Stale)`: built for something else; dropped, built again.
            if let Ok(outcome) =
                tree.route_from(g, &cur.map, &self.blocked, from, goal, &mut self.scratch)
            {
                state.tree = Some(tree);
                return outcome;
            }
        }
        // A fresh tree is never stale (same goal, planes and graph).
        MileOutcome::Cancelled
    }

    /// One search of the cross-map router over the loaded graphs.
    /// `cancel` is the request's: a newer map or a shutdown sets it, and the
    /// builds of maps not loaded this session stop on it.
    fn route_once(
        &mut self,
        from: (MapId, MapPoint),
        to: RouteGoal,
        search: Search,
        cancel: &AtomicBool,
    ) -> RouteOutcome {
        let connections = Arc::clone(&self.connections);
        let q = RouteQuery {
            src: from.0,
            start: from.1,
            dst: to.map,
            goal: to.at,
        };
        let mut meshes = PlannerMeshes { core: self, cancel };
        let mut stats = RouteStats::default();
        let mut found = match search {
            Search::Plain => find_route(&connections, &mut meshes, &q, &mut stats),
            Search::Around => find_route_around(&connections, &mut meshes, &q),
        };
        if cancel.load(Ordering::Relaxed) {
            // Its unloaded maps were not built: a route found now would take
            // them as straight legs.
            return RouteOutcome::Cancelled;
        }
        // Each leg's map rect, for the world map.
        if let Ok(route) = found.as_mut() {
            for leg in &mut route.legs {
                leg.rect = self.rect_of(leg.map);
            }
        }
        found.into()
    }

    /// Reads `map`s navmesh from the source when no graph of its
    /// file is loaded, builds it and keeps it in the cache (as a later map
    /// would be). `false`: nothing to read it from, or `cancel` was set. A
    /// file that would not read or build is not tried again this session.
    fn fetch_map(&mut self, file: u32, map: MapId, cancel: &AtomicBool) -> bool {
        if self.failed_files.contains(&file) {
            return false;
        }
        let Some(source) = self.source.clone() else {
            return false;
        };
        let Some((path_map, rect)) = (source.0)(file) else {
            tracing::debug!(file, "milepath: the map's navmesh would not read");
            self.failed_files.insert(file);
            return false;
        };
        self.map_rects.insert(file, rect);
        self.stats.graph_builds = self.stats.graph_builds.saturating_add(1);
        self.builds_started.fetch_add(1, Ordering::Release);
        let graph =
            match MileGraph::build_with(&path_map, teleports_for(map), self.cfg.limits, cancel) {
                Ok(g) => Arc::new(g),
                Err(MileError::Cancelled) => return false,
                Err(error) => {
                    tracing::warn!(file, %error, "milepath: the map's graph would not build");
                    self.failed_files.insert(file);
                    return false;
                }
            };
        self.clock = self.clock.saturating_add(1);
        self.cache.push(Cached {
            file_id: file,
            map: Arc::new(path_map),
            graph,
            used: self.clock,
        });
        while self.cache.len() > self.cfg.max_cached_maps {
            let Some(oldest) = self
                .cache
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| c.used)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.cache.swap_remove(oldest);
        }
        true
    }

    /// `map`'s graph and navmesh, read and built once when not loaded this session, and whether
    /// it is the current one.
    fn mesh(
        &mut self,
        map: MapId,
        cancel: &AtomicBool,
    ) -> Option<(Arc<MileGraph>, Arc<PathMap>, bool)> {
        let file = *self.map_files.get(&map)?;
        if !self.holds(file)
            && (cancel.load(Ordering::Relaxed) || !self.fetch_map(file, map, cancel))
        {
            return None;
        }
        if let Some(cur) = self.current.as_ref().filter(|c| c.file_id == file) {
            return Some((Arc::clone(cur.graph.as_ref()?), Arc::clone(&cur.map), true));
        }
        let c = self.cache.iter().find(|c| c.file_id == file)?;
        Some((Arc::clone(&c.graph), Arc::clone(&c.map), false))
    }

    /// Whether navmesh file `file` is loaded: the current map's or cached.
    fn holds(&self, file: u32) -> bool {
        self.current.as_ref().is_some_and(|c| c.file_id == file)
            || self.cache.iter().any(|c| c.file_id == file)
    }

    /// `map`'s game rect: as read, else from the source.
    fn rect_of(&mut self, map: MapId) -> Option<[f32; 4]> {
        let file = *self.map_files.get(&map)?;
        if let Some(&r) = self.map_rects.get(&file) {
            return Some(r);
        }
        let (_, rect) = (self.source.as_ref()?.0)(file)?;
        self.map_rects.insert(file, rect);
        Some(rect)
    }

    /// The reader for maps not loaded this session.
    #[must_use]
    pub fn with_source(mut self, source: Option<PathSource>) -> Self {
        self.source = source;
        self
    }
}

/// The router's view of the planner's loaded maps.
struct PlannerMeshes<'a> {
    core: &'a mut PlannerCore,
    /// The route request's cancel flag.
    cancel: &'a AtomicBool,
}

impl Meshes for PlannerMeshes<'_> {
    /// A tabled map's file, while its navmesh can be walked: loaded this
    /// session, or readable through the source. Without a source a map
    /// never loaded is `Unavailable` (`PlannerCore`'s `source`); the
    /// table alone does not make it routable.
    fn file_id(&self, map: MapId) -> Option<u32> {
        let file = *self.core.map_files.get(&map)?;
        let readable = self.core.source.is_some() && !self.core.failed_files.contains(&file);
        (readable || self.core.holds(file)).then_some(file)
    }

    fn continent(&self, _map: MapId) -> Option<u32> {
        // Eden has no area table yet: no same-continent prune.
        None
    }

    fn walk(&mut self, map: MapId, from: MapPoint, to: MapPoint) -> Walk {
        let Some((graph, path_map, current)) = self.core.mesh(map, self.cancel) else {
            return Walk::Unavailable;
        };
        let core = &mut *self.core;
        let none = BlockedPlanes::default();
        let blocked = if current { &core.blocked } else { &none };
        if path_map.trapezoid_count() == 0 {
            return Walk::NoData;
        }
        match find(&graph, &path_map, blocked, from, to, &mut core.scratch) {
            MileOutcome::Found(r) => Walk::Route(r),
            _ => Walk::Unreachable,
        }
    }
}

/// The planner thread and its two channels.
#[derive(Debug)]
pub struct MilePlanner {
    requests: Sender<Envelope>,
    responses: Receiver<Response>,
    /// The cancel flag the newest `MapLoaded` carries.
    build_cancel: Arc<AtomicBool>,
    /// The thread's [`PlannerCore`] builds started.
    builds_started: Arc<AtomicU64>,
    thread: Option<JoinHandle<ServiceStats>>,
}

impl MilePlanner {
    /// Graph builds the thread has started (it bumps the count just before
    /// a build runs).
    #[must_use]
    pub fn builds_started(&self) -> u64 {
        self.builds_started.load(Ordering::Acquire)
    }

    /// Starts the `milepath-planner` thread. Call only when the mod is on
    /// (off means no thread).
    ///
    /// # Errors
    ///
    /// The OS refused the thread.
    pub fn spawn(cfg: PlannerConfig) -> std::io::Result<Self> {
        Self::spawn_with(cfg, None)
    }

    /// [`Self::spawn`] with a file reader for maps not loaded this
    /// session.
    ///
    /// # Errors
    ///
    /// The OS refused the thread.
    pub fn spawn_with(cfg: PlannerConfig, source: Option<PathSource>) -> std::io::Result<Self> {
        let (requests, inbox) = mpsc::channel::<Envelope>();
        let (outbox, responses) = mpsc::channel::<Response>();
        let core = PlannerCore::new(cfg).with_source(source);
        let builds_started = Arc::clone(&core.builds_started);
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || run(core, &inbox, &outbox))?;
        Ok(Self {
            requests,
            responses,
            build_cancel: Arc::new(AtomicBool::new(false)),
            builds_started,
            thread: Some(thread),
        })
    }

    /// Stops the thread and joins it; its work counters, or `None` when it
    /// had panicked.
    pub fn shutdown(mut self) -> Option<ServiceStats> {
        self.stop()
    }

    fn stop(&mut self) -> Option<ServiceStats> {
        let thread = self.thread.take()?;
        self.send(Request::Shutdown);
        thread.join().ok()
    }
}

impl Planner for MilePlanner {
    fn send(&mut self, r: Request) {
        let cancel = match r {
            // A newer map or a shutdown stops the build running, from here:
            // the planner thread is busy in it and reads no queue.
            Request::MapLoaded { .. } => {
                self.build_cancel.store(true, Ordering::Relaxed);
                self.build_cancel = Arc::new(AtomicBool::new(false));
                Arc::clone(&self.build_cancel)
            }
            Request::Shutdown => {
                self.build_cancel.store(true, Ordering::Relaxed);
                Arc::clone(&self.build_cancel)
            }
            _ => Arc::clone(&self.build_cancel),
        };
        // A dead thread (it panicked) answers nothing; the controller's
        // timeout covers it.
        let _ = self.requests.send(Envelope { req: r, cancel });
    }

    fn poll(&mut self, out: &mut Vec<Response>) {
        loop {
            match self.responses.try_recv() {
                Ok(r) => out.push(r),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
            }
        }
    }
}

impl Drop for MilePlanner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The thread's loop: block for one request, drain the rest, serve.
fn run(
    mut core: PlannerCore,
    inbox: &Receiver<Envelope>,
    outbox: &Sender<Response>,
) -> ServiceStats {
    let mut out = Vec::new();
    while let Ok(first) = inbox.recv() {
        let mut batch = vec![first];
        while let Ok(e) = inbox.try_recv() {
            batch.push(e);
        }
        let more = core.serve(batch, &mut out);
        for r in out.drain(..) {
            if outbox.send(r).is_err() {
                return core.stats();
            }
        }
        if !more {
            break;
        }
    }
    core.stats()
}

#[cfg(test)]
mod tests;
