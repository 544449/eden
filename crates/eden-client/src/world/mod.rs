//! The client-side world model of one game instance: the agent table, the
//! clocks, and each agent's movement and facing between server messages.
//!
//! Sans-IO. [`World::apply`] takes one [`WorldEvent`] — a decoded game-server
//! message in neutral form — and [`World::snapshot`] hands the renderer a
//! [`WorldSnapshot`] of `Copy` rows. Nothing here opens a socket, reads the
//! archive or names a renderer type, so a synthetic message sequence drives it
//! in a test exactly as a live link would.
//!
//! # Two copies, two clocks
//!
//! There are **two copies of every agent**, which differ in the clock that
//! drives them and in which messages reach them:
//!
//! - the **server copy** runs on the server's clock: `31 Connect` seeds it and
//!   each `30 Advance` moves it by the message's delta. Every movement message
//!   reaches it.
//! - the **drawn copy** is what is drawn. Its clock runs on frame time
//!   ([`World::advance_view`]), trimmed by the
//!   [`tracker`] frame clock; an `Advance` that finds it more than 1000 ms
//!   behind the server clock pulls it forward, more than 10 s ahead throws it
//!   forward by `0x7fffffff`. The movement orders `41`/`42`/`43` do **not**
//!   reach it: each frame the [`history`] playback walks it along the server
//!   copy's recorded motion.
//!
//! A [`Replica::View`] world keeps both copies and shows the drawn one; a
//! renderer holds one and calls [`World::advance_view`] each frame. A
//! [`Replica::Server`] world keeps the server copy only.
//!
//! Movement is a closed form of a copy's clock: a movement order starts a leg
//! at that clock's current time, and the position is integrated from the leg's
//! start (`agent` module). Legs and turns end on timers that fire as the clock
//! passes them, in time order.
//!
//! The local player's clicks are the one input: [`World::order_move`]
//! predicts the move on the drawn copy, which becomes **client-controlled**
//! until the server copy contradicts it ([`control`]), and hands back the
//! `CtoS 62` to send. The waypoint queue holds at most
//! [`control::QUEUED_WAYPOINTS`] points; a path query at most
//! [`control::ORDER_MAX_POINTS`].
//!
//! # Bounds
//!
//! The input is already decoded: **minimum input** — none; an empty world
//! snapshots to no rows. **Maximum allocation** — [`MAX_AGENTS`] table entries,
//! Eden's own bound; a new agent past it is refused as
//! [`WorldError::Capacity`]. In a `View` world each also holds at most
//! [`history::MAX_RECORDS`] history records of 36 bytes: `MAX_AGENTS ×
//! MAX_RECORDS` records, about 0.6 GB, is the worst case, reached when frames
//! stop (only the playback drains a history) while `Advance`s and orders keep
//! arriving. **Invalid input** — an out-of-range value or a non-finite float is
//! refused as [`WorldError::Malformed`] and changes nothing. A
//! `View` world judges its drawn copy on the drawn copy's own state: a refusal
//! there leaves that copy as it was, counts in
//! [`WorldStats::drawn_copy_refusals`], and does not refuse the event. An
//! update naming an agent not in the table is refused as
//! [`WorldError::UnknownAgent`]. All are counted in [`WorldStats`]; none stops
//! the stream.

pub mod agent;
pub mod collision;
pub mod control;
pub mod event;
pub mod history;
pub mod locomotion;
pub mod snapshot;
pub mod tracker;

#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

pub use agent::{AgentMotion, Bounds, FLAG_PERSISTENT_ROTATION};
pub use control::{
    LocalPlayer, MovePaths, OrderMove, OrderMoveOutcome, OrderMovePos, refused_while_dead,
    skill_refused_while_dead,
};
pub use event::{AgentId, AgentKind, Spawn, WorldEvent};
pub use history::{History, Lookup, Record};
pub use locomotion::{CharAnimation, Posture, movement_animation};
pub use snapshot::{AgentSnapshot, Altitude, NoGround, WorldSnapshot};
pub use tracker::{FrameClock, StallNotice};

use agent::{FLAG_PLACEMENT, reached};
use collision::{BodyLog, CellMap, Space};

use eden_pathing::{MapPoint, PathDistance, StraightLine};

/// The most agents the table holds. Eden's bound, not the client's: the id
/// space is a `u32` a hostile server chooses.
pub const MAX_AGENTS: usize = 1 << 16;

/// How far behind the server clock the view may fall before an `Advance`
/// pulls it forward (`1000 < sync − async`).
pub const VIEW_CATCH_UP_MS: i32 = 1000;

/// How far ahead of the server clock the view may run before an `Advance`
/// throws it forward by [`VIEW_FAR_AHEAD_JUMP_MS`]
/// (`sync − async < −10000`).
pub const VIEW_FAR_AHEAD_MS: i32 = -10_000;

/// The far-ahead reaction: the view queue advances by `0x7fffffff`, firing
/// every pending timer. On the wrapping clock that leaves the view about
/// `2³¹` behind, and the next `Advance` pulls it back to the server clock.
pub const VIEW_FAR_AHEAD_JUMP_MS: u32 = 0x7fff_ffff;

/// How far the drawn copy may stray from the recorded path before the
/// playback places it back on it.
pub const PLAYBACK_SNAP: f32 = 25.0;

/// The move-speed range `43 UpdateMoveType` accepts
/// (`0.01 ≤ ms ≤ 1.0`).
pub const MOVE_SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.01..=1.0;

/// `43 UpdateMoveType` accepts a facing mode below this
/// (`facing < 16`).
pub const FACING_MODES: u32 = 16;

