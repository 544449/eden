//! The local player's click-to-move: the client-side prediction of a
//! movement order, the waypoint queue it walks, how the server's copy
//! corrects it, and what happens when the prediction fails.
//!
//! A click becomes [`World::order_move`], the client's
//! move-position order:
//!
//! 1. the point must lie in the map rect, half-open (`x0 ≤ x < x1`,
//!    `y0 ≤ y < y1`); outside it the click is dropped, nothing is sent;
//! 2. the player's character record must exist and not carry flag `0x10`
//!    ([`PLAYER_FLAG_0X10`], the status word's dead bit);
//! 3. the record's move-position step predicts the
//!    move: the path search `(here, target, 10000.0, 9)`, points within one unit
//!    of here on its plane dropped, a queued agent move on the first, the rest
//!    (at most 8) queued on the record;
//! 4. when that fails — no path, or nothing left after the drop —
//!    the record gives the
//!    drawn copy back to the server's, and a resync
//!    resyncs every drawn agent if the player is not on the navmesh;
//! 5. the order is sent all the same,
//!    `CtoS 62` — here an [`OrderMovePos`] for the caller to
//!    send. The world has no socket.
//!
//! The keyboard's directional move and stop are [`World::order_move_dir`]
//! and [`World::order_stop`]; its turn in place is [`World::order_rotate`]
//! (the drawn copy spins, `CtoS 64` while standing).
//!
//! # The client-controlled agent (the agent tracker)
//!
//! A queued agent move makes the agent **client-controlled**
//! (the tracker's client-controlled flag): its drawn copy is
//! walked by these orders, not by the playback, and the tracker records the
//! **drawn** copy's motion instead of the server's. Each time the server copy
//! then begins a leg, stops or is placed, the tracker's update
//! asks the track-behind test whether the
//! server is merely behind the prediction:
//!
//! - the server copy moving with facing mode 9 ([`FACING_MODE_9`]), or with
//!   no position, is accepted;
//! - otherwise its position is tested against each recorded segment, oldest
//!   match wins (a range-to-segment test, 100 units):
//!   older records are dropped and the prediction stands;
//! - otherwise the server copy (at the server clock) and the drawn copy (at
//!   the view clock) must be within 300 units in a straight line, with a path
//!   of at most 4 points between them (a path search `(…, 300.0, 4)`) and the
//!   agent able to progress along it (the agent's progress test).
//!
//! When all of that fails the tracker gives up: control is removed, the
//! server copy is recorded, and **every** drawn agent is resynced from its
//! server copy (the loop at the end of the tracker's update, the same as
//! the resync). A server `44 UpdatePoint` removes control first.
//!
//! # What is not here
//!
//! The agent's progress test (`collision::Space::can_progress`) is not run
//! by the track-behind test: it is taken as `true` there. The record's direction and timer
//! state, the directional move and the queued notification types other than a
//! drawn agent's arrival are not done. The notification is delivered after the
//! frame's timers (Assumed: appends to a queue).

use std::f32::consts::PI;

use eden_compat::table_math::table_sqrt;
use eden_math::Vec2;
use eden_pathing::{
    MapPoint, ObstacleHit, ObstacleRayError, PathDistance, PathOutcome, PathQuery,
    RANGE_CAP_MARGIN, SearchLimits, StraightLine, WalkMode, find_path_obstacle,
    find_trapezoid_snapped, path_along, path_calc_range, path_to_point, path_walkable,
};

use super::agent::{AgentMotion, Bounds};
use super::event::AgentId;
use super::history::segment_dist_sq;
use super::{Agent, FLAG_0X10000, MOVE_SPEED_RANGE, Replica, World, WorldError, signed};

/// The record's flag `0x10`: the player takes no movement order (the
/// move-position order returns before anything; the move-direction, rotate and
/// stop orders alike). It is the status word's dead bit
/// ([`World::set_local_player_status`], `agent_stats::STATUS_DEAD`).
pub const PLAYER_FLAG_0X10: u32 = 0x10;

/// Whether the client refuses `command` while the player's
/// status word carries [`PLAYER_FLAG_0X10`] (dead): nothing is sent.
/// The interact, follow and pickup orders return before the control give-back
/// and the send while dead (the use order too: Eden's gadget click sends `CtoS
/// 81`; the item use order, which Eden does not send). The attack order has no
/// such gate (the map's type and the player only), nor has the inventory's item
/// use (the inventory's `126`): both still go.
#[must_use]
pub const fn refused_while_dead(command: &crate::inventory::ItemOrder) -> bool {
    use crate::game_order::GameOrder as G;
    // The transact order and its
    // propose and cancel orders
    // return without a player or while dead too (the
    // merchant's and the trader's `74`–`77`).
    matches!(
        command,
        crate::inventory::ItemOrder::Game(
            G::Interact { .. }
                | G::Follow { .. }
                | G::Pickup { .. }
                | G::Use { .. }
                // A dialog's answer, the interact
                // response (`CtoS 59`) and the use response
                // (`83`): player, not dead.
                | G::InteractResponse { .. }
                | G::UseResponse { .. }
        ) | crate::inventory::ItemOrder::Transact(_)
            // The trade order (`CtoS
            // 73`'s trade request): player, not dead, then
            // the control give-back.
            | crate::inventory::ItemOrder::Trade(crate::inventory::trade::TradeOrder::Request { .. })
    )
}

/// Whether the client refuses a skill bar `command` while the
/// player is dead. Ordering a skill returns before looking up the slot when the
/// map is not explorable, there is no player, or the player is dead; so the
/// cast and the attack skill are never sent. The bar's other orders (hot keys,
/// alerts) are not gated there.
#[must_use]
pub const fn skill_refused_while_dead(command: &crate::skillbar::SkillbarCommand) -> bool {
    matches!(
        command,
        crate::skillbar::SkillbarCommand::OrderSkill { .. }
            | crate::skillbar::SkillbarCommand::OrderAttackSkill { .. }
    )
}

/// The record's flag `0x100`: an order is not predicted; the agent's control goes
/// back to the server (the move-position step).
pub const PLAYER_FLAG_0X100: u32 = 0x100;

/// The record's state bit `0x1`: as [`PLAYER_FLAG_0X100`].
pub const PLAYER_STATE_0X1: u32 = 0x1;

/// The record's state bit `0x2`, controlled (the client requires it in the
/// face-desired-direction timer): this record is the local player's;
/// [`World::set_local_player`] sets it.
pub const PLAYER_STATE_CONTROLLED: u32 = 0x2;

/// The record's state bit `0x20` (the create copies it from the player record's
/// flags): the rotate returns without a write.
pub const PLAYER_STATE_0X20: u32 = 0x20;

/// The record's state bit `0x4`, first person: set from the player's
/// first-person set (viewpoint opacity == 0).
pub const PLAYER_STATE_FIRST_PERSON: u32 = 0x4;

/// The face timer's delay (`now + 250`, the
/// desired-direction set).
pub const FACE_DELAY_MS: u32 = 250;
/// The face-desired-direction timer's `k < 0.5` knee.
pub const FACE_HALF: f32 = 0.5;
/// … its `s < 0.1` floor (under ~6°: no turn).
pub const FACE_MIN: f32 = 0.1;

/// The rotate's turn rate per unit of turn, rad/s: `2.0943952f`
/// (2π/3) widened (the walk's turn rate too).
pub const ROTATE_RATE: f32 = 2.094_395_2;

/// The queued rotate clamps the rate into `[ROTATE_RATE_MIN,
/// ROTATE_RATE_MAX]` rad/s: `62.831856f` (20π; compared as the
/// double).
pub const ROTATE_RATE_MAX: f32 = 62.831_856;
/// See [`ROTATE_RATE_MAX`]: `0.03141593f` (π/100; compared as
/// the double).
pub const ROTATE_RATE_MIN: f32 = 0.031_415_93;

/// The rate the rotate sends with a stop.
pub const ROTATE_STOP_RATE: f32 = 1.0;

/// The rotate order requires `−1 <= rotation <= 1` (`-1.0f`, `1.0`).
pub const ORDER_ROTATE_LIMIT: f32 = 1.0;

/// The path search's budget for a click.
pub const ORDER_MAX_COST: f32 = 10_000.0;

/// The path search's point buffer for a click.
pub const ORDER_MAX_POINTS: usize = 9;

/// The record's waypoint queue: 8 slots.
pub const QUEUED_WAYPOINTS: usize = 8;

