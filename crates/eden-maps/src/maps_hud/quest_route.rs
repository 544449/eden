//! The quest path on the maps: the session's quests
//! as `eden_client::quest_path::QuestGoal`s, the controller ticked each frame, and its
//! primitives handed to the three surfaces. A **mod**: with `EdenPref::QuestPath` off nothing
//! here runs and no planner exists.
//!
//! **The planner is `eden_pathing::milepath::MilePlanner`**: one `milepath-planner` thread,
//! spawned when the mod turns on and joined when it turns off. It is fed here, ahead of each
//! tick: the session map's navmesh and file id (`Request::MapLoaded`, once per map) and its
//! blocked planes from `StoC 273` (`Request::Blocked`, on a change; `eden_pathing::blocked`).
//!
//! Eden-original wiring; the rules are `eden_client::quest_path`'s (GWToolbox-derived).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eden_client::maps::compass::GamePos;
use eden_client::maps::overlay::OverlayPrim;
use eden_client::options::QuestPathPrefs;
use eden_client::quest_path::{CUSTOM_MARKER, QuestGoal, QuestPaths};
use eden_pathing::milepath::{MapId, MilePlanner, Planner, PlannerConfig, Request, Response};
use eden_pathing::{BlockedPlanes, MapPoint, PathMap};

/// The planner behind the controller: the real thread, or (tests) a stand-in.
#[derive(Debug)]
enum Backend {
    /// The planner's thread.
    Mile(MilePlanner),
    /// The straight-line stand-in.
    #[cfg(any(test, feature = "test-support"))]
    Straight(StraightPlanner),
}

impl Planner for Backend {
    fn send(&mut self, r: Request) {
        match self {
            Self::Mile(p) => p.send(r),
            #[cfg(any(test, feature = "test-support"))]
            Self::Straight(p) => p.send(r),
        }
    }

    fn poll(&mut self, out: &mut Vec<Response>) {
        match self {
            Self::Mile(p) => p.poll(out),
            #[cfg(any(test, feature = "test-support"))]
            Self::Straight(p) => p.poll(out),
        }
    }
}

/// The session map's navmesh, as `super::MapsHud` loaded it: its file id, the navmesh, and the
/// section-4 prop tags (tag → prop index) the blocked planes need.
#[derive(Debug, Clone)]
pub struct Navmesh {
    /// The map file id (the planner's LRU key).
    pub file_id: u32,
    /// The navmesh.
    pub map: Arc<PathMap>,
    /// Tag → prop index (the first record of a tag).
    pub tags: BTreeMap<u16, u16>,
}

/// What the planner was last told: the map, and the blocked planes.
#[derive(Debug, Default)]
struct Fed {
    map: Option<(u32, MapId)>,
    prop_version: Option<u64>,
    blocked: BTreeSet<u32>,
    blocked_version: u64,
}

/// The stand-in (tests and the shots that have no real map): a straight segment from the
/// start to the path's goal; every cross-map route "no route".
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct StraightPlanner {
    goals: BTreeMap<eden_pathing::milepath::PathId, MapPoint>,
    answers: Vec<Response>,
    /// Every request's kind, in order (the feed tests read it).
    log: Vec<&'static str>,
}

#[cfg(any(test, feature = "test-support"))]
impl Planner for StraightPlanner {
    fn send(&mut self, r: Request) {
        use eden_pathing::milepath::{Answer, MileOutcome, MileRoute, RouteOutcome};
        match r {
            Request::SetGoal { path, goal } => {
                self.log.push("goal");
                match goal {
                    Some(g) => self.goals.insert(path, g),
                    None => self.goals.remove(&path),
                };
            }
            Request::Replan { path, seq, from } => {
                let outcome = match self.goals.get(&path) {
                    Some(&g) => MileOutcome::Found(MileRoute {
                        points: vec![from, g],
                        cost: (g.x - from.x).hypot(g.y - from.y),
                    }),
                    None => MileOutcome::OffMesh(eden_pathing::milepath::End::Goal),
                };
                self.answers.push(Response {
                    path,
                    seq,
                    answer: Answer::Path(outcome),
                });
            }
            Request::Route { path, seq, .. } => self.answers.push(Response {
                path,
                seq,
                answer: Answer::Route(RouteOutcome::NoRoute),
            }),
            Request::Cancel { path } => {
                self.goals.remove(&path);
                self.answers.retain(|a| a.path != path);
            }
            Request::MapLoaded { .. } => self.log.push("map"),
            Request::Blocked { .. } => self.log.push("blocked"),
            // `Shutdown`, and any later request, ask nothing of the stand-in.
            _ => {}
        }
    }