/// Agent flags bit `0x10000`: the tracker's advance leaves a drawn agent with it
/// set alone — no playback, no 3333 ms refresh; the resync skips it too. Only
/// `Create` sets it (the flags are taken whole); `UpdateFlags` keeps it.
const FLAG_0X10000: u32 = 0x0001_0000;

/// Which of the two agent copies this world shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replica {
    /// The server copy: driven by the server's `Advance` messages.
    Server,
    /// The drawn copy: driven by frame time and the playback, caught up by
    /// `Advance`.
    View,
}

/// Why an event was refused. The world is unchanged by a refused event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WorldError {
    /// An update named an agent that is not in the table.
    #[error("{event}: the agent is not in the table")]
    UnknownAgent {
        /// The event's name.
        event: &'static str,
        /// The agent it named. Not in the message text: an id is payload.
        agent: AgentId,
    },
    /// A value out of range, or a non-finite float.
    #[error("{event}: {reason}")]
    Malformed {
        /// The event's name.
        event: &'static str,
        /// Which check.
        reason: &'static str,
    },
    /// A `Create` for a new agent with the table at [`MAX_AGENTS`].
    #[error("Create: the agent table is full")]
    Capacity,
    /// [`World::advance_view`] on a [`Replica::Server`] world, whose clock
    /// only the server moves.
    #[error("advance_view: a server replica's clock is the server's")]
    NotAView,
}

/// Counts of what the world did — the part worth logging; no payload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldStats {
    /// Events applied.
    pub applied: u64,
    /// Updates naming an agent not in the table.
    pub unknown_agent: u64,
    /// Events refused as malformed.
    pub malformed: u64,
    /// Updates the server copy took that the drawn copy's own checks refused:
    /// the drawn copy is left as it was, the server copy is not rolled back.
    pub drawn_copy_refusals: u64,
    /// `Create`s refused at [`MAX_AGENTS`].
    pub over_capacity: u64,
    /// Legs of the shown copy that ended on their timer.
    pub arrivals: u64,
    /// `UpdateRotation`s the client ignores: the agent was moving without
    /// persistent rotation.
    pub ignored_rotations: u64,
    /// `Advance`s that pulled the view clock forward.
    pub view_catch_ups: u64,
    /// `Advance`s that found the view clock more than 10 s ahead.
    pub view_far_ahead: u64,
    /// Playback corrections that placed the drawn copy back on the path.
    pub playback_snaps: u64,
    /// Playback corrections that sent the drawn copy on toward a leg's end.
    pub playback_moves: u64,
    /// Server-copy updates of a client-controlled agent that the prediction
    /// could not explain (the track-behind test failed): control was removed.
    pub prediction_rejected: u64,
    /// Resyncs of every drawn agent from its server copy (the resync, or
    /// a rejected prediction).
    pub resyncs: u64,
    /// Copies stopped by body blocking: at an agent or an obstacle circle
    /// ([`collision`]).
    pub body_stops: u64,
    /// Sidesteps around an agent or an obstacle circle (the path-around).
    pub sidesteps: u64,
    /// Impossible body-blocking states ([`collision`]), skipped.
    pub body_asserts: u64,
}

/// Timer firings one clock advance may run: Eden's bound against a loop
/// the input could build.
pub const MAX_FIRINGS_PER_ADVANCE: usize = 1 << 20;

/// One agent: what it is, and its copies.
#[derive(Clone, Debug, PartialEq)]
struct Agent {
    model_id: u32,
    kind: AgentKind,
    /// The agent def as sent (the reach compares defs).
    def: u32,
    /// The bounding radius, set at creation only.
    radius: f32,
    /// The team token: Create f11, then `StoC` 47 (both copies get the same
    /// value, so one field holds it).
    team_token: u32,
    /// The team radius, set at creation only.
    team_radius: f32,
    /// The server copy.
    sync: AgentMotion,
    /// The drawn copy, in a [`Replica::View`] world.
    view: Option<AgentMotion>,
    /// The tracker's record of `sync`, played back into `view` — or, while
    /// client-controlled, of `view` itself.
    history: History,
    /// The drawn copy is client-controlled ([`control`]).
    controlled: bool,
    /// The id of the local move the drawn copy is walking, reported when it
    /// arrives.
    drawn_move_id: u32,
}

impl Agent {
    /// The copy this world shows.
    fn shown(&self) -> &AgentMotion {
        self.view.as_ref().unwrap_or(&self.sync)
    }
}

/// The world model of one instance.
///
/// One `World` per instance: a map change is a new instance, and the caller
/// starts a new `World` for it.
#[derive(Clone, Debug)]
pub struct World {
    replica: Replica,
    agents: BTreeMap<AgentId, Agent>,
    server_now: u32,
    now: u32,
    seeded: bool,
    bounds: Option<Bounds>,
    frame_clock: FrameClock,
    stats: WorldStats,
    /// The local player's character record, if set ([`control`]).
    player: Option<LocalPlayer>,
    /// The agent last made client-controlled. Its drawn copy takes no
    /// `37`/`45`/`46` from the server, even once control is gone.
    last_controlled: Option<AgentId>,
    /// The body events' cell maps and what they did since last drained.
    bodies: Bodies,
}

/// The body events' world state ([`collision`]): one cell map per copy set
/// (server, drawn), and their log.
#[derive(Clone, Debug, Default)]
struct Bodies {
    maps: [CellMap; 2],
    log: BodyLog,
}

impl World {
    /// An empty world with no clock yet and no world rect.
    #[must_use]
    pub fn new(replica: Replica) -> Self {
        Self {
            replica,
            agents: BTreeMap::new(),
            server_now: 0,
            now: 0,
            seeded: false,
            bounds: None,
            frame_clock: FrameClock::default(),
            stats: WorldStats::default(),
            player: None,
            last_controlled: None,
            bodies: Bodies::default(),
        }
    }