/// "Already here": the path range `(…, 1.0, 1) > 1` decides whether an
/// order moves, and which leading points are dropped.
pub const ARRIVAL_RANGE: f32 = 1.0;

/// The track-behind test's segment tolerance (100 units).
pub const TRACK_SEGMENT_RANGE: f32 = 100.0;

/// The track-behind test's last-chance distance between the two copies
/// (300 units): the straight-line cap and the path budget.
pub const TRACK_BEHIND_RANGE: f32 = 300.0;

/// The track-behind test's path buffer (a path search `(…, 300.0, 4)`).
pub const TRACK_BEHIND_MAX_POINTS: usize = 4;

/// The facing mode for which the track-behind test accepts a moving server
/// copy unchecked.
pub const FACING_MODE_9: u32 = 9;

/// Past this fraction of a segment the range-to-segment test measures to the
/// segment's newer end (the `float` `0.99` widened).
const SEGMENT_END_FRACTION: f32 = 0.99;

/// A click's move type and speed factor.
const CLICK_MOVE_TYPE: u32 = 1;
const CLICK_MOVE_SPEED: f32 = 1.0;

/// The low nibble a queued agent move keeps of the move type (`& 0xf`).
const MOVE_TYPE_MASK: u32 = 0xf;

/// The move type a directional move's legs are queued with: 0, the facing left
/// to the queued agent direction.
pub const DIRECTION_LEG_MOVE_TYPE: u32 = 0;

/// The map-level walk's point buffer for a directional move;
/// a longer answer is cut to it.
pub const DIRECTION_MAX_POINTS: usize = 9;

/// The move-direction step re-sends the direction when it moved by this much,
/// squared (`float` `0.0003`).
pub const DIRECTION_CHANGE_SQ: f32 = 0.000_3;

/// The directional legs' speed factor by move type: `1.0` forward
/// (types 1–3), `0.66` backward (4–6), `0.75` sideways (7–8).
pub const FORWARD_SPEED: f32 = 1.0;
/// See [`FORWARD_SPEED`].
pub const BACKWARD_SPEED: f32 = 0.66;
/// See [`FORWARD_SPEED`].
pub const SIDEWAYS_SPEED: f32 = 0.75;

/// A directional leg's speed is scaled by how far it turns from the asked
/// direction: `clamp(dot + DIRECTION_SPEED_BIAS, DIRECTION_SPEED_MIN, 1)`
/// (`(double)0.01f`; the move-complete step adds no bias).
pub const DIRECTION_SPEED_BIAS: f32 = 0.01;
/// See [`DIRECTION_SPEED_BIAS`] (compared as `(double)0.33f`).
pub const DIRECTION_SPEED_MIN: f32 = 0.33;

/// The stop order sends nothing while the player is closer than
/// this on both axes, and on the same plane, to the last stop it sent
/// (`1.0` against `|Δ|`).
pub const STOP_RESEND_RANGE: f32 = 1.0;

/// The stop gate after any move: `(+inf, +inf, 0)`.
const NO_STOP_SENT: MapPoint = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);

/// Directional move types, the facing modes the agent's direction update
/// turns by (`agent::AgentMotion::update_direction`): forward (also "no
/// key"), forward-left, forward-right.
pub const MOVE_FORWARD: u32 = 1;
/// See [`MOVE_FORWARD`].
pub const MOVE_FORWARD_LEFT: u32 = 2;
/// See [`MOVE_FORWARD`].
pub const MOVE_FORWARD_RIGHT: u32 = 3;
/// Backward, backward-left, backward-right.
pub const MOVE_BACK: u32 = 4;
/// See [`MOVE_BACK`].
pub const MOVE_BACK_LEFT: u32 = 5;
/// See [`MOVE_BACK`].
pub const MOVE_BACK_RIGHT: u32 = 6;
/// Sideways, left and right.
pub const MOVE_LEFT: u32 = 7;
/// See [`MOVE_LEFT`].
pub const MOVE_RIGHT: u32 = 8;

/// The move type the move-direction order sends
/// for the signs of `forward` and `strafe` (a positive `strafe`
/// is right); nothing at all is [`MOVE_FORWARD`].
#[must_use]
pub const fn move_dir_type(forward: i32, strafe: i32) -> u32 {
    match (forward.signum(), strafe.signum()) {
        (1, -1) => MOVE_FORWARD_LEFT,
        (1, 1) => MOVE_FORWARD_RIGHT,
        (-1, 0) => MOVE_BACK,
        (-1, -1) => MOVE_BACK_LEFT,
        (-1, 1) => MOVE_BACK_RIGHT,
        (0, -1) => MOVE_LEFT,
        (0, 1) => MOVE_RIGHT,
        _ => MOVE_FORWARD,
    }
}

/// The directional legs' speed factor of `move_type` ([`FORWARD_SPEED`]);
/// `None` leaves the factor as it was (any other type).
const fn direction_speed(move_type: u32) -> Option<f32> {
    match move_type {
        MOVE_FORWARD..=MOVE_FORWARD_RIGHT => Some(FORWARD_SPEED),
        MOVE_BACK..=MOVE_BACK_RIGHT => Some(BACKWARD_SPEED),
        MOVE_LEFT | MOVE_RIGHT => Some(SIDEWAYS_SPEED),
        _ => None,
    }
}

/// `clamp(v, DIRECTION_SPEED_MIN, 1)` as the client does it: above `1`
/// (ordered) is `1`, below `0.33` (ordered) is `0.33`, NaN passes both.
pub(crate) fn clamp_direction_speed(v: f32) -> f32 {
    let v = if v > 1.0 { 1.0 } else { v };
    if v < DIRECTION_SPEED_MIN {
        DIRECTION_SPEED_MIN
    } else {
        v
    }
}

/// `dot(unit(to − from), dir)` with the client's normalise (the
/// table root): `u.y · dir.y + u.x · dir.x`, `f32` per operation.
fn heading_dot(from: MapPoint, to: MapPoint, dir: [f32; 2]) -> f32 {
    let [ux, uy] = super::agent::normalised(to.x - from.x, to.y - from.y);
    uy * dir[1] + ux * dir[0]
}

/// The path queries a movement order needs, over the navmesh or without one.
pub trait MovePaths: PathDistance {
    /// The path range `(a, b, range, direct)`.
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32;

    /// The path search `(from, to, max_cost, max_count)`: at
    /// most `max_count` points ending at (or near) `to`; empty for no path.
    fn path_to_point(
        &self,
        from: MapPoint,
        to: MapPoint,
        max_cost: f32,
        max_count: usize,
    ) -> Vec<MapPoint>;

    /// The buffered walkable test of `p`:
    /// a cell within the 50-unit buffer holds `p`.
    fn walkable_buffer(&self, p: MapPoint) -> bool;

    /// The map-level walk `(from, delta, 0, max_count)` (the
    /// walk-and-slide mode): at most `max_count` points along `delta`; empty
    /// for none. Without a navmesh (the default), the straight end point.
    fn path_along(&self, from: MapPoint, delta: [f32; 2], max_count: usize) -> Vec<MapPoint> {
        let to = MapPoint::new(from.x + delta[0], from.y + delta[1], from.plane);
        if max_count == 0 || !from.is_finite() || !to.is_finite() {
            return Vec::new();
        }
        vec![to]
    }

    /// The map-level obstacle ray `(p, d, r, clip, &C, &R)`: the
    /// first tag-13 obstacle circle the disk of radius `r` at `p` meets
    /// moving `d` per second, within `clip` (`pathing::find_path_obstacle`).
    /// Without a navmesh (the default), none.
    ///
    /// # Errors
    ///
    /// Where the client asserts ([`ObstacleRayError`]).
    fn find_obstacle(
        &self,
        _p: MapPoint,
        _d: [f32; 2],
        _r: f32,
        _clip: [f32; 4],
    ) -> Result<ObstacleHit, ObstacleRayError> {
        Ok(ObstacleHit::NONE)
    }

    /// The walkable test of `p`: a cell holds `p` exactly and
    /// no obstacle does (`pathing::path_walkable`). Without a navmesh (the
    /// default), everywhere.
    fn walkable(&self, _p: MapPoint) -> bool {
        true
    }

    /// The map-level walk `(from, delta, 1, max_count)`: the walk-only mode,
    /// stopping at the first wall (the path-around's check). Without a navmesh
    /// (the default), as [`Self::path_along`].
    fn path_along_walk_only(
        &self,
        from: MapPoint,
        delta: [f32; 2],
        max_count: usize,
    ) -> Vec<MapPoint> {
        self.path_along(from, delta, max_count)
    }
}

