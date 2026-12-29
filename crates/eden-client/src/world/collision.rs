//! Body blocking at runtime: agents against agents, and agents against the
//! map's tag-13 obstacle circles. Both copies run it, each on its own clock and its own
//! cell map, as the client's two worlds do.
//!
//! The functions: `on_timer` the agent's timer, `Mover::cell_boundary` the
//! cell-boundary event, `recalc_external` the external (obstacle) events,
//! `recalc_own` / `recalc_other` the own and others' contact events,
//! `can_progress` the progress test, `path_around` the path-around (its
//! arithmetic: `eden_compat::collision`), `run_recalc` the tails of the movement
//! and point updates, `spawn_events` the constructor's tail, and `query` the
//! cell map's query.
//!
//! **The cell map.** The client's cell map keeps one bit array per 2048-unit cell and per
//! layer; a query `(link, rect)` ORs the cells of the half-open `rect`. Eden keeps
//! each copy's two rectangles ([`BodyState::cells`]) in a per-layer cell
//! index, each 2048-unit cell listing the agents registered in it, and a
//! query visits only its rectangle's cells — the same set, in the same
//! ascending-id order (a bit scan). A rectangle covering more than
//! [`MAX_INDEXED_CELLS`] cells (by area) sits on a side list every query
//! tests, and a query that large walks the occupied cells instead. The client also clamps
//! both rectangles to the map's cell bounds; for agents
//! inside the world rect that changes no intersection, and Eden leaves it out.
//!
//! **The order.** A copy's timer fires at the earliest of its leg's stop, its
//! turn's end and its three body events, those three rounded up to 64 ms
//! ([`AgentMotion::next_due`]); copies fire in time order, a tie in id order
//! (Assumed). Candidates are visited in ascending id, and the contact scan
//! restarts at the lowest id after every stop or sidestep.
//!
//! **Asserts.** Where the client asserts (a NaN or overlapping time to
//! contact, a sidestep beyond reach, an obstacle time below zero), Eden skips
//! the candidate or ends the routine and counts it in
//! [`super::WorldStats::body_asserts`].
//!
//! **Not here:** the visibility-radius machinery (its count is always 0) is the
//! constant it is; agent binding is not done; a drawn copy stopped by a contact
//! only loses its move id.
//!
//! # Precision
//!
//! Every routine above works as the client does, with `double` constants that are
//! floats widened (`0.5f`, `1000.0`, `60000.0`, `2048.0`, `(double)0.001f`) or
//! the exact `0.001` of the leg clock; `f32` per operation, in the client's
//! association. Each NaN branch is the client's and is stated at its site.

// The float compares are exact tests, as the client's are (`pick.rs` and
// `eden_compat::collision` do the same).
#![allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "exact compares, as the client makes them; short paired names"
)]

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;

use eden_compat::collision::{
    AGENT_CELL, AGENT_DEF_SPACING, ReachAgent, cell_rect, path_around_candidate, reach_sq,
    time_to_contact,
};
use eden_compat::table_math::{f32_to_u32, f32_to_u32_ceil, table_inv_sqrt};
use eden_pathing::MapPoint;

use super::Agent;
use super::agent::{AgentMotion, BodyState, Bounds, FLAG_DETOUR, Recalc, reached};
use super::control::MovePaths;
use super::event::AgentId;

/// Agent flags bit 0: solid; a contact needs both agents to have it.
pub const FLAG_SOLID: u32 = 0x1;
/// Agent flags bit 1: invisible; no layer-0 cell, so nobody finds it.
pub const FLAG_INVISIBLE: u32 = 0x2;
/// Agent flags bit 3: an agent whose destination lies inside an obstacle circle
/// walks on instead of stopping (NPCs carry it).
pub const FLAG_NO_TARGET_STOP: u32 = 0x8;
/// Agent flags `0x20000`: in the world (a valid point); the constructor sets
/// it.
pub const FLAG_IN_WORLD: u32 = 0x0002_0000;
/// The sidestep budget: the counter's old value must be below this
/// (unsigned).
pub const SIDESTEP_MAX: u32 = 6;
/// "No event": a horizon or an obstacle time this long is none
/// (`0x1fffffff`).
pub const EVENT_NEVER_MS: u32 = 0x1fff_ffff;
/// An event is at least this far off, ms.
pub const EVENT_MIN_MS: u32 = 1;
/// The longest event horizon, ms (`60000.0`, `double`, `float`).
pub const EVENT_MAX_MS: f32 = 60_000.0;
/// An obstacle further than this, seconds, is never met (`536870.94f`).
pub const EVENT_MAX_S: f32 = 536_870.94;
/// The contact cone: a candidate counts only ahead, `cos 60°` (`0.5f`).
pub const AHEAD_DOT: f32 = 0.5;
/// A sidestep making less progress than this before an obstacle, seconds,
/// is refused (`0.0005f`).
pub const OBSTACLE_PROGRESS_MIN_S: f32 = 0.0005;
/// Milliseconds per second (`1000.0`, `double`).
pub const MS_PER_S: f32 = 1000.0;
/// A horizon in ms to seconds: `(double)0.001f`, the `float`
/// `0.001`.
pub const HORIZON_SCALE: f32 = 0.001;
/// Half the def spacing pads the layer-0 disk (`0.5`, `double`).
pub const SPACING_HALF: f32 = 0.5;
/// The path-around's walk-only check: the points the map-level walk may return.
pub const SIDESTEP_DIRECTION_POINTS: usize = 4;