    fn poll(&mut self, out: &mut Vec<Response>) {
        out.append(&mut self.answers);
    }
}

/// The controller, its planner while the mod is on, and this frame's primitives.
#[derive(Debug, Default)]
pub struct QuestRoute {
    paths: QuestPaths,
    planner: Option<Backend>,
    /// The thread would not start: not retried until the mod is switched off and on.
    spawn_failed: bool,
    /// Tests: the stand-in instead of the thread.
    #[cfg(any(test, feature = "test-support"))]
    stand_in: bool,
    /// The session map's navmesh, once loaded.
    navmesh: Option<Navmesh>,
    fed: Fed,
    /// This frame's primitives (`QuestPaths::overlays`).
    pub prims: Vec<OverlayPrim>,
    /// A cross-map route is in flight (`QuestPaths::routing`).
    pub routing: bool,
    /// Whether the custom marker is the active goal.
    marker: MarkerTurn,
    /// Reads a map not loaded this session for the planner.
    source: Option<eden_pathing::milepath::service::PathSource>,
    /// Map id → its game rect (the map rect query): the session map's,
    /// and each cross-map leg's as the planner read it.
    map_rects: std::collections::BTreeMap<u32, [f32; 4]>,
}

/// The custom marker's turn as the active goal (GWToolbox's
/// `SetCustomQuestMarker(…, true)` makes it the active quest,
/// `QuestModule.cpp:697`; choosing another quest ends that).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MarkerTurn {
    /// Not active.
    #[default]
    Off,
    /// Active over this active quest (`None`: there was none).
    Over(Option<u32>),
}

/// One frame's quest inputs (`super::MapsHud`'s quest state).
#[derive(Clone, Copy, Debug)]
pub struct QuestInputs<'a> {
    /// The session's mission id.
    pub mission: Option<u32>,
    /// The controlled agent.
    pub player: Option<GamePos>,
    /// Each quest's marker, by id (the log's order).
    pub points: &'a BTreeMap<u32, [f32; 2]>,
    /// Each quest's `mapTo`.
    pub maps: &'a BTreeMap<u32, u32>,
    /// The active quest.
    pub active: Option<u32>,
    /// The custom marker's goal (`eden_client::maps::marker`), if placed.
    pub marker: Option<QuestGoal>,
    /// Each prop tag's merged `273 PropState` bits (a set bit: that layer closed).
    pub prop_states: &'a BTreeMap<u16, u32>,
    /// Grows whenever `prop_states` changes.
    pub prop_version: u64,
}

impl QuestRoute {
    /// The straight-line stand-in instead of the thread (tests, synthetic shots).
    #[cfg(any(test, feature = "test-support"))]
    pub fn stand_in() -> Self {
        Self {
            stand_in: true,
            ..Self::default()
        }
    }

    /// The session map's navmesh (`None`: no map, or it would not load).
    pub fn set_navmesh(&mut self, navmesh: Option<Navmesh>) {
        self.navmesh = navmesh;
    }

    /// The navmesh's file id, if one is loaded.
    pub fn navmesh_file(&self) -> Option<u32> {
        self.navmesh.as_ref().map(|n| n.file_id)
    }

    /// The loaded navmesh (the terrain line's drape planes).
    pub fn navmesh_map(&self) -> Option<&PathMap> {
        self.navmesh.as_ref().map(|n| &*n.map)
    }