/// The points of the map's walk from `from` along `delta`.
fn direction_points(
    query: &PathQuery<'_>,
    from: MapPoint,
    delta: [f32; 2],
    mode: WalkMode,
    max_count: usize,
) -> Vec<MapPoint> {
    let delta = Vec2 {
        x: delta[0],
        y: delta[1],
    };
    path_along(query.map, query.blocked, from, delta, mode, max_count)
        .into_iter()
        .map(|w| w.point)
        .collect()
}

/// The path range's straight branch: the table square root, capped at
/// `range + 1` (`cap > len ? len : cap`).
fn straight_range(a: MapPoint, b: MapPoint, range: f32) -> f32 {
    let dy = b.y - a.y;
    let dx = b.x - a.x;
    let len = table_sqrt(dy * dy + dx * dx);
    let cap = range + RANGE_CAP_MARGIN;
    if len < cap { len } else { cap }
}

/// No navmesh: every point is walkable and every path is the straight line.
impl MovePaths for StraightLine {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
        if direct {
            straight_range(a, b, range)
        } else {
            self.path_distance(a, b, range)
        }
    }

    fn path_to_point(
        &self,
        from: MapPoint,
        to: MapPoint,
        _max_cost: f32,
        max_count: usize,
    ) -> Vec<MapPoint> {
        if max_count == 0 || !from.is_finite() || !to.is_finite() {
            return Vec::new();
        }
        vec![to]
    }

    fn walkable_buffer(&self, _p: MapPoint) -> bool {
        true
    }
}

/// The navmesh. `path_to_point` is the client's map-level path search
/// (`pathing::path_to_point`). `walkable_buffer` is **interim**.
impl MovePaths for PathQuery<'_> {
    fn calc_range(&self, a: MapPoint, b: MapPoint, range: f32, direct: bool) -> f32 {
        path_calc_range(self.map, self.blocked, a, b, range, direct)
    }

    fn path_to_point(
        &self,
        from: MapPoint,
        to: MapPoint,
        max_cost: f32,
        max_count: usize,
    ) -> Vec<MapPoint> {
        let limits = SearchLimits {
            max_cost,
            max_count,
        };
        match path_to_point(self.map, self.blocked, from, to, limits) {
            PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => {
                w.iter().map(|w| w.point).collect()
            }
            PathOutcome::NoPath(_) => Vec::new(),
        }
    }

    fn walkable_buffer(&self, p: MapPoint) -> bool {
        find_trapezoid_snapped(self.map, p).1.is_some()
    }

    fn path_along(&self, from: MapPoint, delta: [f32; 2], max_count: usize) -> Vec<MapPoint> {
        direction_points(self, from, delta, WalkMode::Slide, max_count)
    }

    fn find_obstacle(
        &self,
        p: MapPoint,
        d: [f32; 2],
        r: f32,
        clip: [f32; 4],
    ) -> Result<ObstacleHit, ObstacleRayError> {
        find_path_obstacle(self.map, p, d, r, clip)
    }

    fn walkable(&self, p: MapPoint) -> bool {
        path_walkable(self.map, p).is_some()
    }

    fn path_along_walk_only(
        &self,
        from: MapPoint,
        delta: [f32; 2],
        max_count: usize,
    ) -> Vec<MapPoint> {
        direction_points(self, from, delta, WalkMode::WalkOnly, max_count)
    }
}

/// The local player's character record: the movement part.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalPlayer {
    /// The agent it drives.
    pub agent: AgentId,
    /// The flags the order gate and the prediction read.
    pub flags: u32,
    /// The state word the prediction reads.
    pub state: u32,
    /// The id of the move the drawn copy is walking.
    move_id: u32,
    /// The speed factor of the queued legs.
    move_speed: f32,
    /// The move type of the queued legs.
    move_type: u32,
    /// The waypoints still to walk, first next.
    queue: Vec<MapPoint>,
    /// The directional move's unit direction; zero for a click.
    direction: [f32; 2],
    /// The directional move's type ([`move_dir_type`]).
    direction_type: u32,
    /// Where the last stop was sent from; `(+inf, +inf)` after any move
    /// ([`World::order_stop`]).
    stop_sent: MapPoint,
    /// The turn last given to the rotate ([`World::order_rotate`]).
    rotation: f32,
    /// The `(angle, rate)` last sent in `CtoS 64`; the constructor's `(0, 0)`
    /// until then.
    rotate_sent: [f32; 2],
    /// The desired direction.
    desired: [f32; 2],
    /// The face timer is armed.
    face_armed: bool,
    /// When it fires, ms on the view clock.
    face_due: u32,
}

impl LocalPlayer {
    fn new(agent: AgentId) -> Self {
        Self {
            agent,
            flags: 0,
            state: PLAYER_STATE_CONTROLLED,
            move_id: 0,
            move_speed: CLICK_MOVE_SPEED,
            move_type: CLICK_MOVE_TYPE,
            queue: Vec::new(),
            direction: [0.0, 0.0],
            direction_type: 0,
            stop_sent: NO_STOP_SENT,
            rotation: 0.0,
            rotate_sent: [0.0, 0.0],
            desired: [0.0, 0.0],
            face_armed: false,
            face_due: 0,
        }
    }

    /// Whether the face timer is armed and when it fires.
    #[must_use]
    pub const fn face_timer(&self) -> Option<u32> {
        if self.face_armed {
            Some(self.face_due)
        } else {
            None
        }
    }

    /// The turn last given to the rotate (`0` when it was refused or stopped).
    #[must_use]
    pub const fn rotation(&self) -> f32 {
        self.rotation
    }

    /// The directional move's unit direction (zero for a click).
    #[must_use]
    pub const fn direction(&self) -> [f32; 2] {
        self.direction
    }

    /// The waypoints still queued after the current leg.
    #[must_use]
    pub fn queued(&self) -> &[MapPoint] {
        &self.queue
    }

    /// The current move's id (`0` when none).
    #[must_use]
    pub const fn move_id(&self) -> u32 {
        self.move_id
    }

    /// The default: no move, an empty queue.
    fn reset(&mut self) {
        self.move_id = 0;
        self.queue.clear();
    }
}

/// What the composition root sends for a movement order: `CtoS 62`,
/// the picked point and plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderMovePos {
    /// The point, as ordered.
    pub point: MapPoint,
}

/// What [`World::order_move`] did locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderMoveOutcome {
    /// Outside the map rect (or not finite): dropped, nothing sent.
    OutsideMap,
    /// No local player set: dropped, nothing sent.
    NoPlayer,
    /// The player carries [`PLAYER_FLAG_0X10`]: dropped, nothing sent.
    NotAllowed,
    /// Predicted: the drawn copy walks `legs` legs, the first under way.
    Moving {
        /// Legs of the predicted path.
        legs: usize,
    },
    /// Within a unit of the target: nothing moves.
    AlreadyThere,
    /// [`PLAYER_FLAG_0X100`] or [`PLAYER_STATE_0X1`]: not predicted, and the
    /// agent's control went back to the server.
    NotPredicted,
    /// No path: control went back to the server; `resynced` when the player
    /// was off the navmesh and every drawn agent was resynced.
    Failed {
        /// Whether the resync ran.
        resynced: bool,
    },
}

/// A movement order's result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderMove {
    /// What happened locally.
    pub outcome: OrderMoveOutcome,
    /// What to send, if anything.
    pub send: Option<OrderMovePos>,
}

/// What the composition root sends for a directional move: `CtoS 61`,
/// carrying, in order,
/// where the player stood, the walk asked for, and its move type. Never the
/// predicted waypoints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderMoveDir {
    /// The drawn copy's point when the order was given.
    pub point: MapPoint,
    /// `distance · dir`.
    pub delta: [f32; 2],
    /// [`move_dir_type`].
    pub move_type: u32,
}

/// A directional move's result ([`World::order_move_dir`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderDir {
    /// What happened locally (never [`OrderMoveOutcome::OutsideMap`] or
    /// [`OrderMoveOutcome::AlreadyThere`]).
    pub outcome: OrderMoveOutcome,
    /// What to send, when the caller asked for a send and the gate passed.
    pub send: Option<OrderMoveDir>,
}

/// What the composition root sends when the player stops: `CtoS 71`,
/// where the drawn copy stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderStop {
    /// The drawn copy's point.
    pub point: MapPoint,
}