/// The most agents one cell query returns, lowest ids first: Eden's bound
/// against a hostile density (the client has none, and visits them all).
/// Past it, the rest are not candidates and the query counts in
/// [`super::WorldStats::body_asserts`].
pub const MAX_QUERY_CANDIDATES: usize = 1024;
/// A rectangle covering more cells than this is kept on a side list and
/// tested against every query, not entered cell by cell (Eden's bound: a
/// hostile radius covers the whole `i8` grid).
pub const MAX_INDEXED_CELLS: usize = 64;

/// The cell layers: 0 "where I am", 1 "what I look at".
const LAYER_HERE: usize = 0;
const LAYER_LOOK: usize = 1;
/// An unregistered rectangle.
const NO_CELLS: [i8; 4] = [0; 4];

/// One world's cell map: per layer, the agents registered in each
/// 2048-unit cell (`BTreeSet`: ascending id, as the bit scan visits them).
#[derive(Clone, Debug, Default)]
pub(super) struct CellMap {
    /// Layer 0, "where I am".
    here: CellLayer,
    /// Layer 1, "what I look at".
    look: CellLayer,
    /// Every copy that was moving when its events last ran (a superset of
    /// the moving ones: a stop outside the events leaves it here, and the
    /// readers test the stop time again). The other-radius events tell only moving
    /// agents, so it visits these instead of the cell map's crowd.
    moving: BTreeSet<AgentId>,
}

/// One layer of a [`CellMap`].
#[derive(Clone, Debug, Default)]
struct CellLayer {
    /// Fx-hashed (the fastest on cells);
    /// each cell's set stays ascending (`query`'s order).
    cells: FxHashMap<(i8, i8), BTreeSet<AgentId>>,
    /// Agents whose rectangle is wider than [`MAX_INDEXED_CELLS`], with it.
    wide: BTreeMap<AgentId, [i8; 4]>,
}

/// The cells of a half-open rectangle, `None` past [`MAX_INDEXED_CELLS`].
fn cells_of(rect: [i8; 4]) -> Option<Vec<(i8, i8)>> {
    let [x0, y0, x1, y1] = rect;
    let span = |lo: i8, hi: i8| usize::try_from(i16::from(hi).saturating_sub(i16::from(lo)));
    let area = span(x0, x1)
        .unwrap_or(0)
        .saturating_mul(span(y0, y1).unwrap_or(0));
    if area > MAX_INDEXED_CELLS {
        return None;
    }
    Some(
        (x0..x1)
            .flat_map(|x| (y0..y1).map(move |y| (x, y)))
            .collect(),
    )
}

impl CellLayer {
    /// The cell map's update: `id`'s rectangle moves from `old` to `new`.
    fn update(&mut self, id: AgentId, old: [i8; 4], new: [i8; 4]) {
        if old == new {
            return;
        }
        self.remove(id, old);
        match cells_of(new) {
            Some(cells) => {
                for cell in cells {
                    self.cells.entry(cell).or_default().insert(id);
                }
            }
            None => {
                self.wide.insert(id, new);
            }
        }
    }

    fn remove(&mut self, id: AgentId, rect: [i8; 4]) {
        self.wide.remove(&id);
        for cell in cells_of(rect).unwrap_or_default() {
            if let Some(set) = self.cells.get_mut(&cell) {
                set.remove(&id);
                if set.is_empty() {
                    self.cells.remove(&cell);
                }
            }
        }
    }

    /// The cell map's query `(link, rect)` on this layer: the agents whose rectangle
    /// meets `rect`, ascending id, `me` left out, at most
    /// [`MAX_QUERY_CANDIDATES`] (`true` when more were cut).
    fn query(&self, rect: [i8; 4], me: AgentId) -> (Vec<AgentId>, bool) {
        let mut found: BTreeSet<AgentId> = self
            .wide
            .iter()
            .filter(|&(_, &r)| meets(rect, r))
            .map(|(&id, _)| id)
            .collect();
        let limit = MAX_QUERY_CANDIDATES.saturating_add(1);
        let mut take = |set: &BTreeSet<AgentId>| {
            found.extend(set.iter().filter(|&&id| id != me).take(limit));
        };
        match cells_of(rect) {
            Some(cells) => cells
                .iter()
                .filter_map(|cell| self.cells.get(cell))
                .for_each(&mut take),
            None => self
                .cells
                .iter()
                .filter(|&(&(x, y), _)| meets(rect, [x, y, x.wrapping_add(1), y.wrapping_add(1)]))
                .for_each(|(_, set)| take(set)),
        }
        found.remove(&me);
        let cut = found.len() > MAX_QUERY_CANDIDATES;
        (found.into_iter().take(MAX_QUERY_CANDIDATES).collect(), cut)
    }
}