    /// An empty world whose positions are clamped into `bounds` and whose
    /// positions and destinations must lie inside it.
    #[must_use]
    pub fn with_bounds(replica: Replica, bounds: Bounds) -> Self {
        Self {
            bounds: Some(bounds),
            ..Self::new(replica)
        }
    }

    /// Which copy this world shows.
    #[must_use]
    pub const fn replica(&self) -> Replica {
        self.replica
    }

    /// The shown copy's clock, ms.
    #[must_use]
    pub const fn now(&self) -> u32 {
        self.now
    }

    /// The server clock, ms.
    #[must_use]
    pub const fn server_now(&self) -> u32 {
        self.server_now
    }

    /// The view's frame-clock state ([`tracker`]).
    #[must_use]
    pub const fn frame_clock(&self) -> FrameClock {
        self.frame_clock
    }

    /// Whether `31 Connect` has seeded the clocks.
    #[must_use]
    pub const fn is_seeded(&self) -> bool {
        self.seeded
    }

    /// Agents in the table.
    #[must_use]
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    /// Whether the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// Whether `id` is in the table.
    #[must_use]
    pub fn contains(&self, id: AgentId) -> bool {
        self.agents.contains_key(&id)
    }

    /// The shown copy's movement state, as of its last update.
    #[must_use]
    pub fn motion(&self, id: AgentId) -> Option<&AgentMotion> {
        self.agents.get(&id).map(Agent::shown)
    }

    /// The server copy's movement state.
    #[must_use]
    pub fn server_motion(&self, id: AgentId) -> Option<&AgentMotion> {
        self.agents.get(&id).map(|a| &a.sync)
    }

    /// `id`'s identity as the HUD reads it: the tagged model id, the agent
    /// type, and the team token.
    #[must_use]
    pub fn identity(&self, id: AgentId) -> Option<(u32, AgentKind, u32)> {
        self.agents
            .get(&id)
            .map(|a| (a.model_id, a.kind, a.team_token))
    }

    /// The tracker history of the server copy (recorded in a `View` world).
    #[must_use]
    pub fn history(&self, id: AgentId) -> Option<&History> {
        self.agents.get(&id).map(|a| &a.history)
    }

    /// What has been applied and refused so far.
    #[must_use]
    pub const fn stats(&self) -> WorldStats {
        self.stats
    }

    /// Applies one event.
    ///
    /// # Errors
    ///
    /// [`WorldError::UnknownAgent`], [`WorldError::Malformed`] and
    /// [`WorldError::Capacity`], each counted in [`World::stats`]. A refused
    /// event leaves the world exactly as it was, so the caller logs the error
    /// and carries on with the stream.
    pub fn apply(&mut self, event: WorldEvent) -> Result<(), WorldError> {
        self.apply_with(event, &StraightLine)
    }

    /// [`World::apply`] with the path queries a client-controlled agent's
    /// server corrections need (the track-behind test, [`control`]) asked of
    /// `paths`; [`World::apply`] passes [`StraightLine`].
    ///
    /// # Errors
    ///
    /// As [`World::apply`].
    pub fn apply_with(
        &mut self,
        event: WorldEvent,
        paths: &dyn MovePaths,
    ) -> Result<(), WorldError> {
        let result = self.apply_inner(event, paths);
        self.count(result);
        result
    }

    /// One frame of the drawn copy:
    /// `elapsed_ms` is trimmed by the frame clock ([`tracker`] — 31/32 to
    /// 33/32, ramping to a stop when `Advance`s stop arriving); the playback
    /// then corrects every drawn agent at the current view time, and the view
    /// clock moves on by the trimmed time, firing the timers it passes.
    ///
    /// Returns the `CtoS` message the client sends at this frame, if any —
    /// the world has no socket, so the caller sends it, and is its only
    /// sender.
    ///
    /// # Errors
    ///
    /// [`WorldError::NotAView`] on a server replica; [`WorldError::Malformed`]
    /// for an `elapsed_ms` that is negative as a signed int.
    pub fn advance_view(&mut self, elapsed_ms: u32) -> Result<Option<StallNotice>, WorldError> {
        self.advance_view_with(elapsed_ms, &StraightLine)
    }

    /// [`World::advance_view`] with the playback's 25-unit test and the body
    /// events' map queries (obstacles, walkability) asked of `paths` — normally
    /// the loaded navmesh ([`eden_pathing::PathQuery`]).
    /// [`World::advance_view`] passes [`StraightLine`], the straight line
    /// with no obstacles, which is never longer than the path and so can
    /// miss a snap near walls.
    ///
    /// # Errors
    ///
    /// As [`World::advance_view`].
    pub fn advance_view_with(
        &mut self,
        elapsed_ms: u32,
        paths: &dyn MovePaths,
    ) -> Result<Option<StallNotice>, WorldError> {
        let result = if self.replica != Replica::View {
            Err(WorldError::NotAView)
        } else if i32::try_from(elapsed_ms).is_err() {
            Err(WorldError::Malformed {
                event: "agent advance",
                reason: "negative elapsed time",
            })
        } else {
            let (scaled, notice) = self.frame_clock.scale(elapsed_ms);
            self.playback(paths);
            let arrived = self.advance_view_clock(scaled, paths);
            self.deliver_move_complete(&arrived, paths);
            Ok(notice)
        };
        self.count(result.map(|_| ()));
        result
    }

