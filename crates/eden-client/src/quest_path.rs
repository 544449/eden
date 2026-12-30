//! The quest-path controller: which quests get a drawn path,
//! what each path's goal is, and when it asks the `MilePath` planner again. A pure state machine:
//! time is a parameter, the planner is the [`Planner`] seam, and nothing here blocks or sends.
//!
//! A **mod**: off by default, local, never on the wire. Nothing in
//! [`eden_pathing`], `crate::world` or the session reads it.
//!
//! | GWToolbox (`Modules/QuestModule.cpp`) | Here |
//! |---|---|
//! | `IsActiveQuestPath` (`:92-108`): the active quest; with "all quests", the first quest in the log with each marker | [`QuestPaths::tick`]'s wanted set |
//! | `RefreshQuestPath` (`:439-484`): custom marker, marker, or the cross-map/far `map_to` rule; a goal moved > 10 world-map units cancels the calculation and the back-off | [`QuestPath`] `refresh`, [`resolve`] |
//! | `Recalculate` (`:310-335`): same map unless latched cross-map | `recalculate` |
//! | `RecalculateMap` / `RecalculateWorld` (`:203-308`): a stale `calculation_id` dropped; the goal moved mid-calculation → re-plot; a same-map failure → latched cross-map route | `on_response` |
//! | `TrimLeadingWaypoints` (`:338-355`) | `trim` |
//! | `Update` (`:357-382`): per-path 33 ms throttle, 5 s in-flight timeout, 10 s failure back-off, re-plan after `path_recalc_distance` | `update` |
//! | `OnMapLoaded` → `ClearCalculatedPaths` (`:570-580`) | [`QuestPaths::tick`] on a new map |
//!
//! # Where Eden's rules replace GWToolbox's
//!
//! - **Goals stay in game coordinates.** GWToolbox keeps every goal as a world-map point. Here a
//!   goal on this map is its `MapPoint`, and a goal on another map is a [`RouteGoal`] (the map,
//!   and a point on it when known): the planner's legs stay in their own maps' coordinates.
//!   The "moved > 10 world-map units" test is the same distance in game units
//!   (`10 × 96`, one transform's scale on both points); a goal that changes map has moved.
//! - **A goal re-resolves when its input changes** (the quest's marker or `map_to`, the active
//!   quest, a new map). GWToolbox re-resolves on its quest UI messages, which carry the same
//!   changes. Assumed: no visible difference.
//! - **No goal means no requests.** GWToolbox keeps the old `goal_world` when a goal goes away
//!   (`:468-476` clears the route but not the goal), so a later move re-plots the old route.
//!   A goal of `(INF, INF)` is no goal.
//! - **`map_to`'s marker.** GWToolbox routes to the destination map's world-map label point
//!   (`GetMapMarkerWorldPos`); Eden routes to the map itself ([`RouteGoal::at`] `None`, its
//!   arrival portal).
//! - **A goal on ground nobody can reach** ([`RouteOutcome::Found`]'s `moved`): the path ends
//!   at the closest point that can be reached. The goal kept here stays the marker's own, so a
//!   moved marker and a late answer are told as for any other goal.
//! - The calculation id is per [`QuestPaths`] (GWToolbox's is global); a removed path's id is
//!   never reused, so a late answer for it finds nothing.
//!
//! Source: rules and constants transcribed from GWToolbox++ (MIT), `origin/dev` `9f86760fe`
//! (2026-10-10), `GWToolboxdll/Modules/QuestModule.cpp` (`CalculatedQuestPath`,
//! `RefreshQuestPath`, `IsActiveQuestPath`) and `Windows/Pathfinding/PathfindingWindow.h`
//! (`path_recalc_distance`). The state layout is Eden's own.

pub mod drape;
pub mod qol;

use std::collections::BTreeMap;

use eden_pathing::MapPoint;
use eden_pathing::milepath::{
    Answer, Leg, MapId, MileOutcome, PathId, Planner, Request, Response, RouteGoal, RouteOutcome,
};