    /// Starts the planner (the mod just turned on).
    fn spawn(&mut self) -> Option<&mut Backend> {
        #[cfg(any(test, feature = "test-support"))]
        if self.stand_in {
            return Some(
                self.planner
                    .insert(Backend::Straight(StraightPlanner::default())),
            );
        }
        if self.spawn_failed {
            return None;
        }
        match MilePlanner::spawn_with(PlannerConfig::default(), self.source.clone()) {
            Ok(p) => Some(self.planner.insert(Backend::Mile(p))),
            Err(error) => {
                tracing::warn!(%error, "quest path: the planner thread would not start");
                self.spawn_failed = true;
                None
            }
        }
    }

    /// The map and blocked-plane feeds, before the tick (a `SetGoal` after a new map must
    /// follow its `MapLoaded`). `true` when the planner was handed another map.
    fn feed(
        planner: &mut Backend,
        navmesh: Option<&Navmesh>,
        fed: &mut Fed,
        map_id: MapId,
        q: &QuestInputs<'_>,
    ) -> bool {
        let Some(nav) = navmesh else {
            return false;
        };
        let reloaded = fed.map != Some((nav.file_id, map_id));
        if reloaded {
            fed.map = Some((nav.file_id, map_id));
            fed.prop_version = None;
            fed.blocked.clear();
            planner.send(Request::MapLoaded {
                map_id,
                file_id: nav.file_id,
                map: Arc::clone(&nav.map),
            });
        }
        if fed.prop_version != Some(q.prop_version) {
            fed.prop_version = Some(q.prop_version);
            let planes =
                eden_pathing::blocked::blocked_planes(&nav.map, &nav.tags, q.prop_states).0;
            if planes != fed.blocked {
                fed.blocked.clone_from(&planes);
                fed.blocked_version = fed.blocked_version.saturating_add(1);
                planner.send(Request::Blocked {
                    version: fed.blocked_version,
                    planes: BlockedPlanes(planes),
                });
            }
        }
        reloaded
    }

    /// The real planner runs (not the tests' stand-in, which needs no navmesh).
    #[cfg(any(test, feature = "test-support"))]
    const fn needs_navmesh(&self) -> bool {
        !self.stand_in
    }

    /// The real planner runs: always outside the tests.
    #[cfg(not(any(test, feature = "test-support")))]
    #[allow(clippy::unused_self, reason = "the tests' twin reads `stand_in`")]
    const fn needs_navmesh(&self) -> bool {
        true
    }

    /// Whether a planner exists (the mod is on).
    #[cfg(test)]
    const fn planning(&self) -> bool {
        self.planner.is_some()
    }

    /// "Place Marker": the marker becomes the active goal over `active`.
    pub const fn marker_placed(&mut self, active: Option<u32>) {
        self.marker = MarkerTurn::Over(active);
    }

    /// "Remove Marker".
    pub const fn marker_removed(&mut self) {
        self.marker = MarkerTurn::Off;
    }