    fn count(&mut self, result: Result<(), WorldError>) {
        let s = &mut self.stats;
        let counter = match result {
            Ok(()) => &mut s.applied,
            Err(WorldError::UnknownAgent { .. }) => &mut s.unknown_agent,
            Err(WorldError::Malformed { .. } | WorldError::NotAView) => &mut s.malformed,
            Err(WorldError::Capacity) => &mut s.over_capacity,
        };
        *counter = counter.saturating_add(1);
    }

    /// The player's drawn arrivals, reported after the frame's timers (the
    /// move-complete step for each, [`control`]). A refused next leg is counted
    /// and ends the chain.
    fn deliver_move_complete(&mut self, arrived: &[u32], paths: &dyn MovePaths) {
        for &move_id in arrived {
            let result = self.on_move_complete(move_id, paths);
            if result.is_err() {
                self.count(result);
            }
        }
    }

    /// A body-event context on one copy set, at its clock.
    fn space<'a>(
        agents: &'a mut BTreeMap<AgentId, Agent>,
        bodies: &'a mut Bodies,
        view: bool,
        clock: u32,
        bounds: Option<Bounds>,
        paths: &'a dyn MovePaths,
    ) -> Space<'a> {
        let Bodies { maps, log } = bodies;
        let [sync_cells, view_cells] = maps;
        Space {
            agents,
            view,
            clock,
            bounds,
            paths,
            log,
            cells: if view { view_cells } else { sync_cells },
        }
    }

    /// Runs the events `id`'s copy owes from its last movement update or
    /// point update ([`collision`]).
    fn recalc_copy(&mut self, view: bool, id: AgentId, paths: &dyn MovePaths) {
        let clock = if view { self.now } else { self.server_now };
        let mut space = Self::space(
            &mut self.agents,
            &mut self.bodies,
            view,
            clock,
            self.bounds,
            paths,
        );
        collision::run_recalc(&mut space, id);
        self.count_body_log();
    }

    /// The body events' counts into [`WorldStats`].
    fn count_body_log(&mut self) {
        let log = &mut self.bodies.log;
        let s = &mut self.stats;
        s.body_stops = s.body_stops.saturating_add(std::mem::take(&mut log.stops));
        s.sidesteps = s
            .sidesteps
            .saturating_add(std::mem::take(&mut log.sidesteps));
        s.body_asserts = s
            .body_asserts
            .saturating_add(std::mem::take(&mut log.asserts));
    }

    /// The drawn arrivals at an agent since the last call (from a contact), as
    /// the player's move ids — delivered with the frame's arrivals.
    fn take_body_arrivals(&mut self) -> Vec<u32> {
        self.count_body_log();
        let arrived = std::mem::take(&mut self.bodies.log.arrived);
        let player = self.player.as_ref().map(|p| p.agent);
        arrived
            .into_iter()
            .filter(|&(id, _)| {
                Some(id) == player
                    && self
                        .agents
                        .get(&id)
                        .and_then(|a| a.view.as_ref())
                        .is_some_and(|v| v.flags & FLAG_0X10000 == 0)
            })
            .map(|(_, move_id)| move_id)
            .collect()
    }

    /// Fires one copy set's timers due by `until`, from its clock `from`, in
    /// time order ([`collision::next_firing`], [`collision::on_timer`]),
    /// handing each firing to `each`.
    fn run_queue(
        &mut self,
        view: bool,
        from: u32,
        until: u32,
        paths: &dyn MovePaths,
        mut each: impl FnMut(&mut Self, AgentId, &collision::Fired),
    ) {
        let mut clock = from;
        for _ in 0..MAX_FIRINGS_PER_ADVANCE {
            let space = Self::space(
                &mut self.agents,
                &mut self.bodies,
                view,
                clock,
                self.bounds,
                paths,
            );
            let Some((id, at)) = collision::next_firing(&space, until) else {
                return;
            };
            let mut space = Self::space(
                &mut self.agents,
                &mut self.bodies,
                view,
                at,
                self.bounds,
                paths,
            );
            clock = at;
            if let Some(fired) = collision::on_timer(&mut space, id, at) {
                each(self, id, &fired);
            }
        }
    }

    fn apply_inner(&mut self, event: WorldEvent, paths: &dyn MovePaths) -> Result<(), WorldError> {
        let event_name = event.name();
        match event {
            WorldEvent::Connect { instance_ms } => {
                // Both clocks are set; the drift and the stall count are
                // zeroed.
                self.server_now = instance_ms;
                self.now = instance_ms;
                self.frame_clock.on_advance(0);
                self.seeded = true;
                Ok(())
            }
            WorldEvent::Advance { delta_ms } => {
                if i32::try_from(delta_ms).is_err() {
                    return Err(WorldError::Malformed {
                        event: event_name,
                        reason: "negative delta",
                    });
                }
                self.on_server_advance(delta_ms, paths);
                Ok(())
            }
            WorldEvent::Create(spawn) => self.create(spawn, paths),
            // The token is written with no body event, so the new reach is
            // read by the next one.
            WorldEvent::UpdateTeamToken { agent, token } => match self.agents.get_mut(&agent) {
                Some(a) => {
                    a.team_token = token;
                    Ok(())
                }
                None => Err(WorldError::UnknownAgent {
                    event: event_name,
                    agent,
                }),
            },
            WorldEvent::Destroy { agent } => match self.agents.remove(&agent) {
                Some(gone) => {
                    // Out of both worlds' cell maps.
                    let [sync_cells, view_cells] = &mut self.bodies.maps;
                    sync_cells.forget(agent, gone.sync.body.cells);
                    if let Some(view) = gone.view {
                        view_cells.forget(agent, view.body.cells);
                    }
                    Ok(())
                }
                None => Err(WorldError::UnknownAgent {
                    event: event_name,
                    agent,
                }),
            },
            update => self.update(update, paths),
        }
    }

    /// A per-agent update: to the server copy always; to the drawn copy unless
    /// it is a movement order (those touch the server copy only). Each copy is
    /// judged on its own checks: the event is refused only when
    /// the server copy refuses it; a drawn copy that refuses it (its state
    /// lags the server copy's) is left as it was and counted in
    /// [`WorldStats::drawn_copy_refusals`].
    ///
    /// A client-controlled agent ([`control`]): `44 UpdatePoint` removes the
    /// control first; the server copy's
    /// tracker event tests the prediction, and a rejected one resyncs every
    /// drawn agent before the drawn copy takes the update; `37`/`45`/`46`
    /// skip the drawn copy of a controlled or last-controlled agent.
    fn update(&mut self, update: WorldEvent, paths: &dyn MovePaths) -> Result<(), WorldError> {
        let event_name = update.name();
        let Some(id) = update.agent() else {
            return Ok(());
        };
        let (server_now, now, bounds) = (self.server_now, self.now, self.bounds);
        let agent = self.agents.get_mut(&id).ok_or(WorldError::UnknownAgent {
            event: event_name,
            agent: id,
        })?;
        let malformed = |reason| WorldError::Malformed {
            event: event_name,
            reason,
        };
        // `update_agent` checks before it writes: an `Err` changes nothing.
        let taken = update_agent(&mut agent.sync, update, server_now, bounds).map_err(malformed)?;
        if matches!(update, WorldEvent::UpdatePoint { .. }) && agent.controlled {
            agent.controlled = false;
            agent.history.clear();
        }
        // The operation's own tracker update, then its body events, which
        // may stop or sidestep the copy and record again.
        self.sync_tracker(id, server_now, paths);
        self.recalc_copy(false, id, paths);
        self.sync_tracker(id, server_now, paths);
        let last_controlled = self.last_controlled == Some(id);
        let Some(agent) = self.agents.get_mut(&id) else {
            return Ok(());
        };
        let skip_drawn = turns_drawn_copy(update) && (agent.controlled || last_controlled);
        let mut drawn_refused = false;
        if let Some(v) = agent.view.as_mut()
            && reaches_drawn_copy(update)
            && !skip_drawn
        {
            drawn_refused = update_agent(v, update, now, bounds).is_err();
        }
        self.recalc_copy(true, id, paths);
        let Some(agent) = self.agents.get_mut(&id) else {
            return Ok(());
        };
        control::record_drawn(agent, now, bounds);
        if !taken {
            self.stats.ignored_rotations = self.stats.ignored_rotations.saturating_add(1);
        }
        if drawn_refused {
            self.stats.drawn_copy_refusals = self.stats.drawn_copy_refusals.saturating_add(1);
        }
        Ok(())
    }

    /// The server copy's pending tracker update at the server clock `at`
    /// (a `View` world records it, [`control::sync_tracker_event`]); a
    /// rejected prediction resyncs every drawn agent.
    fn sync_tracker(&mut self, id: AgentId, at: u32, paths: &dyn MovePaths) {
        let (now, bounds) = (self.now, self.bounds);
        let recording = self.replica == Replica::View;
        let Some(agent) = self.agents.get_mut(&id) else {
            return;
        };
        if !std::mem::take(&mut agent.sync.tracker_update) || !recording {
            return;
        }
        if control::sync_tracker_event(agent, at, now, bounds, paths) {
            self.stats.prediction_rejected = self.stats.prediction_rejected.saturating_add(1);
            self.resync_all(paths);
        }
    }

    /// `30 Advance`: the server copy's clock moves on.
    /// A `View` world then records the drift and restarts its stall count;
    /// more than 1000 ms behind, the view is pulled to the server clock, more
    /// than 10 s ahead it is thrown forward by `0x7fffffff`.
    fn on_server_advance(&mut self, delta_ms: u32, paths: &dyn MovePaths) {
        self.advance_server_clock(delta_ms, paths);
        match self.replica {
            Replica::Server => self.now = self.server_now,
            Replica::View => {
                let drift = signed(self.server_now.wrapping_sub(self.now));
                self.frame_clock.on_advance(drift);
                let jump = if drift < VIEW_FAR_AHEAD_MS {
                    self.stats.view_far_ahead = self.stats.view_far_ahead.saturating_add(1);
                    VIEW_FAR_AHEAD_JUMP_MS
                } else if drift > VIEW_CATCH_UP_MS {
                    self.stats.view_catch_ups = self.stats.view_catch_ups.saturating_add(1);
                    self.server_now.wrapping_sub(self.now)
                } else {
                    return;
                };
                let arrived = self.advance_view_clock(jump, paths);
                self.frame_clock.drift = 0;
                self.deliver_move_complete(&arrived, paths);
            }
        }
    }

    /// Moves the server clock on, firing the server copies' timers — each at
    /// its own time and recording the history (a client-controlled agent's
    /// prediction is tested instead, [`control`]).
    fn advance_server_clock(&mut self, delta_ms: u32, paths: &dyn MovePaths) {
        let from = self.server_now;
        self.server_now = self.server_now.wrapping_add(delta_ms);
        let until = self.server_now;
        let recording = self.replica == Replica::View;
        let (mut arrivals, mut rejected) = (0_u64, 0_u64);
        self.run_queue(false, from, until, paths, |w, id, fired| {
            arrivals = arrivals.saturating_add(u64::from(fired.arrived));
            let (now, bounds) = (w.now, w.bounds);
            if fired.tracker
                && recording
                && let Some(agent) = w.agents.get_mut(&id)
                && control::sync_tracker_event(agent, fired.at, now, bounds, paths)
            {
                rejected = rejected.saturating_add(1);
            }
        });
        self.count_body_log();
        if self.replica == Replica::Server {
            self.stats.arrivals = self.stats.arrivals.saturating_add(arrivals);
        }
        if rejected != 0 {
            self.stats.prediction_rejected =
                self.stats.prediction_rejected.saturating_add(rejected);
            self.resync_all(paths);
        }
    }

    /// Moves the view clock on, firing the drawn copies' timers; returns the
    /// move ids the local player's drawn copy reported on arriving.
    fn advance_view_clock(&mut self, delta_ms: u32, paths: &dyn MovePaths) -> Vec<u32> {
        let from = self.now;
        self.now = self.now.wrapping_add(delta_ms);
        let until = self.now;
        let player = self.player.as_ref().map(|p| p.agent);
        let mut arrivals = 0_u64;
        let mut reported = Vec::new();
        self.run_queue(true, from, until, paths, |w, id, fired| {
            let bounds = w.bounds;
            let Some(agent) = w.agents.get_mut(&id) else {
                return;
            };
            let Agent {
                view,
                history,
                controlled,
                drawn_move_id,
                ..
            } = agent;
            let Some(view) = view.as_mut() else {
                return;
            };
            if fired.tracker && *controlled {
                history.update(view, fired.at, bounds);
            }
            if fired.arrived {
                arrivals = arrivals.saturating_add(1);
                let move_id = std::mem::take(drawn_move_id);
                if Some(id) == player && view.flags & FLAG_0X10000 == 0 {
                    reported.push(move_id);
                }
            }
        });
        reported.extend(self.take_body_arrivals());
        self.stats.arrivals = self.stats.arrivals.saturating_add(arrivals);
        reported
    }

    /// The playback at the current view time, for every drawn agent without
    /// [`FLAG_0X10000`].
    fn playback(&mut self, paths: &dyn MovePaths) {
        let (t, server_now, bounds) = (self.now, self.server_now, self.bounds);
        let (mut placed, mut sent) = (0_u64, 0_u64);
        let ids: Vec<AgentId> = self.agents.keys().copied().collect();
        for id in ids {
            let Some(agent) = self.agents.get_mut(&id) else {
                continue;
            };
            let Some(view) = agent.view.as_mut() else {
                continue;
            };
            if view.flags & FLAG_0X10000 != 0 {
                continue;
            }
            if agent.controlled {
                // Controlled: no lookup; a stale record is refreshed from the
                // drawn copy at its own clock.
                if agent
                    .history
                    .newest_time()
                    .is_some_and(|newest| signed(t.wrapping_sub(newest)) > history::STALE_MS)
                {
                    agent.history.update(view, t, bounds);
                }
                continue;
            }
            if agent.history.is_empty() {
                continue;
            }
            let here = view.point_or_leg_end(t, bounds);
            if let Some(look) = agent.history.lookup(t, here, view.velocity) {
                let (snapped, resend) = correction(view, &look, here, paths);
                // Each operation runs its own body events, in order.
                if snapped {
                    view.update_point(look.point, t, bounds);
                    self.recalc_copy(true, id, paths);
                }
                if resend
                    && let Some(dest) = look.dest
                    && let Some(view) = self.agents.get_mut(&id).and_then(|a| a.view.as_mut())
                {
                    if let Some(record) = look.record {
                        view.update_move_type(record.move_speed, record.facing);
                    }
                    view.update_movement(dest, 0, None, t, bounds);
                    self.recalc_copy(true, id, paths);
                }
                placed = placed.saturating_add(u64::from(snapped));
                sent = sent.saturating_add(u64::from(resend));
            }
            let Some(agent) = self.agents.get_mut(&id) else {
                continue;
            };
            if let Some(view) = agent.view.as_mut() {
                view.tracker_update = false;
            }
            if agent
                .history
                .newest_time()
                .is_some_and(|newest| signed(t.wrapping_sub(newest)) > history::STALE_MS)
            {
                agent.history.update(&agent.sync, server_now, bounds);
            }
        }
        self.stats.playback_snaps = self.stats.playback_snaps.saturating_add(placed);
        self.stats.playback_moves = self.stats.playback_moves.saturating_add(sent);
    }

    fn create(&mut self, spawn: Spawn, paths: &dyn MovePaths) -> Result<(), WorldError> {
        let malformed = |reason| WorldError::Malformed {
            event: "Create",
            reason,
        };
        let moving = spawn.stop_movement != 0;
        if !spawn.point.is_finite() {
            return Err(malformed("position"));
        }
        if let Some(b) = self.bounds
            && !b.contains(spawn.point.x, spawn.point.y)
        {
            return Err(malformed("position outside the world rect"));
        }
        if !(spawn.direction.iter().all(|v| v.is_finite())
            && spawn.max_speed.is_finite()
            && spawn.move_speed.is_finite())
        {
            return Err(malformed("non-finite motion"));
        }
        // A bounding radius below the team radius, or a NaN one, is refused.
        #[allow(clippy::neg_cmp_op_on_partial_ord, reason = "the client's NaN arm")]
        if !(spawn.radius >= spawn.team_radius) {
            return Err(malformed("radius below the team radius"));
        }
        if moving
            && !(spawn.segment.is_finite()
                && spawn.target.is_finite()
                && spawn.velocity.iter().all(|v| v.is_finite()))
        {
            return Err(malformed("moving without a destination"));
        }
        // The agent id must be free.
        if self.agents.contains_key(&spawn.agent) {
            return Err(malformed("the agent already exists"));
        }
        if self.agents.len() >= MAX_AGENTS {
            return Err(WorldError::Capacity);
        }
        let sync = spawned(&spawn, |t| t);
        let recording = self.replica == Replica::View;
        let view = recording.then(|| {
            let (now, server_now) = (self.now, self.server_now);
            spawned(&spawn, |t| view_time(t, now, server_now))
        });
        let id = spawn.agent;
        self.agents.insert(
            id,
            Agent {
                model_id: spawn.model_id,
                kind: spawn.kind,
                def: spawn.kind.to_wire(),
                radius: spawn.radius,
                team_token: spawn.team_token,
                team_radius: spawn.team_radius,
                sync,
                view,
                history: History::default(),
                controlled: false,
                drawn_move_id: 0,
            },
        );
        // The new agent's events on each copy, then any timer already due
        // (a leg created ending now).
        let (server_now, now, bounds) = (self.server_now, self.now, self.bounds);
        let mut space = Self::space(
            &mut self.agents,
            &mut self.bodies,
            false,
            server_now,
            bounds,
            paths,
        );
        collision::spawn_events(&mut space, id);
        let fired = collision::fire_own(&mut space, id, server_now);
        if recording && let Some(agent) = self.agents.get_mut(&id) {
            for at in fired.iter().filter(|f| f.tracker).map(|f| f.at) {
                agent.history.update(&agent.sync, at, bounds);
            }
        }
        if recording {
            let mut space =
                Self::space(&mut self.agents, &mut self.bodies, true, now, bounds, paths);
            collision::spawn_events(&mut space, id);
            let fired = collision::fire_own(&mut space, id, now);
            let arrivals = fired.iter().filter(|f| f.arrived).count();
            let arrivals = u64::try_from(arrivals).unwrap_or(u64::MAX);
            self.stats.arrivals = self.stats.arrivals.saturating_add(arrivals);
        }
        self.count_body_log();
        Ok(())
    }

    /// Every agent at this world's clock, lifted by `ground`.
    #[must_use]
    pub fn snapshot(&self, ground: &dyn Altitude) -> WorldSnapshot {
        let mut out = WorldSnapshot::default();
        self.snapshot_into(ground, &mut out);
        out
    }

    /// [`World::snapshot`] into a buffer the caller keeps between frames.
    pub fn snapshot_into(&self, ground: &dyn Altitude, out: &mut WorldSnapshot) {
        let now = self.now;
        out.time_ms = now;
        out.agents.clear();
        out.agents.extend(self.agents.iter().map(|(&id, a)| {
            let m = a.shown();
            let point = m.point_at(now, self.bounds);
            let velocity = m.velocity_at(now);
            let direction = m.direction_at(now);
            AgentSnapshot {
                id,
                model_id: a.model_id,
                kind: a.kind,
                flags: m.flags,
                point,
                z: ground.altitude(point),
                facing: direction[1].atan2(direction[0]),
                direction,
                velocity,
                moving: m.is_moving() && !reached(now, m.stop_movement),
                movement_animation: movement_animation(direction, velocity, Posture::default()),
                radius: a.radius,
            }
        }));
    }
}