/// What the composition root sends when the standing player turns in place:
/// `CtoS 64`, an angle and a rate (the floats travel as their bit patterns).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderRotate {
    /// `±inf` while turning (the sign of the turn); the drawn facing's
    /// `atan2` when the turn stops.
    pub angle: f32,
    /// `|turn|` while turning; [`ROTATE_STOP_RATE`] when it stops.
    pub rate: f32,
}

/// The move-position step's answer.
#[derive(Clone, Copy)]
enum Initiated {
    Moving(usize),
    AlreadyThere,
    NotPredicted,
    Failed,
}

impl World {
    /// Names the agent the local player drives (the player's
    /// character record). One per instance, set after its creation.
    pub fn set_local_player(&mut self, agent: AgentId) {
        self.player = Some(LocalPlayer::new(agent));
    }

    /// The local player, if set.
    #[must_use]
    pub const fn local_player(&self) -> Option<&LocalPlayer> {
        self.player.as_ref()
    }

    /// The local player's flags and state word. Keep `PLAYER_STATE_CONTROLLED`
    /// in `state` (what [`Self::set_local_player`] sets): without it the rotate
    /// refuses, and A/D silently stops turning the player.
    pub fn set_local_player_flags(&mut self, flags: u32, state: u32) {
        if let Some(p) = self.player.as_mut() {
            p.flags = flags;
            p.state = state;
        }
    }

    /// The record's status set (from the `240` / `241` status word) for the
    /// local player: the flags ARE the agent's status word, so
    /// [`PLAYER_FLAG_0X10`] is its dead bit and every movement order refuses
    /// while it is set. On the bit's rise the walk in progress is aborted (a
    /// queued abort, `(agent, 0)`) and the turn stopped (a rotate of `0.0`,
    /// whose `CtoS 64` is returned to send); a rise of [`PLAYER_FLAG_0X100`]
    /// aborts the walk too. The bit's fall, the agent controlled, restarts the
    /// face timer (`now + 250`). No local player: nothing.
    ///
    /// # Errors
    ///
    /// As [`Self::order_rotate`] for the stopped turn.
    pub fn set_local_player_status(
        &mut self,
        status: u32,
    ) -> Result<Option<OrderRotate>, WorldError> {
        let Some(player) = self.player.as_ref() else {
            return Ok(None);
        };
        let (agent, old) = (player.agent, player.flags);
        let changed = old ^ status;
        let mut rotate = None;
        if changed & PLAYER_FLAG_0X10 != 0 && status & PLAYER_FLAG_0X10 != 0 {
            self.queue_abort_move(agent);
            // The rotate `(0.0)` before the status is stored: its gates are
            // the record's, not the order's.
            rotate = self.order_rotate_inner(0.0)?;
        }
        if status & changed & PLAYER_FLAG_0X100 != 0 {
            self.queue_abort_move(agent);
        }
        // The dead bit's fall, the agent controlled, restarts
        // the face timer (`now + 250`).
        let now = self.now;
        if let Some(p) = self.player.as_mut() {
            if changed & PLAYER_FLAG_0X10 != 0
                && status & PLAYER_FLAG_0X10 == 0
                && p.state & PLAYER_STATE_CONTROLLED != 0
            {
                p.face_armed = true;
                p.face_due = now.wrapping_add(FACE_DELAY_MS);
            }
            p.flags = status;
        }
        Ok(rotate)
    }

    /// The record's desired-direction set `(dir)`:
    /// stores `dir`; then, unless dead, not controlled, busy or already armed,
    /// the face timer arms for `now + 250`. No local player: nothing.
    pub fn set_desired_direction(&mut self, dir: [f32; 2]) {
        let now = self.now;
        let Some(p) = self.player.as_mut() else {
            return;
        };
        p.desired = dir;
        if p.flags & PLAYER_FLAG_0X10 != 0
            || p.state & (PLAYER_STATE_0X1 | PLAYER_STATE_CONTROLLED) != PLAYER_STATE_CONTROLLED
            || p.face_armed
        {
            return;
        }
        p.face_armed = true;
        p.face_due = now.wrapping_add(FACE_DELAY_MS);
    }

    /// The record's first-person set `(on)`:
    /// [`PLAYER_STATE_FIRST_PERSON`] set or cleared.
    pub fn set_first_person(&mut self, on: bool) {
        if let Some(p) = self.player.as_mut() {
            if on {
                p.state |= PLAYER_STATE_FIRST_PERSON;
            } else {
                p.state &= !PLAYER_STATE_FIRST_PERSON;
            }
        }
    }

    /// The face timer at the view clock: once due, it is
    /// disarmed (Assumed: before the call, since the re-arm tests it) and the
    /// record's face-desired-direction timer runs: nothing under state bit
    /// `0x20`, out of first person, or with no desired direction; busy (state
    /// bit `0x1`), keyboard-turning or moving re-arms for `now + 250`; else the
    /// turn toward the desired direction, `d` wrapped once into `[−π, π]`, `k =
    /// |d| / (2π/3)`, `s = 2k` under [`FACE_HALF`] else 1, none under
    /// [`FACE_MIN`]: the queued rotate `(agent, target, s · 2π/3, 0)` and the
    /// returned `CtoS 64 {target, s}`.
    ///
    /// # Errors
    ///
    /// As [`Self::order_rotate`]'s queued rotate; the player's agent
    /// not drawn.
    pub fn face_timer(&mut self) -> Result<Option<OrderRotate>, WorldError> {
        let now = self.now;
        let Some(p) = self.player.as_mut() else {
            return Ok(None);
        };
        // A wrapping clock: due when `now − due` is under half the range.
        if !p.face_armed || now.wrapping_sub(p.face_due) > u32::MAX >> 1 {
            return Ok(None);
        }
        p.face_armed = false;
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let no_desired = p.desired == [0.0, 0.0];
        if p.state & PLAYER_STATE_0X20 != 0
            || p.state & PLAYER_STATE_FIRST_PERSON == 0
            || no_desired
        {
            return Ok(None);
        }
        let (agent, desired, busy) = (
            p.agent,
            p.desired,
            p.state & PLAYER_STATE_0X1 != 0 || p.rotation != 0.0,
        );
        let velocity = self.drawn(agent, "FaceDesiredDirection")?.velocity_at(now);
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let moving = velocity != [0.0, 0.0];
        if busy || moving {
            if let Some(p) = self.player.as_mut() {
                p.face_armed = true;
                p.face_due = now.wrapping_add(FACE_DELAY_MS);
            }
            return Ok(None);
        }
        let target = super::agent::atan2(desired[1], desired[0]);
        let [cx, cy] = self.drawn_direction(agent)?;
        let current = super::agent::atan2(cy, cx);
        let mut d = target - current;
        if d > PI {
            d -= 2.0 * PI;
        } else if d < -PI {
            d += 2.0 * PI;
        }
        let k = d.abs() / ROTATE_RATE;
        let s = if k < FACE_HALF { k + k } else { 1.0 };
        if s < FACE_MIN {
            return Ok(None);
        }
        self.queue_rotate(agent, target, s * ROTATE_RATE)?;
        if let Some(p) = self.player.as_mut() {
            p.rotate_sent = [target, s];
        }
        Ok(Some(OrderRotate {
            angle: target,
            rate: s,
        }))
    }

    /// Whether `id`'s drawn copy is client-controlled.
    #[must_use]
    pub fn is_client_controlled(&self, id: AgentId) -> bool {
        self.agents.get(&id).is_some_and(|a| a.controlled)
    }

    /// The record's control give-back for the
    /// local player: the drawn copy is the server's again (its record
    /// forgotten) and the player's move state is reset. Nothing is sent; no
    /// local player, nothing happens. A cast that drops client movement
    /// prediction calls it (the skillbar).
    pub fn player_stop_client_control(&mut self) {
        if let Some(agent) = self.player.as_ref().map(|p| p.agent) {
            self.player_drop_own_control(agent);
        }
    }

    /// The move-position order `(target)` (module docs): the local
    /// prediction, and the order to send.
    ///
    /// # Errors
    ///
    /// [`WorldError::NotAView`] on a server replica (the prediction walks
    /// the drawn copy); [`WorldError::UnknownAgent`] when the player's agent
    /// is not in the table (the client asserts); [`WorldError::Malformed`]
    /// for a path point outside the world rect (the queued agent move asserts).
    /// Each is counted in [`World::stats`], and the world is left as it was
    /// up to the refused step.
    pub fn order_move(
        &mut self,
        target: MapPoint,
        paths: &dyn MovePaths,
    ) -> Result<OrderMove, WorldError> {
        let result = self.order_move_inner(target, paths);
        self.count(result.map(|_| ()));
        result
    }