impl CellMap {
    fn layer(&self, link: usize) -> &CellLayer {
        if link == LAYER_HERE {
            &self.here
        } else {
            &self.look
        }
    }

    /// Both layers' rectangles move from `old` to `new`.
    fn update(&mut self, id: AgentId, old: [[i8; 4]; 2], new: [[i8; 4]; 2]) {
        let [old_here, old_look] = old;
        let [new_here, new_look] = new;
        self.here.update(id, old_here, new_here);
        self.look.update(id, old_look, new_look);
    }

    /// An agent leaves the world: both layers.
    pub(super) fn forget(&mut self, id: AgentId, rects: [[i8; 4]; 2]) {
        let [here, look] = rects;
        self.here.remove(id, here);
        self.look.remove(id, look);
        self.moving.remove(&id);
    }

    /// The cell map's query `(link, rect)`.
    fn query(&self, link: usize, rect: [i8; 4], me: AgentId) -> (Vec<AgentId>, bool) {
        self.layer(link).query(rect, me)
    }
}

/// What the events did, for the world to deliver and count.
#[derive(Clone, Debug, Default)]
pub(super) struct BodyLog {
    /// Drawn copies that reached the agent they walked to: the agent and its
    /// move id.
    pub(super) arrived: Vec<(AgentId, u32)>,
    /// Copies stopped by a contact or an obstacle.
    pub(super) stops: u64,
    /// Sidesteps begun.
    pub(super) sidesteps: u64,
    /// Client assertions met (see the module docs).
    pub(super) asserts: u64,
}

/// One world's copies, at one clock: the context every event runs in.
pub(super) struct Space<'a> {
    /// The agent table.
    pub(super) agents: &'a mut BTreeMap<AgentId, Agent>,
    /// The drawn copies (world 1), else the server copies (world 0).
    pub(super) view: bool,
    /// This world's queue time.
    pub(super) clock: u32,
    /// The world rect.
    pub(super) bounds: Option<Bounds>,
    /// The map's path queries.
    pub(super) paths: &'a dyn MovePaths,
    /// What happened.
    pub(super) log: &'a mut BodyLog,
    /// This world's cell map.
    pub(super) cells: &'a mut CellMap,
}

/// One timer firing ([`on_timer`]).
pub(super) struct Fired {
    /// The time it fired at: the queue's clock while it runs.
    pub(super) at: u32,
    /// A leg ended on its target (not a detour's end).
    pub(super) arrived: bool,
    /// The firing raised a tracker update (cleared here).
    pub(super) tracker: bool,
}

fn copy(a: &Agent, view: bool) -> Option<&AgentMotion> {
    if view { a.view.as_ref() } else { Some(&a.sync) }
}

fn copy_mut(a: &mut Agent, view: bool) -> Option<&mut AgentMotion> {
    if view {
        a.view.as_mut()
    } else {
        Some(&mut a.sync)
    }
}

/// The agent fields the reach reads, with this copy's move target.
fn reach_of(id: AgentId, a: &Agent, m: &AgentMotion) -> ReachAgent {
    ReachAgent {
        id: id.0,
        def: a.def,
        move_target: m.move_target,
        radius: a.radius,
        team: a.team_token,
        team_radius: a.team_radius,
    }
}

/// The agent an event runs on, taken out of the table while it runs (the
/// others are read in place; none of the routines reads the mover there).
struct Mover {
    id: AgentId,
    reach: ReachAgent,
    m: AgentMotion,
}

impl Mover {
    fn reach(&self) -> ReachAgent {
        ReachAgent {
            move_target: self.m.move_target,
            ..self.reach
        }
    }

    /// The cell-boundary event `(time, p)`: the copy's two
    /// cell rectangles for the disk at `p`, and when it next crosses a cell
    /// boundary. Returns whether either rectangle changed.
    fn cell_boundary(&mut self, time: u32, p: MapPoint) -> bool {
        let body = &mut self.m.body;
        body.cell_boundary = 0;
        // `f32(spacing · 0.5 + R)`; layer 1's radius is the same while the
        // visibility count is 0.
        let rc = AGENT_DEF_SPACING * SPACING_HALF + self.reach.radius;
        let r1 = rc;
        let flags = self.m.flags;
        let invalid = p.is_unset() || flags & FLAG_IN_WORLD == 0;
        let invisible = flags & FLAG_INVISIBLE != 0;
        let here = if invalid || invisible {
            NO_CELLS
        } else {
            cell_rect([p.x, p.y], rc)
        };
        let look = if invalid {
            NO_CELLS
        } else {
            cell_rect([p.x, p.y], r1)
        };
        let changed = body.cells[LAYER_HERE] != here || body.cells[LAYER_LOOK] != look;
        body.cells = [here, look];
        if invalid {
            return changed;
        }
        // The sides along each axis: `[x0, y0, x1, y1]`.
        let [hx0, hy0, hx1, hy1] = here;
        let [lx0, ly0, lx1, ly1] = look;
        let [vx, vy] = self.m.velocity;
        let x = axis_crossing(vx, p.x, (rc, hx0, hx1), (r1, lx0, lx1), invisible);
        let y = axis_crossing(vy, p.y, (rc, hy0, hy1), (r1, ly0, ly1), invisible);
        let soonest = x.min(y);
        if soonest < EVENT_NEVER_MS {
            body.cell_boundary = nonzero(time.wrapping_add(soonest));
        }
        changed
    }
}