/// A new copy built from `Create`, its stop times passed through `time`
/// (identity for the server copy, [`view_time`] for the drawn one). The agent
/// time is passed unconverted to both.
fn spawned(spawn: &Spawn, time: impl Fn(u32) -> u32) -> AgentMotion {
    let stop = |t: u32| if t == 0 { 0 } else { time(t) };
    let mut motion = AgentMotion {
        // An agent with a valid point is in the world (`Create` refuses any
        // other).
        flags: spawn.flags | collision::FLAG_IN_WORLD,
        time: spawn.time,
        stop_movement: 0,
        stop_rotation: stop(spawn.stop_rotation),
        max_speed: spawn.max_speed,
        move_speed: spawn.move_speed,
        point: spawn.point,
        segment: None,
        move_target: 0,
        target: None,
        velocity: [0.0, 0.0],
        angle: None,
        direction: spawn.direction,
        facing: spawn.facing,
        rotation_rate: 0.0,
        target_angle: 0.0,
        tracker_update: false,
        body: collision::spawn_body(0),
        recalc: None,
    };
    if spawn.stop_movement != 0 {
        motion.stop_movement = stop(spawn.stop_movement);
        motion.velocity = spawn.velocity;
        motion.segment = Some(spawn.segment);
        motion.target = Some(spawn.target);
        motion.move_target = spawn.move_target;
        // From f16, on the moving branch only.
        motion.body.path_around_count = spawn.path_around_count;
        if spawn.segment != spawn.target {
            motion.flags |= agent::FLAG_DETOUR;
        }
    }
    motion
}