use crate::maps::line_width::LineWidth;
use crate::maps::overlay::{OverlayPrim, Polyline, Space};
use crate::maps::transform::{WORLD_MAP_UNIT, WorldMapPos};

/// The active quest's line, `0xAARRGGBB` (GWToolbox's `color_quest_line`,
/// `Widgets/Minimap/SymbolsRenderer.h:22`).
pub const ACTIVE_RGBA: u32 = 0xFF22_EF22;
/// Another quest's line (`color_other_quests`, `:23`): alpha 0, so it is not seen.
pub const OTHERS_RGBA: u32 = 0x0000_6400;

/// The custom map marker's quest id (GWToolbox injects quest `0xFDD`; Eden's marker is a local
/// goal only and maps to [`PathId::MARKER`]).
pub const CUSTOM_MARKER: u32 = PathId::MARKER.0;

/// GWToolbox's `path_recalc_distance` default (`PathfindingWindow.h` `Settings`).
pub const RECALC_DISTANCE: f32 = 5.0;
/// `Update`'s per-path throttle (`QuestModule.cpp:360`).
pub const THROTTLE_MS: u64 = 33;
/// `failed_route_backoff` (`:375`).
pub const FAILURE_BACKOFF_MS: u64 = 10_000;
/// `IsCalculating`'s in-flight timeout (`:133`).
pub const CALC_TIMEOUT_MS: u64 = 5_000;
/// `RefreshQuestPath`'s goal move, world-map units (`:477`).
pub const GOAL_MOVE_WORLD: f32 = 10.0;
/// `waypoint_reached_sqr`'s radius, "adjacent range" (`:347`): the client's skill-table radius;
/// GWToolbox/GWCA use 166.
pub const REACHED_RADIUS: f32 = 156.0;
/// `marker_far`'s distance (`:462`).
pub const MARKER_FAR: f32 = 5_000.0;

/// The controller's settings (GWToolbox's `QuestPathConfig`, `recalc_distance` and
/// `all_quests`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuestPathConfig {
    /// Movement before a re-plan, game units.
    pub recalc_distance: f32,
    /// Per-path `Update` throttle.
    pub throttle_ms: u64,
    /// No re-plan this long after a failed route.
    pub failure_backoff_ms: u64,
    /// An unanswered request stops counting as in flight after this long.
    pub calc_timeout_ms: u64,
    /// A goal moved further than this (world-map units) is a new goal.
    pub goal_move_world: f32,
    /// Standing this close to waypoint 1 passes it.
    pub reached_radius: f32,
    /// A cross-map quest's marker further than this routes to `map_to` instead.
    pub marker_far: f32,
    /// A path for every quest, not only the active one (`show_paths_to_all_quests`).
    pub all_quests: bool,
}

impl Default for QuestPathConfig {
    fn default() -> Self {
        Self {
            recalc_distance: RECALC_DISTANCE,
            throttle_ms: THROTTLE_MS,
            failure_backoff_ms: FAILURE_BACKOFF_MS,
            calc_timeout_ms: CALC_TIMEOUT_MS,
            goal_move_world: GOAL_MOVE_WORLD,
            reached_radius: REACHED_RADIUS,
            marker_far: MARKER_FAR,
            all_quests: false,
        }
    }
}

/// One quest's goal input, from the quest model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuestGoal {
    /// The quest id ([`CUSTOM_MARKER`] for the custom marker).
    pub quest: u32,
    /// The marker; `None` for `(+INF, +INF)`. A quest's marker is in the **current** map's game
    /// coordinates; the custom marker's is in `map_to`'s.
    pub marker: Option<MapPoint>,
    /// `mapTo`; `None` for 0.
    pub map_to: Option<MapId>,
}

impl QuestGoal {
    /// The quest log's fields: a non-finite marker is none, `map_to` 0 is none.
    #[must_use]
    pub fn from_log(quest: u32, marker: [f32; 2], map_to: u32) -> Self {
        let [x, y] = marker;
        let p = MapPoint::new(x, y, 0);
        Self {
            quest,
            marker: p.is_finite().then_some(p),
            map_to: (map_to != 0).then_some(MapId(map_to)),
        }
    }
}