    fn order_move_inner(
        &mut self,
        target: MapPoint,
        paths: &dyn MovePaths,
    ) -> Result<OrderMove, WorldError> {
        let dropped = |outcome| {
            Ok(OrderMove {
                outcome,
                send: None,
            })
        };
        if self.replica != Replica::View {
            return Err(WorldError::NotAView);
        }
        // DELIBERATE DIVERGENCE: the client's rect test lets a NaN
        // coordinate through, predicts on
        // it and sends it in `CtoS 62`. Eden drops a non-finite click unsent:
        // it never puts a value on the wire a retail click cannot produce.
        let in_rect = target.is_finite()
            && self.bounds.is_none_or(|b| {
                b.x0 <= target.x && target.x < b.x1 && b.y0 <= target.y && target.y < b.y1
            });
        if !in_rect {
            return dropped(OrderMoveOutcome::OutsideMap);
        }
        let Some(player) = self.player.as_ref() else {
            return dropped(OrderMoveOutcome::NoPlayer);
        };
        if player.flags & PLAYER_FLAG_0X10 != 0 {
            return dropped(OrderMoveOutcome::NotAllowed);
        }
        let agent = player.agent;
        let initiated = self.start_move_to(agent, target, paths)?;
        let outcome = self.settle_order(agent, initiated, paths)?;
        Ok(OrderMove {
            outcome,
            send: Some(OrderMovePos { point: target }),
        })
    }

    /// The outcome of an initiated order: a failed one gives up client control
    /// and resyncs when the player stands off the map.
    fn settle_order(
        &mut self,
        agent: AgentId,
        initiated: Initiated,
        paths: &dyn MovePaths,
    ) -> Result<OrderMoveOutcome, WorldError> {
        Ok(match initiated {
            Initiated::Moving(legs) => OrderMoveOutcome::Moving { legs },
            Initiated::AlreadyThere => OrderMoveOutcome::AlreadyThere,
            Initiated::NotPredicted => OrderMoveOutcome::NotPredicted,
            Initiated::Failed => {
                self.player_drop_own_control(agent);
                let here = self.drawn_point(agent)?;
                let resynced = !paths.walkable_buffer(here);
                if resynced {
                    self.resync_all(paths);
                }
                OrderMoveOutcome::Failed { resynced }
            }
        })
    }

    /// `id`'s drawn copy; `event` names the asker in the error.
    fn drawn(&self, id: AgentId, event: &'static str) -> Result<&AgentMotion, WorldError> {
        self.agents
            .get(&id)
            .and_then(|a| a.view.as_ref())
            .ok_or(WorldError::UnknownAgent { event, agent: id })
    }

    /// [`Self::drawn`] to write; an agent without a drawn copy is malformed.
    fn drawn_mut(
        &mut self,
        id: AgentId,
        event: &'static str,
    ) -> Result<&mut AgentMotion, WorldError> {
        let agent = self
            .agents
            .get_mut(&id)
            .ok_or(WorldError::UnknownAgent { event, agent: id })?;
        agent.view.as_mut().ok_or(WorldError::Malformed {
            event,
            reason: "no drawn copy",
        })
    }

    /// The agent's point: the drawn copy where it is at the view clock.
    pub(crate) fn drawn_point(&self, id: AgentId) -> Result<MapPoint, WorldError> {
        let view = self.drawn(id, "OrderMovePos")?;
        Ok(view.point_or_leg_end(self.now, self.bounds))
    }

    /// The record's move-position step.
    fn start_move_to(
        &mut self,
        agent: AgentId,
        target: MapPoint,
        paths: &dyn MovePaths,
    ) -> Result<Initiated, WorldError> {
        let here = self.drawn_point(agent)?;
        let Some(player) = self.player.as_ref() else {
            return Ok(Initiated::Failed);
        };
        if player.flags & PLAYER_FLAG_0X100 != 0 || player.state & PLAYER_STATE_0X1 != 0 {
            self.drop_own_control(agent);
            self.clear_stop_sent();
            return Ok(Initiated::NotPredicted);
        }
        // `1 < range`, unordered counting as less: only an ordered
        // `1 >= range` is "here", a NaN range is beyond. Both sites compare
        // the returned range against `1.0`.
        let beyond = |range: f32| range.is_nan() || range > ARRIVAL_RANGE;
        // A NaN range moves.
        if !beyond(paths.calc_range(target, here, ARRIVAL_RANGE, true)) {
            self.clear_stop_sent();
            return Ok(Initiated::AlreadyThere);
        }
        let mut path = paths.path_to_point(here, target, ORDER_MAX_COST, ORDER_MAX_POINTS);
        path.truncate(ORDER_MAX_POINTS);
        // Leading points still "here", on this plane, are dropped; a NaN
        // leading point is kept.
        let reached = |p: MapPoint| {
            !beyond(paths.calc_range(p, here, ARRIVAL_RANGE, true)) && p.plane == here.plane
        };
        let skip = path.iter().take_while(|&&p| reached(p)).count();
        path.drain(..skip);
        let Some((&first, rest)) = path.split_first() else {
            return Ok(Initiated::Failed);
        };
        let move_id = {
            let Some(player) = self.player.as_mut() else {
                return Ok(Initiated::Failed);
            };
            player.move_id = player.move_id.wrapping_add(1);
            player.move_speed = CLICK_MOVE_SPEED;
            player.move_type = CLICK_MOVE_TYPE;
            player.direction_type = CLICK_MOVE_TYPE;
            player.direction = [0.0, 0.0];
            player.move_id
        };
        self.queue_move(
            agent,
            first,
            CLICK_MOVE_SPEED,
            CLICK_MOVE_TYPE,
            move_id,
            paths,
        )?;
        if let Some(player) = self.player.as_mut() {
            player.queue = rest.iter().copied().take(QUEUED_WAYPOINTS).collect();
        }
        self.clear_stop_sent();
        Ok(Initiated::Moving(path.len()))
    }

    /// The stop gate back to `(+inf, +inf, 0)`: every successful prediction
    /// ends so.
    fn clear_stop_sent(&mut self) {
        if let Some(p) = self.player.as_mut() {
            p.stop_sent = NO_STOP_SENT;
        }
    }

    /// The move-direction order `(dir, distance, forward, strafe, send)`:
    /// the keyboard's move. The
    /// player's record must exist without [`PLAYER_FLAG_0X10`]; `delta =
    /// distance · dir` from the drawn copy's point; the move-direction step
    /// predicts; a failed prediction gives control back (and resyncs off the
    /// navmesh) exactly as a click's does; with `send`, the order is
    /// returned for the caller to send (`CtoS 61`).
    ///
    /// # Errors
    ///
    /// As [`World::order_move`].
    pub fn order_move_dir(
        &mut self,
        dir: [f32; 2],
        distance: f32,
        forward: i32,
        strafe: i32,
        send: bool,
        paths: &dyn MovePaths,
    ) -> Result<OrderDir, WorldError> {
        let result = self.order_move_dir_inner(dir, distance, forward, strafe, send, paths);
        self.count(result.map(|_| ()));
        result
    }

    fn order_move_dir_inner(
        &mut self,
        dir: [f32; 2],
        distance: f32,
        forward: i32,
        strafe: i32,
        send: bool,
        paths: &dyn MovePaths,
    ) -> Result<OrderDir, WorldError> {
        let dropped = |outcome| {
            Ok(OrderDir {
                outcome,
                send: None,
            })
        };
        if self.replica != Replica::View {
            return Err(WorldError::NotAView);
        }
        let Some(player) = self.player.as_ref() else {
            return dropped(OrderMoveOutcome::NoPlayer);
        };
        if player.flags & PLAYER_FLAG_0X10 != 0 {
            return dropped(OrderMoveOutcome::NotAllowed);
        }
        let agent = player.agent;
        let here = self.drawn_point(agent)?;
        let delta = [dir[0] * distance, distance * dir[1]];
        let move_type = move_dir_type(forward, strafe);
        let initiated = self.start_move_along(agent, here, dir, delta, move_type, paths)?;
        let outcome = self.settle_order(agent, initiated, paths)?;
        Ok(OrderDir {
            outcome,
            send: send.then_some(OrderMoveDir {
                point: here,
                delta,
                move_type,
            }),
        })
    }