/// A server-clock stop time as the drawn copy keeps it: shifted by the view's
/// lead, `0 → 1`.
fn view_time(t: u32, view_now: u32, server_now: u32) -> u32 {
    let shifted = t.wrapping_add(view_now).wrapping_sub(server_now);
    if shifted == 0 { 1 } else { shifted }
}

/// The turns: skipped on the drawn copy of a controlled or last-controlled
/// agent.
const fn turns_drawn_copy(update: WorldEvent) -> bool {
    matches!(
        update,
        WorldEvent::UpdateDirection { .. }
            | WorldEvent::UpdateRotateAbort { .. }
            | WorldEvent::UpdateRotation { .. }
    )
}

/// The messages that reach the drawn copy directly: all but the movement
/// orders.
const fn reaches_drawn_copy(update: WorldEvent) -> bool {
    !matches!(
        update,
        WorldEvent::UpdateMovePath { .. }
            | WorldEvent::UpdateMoveTarget { .. }
            | WorldEvent::UpdateMoveType { .. }
    )
}

/// The playback's correction of one drawn copy:
/// off the recorded path by more than
/// [`PLAYBACK_SNAP`], it is placed back on it (`snapped`); then, if the
/// recorded leg ends elsewhere than where the copy is headed, it is sent
/// there with the record's move type (`resend`). The caller runs the two,
/// each with its body events.
///
/// The distance is the **path** distance, asked of `paths`: the straight line on
/// one plane within a unit, else the navmesh path, capped at 26.
fn correction(
    view: &AgentMotion,
    look: &Lookup,
    here: MapPoint,
    paths: &dyn PathDistance,
) -> (bool, bool) {
    let off = paths.path_distance(look.point, here, PLAYBACK_SNAP);
    // `> 25`, or unordered.
    let snapped = off.is_nan() || off > PLAYBACK_SNAP;
    let resend = match look.dest {
        None => false,
        Some(dest) if snapped => !same_xy(look.point, dest),
        Some(dest) => {
            !same_xy(here, dest) && view.target.is_none_or(|target| !same_xy(target, dest))
        }
    };
    (snapped, resend)
}