/// One axis of the cell-boundary event's crossing time, ms: the gap from the
/// disk's leading edge to its rectangle's far side, the nearer of the two
/// layers, over `|v|` (`y` alike). `v == 0`
/// (ordered) has none; a NaN `v` takes the `v <= 0` side.
fn axis_crossing(v: f32, p: f32, here: (f32, i8, i8), look: (f32, i8, i8), invisible: bool) -> u32 {
    // Only an ordered zero skips.
    if v == 0.0 {
        return EVENT_NEVER_MS;
    }
    let toward_low = v.is_nan() || v <= 0.0;
    let gap = |(r, low, high): (f32, i8, i8)| {
        if toward_low {
            (p - r) - f32::from(low) * AGENT_CELL
        } else {
            f32::from(high) * AGENT_CELL - (r + p)
        }
    };
    let g0 = if invisible { f32::INFINITY } else { gap(here) };
    let g1 = gap(look);
    // `g1 <= g0` or NaN keeps `g1`.
    let g = if g0 < g1 { g0 } else { g1 };
    // Only `g < 0` (ordered) becomes 0.
    let g = if g < 0.0 { 0.0 } else { g };
    let ms = (g * MS_PER_S) / v.abs();
    // `60000 < ms` caps; NaN is kept.
    let ms = if EVENT_MAX_MS < ms { EVENT_MAX_MS } else { ms };
    f32_to_u32_ceil(ms).max(EVENT_MIN_MS)
}

/// `t == 0 ? 1 : t`, the client's stamp for a time it stores.
const fn nonzero(t: u32) -> u32 {
    if t == 0 { 1 } else { t }
}

/// Two half-open cell rectangles share a cell. An empty one (an invisible
/// copy's layer 0, an invalid point's both) has no cell to share: a query of it
/// finds nobody.
const fn meets(a: [i8; 4], b: [i8; 4]) -> bool {
    a[0] < a[2]
        && a[1] < a[3]
        && b[0] < b[2]
        && b[1] < b[3]
        && a[0] < b[2]
        && b[0] < a[2]
        && a[1] < b[3]
        && b[1] < a[3]
}

/// `f32(i8) · 2048` per side: a cell rectangle in world units (the clip
/// the external events and the progress test pass).
fn cells_rect(cells: [i8; 4]) -> [f32; 4] {
    cells.map(|c| f32::from(c) * AGENT_CELL)
}

/// Another copy as an event reads it, at the world's clock `time`: the
/// point integrated and clamped, its velocity, flags and reach.
struct Other {
    point: MapPoint,
    velocity: [f32; 2],
    moving: bool,
    flags: u32,
    reach: ReachAgent,
    radius_event: u32,
}

fn other(space: &Space<'_>, id: AgentId, time: u32) -> Option<Other> {
    let a = space.agents.get(&id)?;
    let m = copy(a, space.view)?;
    Some(Other {
        point: m.point_at(time, space.bounds),
        velocity: m.velocity,
        moving: m.stop_movement != 0,
        flags: m.flags,
        reach: reach_of(id, a, m),
        radius_event: m.body.radius_event,
    })
}

