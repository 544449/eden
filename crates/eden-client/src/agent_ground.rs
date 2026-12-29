//! Where a drawn agent stands vertically: on its **path plane's** surface —
//! the terrain, or the prop (bridge, stairs) that plane is bound to.
//!
//! The client places each agent view every frame:
//!
//! ```text
//! p   = the agent's point {x, y, plane}
//! r   = the model's bound-1 cylinder radius × scale × 0.25
//! alt = altitude(p, r), re-asked only when x, y or plane changed,
//!       or a prop plane's last query failed
//! z   = alt − 1.0, the model's position
//! ```
//!
//! The altitude query is the one copy in `eden_compat::pick::altitude`, reached
//! through `crate::pick::MapPick::altitude`: the map-rect clamp,
//! the terrain, and on a plane bound to a prop that prop's collision floor
//! when it is higher. **The plane is the point's own**: an agent walking a
//! funnel path crosses onto a prop plane at a waypoint on that plane, and
//! from there its point carries it (`World` keeps the point's plane per leg).
//!
//! # The radius, and what is Eden's
//!
//! - **The radius is the client's**: [`AgentGround::stand_height`] takes the
//!   model's bound-1 cylinder radius
//!   (`crate::agent_model::AgentModel::pick_cylinder`) and the agent's scale,
//!   and asks with `(radius · scale) · 0.25` as the client does;
//!   [`AgentGround::stand_frames`] does so for every drawn agent.
//! - **The world's [`Altitude`] seam carries no model** — it maps a point to
//!   a height — so a snapshot's rows are asked with
//!   [`AGENT_ALTITUDE_RADIUS`], and `stand_frames` re-asks each with its
//!   model's. A frame whose model has not loaded yet keeps the seam's height
//!   (the client sets the model first; Eden's viewer loads it on the frame
//!   the agent first appears). The radius only widens the terrain's sampling
//!   circle and the floor ray's cylinder; the surface chosen (the plane's) is
//!   the same.
//! - **No cache, no retry flag**: the client re-asks only when the point
//!   changed; Eden asks every snapshot — the same answer.
//!
//! **Precision:** `alt − 1.0` is stored as `f32`.

use eden_pathing::MapPoint;

use crate::agent_model::AgentFrame;
use crate::pick::MapPick;
use crate::world::{AgentId, Altitude, WorldSnapshot};

/// How far above its ground a drawn agent stands, world units: the view
/// stores `alt − 1.0` (up is `−Z`).
pub const AGENT_STAND_LIFT: f32 = 1.0;

/// The radius the [`Altitude`] seam asks the altitude query with, having no
/// model (module docs; [`AgentGround::stand_height`] takes the client's).
/// `1.0` is what the client's map position query passes.
pub const AGENT_ALTITUDE_RADIUS: f32 = 1.0;

/// The query radius is a quarter of the scaled bound-1 cylinder.
pub const CYLINDER_RADIUS_FRACTION: f32 = 0.25;

/// The world's [`Altitude`] for drawn agents on a loaded map: the point's
/// plane decides between the terrain and the prop it is bound to.
#[derive(Clone, Copy, Debug)]
pub struct AgentGround<'a> {
    pick: &'a MapPick,
}

impl<'a> AgentGround<'a> {
    /// Agents standing on `pick`'s terrain and props.
    #[must_use]
    pub const fn new(pick: &'a MapPick) -> Self {
        Self { pick }
    }

    /// The client's height for an agent at `point` whose model's bound-1
    /// cylinder has `cylinder_radius` and which is drawn at `scale`:
    /// The altitude query `(point, (cylinder_radius · scale) · 0.25) − 1`.
    #[must_use]
    pub fn stand_height(&self, point: MapPoint, cylinder_radius: f32, scale: f32) -> f32 {
        let radius = scale * cylinder_radius * CYLINDER_RADIUS_FRACTION;
        self.stand(point, radius)
    }

    /// Stands each of `frames` (made from `snapshot` by
    /// `crate::agent_model::frames_from`) with its own model's radius:
    /// [`AgentGround::stand_height`] at its snapshot row's point and plane, its
    /// cylinder radius from `cylinder_radius` and its placement's scale. A
    /// frame without a radius (its model not loaded yet) or without a row
    /// keeps the seam's height.
    pub fn stand_frames(
        &self,
        snapshot: &WorldSnapshot,
        frames: &mut [AgentFrame],
        cylinder_radius: impl Fn(&AgentFrame) -> Option<f32>,
    ) {
        for frame in frames {
            let Some(row) = snapshot.agent(AgentId(frame.agent_id)) else {
                continue;
            };
            let Some(radius) = cylinder_radius(frame) else {
                continue;
            };
            let [_, _, z] = &mut frame.placement.position;
            *z = self.stand_height(row.point, radius, frame.placement.scale);
        }
    }

    /// `alt − 1.0`, stored in `f32`.
    fn stand(self, point: MapPoint, radius: f32) -> f32 {
        self.pick.altitude(point, radius) - AGENT_STAND_LIFT
    }
}

impl Altitude for AgentGround<'_> {
    fn altitude(&self, point: MapPoint) -> Option<f32> {
        Some(self.stand(point, AGENT_ALTITUDE_RADIUS))
    }
}

#[cfg(test)]
mod tests;