/// A resolved goal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A point on the current map.
    Here(MapPoint),
    /// Another map (or this one by way of others, once a same-map route failed).
    Away(RouteGoal),
}

/// `RefreshQuestPath`'s goal (`QuestModule.cpp:452-467`): the custom marker owns its point; a
/// quest heading for another map whose marker is missing or further than `marker_far` routes to
/// `map_to`; else the marker; else none.
#[must_use]
pub fn resolve(
    goal: &QuestGoal,
    player: MapPoint,
    here: MapId,
    cfg: &QuestPathConfig,
) -> Option<Target> {
    if goal.quest == CUSTOM_MARKER {
        return match goal.map_to {
            Some(map) if map != here => Some(Target::Away(RouteGoal {
                map,
                at: goal.marker,
            })),
            _ => goal.marker.map(Target::Here),
        };
    }
    let cross_map = goal.map_to.filter(|&m| m != here);
    let far = goal
        .marker
        .is_some_and(|m| dist2(player, m) > cfg.marker_far * cfg.marker_far);
    match (cross_map, goal.marker) {
        (Some(map), None) => Some(Target::Away(RouteGoal { map, at: None })),
        (Some(map), Some(_)) if far => Some(Target::Away(RouteGoal { map, at: None })),
        (_, Some(m)) => Some(Target::Here(m)),
        (None, None) => None,
    }
}

/// `GetSquareDistance(goal, goal_world) > 10²` in game units.
fn moved(old: Option<Target>, new: Target, cfg: &QuestPathConfig) -> bool {
    let limit = cfg.goal_move_world * WORLD_MAP_UNIT;
    let far = |a: MapPoint, b: MapPoint| dist2(a, b) > limit * limit;
    match (old, new) {
        (Some(Target::Here(a)), Target::Here(b)) => far(a, b),
        (Some(Target::Away(a)), Target::Away(b)) => {
            a.map != b.map
                || match (a.at, b.at) {
                    (Some(p), Some(q)) => far(p, q),
                    (None, None) => false,
                    (Some(_), None) | (None, Some(_)) => true,
                }
        }
        (None | Some(Target::Here(_)), Target::Away(_))
        | (None | Some(Target::Away(_)), Target::Here(_)) => true,
    }
}

fn dist2(a: MapPoint, b: MapPoint) -> f32 {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    dx * dx + dy * dy
}

/// The request in flight: its `seq`, the goal it was for, where it started, and whether it is a
/// cross-map `Route` (GWToolbox's `PathCalcScope`, which only `CalculateRoute` holds for the quest
/// path: `PathfindingWindow.cpp:3013`).
#[derive(Clone, Copy, Debug)]
struct InFlight {
    seq: u64,
    goal: Target,
    from: MapPoint,
    route: bool,
}

/// What a path step needs besides the path.
struct Ctx<'a> {
    now: u64,
    player: MapPoint,
    here: MapId,
    cfg: &'a QuestPathConfig,
    planner: &'a mut dyn Planner,
    seq: &'a mut u64,
}

/// One quest's path (`CalculatedQuestPath`).
#[derive(Clone, Debug)]
pub struct QuestPath {
    path: PathId,
    /// The input the goal was last resolved from.
    input: Option<QuestGoal>,
    /// `goal_world`.
    goal: Option<Target>,
    /// `goal_cross_map`: a same-map route failed for this goal.
    cross_map: bool,
    /// The goal the planner holds for this path (`SetGoal`).
    planner_goal: Option<MapPoint>,
    /// `calculated_from` (x, y).
    calculated_from: Option<[f32; 2]>,
    /// `calculated_to`.
    calculated_to: Option<Target>,
    calculated_at: Option<u64>,
    route_failed_at: Option<u64>,
    last_check: Option<u64>,
    /// `calculating`: when the request in flight was sent.
    calculating: Option<u64>,
    inflight: Option<InFlight>,
    /// `route_map`: the current map's part, game coordinates.
    route_here: Vec<MapPoint>,
    /// The other maps' legs (GWToolbox's `route_world`).
    legs_away: Vec<Leg>,
}