impl Space<'_> {
    fn load(&self, id: AgentId) -> Option<Mover> {
        let a = self.agents.get(&id)?;
        let m = *copy(a, self.view)?;
        Some(Mover {
            id,
            reach: reach_of(id, a, &m),
            m,
        })
    }

    fn store(&mut self, mover: &Mover) {
        if let Some(m) = self
            .agents
            .get_mut(&mover.id)
            .and_then(|a| copy_mut(a, self.view))
        {
            let old = m.body.cells;
            *m = mover.m;
            self.cells.update(mover.id, old, mover.m.body.cells);
            if mover.m.stop_movement == 0 {
                self.cells.moving.remove(&mover.id);
            } else {
                self.cells.moving.insert(mover.id);
            }
        }
    }

    /// The cell map's query `(link, rect)`, counting a cut.
    fn query(&mut self, link: usize, rect: [i8; 4], me: AgentId) -> Vec<AgentId> {
        let (found, cut) = self.cells.query(link, rect, me);
        if cut {
            self.log.asserts = self.log.asserts.saturating_add(1);
        }
        found
    }

    /// A drawn copy loses its move id; then the movement stop `(p)`.
    fn stop(&mut self, me: &mut Mover, p: MapPoint, time: u32, arrived: bool) {
        if self.view
            && let Some(a) = self.agents.get_mut(&me.id)
        {
            let move_id = std::mem::take(&mut a.drawn_move_id);
            if arrived {
                self.log.arrived.push((me.id, move_id));
            }
        }
        me.m.stop_movement(p, time, self.bounds);
        self.log.stops = self.log.stops.saturating_add(1);
    }

    /// The progress test `(from, to)`: no agent ahead of the
    /// step within reach, and the obstacle ray along it at the agent's speed
    /// not met within [`OBSTACLE_PROGRESS_MIN_S`]. No solid test: any visible
    /// agent can refuse a step.
    fn can_progress(&mut self, me: &Mover, from: MapPoint, to: MapPoint) -> bool {
        let time = self.clock;
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let inv_d = table_inv_sqrt(dy * dy + dx * dx);
        let dir = [inv_d * dx, inv_d * dy];
        for id in self.query(LAYER_HERE, me.m.body.cells[LAYER_HERE], me.id) {
            let Some(o) = other(self, id, time) else {
                continue;
            };
            let rx = o.point.x - from.x;
            let ry = o.point.y - from.y;
            let inv_r = table_inv_sqrt(rx * rx + ry * ry);
            let dot = dir[0] * (rx * inv_r) + (ry * inv_r) * dir[1];
            // Against 0.5: on when `> 0.5` or NaN.
            if dot.is_nan() || dot > AHEAD_DOT {
                let d2 = ry * ry + rx * rx;
                // `reach² >= d²` (ordered) refuses.
                if reach_sq(&me.reach(), &o.reach, AGENT_DEF_SPACING) >= d2 {
                    return false;
                }
            }
        }
        let speed = me.m.move_speed * me.m.max_speed;
        let inv = table_inv_sqrt(dx * dx + dy * dy);
        let d = [(inv * dx) * speed, speed * (inv * dy)];
        let clip = cells_rect(me.m.body.cells[LAYER_HERE]);
        let Ok(hit) = self.paths.find_obstacle(from, d, me.reach.radius, clip) else {
            self.log.asserts = self.log.asserts.saturating_add(1);
            return false;
        };
        // `t >= 0` (NaN asserts); a hit is not at the point.
        if hit.t.is_nan()
            || hit.t < 0.0
            || (hit.t != f32::INFINITY
                && hit.centre[0] == me.m.point.x
                && hit.centre[1] == me.m.point.y)
        {
            self.log.asserts = self.log.asserts.saturating_add(1);
            return false;
        }
        // `t >= 0.0005`.
        hit.t >= OBSTACLE_PROGRESS_MIN_S
    }

    /// The path-around `(from, blocker, reach²)`: the
    /// candidate (`eden_compat::collision::path_around_candidate`), kept only
    /// when walkable, the progress test allows it and the walk-only direction
    /// walk stays on `from`'s plane.
    fn path_around(
        &mut self,
        me: &Mover,
        from: MapPoint,
        blocker: [f32; 2],
        reach2: f32,
    ) -> Option<MapPoint> {
        let target = me.m.target.map_or([f32::INFINITY; 2], |t| [t.x, t.y]);
        let Ok(step) =
            path_around_candidate([from.x, from.y], target, blocker, reach2, me.m.velocity)
        else {
            self.log.asserts = self.log.asserts.saturating_add(1);
            return None;
        };
        let step = step?;
        let cand = MapPoint::new(step[0], step[1], from.plane);
        if !self.paths.walkable(cand) || !self.can_progress(me, from, cand) {
            return None;
        }
        let delta = [cand.x - from.x, cand.y - from.y];
        let walked = self
            .paths
            .path_along_walk_only(from, delta, SIDESTEP_DIRECTION_POINTS);
        walked.iter().all(|w| w.plane == from.plane).then_some(cand)
    }

    /// A sidestep: a leg start `(d, 1, 0)`.
    fn sidestep(&mut self, me: &mut Mover, d: MapPoint, time: u32) {
        me.m.begin_segment(d, true, false, time, self.bounds);
        self.log.sidesteps = self.log.sidesteps.saturating_add(1);
    }

    /// The external events `(time, p)`: when the
    /// moving disk meets an obstacle circle; met now, it stops (its destination
    /// inside the circle), sidesteps, or gives up.
    fn recalc_external(&mut self, me: &mut Mover, time: u32, p: MapPoint) -> bool {
        let v = me.m.velocity;
        // Exact zero tests: only an ordered `(0, 0)` is still.
        if (v[0] == 0.0 && v[1] == 0.0) || me.m.flags & FLAG_SOLID == 0 {
            me.m.body.external = 0;
            return false;
        }
        let mut changed = false;
        loop {
            let clip = cells_rect(me.m.body.cells[LAYER_HERE]);
            let v = me.m.velocity;
            let Ok(hit) = self.paths.find_obstacle(p, v, me.reach.radius, clip) else {
                self.log.asserts = self.log.asserts.saturating_add(1);
                me.m.body.external = 0;
                return changed;
            };
            let t = hit.t;
            // `t >= 0`, NaN asserts; a hit is not at the point.
            if t.is_nan()
                || t < 0.0
                || (t != f32::INFINITY
                    && hit.centre[0] == me.m.point.x
                    && hit.centre[1] == me.m.point.y)
            {
                self.log.asserts = self.log.asserts.saturating_add(1);
                me.m.body.external = 0;
                return changed;
            }
            // `536870.94 < t` is never; else rounded.
            let ms = if EVENT_MAX_S < t {
                EVENT_NEVER_MS
            } else {
                f32_to_u32(t * MS_PER_S)
            };
            if ms != 0 {
                me.m.body.external = if ms == EVENT_NEVER_MS {
                    0
                } else {
                    nonzero(time.wrapping_add(ms))
                };
                return changed;
            }
            changed = true;
            let reach = me.reach.radius + hit.radius;
            let reach2 = reach * reach;
            if me.m.flags & FLAG_NO_TARGET_STOP == 0 {
                let target =
                    me.m.target
                        .unwrap_or(MapPoint::new(f32::INFINITY, f32::INFINITY, 0));
                let dx = target.x - hit.centre[0];
                let dy = target.y - hit.centre[1];
                // `d² < reach²` (ordered) stops.
                if dy * dy + dx * dx < reach2 {
                    self.stop(me, p, time, false);
                    continue;
                }
            }
            let n = me.m.body.path_around_count;
            me.m.body.path_around_count = n.wrapping_add(1);
            if n >= SIDESTEP_MAX {
                me.m.body.external = 0;
                return true;
            }
            let Some(d) = self.path_around(me, p, hit.centre, reach2) else {
                me.m.body.external = 0;
                return true;
            };
            self.sidestep(me, d, time);
            me.cell_boundary(time, p);
        }
    }

    /// The mover's contact events `(time, p, recalc_all, force)`: the soonest contact with an
    /// agent ahead; one met now stops the mover (the agent it walks to, an arrival), sidesteps
    /// it, or stops it. The scan restarts after each.
    fn recalc_own(
        &mut self,
        me: &mut Mover,
        time: u32,
        p: MapPoint,
        recalc_all: bool,
        force: bool,
    ) -> bool {
        let pending = me.m.body.radius_event;
        // The pending event has not passed (`recalc_all` excepted).
        if !recalc_all && pending != 0 && reached(time, pending) {
            self.log.asserts = self.log.asserts.saturating_add(1);
        }
        let mut horizon_ms = if pending != 0 && !recalc_all {
            pending.wrapping_sub(time)
        } else {
            EVENT_NEVER_MS
        };
        #[allow(
            clippy::cast_precision_loss,
            reason = "the u32 as f32, rounded to nearest"
        )]
        let mut horizon_s = (horizon_ms as f32) * HORIZON_SCALE;
        // A copy that is not moving meets no candidate (the stop time is tested
        // before any contact), so its scan only restamps the horizon.
        let candidates = if me.m.stop_movement == 0 {
            Vec::new()
        } else {
            self.query(LAYER_HERE, me.m.body.cells[LAYER_LOOK], me.id)
        };
        let mut changed = false;
        let mut i = 0;
        while let Some(&id) = candidates.get(i) {
            i = i.saturating_add(1);
            let Some(o) = other(self, id, time) else {
                continue;
            };
            let rel = [o.point.x - p.x, o.point.y - p.y];
            let rel_v = [
                o.velocity[0] - me.m.velocity[0],
                o.velocity[1] - me.m.velocity[1],
            ];
            let d2 = rel[0] * rel[0] + rel[1] * rel[1];
            let a = rel_v[0] * rel_v[0] + rel_v[1] * rel_v[1];
            let b = rel[0] * rel_v[0] + rel[1] * rel_v[1];
            // On when closing (`b <= 0`, ordered) or forced.
            if !(b <= 0.0 || force) {
                continue;
            }
            if me.m.stop_movement == 0
                || me.m.flags & o.flags & FLAG_SOLID == 0
                || (o.point.x == p.x && o.point.y == p.y)
            {
                continue;
            }
            let [vx, vy] = me.m.velocity;
            let inv_v = table_inv_sqrt(vy * vy + vx * vx);
            let u = [vx * inv_v, inv_v * vy];
            let inv_r = table_inv_sqrt(d2);
            let ur = [inv_r * rel[0], rel[1] * inv_r];
            let dot = ur[0] * u[0] + ur[1] * u[1];
            // Against 0.5: only `> 0.5` goes on.
            if dot.is_nan() || dot <= AHEAD_DOT {
                continue;
            }
            let reach2 = reach_sq(&o.reach, &me.reach(), AGENT_DEF_SPACING);
            // `reach² < d²` or NaN is not touching.
            if reach2 < d2 || reach2.is_nan() || d2.is_nan() {
                match time_to_contact(d2, a, b, reach2) {
                    // Strictly sooner; NaN never.
                    Ok(t) if t < horizon_s => {
                        horizon_s = t;
                        let ms = t * MS_PER_S;
                        let ms = if EVENT_MAX_MS < ms { EVENT_MAX_MS } else { ms };
                        horizon_ms = f32_to_u32_ceil(ms).max(EVENT_MIN_MS);
                    }
                    Ok(_) => {}
                    Err(_) => self.log.asserts = self.log.asserts.saturating_add(1),
                }
                continue;
            }
            changed = true;
            if id.0 == me.m.move_target {
                self.stop(me, p, time, true);
            } else {
                let at_target =
                    me.m.target
                        .is_some_and(|t| t.x == me.m.point.x && t.y == me.m.point.y);
                let mut stepped = false;
                if !at_target {
                    let n = me.m.body.path_around_count;
                    me.m.body.path_around_count = n.wrapping_add(1);
                    if n < SIDESTEP_MAX
                        && let Some(d) = self.path_around(me, p, [o.point.x, o.point.y], reach2)
                    {
                        self.sidestep(me, d, time);
                        self.recalc_external(me, time, p);
                        me.cell_boundary(time, p);
                        stepped = true;
                    }
                }
                if !stepped {
                    self.stop(me, p, time, false);
                }
            }
            i = 0;
        }
        me.m.body.radius_event = if horizon_ms == EVENT_NEVER_MS {
            0
        } else {
            nonzero(time.wrapping_add(horizon_ms))
        };
        changed
    }

    /// The others' contact events `(time, p, recalc_all, force)`: each moving agent that looks
    /// at the mover and would meet it sooner than its own pending contact event gets that
    /// event moved up. No cone test here; the other's own contact events apply it when the
    /// event fires.
    fn recalc_other(&mut self, me: &Mover, time: u32, p: MapPoint, recalc_all: bool, force: bool) {
        if me.m.flags & FLAG_INVISIBLE != 0 && !recalc_all {
            return;
        }
        // The layer-1 query of `rect0`, of the moving agents only: moving is
        // tested with the rest below, and no test before it has an effect.
        let here = me.m.body.cells[LAYER_HERE];
        let view = self.view;
        let movers: Vec<AgentId> = self
            .cells
            .moving
            .iter()
            .copied()
            .filter(|&id| id != me.id)
            .filter(|id| {
                self.agents
                    .get(id)
                    .and_then(|a| copy(a, view))
                    .is_some_and(|m| m.stop_movement != 0 && meets(here, m.body.cells[LAYER_LOOK]))
            })
            .collect();
        for id in movers {
            let Some(o) = other(self, id, time) else {
                continue;
            };
            let rel = [p.x - o.point.x, p.y - o.point.y];
            let rel_v = [
                me.m.velocity[0] - o.velocity[0],
                me.m.velocity[1] - o.velocity[1],
            ];
            let d2 = rel[1] * rel[1] + rel[0] * rel[0];
            let a = rel_v[0] * rel_v[0] + rel_v[1] * rel_v[1];
            let b = rel[0] * rel_v[0] + rel[1] * rel_v[1];
            if !(b <= 0.0 || force) {
                continue;
            }
            if !o.moving
                || o.flags & me.m.flags & FLAG_SOLID == 0
                || (o.point.x == p.x && o.point.y == p.y)
            {
                continue;
            }
            let reach2 = reach_sq(&me.reach(), &o.reach, AGENT_DEF_SPACING);
            let t = if reach2 < d2 || reach2.is_nan() || d2.is_nan() {
                let Ok(t) = time_to_contact(d2, a, b, reach2) else {
                    self.log.asserts = self.log.asserts.saturating_add(1);
                    continue;
                };
                t
            } else {
                0.0
            };
            // Armed against `+inf` when no event is pending;
            // otherwise (or failing that) strictly sooner than the pending
            // one, `(float)(int)(pending − time) · 0.001f`.
            let pending = o.radius_event;
            #[allow(
                clippy::cast_possible_wrap,
                clippy::cast_precision_loss,
                reason = "the client converts the signed ms delta to float"
            )]
            let pending_s = (pending.wrapping_sub(time) as i32 as f32) * HORIZON_SCALE;
            let sooner = (pending == 0 && t < f32::INFINITY) || t < pending_s;
            if !sooner {
                continue;
            }
            let ms = t * MS_PER_S;
            let ms = if EVENT_MAX_MS < ms { EVENT_MAX_MS } else { ms };
            let armed = time.wrapping_add(f32_to_u32_ceil(ms).max(EVENT_MIN_MS));
            if let Some(m) = self
                .agents
                .get_mut(&id)
                .and_then(|a| copy_mut(a, self.view))
            {
                m.body.radius_event = armed;
            }
        }
    }

    /// The events the movement or point update ran on `id` (the
    /// `recalc` its last operation set).
    fn recalc(&mut self, id: AgentId, kind: Recalc) {
        let Some(mut me) = self.load(id) else {
            return;
        };
        me.m.recalc = None;
        match kind {
            Recalc::Movement => {
                let (time, p) = (me.m.time, me.m.point);
                me.cell_boundary(time, p);
                self.recalc_external(&mut me, time, p);
                self.recalc_own(&mut me, time, p, true, false);
                self.recalc_other(&me, time, p, true, false);
            }
            Recalc::Point => {
                let (time, p) = (self.clock, me.m.point);
                me.cell_boundary(time, p);
                me.m.body.external = 0;
                self.recalc_own(&mut me, time, p, true, true);
                self.recalc_other(&me, time, p, true, true);
            }
        }
        self.store(&me);
    }
}