/// [`correction`] applied to `view` alone, without the body events the
/// playback runs after each operation.
#[cfg(test)]
fn correct(
    view: &mut AgentMotion,
    look: &Lookup,
    here: MapPoint,
    t: u32,
    bounds: Option<Bounds>,
    paths: &dyn PathDistance,
) -> (bool, bool) {
    let (snapped, resend) = correction(view, look, here, paths);
    if snapped {
        view.update_point(look.point, t, bounds);
    }
    if resend && let Some(dest) = look.dest {
        if let Some(record) = look.record {
            view.update_move_type(record.move_speed, record.facing);
        }
        view.update_movement(dest, 0, None, t, bounds);
    }
    (snapped, resend)
}

#[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
fn same_xy(a: MapPoint, b: MapPoint) -> bool {
    a.x == b.x && a.y == b.y
}

/// Applies a per-agent update. Every check runs before the first write, so an
/// `Err` (the refused check's name) leaves the agent unchanged. `Ok(false)`
/// is an update that is ignored.
fn update_agent(
    m: &mut AgentMotion,
    update: WorldEvent,
    now: u32,
    bounds: Option<Bounds>,
) -> Result<bool, &'static str> {
    let in_rect = |p: MapPoint| p.is_finite() && bounds.is_none_or(|b| b.contains(p.x, p.y));
    match update {
        WorldEvent::UpdateDirection {
            direction, facing, ..
        } => {
            if !direction.iter().all(|v| v.is_finite()) {
                return Err("direction");
            }
            m.update_direction(direction, facing);
        }
        WorldEvent::UpdateFlags { flags, .. } => {
            let toggled = (m.flags ^ flags) & FLAG_PLACEMENT != 0;
            if toggled && m.is_moving() {
                return Err("placement flag toggled while moving");
            }
            m.update_flags(flags);
            // The flags update: a change of bit 1 (invisible) re-places
            // the agent where it stands, with the point update's events.
            if toggled {
                m.update_point(m.point, now, bounds);
            }
        }
        WorldEvent::UpdateMaxSpeed { max_speed, .. } => {
            if !(max_speed.is_finite() && max_speed >= 0.0) {
                return Err("max speed");
            }
            m.update_max_speed(max_speed, now, bounds);
        }
        WorldEvent::UpdateMoveAbort { .. } => m.abort_movement(now, bounds),
        WorldEvent::UpdateMovePath { dest, plane, .. } => {
            if !in_rect(dest) {
                return Err("destination outside the world rect");
            }
            m.update_movement(dest, 0, Some(plane), now, bounds);
        }
        WorldEvent::UpdateMoveTarget {
            dest,
            plane,
            move_target,
            ..
        } => {
            if !in_rect(dest) {
                return Err("destination outside the world rect");
            }
            m.update_movement(dest, move_target, Some(plane), now, bounds);
        }
        WorldEvent::UpdateMoveType {
            move_speed, facing, ..
        } => {
            if !MOVE_SPEED_RANGE.contains(&move_speed) {
                return Err("move speed");
            }
            if facing >= FACING_MODES {
                return Err("facing");
            }
            m.update_move_type(move_speed, facing);
        }
        WorldEvent::UpdatePoint { point, .. } => {
            if !in_rect(point) {
                return Err("position outside the world rect");
            }
            m.update_point(point, now, bounds);
        }
        WorldEvent::UpdateRotateAbort { .. } => m.abort_rotation(now, bounds),
        WorldEvent::UpdateRotation {
            target_angle, rate, ..
        } => {
            // Neither value is range-checked or clamped. A negative rate is
            // refused, and so are a NaN and an infinite rate (`dt * inf` makes
            // the facing NaN).
            if !rate.is_finite() || rate < 0.0 || target_angle.is_nan() {
                return Err("rotation");
            }
            return Ok(m.update_rotation(target_angle, rate, now, bounds));
        }
        // Clock and table events are `World::apply_inner`'s and never reach
        // here; listed so a new variant must be placed deliberately.
        WorldEvent::Connect { .. }
        | WorldEvent::Advance { .. }
        | WorldEvent::Create(_)
        | WorldEvent::Destroy { .. }
        | WorldEvent::UpdateTeamToken { .. } => {}
    }
    Ok(true)
}

/// `v` read as signed.
#[allow(clippy::cast_possible_wrap, reason = "the client's signed reading")]
const fn signed(v: u32) -> i32 {
    v as i32
}