    /// The record's move-direction step `(here, dir, delta, type)`.
    fn start_move_along(
        &mut self,
        agent: AgentId,
        here: MapPoint,
        dir: [f32; 2],
        delta: [f32; 2],
        move_type: u32,
        paths: &dyn MovePaths,
    ) -> Result<Initiated, WorldError> {
        let Some(player) = self.player.as_ref() else {
            return Ok(Initiated::Failed);
        };
        if player.flags & (PLAYER_FLAG_0X100 | PLAYER_FLAG_0X10) != 0
            || player.state & PLAYER_STATE_0X1 != 0
        {
            self.drop_own_control(agent);
            self.clear_stop_sent();
            return Ok(Initiated::NotPredicted);
        }
        let mut path = paths.path_along(here, delta, DIRECTION_MAX_POINTS);
        path.truncate(DIRECTION_MAX_POINTS);
        // Only an ordered
        // `1 >= range` on here's plane is "still here"; a NaN range keeps.
        let reached = |p: MapPoint| {
            let range = paths.calc_range(p, here, ARRIVAL_RANGE, true);
            range <= ARRIVAL_RANGE && p.plane == here.plane
        };
        let skip = path.iter().take_while(|&&p| reached(p)).count();
        path.drain(..skip);
        let Some((&first, rest)) = path.split_first() else {
            return Ok(Initiated::Failed);
        };
        let turned = {
            let Some(player) = self.player.as_mut() else {
                return Ok(Initiated::Failed);
            };
            let dx = dir[0] - player.direction[0];
            let dy = dir[1] - player.direction[1];
            // An ordered
            // `>= 0.0003` turns; a NaN turns only with a new type.
            let turned =
                dy * dy + dx * dx >= DIRECTION_CHANGE_SQ || move_type != player.direction_type;
            if turned {
                player.direction = dir;
                player.direction_type = move_type;
            }
            if let Some(factor) = direction_speed(move_type) {
                player.move_speed = factor;
            }
            turned
        };
        if turned {
            self.queue_direction(agent, dir, move_type)?;
        }
        let (speed, move_id) = {
            let Some(player) = self.player.as_mut() else {
                return Ok(Initiated::Failed);
            };
            let toward =
                clamp_direction_speed(heading_dot(here, first, dir) + DIRECTION_SPEED_BIAS);
            player.move_type = DIRECTION_LEG_MOVE_TYPE;
            player.move_id = player.move_id.wrapping_add(1);
            (player.move_speed * toward, player.move_id)
        };
        self.queue_move(agent, first, speed, DIRECTION_LEG_MOVE_TYPE, move_id, paths)?;
        if let Some(player) = self.player.as_mut() {
            player.queue = rest.iter().copied().take(QUEUED_WAYPOINTS).collect();
        }
        self.clear_stop_sent();
        Ok(Initiated::Moving(path.len()))
    }

    /// The queued agent direction `(agent, dir, type)`:
    /// the agent becomes client-controlled and its drawn
    /// copy faces `dir` by `type` (the agent's direction update).
    fn queue_direction(
        &mut self,
        id: AgentId,
        dir: [f32; 2],
        move_type: u32,
    ) -> Result<(), WorldError> {
        let malformed = |reason| WorldError::Malformed {
            event: "queue direction",
            reason,
        };
        // `facing <= 0xf` (the client asserts it).
        if move_type > MOVE_TYPE_MASK {
            return Err(malformed("facing"));
        }
        let agent = self.agents.get_mut(&id).ok_or(WorldError::UnknownAgent {
            event: "queue direction",
            agent: id,
        })?;
        let Some(view) = agent.view.as_mut() else {
            return Err(malformed("no drawn copy"));
        };
        if !agent.controlled {
            agent.controlled = true;
            agent.history.clear();
            self.last_controlled = Some(id);
        }
        view.update_direction(dir, move_type);
        Ok(())
    }

    /// The stop order:
    /// unless the drawn copy is within [`STOP_RESEND_RANGE`] on both axes of
    /// the last stop sent, on its plane, the gate takes this point, the
    /// player's move ends (the record's movement end →
    /// the queued move abort `(agent, 0)`) and `CtoS 71` is returned to send.
    /// `None` without a player, with [`PLAYER_FLAG_0X10`], or inside the gate.
    ///
    /// # Errors
    ///
    /// [`WorldError::NotAView`] on a server replica;
    /// [`WorldError::UnknownAgent`] when the player's agent is gone.
    pub fn order_stop(&mut self) -> Result<Option<OrderStop>, WorldError> {
        let result = self.order_stop_inner();
        self.count(result.map(|_| ()));
        result
    }

    fn order_stop_inner(&mut self) -> Result<Option<OrderStop>, WorldError> {
        if self.replica != Replica::View {
            return Err(WorldError::NotAView);
        }
        let Some(player) = self.player.as_ref() else {
            return Ok(None);
        };
        if player.flags & PLAYER_FLAG_0X10 != 0 {
            return Ok(None);
        }
        let agent = player.agent;
        let here = self.drawn_point(agent)?;
        let sent = player.stop_sent;
        // Only an ordered `< 1` on both axes holds; NaN sends.
        let near = (here.x - sent.x).abs() < STOP_RESEND_RANGE
            && (here.y - sent.y).abs() < STOP_RESEND_RANGE
            && here.plane == sent.plane;
        if near {
            return Ok(None);
        }
        if let Some(p) = self.player.as_mut() {
            p.stop_sent = here;
        }
        self.queue_abort_move(agent);
        Ok(Some(OrderStop { point: here }))
    }

    /// The queued move abort `(agent, 0)`: the drawn
    /// copy's move id is cleared and its movement aborted
    /// (the agent's abort-movement update).
    fn queue_abort_move(&mut self, id: AgentId) {
        let (now, bounds) = (self.now, self.bounds);
        if let Some(agent) = self.agents.get_mut(&id)
            && let Some(view) = agent.view.as_mut()
        {
            agent.drawn_move_id = 0;
            if view.is_moving() {
                view.abort_movement(now, bounds);
            }
            record_drawn(agent, now, bounds);
        }
    }

    /// The rotate order `(turn)` → the record's rotate `(turn)`:
    /// the keyboard's turn in place, `turn`
    /// in `[−1, 1]` (positive = counter-clockwise).
    ///
    /// - The player's record must exist without [`PLAYER_FLAG_0X10`]; it
    ///   must be the local one ([`PLAYER_STATE_CONTROLLED`]) and not carry
    ///   [`PLAYER_STATE_0X1`], else the stored turn is zeroed and nothing
    ///   happens; with [`PLAYER_STATE_0X20`] nothing at all happens.
    /// - Turning: the drawn copy spins toward `±inf` at `|turn| ·`
    ///   [`ROTATE_RATE`] (the queued rotate; a moving copy ignores it, as
    ///   the rotation update does). Stopping (`turn == 0`): the spin is aborted
    ///   where the drawn facing is (the queued rotate abort).
    /// - `CtoS 64` is returned only while the drawn copy stands (velocity
    ///   exactly zero) and when `(angle, rate)` differs from the pair last
    ///   sent: `(±inf, |turn|)` turning, `(atan2(facing), 1.0)` stopping.
    ///
    /// **Precision:** the `2.0943952` multiply and the clamps' doubles are
    /// `float`s widened, so `f32` per operation; `atan2` is
    /// `world::agent::atan2`.
    ///
    /// # Errors
    ///
    /// [`WorldError::NotAView`] on a server replica;
    /// [`WorldError::Malformed`] for a turn outside `[−1, 1]` or NaN (the
    /// client asserts); [`WorldError::UnknownAgent`]
    /// when the player's agent is gone.
    pub fn order_rotate(&mut self, turn: f32) -> Result<Option<OrderRotate>, WorldError> {
        let result = self.order_rotate_inner(turn);
        self.count(result.map(|_| ()));
        result
    }