/// Runs the events `id`'s copy owes from its last movement update or
/// point update, if any.
pub(super) fn run_recalc(space: &mut Space<'_>, id: AgentId) {
    let kind = space
        .agents
        .get_mut(&id)
        .and_then(|a| copy_mut(a, space.view))
        .and_then(|m| m.recalc.take());
    if let Some(kind) = kind {
        space.recalc(id, kind);
    }
}

/// The constructor's tail: at the world's clock, the
/// cells, both body events due now, and the others' contact events `(1, 0)`.
pub(super) fn spawn_events(space: &mut Space<'_>, id: AgentId) {
    let Some(mut me) = space.load(id) else {
        return;
    };
    let time = space.clock;
    let p = me.m.point_at(time, space.bounds);
    me.cell_boundary(time, p);
    me.m.body.external = time;
    me.m.body.radius_event = time;
    space.recalc_other(&me, time, p, true, false);
    space.store(&me);
}

/// The agent's timer at `t`: the leg's end, the turn's end,
/// then the body events — the cells when due (or on arrival), the obstacle
/// event when due or after either, the contact events when due or after
/// any.
pub(super) fn on_timer(space: &mut Space<'_>, id: AgentId, t: u32) -> Option<Fired> {
    let mut me = space.load(id)?;
    space.clock = t;
    let bounds = space.bounds;
    let stop = me.m.stop_movement;
    let arrival = stop != 0 && reached(t, stop);
    let mut p = if arrival {
        me.m.segment.unwrap_or(me.m.point)
    } else {
        me.m.point_at(t, bounds)
    };
    let mut arrived = false;
    if arrival {
        let detour = me.m.flags & FLAG_DETOUR != 0;
        me.m.stop_movement_due(bounds);
        arrived = !detour;
        p = me.m.point;
    }
    if me.m.stop_rotation != 0 && reached(t, me.m.stop_rotation) {
        me.m.stop_rotation_due(bounds);
    }
    let due = |x: u32| x != 0 && reached(t, x);
    let body = me.m.body;
    let cell = (due(body.cell_boundary) || arrival) && me.cell_boundary(t, p);
    let external =
        (due(me.m.body.external) || arrival || cell) && space.recalc_external(&mut me, t, p);
    let radius_due = due(me.m.body.radius_event) || arrival;
    if radius_due || cell || external {
        let own = space.recalc_own(&mut me, t, p, radius_due || external, false);
        if arrival || cell || external || own {
            space.recalc_other(&me, t, p, arrival || external || own, false);
        }
    }
    let tracker = std::mem::take(&mut me.m.tracker_update);
    space.store(&me);
    Some(Fired {
        at: t,
        arrived,
        tracker,
    })
}