impl QuestPath {
    fn new(path: PathId) -> Self {
        Self {
            path,
            input: None,
            goal: None,
            cross_map: false,
            planner_goal: None,
            calculated_from: None,
            calculated_to: None,
            calculated_at: None,
            route_failed_at: None,
            last_check: None,
            calculating: None,
            inflight: None,
            route_here: Vec::new(),
            legs_away: Vec::new(),
        }
    }

    /// The path's id.
    #[must_use]
    pub const fn id(&self) -> PathId {
        self.path
    }

    /// The resolved goal.
    #[must_use]
    pub const fn goal(&self) -> Option<Target> {
        self.goal
    }

    /// The current map's part of the route (trimmed; the head is not re-anchored).
    #[must_use]
    pub fn route_here(&self) -> &[MapPoint] {
        &self.route_here
    }

    /// The other maps' legs.
    #[must_use]
    pub fn legs_away(&self) -> &[Leg] {
        &self.legs_away
    }

    /// The current map's part as a [`Space::Game`] polyline whose point 0 is the player
    /// (GWToolbox's `from_player_pos` on segment 0, `QuestModule.cpp:168`); `None` under two
    /// points.
    #[must_use]
    pub fn overlay(&self, player: MapPoint, rgba: u32, width: LineWidth) -> Option<OverlayPrim> {
        let (_, rest) = self.route_here.split_first()?;
        if rest.is_empty() {
            return None;
        }
        let head = std::iter::once(player);
        let points = head.clone().chain(rest.iter().copied());
        Some(OverlayPrim::Polyline(Polyline {
            points: points.clone().map(|p| [p.x, p.y]).collect(),
            planes: points.map(|p| p.plane).collect(),
            space: Space::Game,
            width,
            rgba,
        }))
    }

    /// The other maps' legs as [`Space::WorldMap`] polylines, one per leg (GWToolbox breaks
    /// at `PATH_BREAK`). `project` places a point of a map on the world map; a leg it cannot
    /// place is skipped (never a collapsed leg).
    #[must_use]
    pub fn legs_overlay(
        &self,
        rgba: u32,
        width: LineWidth,
        project: &dyn Fn(MapId, MapPoint) -> Option<WorldMapPos>,
    ) -> Vec<OverlayPrim> {
        self.legs_away
            .iter()
            .filter_map(|leg| {
                let points = leg
                    .points
                    .iter()
                    .map(|&p| project(leg.map, p).map(|w| [w.x, w.y]))
                    .collect::<Option<Vec<_>>>()?;
                (points.len() >= 2).then(|| {
                    OverlayPrim::Polyline(Polyline {
                        points,
                        planes: Vec::new(),
                        space: Space::WorldMap,
                        width,
                        rgba,
                    })
                })
            })
            .collect()
    }

    /// `IsCalculating`: a request sent less than `calc_timeout_ms` ago is unanswered.
    #[must_use]
    pub fn is_calculating(&self, now_ms: u64, cfg: &QuestPathConfig) -> bool {
        self.calculating
            .is_some_and(|t| now_ms.saturating_sub(t) < cfg.calc_timeout_ms)
    }

    /// A cross-map route is in flight (`PathfindingWindow::IsCalculatingPath`, the world map's
    /// "Calculating path..." text, `WorldMapWidget.cpp:1290-1296`). A same-map re-plan does not
    /// count: `RecalculateSegment` holds no `PathCalcScope`.
    #[must_use]
    pub fn routing(&self, now_ms: u64, cfg: &QuestPathConfig) -> bool {
        self.is_calculating(now_ms, cfg) && self.inflight.is_some_and(|f| f.route)
    }

    /// `CancelCalculation`: nothing in flight; a late answer finds no match.
    fn cancel(&mut self) {
        self.calculating = None;
        self.inflight = None;
    }