    fn order_rotate_inner(&mut self, turn: f32) -> Result<Option<OrderRotate>, WorldError> {
        if self.replica != Replica::View {
            return Err(WorldError::NotAView);
        }
        // Only an ordered `−1 <= turn <= 1` passes.
        if !(-ORDER_ROTATE_LIMIT..=ORDER_ROTATE_LIMIT).contains(&turn) {
            return Err(WorldError::Malformed {
                event: "OrderRotate",
                reason: "rotation outside [-1, 1]",
            });
        }
        let Some(player) = self.player.as_mut() else {
            return Ok(None);
        };
        if player.flags & PLAYER_FLAG_0X10 != 0 {
            return Ok(None);
        }
        if player.state & PLAYER_STATE_0X1 != 0 || player.state & PLAYER_STATE_CONTROLLED == 0 {
            player.rotation = 0.0;
            return Ok(None);
        }
        if player.state & PLAYER_STATE_0X20 != 0 {
            return Ok(None);
        }
        player.rotation = turn;
        let agent = player.agent;
        let sent = player.rotate_sent;
        // Only an exact zero stops.
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        let stopping = turn == 0.0;
        let (angle, rate) = if stopping {
            let [x, y] = self.drawn_direction(agent)?;
            let angle = super::agent::atan2(y, x);
            self.queue_abort_rotate(agent)?;
            (angle, ROTATE_STOP_RATE)
        } else {
            // An ordered
            // `0 < turn` is `+inf` and the turn itself; else `−inf`, `−turn`.
            let (angle, rate) = if 0.0 < turn {
                (f32::INFINITY, turn)
            } else {
                (f32::NEG_INFINITY, -turn)
            };
            self.queue_rotate(agent, angle, rate * ROTATE_RATE)?;
            (angle, rate)
        };
        let velocity = self.drawn(agent, "OrderRotate")?.velocity_at(self.now);
        // Exact tests on each: only an exact zero velocity
        // stands; a NaN pair component differs, so it sends.
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let standing = velocity == [0.0, 0.0];
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let same = angle == sent[0] && rate == sent[1];
        if !standing || same {
            return Ok(None);
        }
        if let Some(p) = self.player.as_mut() {
            p.rotate_sent = [angle, rate];
        }
        Ok(Some(OrderRotate { angle, rate }))
    }

    /// The agent's direction: the drawn copy's
    /// facing at the view clock.
    /// The notify's turn: a character notify `0x04`, `0x32` or `0x3C` (attack,
    /// skill and spell warmup) with a source turns `agent` to face it, the
    /// queued rotate `(agent, atan2(src − agent), 2.0943952, 0)`. `Ok(false)`:
    /// no source, or the two stand on one point.
    ///
    /// # Errors
    ///
    /// [`WorldError::UnknownAgent`] when either is not drawn; as
    /// [`Self::order_rotate`]'s queued rotate otherwise.
    pub fn face_source(&mut self, agent: AgentId, source: AgentId) -> Result<bool, WorldError> {
        if source.0 == 0 || source == agent {
            return Ok(false);
        }
        let (here, there) = (self.drawn_point(agent)?, self.drawn_point(source)?);
        let (dx, dy) = (there.x - here.x, there.y - here.y);
        #[allow(
            clippy::float_cmp,
            reason = "only an exact coincidence has no direction"
        )]
        if dx == 0.0 && dy == 0.0 {
            return Ok(false);
        }
        let angle = super::agent::atan2(dy, dx);
        self.queue_rotate(agent, angle, ROTATE_RATE)?;
        Ok(true)
    }

    fn drawn_direction(&self, id: AgentId) -> Result<[f32; 2], WorldError> {
        Ok(self.drawn(id, "OrderRotate")?.direction_at(self.now))
    }

    /// The queued rotate `(agent, angle, rate, 0)`:
    /// the rate clamped into [`ROTATE_RATE_MIN`]..
    /// [`ROTATE_RATE_MAX`], then the drawn copy's rotation update.
    /// Unlike a queued agent move it does not make the agent client-controlled.
    fn queue_rotate(&mut self, id: AgentId, angle: f32, rate: f32) -> Result<(), WorldError> {
        let malformed = |reason| WorldError::Malformed {
            event: "queue rotate",
            reason,
        };
        // The client requires `±inf` or within `[−π, π]`, and a positive rate.
        if !(angle.is_infinite() || (-PI..=PI).contains(&angle)) {
            return Err(malformed("target angle"));
        }
        if rate.is_nan() || rate <= 0.0 {
            return Err(malformed("rotation rate"));
        }
        // Against `62.83` then `0.0314`: ordered compares.
        let rate = if rate > ROTATE_RATE_MAX {
            ROTATE_RATE_MAX
        } else {
            rate
        };
        let rate = if rate < ROTATE_RATE_MIN {
            ROTATE_RATE_MIN
        } else {
            rate
        };
        let (now, bounds) = (self.now, self.bounds);
        let view = self.drawn_mut(id, "queue rotate")?;
        // A moving copy without persistent rotation takes no turn
        // (the rotation update's own gate).
        let _ = view.update_rotation(angle, rate, now, bounds);
        Ok(())
    }

    /// The queued rotate abort `(agent, 0)`:
    /// the drawn copy's abort-rotation update.
    fn queue_abort_rotate(&mut self, id: AgentId) -> Result<(), WorldError> {
        let (now, bounds) = (self.now, self.bounds);
        self.drawn_mut(id, "queue abort rotate")?
            .abort_rotation(now, bounds);
        Ok(())
    }

    /// The queued agent move `(agent, p, speed, type, moveId)`:
    /// the drawn copy, now client-controlled, walks to `p`.
    fn queue_move(
        &mut self,
        id: AgentId,
        p: MapPoint,
        speed: f32,
        move_type: u32,
        move_id: u32,
        paths: &dyn MovePaths,
    ) -> Result<(), WorldError> {
        let malformed = |reason| WorldError::Malformed {
            event: "queue move",
            reason,
        };
        if !p.is_finite() {
            return Err(malformed("point"));
        }
        if !MOVE_SPEED_RANGE.contains(&speed) {
            return Err(malformed("speed"));
        }
        if self.bounds.is_some_and(|b| !b.contains(p.x, p.y)) {
            return Err(malformed("point outside the world rect"));
        }
        let (now, bounds) = (self.now, self.bounds);
        let agent = self.agents.get_mut(&id).ok_or(WorldError::UnknownAgent {
            event: "queue move",
            agent: id,
        })?;
        let Some(view) = agent.view.as_mut() else {
            return Err(malformed("no drawn copy"));
        };
        if !agent.controlled {
            // The tracker's client-controlled flag.
            agent.controlled = true;
            agent.history.clear();
            self.last_controlled = Some(id);
        }
        let move_type = move_type & MOVE_TYPE_MASK;
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let same_type = view.facing == move_type && view.move_speed == speed;
        if !same_type {
            view.update_move_type(speed, move_type);
        }
        agent.drawn_move_id = move_id;
        view.update_movement(p, 0, None, now, bounds);
        self.recalc_copy(true, id, paths);
        if let Some(agent) = self.agents.get_mut(&id) {
            record_drawn(agent, now, bounds);
        }
        Ok(())
    }

    /// The tracker's control give-back: the drawn copy
    /// is the server's again; its record is forgotten.
    pub(super) fn drop_own_control(&mut self, id: AgentId) {
        if let Some(agent) = self.agents.get_mut(&id)
            && agent.controlled
        {
            agent.controlled = false;
            agent.history.clear();
        }
    }

    /// The record's control give-back: the
    /// tracker's, then the record's own move state.
    fn player_drop_own_control(&mut self, id: AgentId) {
        self.drop_own_control(id);
        if let Some(p) = self.player.as_mut() {
            p.reset();
        }
    }

    /// The record's move-complete step `(moveId)`, for a
    /// drawn arrival of the player's agent: the next queued waypoint, or the
    /// end of the move.
    pub(super) fn on_move_complete(
        &mut self,
        move_id: u32,
        paths: &dyn MovePaths,
    ) -> Result<(), WorldError> {
        let Some(player) = self.player.as_mut() else {
            return Ok(());
        };
        if move_id != player.move_id || player.queue.is_empty() {
            player.reset();
            return Ok(());
        }
        let next = player.queue.remove(0);
        let (agent, dir) = (player.agent, player.direction);
        // A directional move scales each leg by how far it turns from the
        // asked direction (no `+0.01` here). The
        // zero tests are exact: a NaN component scales.
        let toward = if dir[0] != 0.0 || dir[1] != 0.0 {
            let here = self.drawn_point(agent)?;
            Some(clamp_direction_speed(heading_dot(here, next, dir)))
        } else {
            None
        };
        let Some(player) = self.player.as_mut() else {
            return Ok(());
        };
        player.move_id = player.move_id.wrapping_add(1);
        let speed = toward.map_or(player.move_speed, |t| t * player.move_speed);
        let (move_type, id) = (player.move_type, player.move_id);
        self.queue_move(agent, next, speed, move_type, id, paths)
    }

    /// The resync / the tracker's resync loop: every
    /// drawn agent without [`FLAG_0X10000`] loses client control and is put
    /// where its server copy is.
    pub(super) fn resync_all(&mut self, paths: &dyn MovePaths) {
        let (server_now, now, bounds, last) =
            (self.server_now, self.now, self.bounds, self.last_controlled);
        let ids: Vec<AgentId> = self.agents.keys().copied().collect();
        for id in ids {
            let Some(agent) = self.agents.get_mut(&id) else {
                continue;
            };
            let Agent {
                sync,
                view,
                history,
                controlled,
                ..
            } = agent;
            let Some(view) = view.as_mut() else {
                continue;
            };
            if view.flags & FLAG_0X10000 != 0 {
                continue;
            }
            if *controlled {
                *controlled = false;
                history.clear();
            }
            let sync = *sync;
            // The point and movement updates each run their body events.
            let placed = resync_place(view, &sync, now, bounds);
            if placed {
                self.recalc_copy(true, id, paths);
            }
            if placed
                && let Some(view) = self.agents.get_mut(&id).and_then(|a| a.view.as_mut())
                && resync_leg(view, &sync, server_now, now, bounds)
            {
                self.recalc_copy(true, id, paths);
            }
            if let Some(view) = self.agents.get_mut(&id).and_then(|a| a.view.as_mut()) {
                if placed {
                    resync_turn(view, &sync, server_now, now, Some(id) != last, bounds);
                }
                view.tracker_update = false;
            }
        }
        self.stats.resyncs = self.stats.resyncs.saturating_add(1);
    }
}

