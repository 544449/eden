//! The world model's output: a renderer-neutral picture of every agent at one
//! instant.
//!
//! Plain `Copy` rows, no lifetime, no renderer or asset type — the same shape
//! as `MeshDesc`, for the same reason: whatever
//! crosses this seam becomes reachable from the drawing code.
//!
//! # Coordinates
//!
//! `x`/`y` are the game plane, world units, exactly as the server sends them.
//! `z` is whatever the caller's [`Altitude`] returns for the agent's
//! [`MapPoint`] — the client's altitude query, where **up is `−Z`**, so a
//! higher surface is a *smaller* `z`. The world
//! model never computes a height itself: the simulation is 2D and the client
//! lifts the point only when it draws.
//!
//! What the client's view does with a row, for whoever draws it: it re-queries
//! the ground only when the point moved, with the altitude query `(point,
//! viewRadius · 0.25)`, and places the agent at `altitude − 1.0`; and it
//! **smooths the velocity** the animation selector reads, `v = (v_prev + v_now)
//! · 0.5` per call, zeroing it when the point did not move. Both are the
//! view's, per frame, and are left to it.

use eden_pathing::MapPoint;

use super::event::{AgentId, AgentKind};
use super::locomotion::CharAnimation;

/// Ground height for a point on the map.
///
/// Implemented by whoever holds the loaded map. `None` means "no answer here"
/// (outside the heightfield, say) and reaches the snapshot as such rather than
/// as a made-up height.
pub trait Altitude {
    /// The height at `point`, `−Z` up.
    fn altitude(&self, point: MapPoint) -> Option<f32>;
}

impl<F: Fn(MapPoint) -> Option<f32>> Altitude for F {
    fn altitude(&self, point: MapPoint) -> Option<f32> {
        self(point)
    }
}

/// No ground at all: every `z` is `None`. For headless use and tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoGround;

impl Altitude for NoGround {
    fn altitude(&self, _point: MapPoint) -> Option<f32> {
        None
    }
}

/// One agent, as it stands at the snapshot's time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentSnapshot {
    /// The agent.
    pub id: AgentId,
    /// The type-tagged model id from `Create`, raw.
    pub model_id: u32,
    /// The agent-type byte.
    pub kind: AgentKind,
    /// The agent flags, raw (from `Create` and `UpdateFlags`).
    pub flags: u32,
    /// Position and plane.
    pub point: MapPoint,
    /// Ground height under `point`, `−Z` up; `None` if the [`Altitude`] had
    /// none.
    pub z: Option<f32>,
    /// Facing, radians in `[-π, π]`, `0` along `+x`.
    pub facing: f32,
    /// `(cos, sin)` of `facing`.
    pub direction: [f32; 2],
    /// Velocity, world units per second; zero when standing.
    pub velocity: [f32; 2],
    /// Whether a movement leg is under way at this time.
    pub moving: bool,
    /// The movement animation state for `velocity` against `direction` with
    /// every posture bit clear ([`super::locomotion::Posture::default`]);
    /// `None` when standing. A caller that knows the posture calls
    /// [`super::locomotion::movement_animation`] itself.
    pub movement_animation: Option<CharAnimation>,
    /// The agent's radius from `Create`.
    pub radius: f32,
}

/// Every agent at one instance time.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WorldSnapshot {
    /// The instance ms the rows are evaluated at.
    pub time_ms: u32,
    /// One row per agent, in ascending id order.
    pub agents: Vec<AgentSnapshot>,
}

impl WorldSnapshot {
    /// The row for `id`.
    #[must_use]
    pub fn agent(&self, id: AgentId) -> Option<&AgentSnapshot> {
        self.agents
            .binary_search_by_key(&id, |a| a.id)
            .ok()
            .and_then(|i| self.agents.get(i))
    }
}