    /// `BeginCalculation`.
    fn begin(&mut self, cx: &mut Ctx<'_>) -> u64 {
        *cx.seq = cx.seq.saturating_add(1);
        self.calculating = Some(cx.now);
        *cx.seq
    }

    /// `RefreshQuestPath` for this path's new input.
    fn refresh(&mut self, input: QuestGoal, cx: &mut Ctx<'_>) {
        self.input = Some(input);
        let Some(target) = resolve(&input, cx.player, cx.here, cx.cfg) else {
            self.cancel();
            self.goal = None;
            self.route_here.clear();
            self.legs_away.clear();
            self.calculated_at = None;
            self.route_failed_at = None;
            return;
        };
        if moved(self.goal, target, cx.cfg) {
            self.cancel();
            self.route_failed_at = None;
        }
        self.goal = Some(target);
        self.recalculate(cx.player, cx);
    }

    /// `Recalculate`.
    fn recalculate(&mut self, from: MapPoint, cx: &mut Ctx<'_>) {
        if self.is_calculating(cx.now, cx.cfg) {
            return;
        }
        let Some(goal) = self.goal else {
            return;
        };
        let from_xy = [from.x, from.y];
        if self.calculated_from == Some(from_xy) && self.calculated_to == Some(goal) {
            return;
        }
        if self.calculated_to != Some(goal) {
            self.cross_map = false;
        }
        self.calculated_from = Some(from_xy);
        self.calculated_to = Some(goal);
        match goal {
            Target::Here(at) if !self.cross_map => self.recalculate_map(from, at, cx),
            Target::Here(_) | Target::Away(_) => self.recalculate_world(from, cx),
        }
    }

    /// `RecalculateMap`: the goal tree's goal, then the re-plan.
    fn recalculate_map(&mut self, from: MapPoint, at: MapPoint, cx: &mut Ctx<'_>) {
        let seq = self.begin(cx);
        if self.planner_goal != Some(at) {
            self.planner_goal = Some(at);
            cx.planner.send(Request::SetGoal {
                path: self.path,
                goal: Some(at),
            });
        }
        cx.planner.send(Request::Replan {
            path: self.path,
            seq,
            from,
        });
        self.inflight = Some(InFlight {
            seq,
            goal: Target::Here(at),
            from,
            route: false,
        });
    }

    /// `RecalculateWorld`: a route by way of other maps.
    fn recalculate_world(&mut self, from: MapPoint, cx: &mut Ctx<'_>) {
        let Some(goal) = self.goal else {
            return;
        };
        let to = match goal {
            Target::Here(at) => RouteGoal {
                map: cx.here,
                at: Some(at),
            },
            Target::Away(to) => to,
        };
        self.calculated_to = Some(goal);
        let seq = self.begin(cx);
        cx.planner.send(Request::Route {
            path: self.path,
            seq,
            from: (cx.here, from),
            to,
        });
        self.inflight = Some(InFlight {
            seq,
            goal,
            from,
            route: true,
        });
    }

    /// The main-task half of `RecalculateMap` / `RecalculateWorld`.
    fn on_response(&mut self, r: Response, cx: &mut Ctx<'_>) {
        let Some(f) = self.inflight.filter(|f| f.seq == r.seq) else {
            return;
        };
        self.inflight = None;
        if self.goal != Some(f.goal) {
            // The marker moved mid-calculation: re-plot for the current goal next tick.
            self.cancel();
            self.calculated_at = None;
            return;
        }
        match r.answer {
            Answer::Path(MileOutcome::Found(route)) => self.found(route.points, Vec::new(), cx),
            Answer::Path(
                MileOutcome::Unreachable | MileOutcome::OffMesh(_) | MileOutcome::TooLong,
            ) => {
                self.cross_map = true;
                self.recalculate_world(f.from, cx);
            }
            Answer::Route(RouteOutcome::Found {
                mut legs, moved, ..
            }) => {
                // The planner keeps the moved goal: the next re-plans on this map go to it.
                if moved.is_some() && matches!(f.goal, Target::Here(_)) {
                    self.cross_map = false;
                }
                let here = if legs.first().is_some_and(|l| l.map == cx.here) {
                    legs.remove(0).points
                } else {
                    Vec::new()
                };
                self.found(here, legs, cx);
            }
            Answer::Route(RouteOutcome::NoRoute) => {
                self.calculating = None;
                self.calculated_at = Some(cx.now);
                self.route_failed_at = Some(cx.now);
            }
            // Not GWToolbox's (its worker cannot be cancelled): ask again next tick.
            Answer::Path(MileOutcome::Cancelled) | Answer::Route(RouteOutcome::Cancelled) => {
                self.calculating = None;
                self.calculated_at = None;
            }
        }
    }