/// The tracker's update for a server-copy event at the server clock `at`:
/// recorded as it is, unless the agent is
/// client-controlled — then the prediction is tested (the track-behind test),
/// and when it cannot explain the server copy, control is removed and the
/// server copy recorded. `true` then: the caller resyncs every drawn agent.
pub(super) fn sync_tracker_event(
    agent: &mut Agent,
    at: u32,
    now: u32,
    bounds: Option<Bounds>,
    paths: &dyn MovePaths,
) -> bool {
    if agent.controlled {
        if track_behind(agent, at, now, bounds, paths) {
            return false;
        }
        agent.controlled = false;
        agent.history.clear();
        agent.history.update(&agent.sync, at, bounds);
        return true;
    }
    agent.history.update(&agent.sync, at, bounds);
    false
}

/// The track-behind test `(state, sync)` for a
/// client-controlled agent (module docs): whether the server copy, at the
/// server clock `server_now`, is only behind the prediction.
pub(super) fn track_behind(
    agent: &mut Agent,
    server_now: u32,
    now: u32,
    bounds: Option<Bounds>,
    paths: &dyn MovePaths,
) -> bool {
    let sync = agent.sync;
    if sync.stop_movement != 0 && sync.facing == FACING_MODE_9 {
        return true;
    }
    let p = sync.point;
    if p.is_unset() {
        return true;
    }
    if agent
        .history
        .track_segments(|a, b| check_range_to_segment(p, a, b, TRACK_SEGMENT_RANGE, paths))
    {
        return true;
    }
    // The client asserts the drawn copy exists.
    let Some(view) = agent.view.as_ref() else {
        return false;
    };
    let server_at = sync.point_or_leg_end(server_now, bounds);
    let drawn_at = view.point_or_leg_end(now, bounds);
    // `range <= 300`: the cap (301) and NaN fail.
    paths.calc_range(server_at, drawn_at, TRACK_BEHIND_RANGE, true) <= TRACK_BEHIND_RANGE
        && !paths
            .path_to_point(
                server_at,
                drawn_at,
                TRACK_BEHIND_RANGE,
                TRACK_BEHIND_MAX_POINTS,
            )
            .is_empty()
    // The agent's progress test `(server_at, path[0])` is not run here.
}

/// The range-to-segment test `(p, a, b, range)`: whether
/// `point` is within `range` of the segment `older → newer`.
pub(super) fn check_range_to_segment(
    point: MapPoint,
    older: MapPoint,
    newer: MapPoint,
    range: f32,
    paths: &dyn MovePaths,
) -> bool {
    let range_sq = range * range;
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    let one_point = older.x == newer.x && older.y == newer.y;
    if one_point {
        let dy = older.y - point.y;
        let dx = older.x - point.x;
        // Strictly inside; NaN is outside.
        return dx * dx + dy * dy < range_sq;
    }
    let (dist_sq, fraction) = segment_dist_sq(point, older, newer);
    // Past `range²` (ordered) is out; NaN goes on.
    if range_sq <= dist_sq {
        return false;
    }
    // `0.99 > t` or unordered: the point on the segment; else its newer end.
    let nearest = if fraction.is_nan() || fraction < SEGMENT_END_FRACTION {
        let ex = newer.x - older.x;
        let ey = newer.y - older.y;
        MapPoint::new(
            ex * fraction + older.x,
            fraction * ey + older.y,
            older.plane,
        )
    } else {
        newer
    };
    // `d <= range`: the cap and NaN fail.
    paths.calc_range(point, nearest, range, false) <= range
}

/// The drawn copy's tracker event while client-controlled: a history update
/// of the drawn copy at the view clock (the tracker's update,
/// the controlled drawn branch).
pub(super) fn record_drawn(agent: &mut Agent, now: u32, bounds: Option<Bounds>) {
    if let Some(view) = agent.view.as_mut()
        && view.tracker_update
    {
        view.tracker_update = false;
        if agent.controlled {
            agent.history.update(view, now, bounds);
        }
    }
}

/// The agent's resync `(sync, rotate)`: the drawn copy put
/// where the server copy is at the view clock, on its leg if the server copy
/// is still walking it, and — unless it is the last client-controlled agent —
/// facing and turning as the server copy does.
///
/// In three steps, so the caller runs each operation's body events between
/// them: [`resync_place`] (the point update), [`resync_leg`]
/// (the movement update), [`resync_turn`].
fn resync_place(
    view: &mut AgentMotion,
    sync: &AgentMotion,
    now: u32,
    bounds: Option<Bounds>,
) -> bool {
    if view.stop_movement != 0 {
        view.abort_movement(now, bounds);
    }
    let p = if sync.stop_movement == 0 || signed(now.wrapping_sub(sync.stop_movement)) < 0 {
        sync.point_at(now, bounds)
    } else {
        sync.segment.unwrap_or(sync.point)
    };
    // The client asserts a point.
    if p.is_unset() {
        return false;
    }
    view.update_point(p, now, bounds);
    true
}

/// [`resync_place`]'s second step: on the server copy's leg if it is still
/// walking it. Whether it started one.
fn resync_leg(
    view: &mut AgentMotion,
    sync: &AgentMotion,
    server_now: u32,
    now: u32,
    bounds: Option<Bounds>,
) -> bool {
    let in_leg = sync.stop_movement != 0
        && signed(now.wrapping_sub(server_now)) >= 0
        && signed(sync.stop_movement.wrapping_sub(now)) >= 0;
    if in_leg && let Some(target) = sync.target {
        view.update_move_type(sync.move_speed, sync.facing);
        view.update_movement(target, sync.move_target, None, now, bounds);
        return true;
    }
    false
}

/// [`resync_place`]'s third step: facing and turning as the server copy,
/// unless `rotate` is off (the last client-controlled agent).
fn resync_turn(
    view: &mut AgentMotion,
    sync: &AgentMotion,
    server_now: u32,
    now: u32,
    rotate: bool,
    bounds: Option<Bounds>,
) {
    if !rotate {
        return;
    }
    if view.stop_movement != 0 {
        view.abort_rotation(now, bounds);
    }
    let at = if sync.stop_rotation != 0
        && now != sync.stop_rotation
        && signed(now.wrapping_sub(sync.stop_rotation)) >= 0
    {
        sync.stop_rotation
    } else {
        now
    };
    view.face_angle(sync.angle_at(at));
    let turning = sync.stop_rotation != 0
        && signed(now.wrapping_sub(server_now)) >= 0
        && signed(sync.stop_movement.wrapping_sub(now)) >= 0;
    if turning {
        let _ = view.update_rotation(sync.target_angle, sync.rotation_rate, now, bounds);
    }
}