    /// One frame. Off: the paths and the planner go.
    pub fn frame(&mut self, prefs: QuestPathPrefs, now_ms: u64, q: QuestInputs<'_>) {
        self.prims.clear();
        self.routing = false;
        if !prefs.enabled {
            if let Some(mut planner) = self.planner.take() {
                self.paths.clear(&mut planner);
            }
            self.spawn_failed = false;
            self.fed = Fed::default();
            return;
        }
        if self.planner.is_none() && self.spawn().is_none() {
            return;
        }
        let needs_navmesh = self.needs_navmesh();
        let Some(planner) = self.planner.as_mut() else {
            return;
        };
        let Some(mission) = q.mission else {
            return;
        };
        // Without the session map's navmesh the planner still holds the last
        // map, so a re-plan there drew the old map's route: no paths until it
        // loads.
        if self.navmesh.is_none() && needs_navmesh {
            self.paths.clear(planner);
            self.fed.map = None;
            return;
        }
        let reloaded = Self::feed(
            planner,
            self.navmesh.as_ref(),
            &mut self.fed,
            MapId(mission),
            &q,
        );
        // A new map in the planner (the navmesh can land a frame apart from
        // the session's mission, either order): every path is planned again
        // on it (`QuestPaths::tick` clears only on a mission change).
        if reloaded {
            self.paths.clear(planner);
        }
        #[allow(clippy::cast_precision_loss, reason = "1..=1000")]
        let recalc = prefs.recalc_distance as f32;
        self.paths.cfg.recalc_distance = recalc;
        // "Show paths to all quests".
        self.paths.cfg.all_quests = prefs.all_quests;
        let mut goals: Vec<QuestGoal> = q
            .points
            .iter()
            .map(|(&id, &pt)| QuestGoal::from_log(id, pt, q.maps.get(&id).copied().unwrap_or(0)))
            .collect();
        // The marker sorts last, as GWToolbox's custom quest id is above every real one.
        goals.extend(q.marker);
        let active = active_goal(&mut self.marker, &q);
        // `TagView` has no plane; the planner locates the point (plane 0, the terrain).
        let player = q.player.map(|p| MapPoint::new(p.x, p.y, 0));
        self.paths
            .tick(now_ms, player, MapId(mission), &goals, active, planner);
        self.routing = self.paths.routing(now_ms);
        if let Some(player) = player {
            // Other maps' legs on the world map, each by its zone's
            // world-map rect and its own game rect (the world-map position).
            for path in self.paths.paths() {
                for leg in path.legs_away() {
                    if let Some(rect) = leg.rect {
                        self.map_rects.insert(leg.map.0, rect);
                    }
                }
            }
            let rects = &self.map_rects;
            let project = |map: MapId, p: MapPoint| {
                let [x0, y0, x1, y1] = *rects.get(&map.0)?;
                let zone = super::map_tables().zone(map.0)?;
                let bounds = eden_client::maps::marker::world_bounds(zone)?;
                // `None` on a degenerate zone rect: never a collapsed line.
                eden_client::maps::overlay::game_to_world(
                    bounds,
                    eden_client::maps::world_map::Rect4f { x0, y0, x1, y1 },
                    [p.x, p.y],
                )
            };
            // The Options' line colour and width for every surface.
            self.prims =
                self.paths
                    .overlays(player, (active, prefs.line_colour, prefs.width()), &project);
        }
    }
}

impl QuestRoute {
    /// The planner's reader for maps not loaded this session (set
    /// before the planner starts; a running one keeps its own).
    pub fn set_path_source(&mut self, source: eden_pathing::milepath::service::PathSource) {
        self.source = Some(source);
    }

    /// The session map's game rect, for its own legs' projection.
    pub fn set_map_rect(&mut self, map: u32, rect: [f32; 4]) {
        self.map_rects.insert(map, rect);
    }

    /// `map`'s game rect, once known (the session map's, or a
    /// route leg's as the planner read it).
    pub fn map_rect(&self, map: u32) -> Option<[f32; 4]> {
        self.map_rects.get(&map).copied()
    }

    /// The custom marker is the active goal this frame (it took
    /// the active quest's place and that quest is still active).
    pub fn marker_is_active(&self, active: Option<u32>, has_marker: bool) -> bool {
        matches!(self.marker, MarkerTurn::Over(over) if has_marker && over == active)
    }
}

/// The active goal: the marker while the active quest is still the one it
/// replaced, else the active quest; another quest chosen (or the marker gone)
/// ends the marker's turn.
fn active_goal(turn: &mut MarkerTurn, q: &QuestInputs<'_>) -> Option<u32> {
    match *turn {
        MarkerTurn::Over(over) if q.marker.is_some() && over == q.active => Some(CUSTOM_MARKER),
        MarkerTurn::Over(_) => {
            *turn = MarkerTurn::Off;
            q.active
        }
        MarkerTurn::Off => q.active,
    }
}

#[cfg(test)]
mod tests;