    fn found(&mut self, here: Vec<MapPoint>, away: Vec<Leg>, cx: &Ctx<'_>) {
        self.route_here = here;
        self.legs_away = away;
        self.trim(cx.player, cx.cfg);
        self.calculated_at = Some(cx.now);
        self.route_failed_at = None;
        self.calculating = None;
    }

    /// `TrimLeadingWaypoints`: drop waypoint 0 while waypoint 1 is behind the player (`t ≥ 1`) or
    /// within `reached_radius`, keeping ≥ 2. `true` when one went.
    fn trim(&mut self, from: MapPoint, cfg: &QuestPathConfig) -> bool {
        let passed = |a: MapPoint, b: MapPoint| {
            let (sx, sy) = (b.x - a.x, b.y - a.y);
            let len2 = sx * sx + sy * sy;
            let t = if len2 > 0.0 {
                ((from.x - a.x) * sx + (from.y - a.y) * sy) / len2
            } else {
                1.0
            };
            // Standing on waypoint 1 but off the line keeps `t` short of 1.
            let reached = dist2(from, b) < cfg.reached_radius * cfg.reached_radius;
            t >= 1.0 || reached
        };
        let max = self.route_here.len().saturating_sub(2);
        let drop = self
            .route_here
            .windows(2)
            .take(max)
            .take_while(|w| matches!(**w, [a, b] if passed(a, b)))
            .count();
        self.route_here.drain(..drop);
        drop > 0
    }

    /// `Update`, once per tick.
    fn update(&mut self, cx: &mut Ctx<'_>) {
        if self
            .last_check
            .is_some_and(|t| cx.now.saturating_sub(t) < cx.cfg.throttle_ms)
        {
            return;
        }
        self.last_check = Some(cx.now);
        if self.is_calculating(cx.now, cx.cfg) {
            return;
        }
        if self.calculated_at.is_none() {
            self.recalculate(cx.player, cx);
            return;
        }
        self.trim(cx.player, cx.cfg);
        if self
            .route_failed_at
            .is_some_and(|t| cx.now.saturating_sub(t) < cx.cfg.failure_backoff_ms)
        {
            return;
        }
        let d = cx.cfg.recalc_distance;
        let p = cx.player;
        if self
            .calculated_from
            .is_none_or(|[x, y]| dist2(p, MapPoint::new(x, y, 0)) > d * d)
        {
            self.recalculate(p, cx);
        }
    }
}

/// Every quest's path (`calculated_quest_paths` and `QuestModule::Update`).
#[derive(Debug, Default)]
pub struct QuestPaths {
    /// The settings.
    pub cfg: QuestPathConfig,
    paths: BTreeMap<PathId, QuestPath>,
    /// The map the paths are for.
    here: Option<MapId>,
    /// `next_quest_path_calculation_id`.
    seq: u64,
    /// The planner's answers, reused each tick.
    inbox: Vec<Response>,
}

impl QuestPaths {
    /// With these settings.
    #[must_use]
    pub fn new(cfg: QuestPathConfig) -> Self {
        Self {
            cfg,
            ..Self::default()
        }
    }

    /// The paths, by id.
    pub fn paths(&self) -> impl Iterator<Item = &QuestPath> {
        self.paths.values()
    }