/// Fires `id`'s own timers due by `until`, in order: a new agent's, whose
/// world has already run every other copy to its clock.
pub(super) fn fire_own(space: &mut Space<'_>, id: AgentId, until: u32) -> Vec<Fired> {
    let mut fired = Vec::new();
    for _ in 0..super::MAX_FIRINGS_PER_ADVANCE {
        let due = space
            .agents
            .get(&id)
            .and_then(|a| copy(a, space.view))
            .and_then(|m| m.next_due(space.clock))
            .filter(|&at| reached(until, at));
        let Some(at) = due else {
            break;
        };
        match on_timer(space, id, at) {
            Some(f) => fired.push(f),
            None => break,
        }
    }
    fired
}

/// The copy that fires next by `until` on this world's queue, and when: the
/// earliest [`AgentMotion::next_due`] at the queue's clock, a tie to the
/// lower id.
pub(super) fn next_firing(space: &Space<'_>, until: u32) -> Option<(AgentId, u32)> {
    let clock = space.clock;
    space
        .agents
        .iter()
        .filter_map(|(&id, a)| {
            let at = copy(a, space.view)?.next_due(clock)?;
            reached(until, at).then_some((at.wrapping_sub(clock), id, at))
        })
        .min_by_key(|&(ahead, id, _)| (ahead, id))
        .map(|(_, id, at)| (id, at))
}

/// A body state as a new copy holds it: no events, no cells, the sidestep
/// count the server sent.
pub(super) const fn spawn_body(path_around_count: u32) -> BodyState {
    BodyState {
        cell_boundary: 0,
        external: 0,
        radius_event: 0,
        path_around_count,
        cells: [NO_CELLS; 2],
    }
}

#[cfg(test)]
mod tests;