    /// Every path's primitives (`DrawLines`), the active quest's in `line_rgba`
    /// (`EdenPref::QuestLineColour`, GWToolbox's one `color_quest_line` for the
    /// ground, the compass and the mission map; default [`ACTIVE_RGBA`]) and the others' in
    /// [`OTHERS_RGBA`] (`GetQuestLineColor`, `QuestModule.cpp:767-773`), `width` wide
    /// (`line_width`, each surface scales a gwinch width).
    #[must_use]
    pub fn overlays(
        &self,
        player: MapPoint,
        (active, line_rgba, width): (Option<u32>, u32, LineWidth),
        project: &dyn Fn(MapId, MapPoint) -> Option<WorldMapPos>,
    ) -> Vec<OverlayPrim> {
        let mut out = Vec::new();
        for path in self.paths.values() {
            let rgba = if active.is_some_and(|a| PathId(a) == path.path) {
                line_rgba
            } else {
                OTHERS_RGBA
            };
            out.extend(path.overlay(player, rgba, width));
            out.extend(path.legs_overlay(rgba, width, project));
        }
        out
    }

    /// Any path has a cross-map route in flight ([`QuestPath::routing`]).
    #[must_use]
    pub fn routing(&self, now_ms: u64) -> bool {
        self.paths.values().any(|p| p.routing(now_ms, &self.cfg))
    }

    /// Drops every path and tells the planner (`ClearCalculatedPaths`).
    pub fn clear(&mut self, planner: &mut dyn Planner) {
        for path in self.paths.keys() {
            planner.send(Request::Cancel { path: *path });
        }
        self.paths.clear();
    }

    /// One frame (`QuestModule::Update`). `player` is `None` while there is no controlled
    /// character (a load); `goals` is the quest log in log order; `active` the active quest.
    pub fn tick(
        &mut self,
        now_ms: u64,
        player: Option<MapPoint>,
        here: MapId,
        goals: &[QuestGoal],
        active: Option<u32>,
        planner: &mut dyn Planner,
    ) {
        if self.here != Some(here) {
            self.clear(planner);
            self.here = Some(here);
        }
        let mut inbox = std::mem::take(&mut self.inbox);
        planner.poll(&mut inbox);
        // No controlled character: the answers wait for one. Dropped, the
        // path kept its "calculated from here" guard and was never asked
        // again until the player moved.
        let Some(player) = player else {
            self.inbox = inbox;
            return;
        };
        let all_quests = self.cfg.all_quests;
        let mut cx = Ctx {
            now: now_ms,
            player,
            here,
            cfg: &self.cfg,
            planner,
            seq: &mut self.seq,
        };
        for r in inbox.drain(..) {
            if let Some(path) = self.paths.get_mut(&r.path) {
                path.on_response(r, &mut cx);
            }
        }
        self.inbox = inbox;
        let wanted = |g: &QuestGoal| wanted(g, goals, active, all_quests);
        self.paths.retain(|id, _| {
            let keep = goals.iter().any(|g| PathId(g.quest) == *id && wanted(g));
            if !keep {
                cx.planner.send(Request::Cancel { path: *id });
            }
            keep
        });
        for g in goals.iter().filter(|g| wanted(g)) {
            let id = PathId(g.quest);
            let path = self.paths.entry(id).or_insert_with(|| QuestPath::new(id));
            if path.input != Some(*g) {
                path.refresh(*g, &mut cx);
            }
        }
        for path in self.paths.values_mut() {
            path.update(&mut cx);
        }
    }
}

/// `IsActiveQuestPath`: none without an active quest in the log; the active quest; with
/// `all_quests`, the first quest in the log with this marker.
fn wanted(g: &QuestGoal, goals: &[QuestGoal], active: Option<u32>, all_quests: bool) -> bool {
    let Some(active) = active.filter(|a| goals.iter().any(|q| q.quest == *a)) else {
        return false;
    };
    if g.quest == active {
        return true;
    }
    all_quests
        && goals
            .iter()
            .find(|q| q.marker == g.marker)
            .is_some_and(|q| q.quest == g.quest)
}

#[cfg(test)]
mod tests;
