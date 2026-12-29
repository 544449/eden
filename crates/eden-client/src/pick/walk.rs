//! A left click → the walk, offline.
//!
//! **An agent hit ends the
//! click** (no marker, no walk). A walk hit places the marker, then the dedup
//! compares `(x, y, plane)` with the last walk target (`NaN`
//! never equal, `+0 == −0`) and stores it. What passes the dedup is
//! [`Order::Send`]: the caller hands it to
//! [`crate::world::World::order_move`] (its map-rect gate, the
//! prediction, and the `CtoS 62` to send). Nothing here touches the network.

use eden_assets::model::collision::BoundingCylinder;
use eden_compat::pick::PickRay;
use eden_compat::pick::agent::{
    AGENT_RAY_LENGTH, Bounds, Candidate, Cylinder, find_agent, self_distance,
};
use eden_pathing::MapPoint;

use super::MapPick;
use super::marker::{GhostView, WalkTargetMarker};
use super::model::PosedModel;
use crate::walk::LastWalk;

/// The lift of an agent's feet from the ground: `alt + (−1.0)`, one unit
/// **up**.
pub const FEET_OFFSET: f32 = -1.0;

/// One agent a click may pick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentTarget {
    /// The agent id a hit reports.
    pub id: u32,
    /// What the pick tests.
    pub candidate: Candidate,
}

impl AgentTarget {
    /// A living character standing on `ground` (`x, y`, and the altitude),
    /// with its model's pick cylinder at `scale`, selectable at rank `0`.
    /// `h = top − bottom`, `radius = scale·R`, `height = h·scale`.
    /// `f32`.
    #[must_use]
    pub fn living_character(
        id: u32,
        ground: [f32; 3],
        cylinder: BoundingCylinder,
        scale: f32,
    ) -> Self {
        let h = cylinder.top - cylinder.bottom;
        Self {
            id,
            candidate: Candidate {
                rank: Some(0.0),
                cylinder: Cylinder {
                    centre: [ground[0], ground[1]],
                    z: ground[2] + FEET_OFFSET,
                    radius: scale * cylinder.radius,
                    height: h * scale,
                    bounds: Bounds::CharAlive,
                    visible: true,
                },
                model_hit: None,
            },
        }
    }
}

impl AgentTarget {
    /// The bounds an agent of `kind` is picked by: a ground item is
    /// picked at radius `× 1.5` and height at least 25 ([`Bounds::Item`]);
    /// a gadget on `[z − h, z]`
    /// ([`Bounds::Base`]); a living character keeps the band
    /// ([`Self::living_character`]'s `CharAlive`).
    #[must_use]
    pub const fn for_kind(mut self, kind: crate::world::AgentKind) -> Self {
        self.candidate.cylinder.bounds = match kind {
            crate::world::AgentKind::Item => Bounds::Item,
            crate::world::AgentKind::Gadget(_) => Bounds::Base,
            crate::world::AgentKind::Living | crate::world::AgentKind::Other(_) => {
                self.candidate.cylinder.bounds
            }
        };
        self
    }
}

/// What the dedup decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// The same `(x, y, plane)` as the last walk target: nothing more.
    Deduped,
    /// The walk order goes to `dest`
    /// ([`crate::world::World::order_move`]); recorded as
    /// [`WalkClick::walk_target`].
    Send,
}

/// What a left click did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClickOutcome {
    /// An agent is under the cursor: the click ends there.
    Agent(u32),
    /// The ray hit nothing: no marker, nothing recorded.
    Miss,
    /// A walk pick.
    Walk {
        /// `{hit.x, hit.y, plane}`; `hit.z` is dropped.
        dest: MapPoint,
        /// The dedup's decision.
        order: Order,
    },
}

/// The walk state: the dedup's last target, the last order, the marker.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WalkClick {
    /// The last walk target, when no walk shares one ([`Self::click_shared`]:
    /// the player's [`crate::walk::Walker`] does).
    last_walk: LastWalk,
    /// The last point that passed the dedup.
    walk_target: Option<MapPoint>,
    /// The marker.
    pub marker: WalkTargetMarker,
}

impl WalkClick {
    /// One left click along `ray` (`PickCamera::ray`). `agents` in agent
    /// order; `own` the player's own position, if it
    /// has one; `view` the agent view the marker's ghost goes into.
    pub fn click(
        &mut self,
        ray: PickRay,
        map: &MapPick,
        agents: &[AgentTarget],
        own: Option<[f32; 3]>,
        view: &mut GhostView<'_>,
    ) -> ClickOutcome {
        self.click_models(ray, map, agents, &[], own, view)
    }

    /// [`Self::click`] with the agents' posed models (`models[i]` is
    /// `agents[i]`'s; missing: none): where no cylinder band is hit, a click
    /// on an agent's drawn mesh picks it.
    pub fn click_models(
        &mut self,
        ray: PickRay,
        map: &MapPick,
        agents: &[AgentTarget],
        models: &[Option<&PosedModel>],
        own: Option<[f32; 3]>,
        view: &mut GhostView<'_>,
    ) -> ClickOutcome {
        self.click_models_with(ray, map, agents, slice_hits(ray, models), own, view)
    }

    /// [`Self::click_models`] with the model fallback asked of `model_hit`
    /// ([`pick_agent_with`]).
    pub fn click_models_with(
        &mut self,
        ray: PickRay,
        map: &MapPick,
        agents: &[AgentTarget],
        model_hit: impl FnMut(usize, f32) -> Option<f32>,
        own: Option<[f32; 3]>,
        view: &mut GhostView<'_>,
    ) -> ClickOutcome {
        let mut last = self.last_walk;
        let outcome = self.click_shared_with(ray, map, agents, model_hit, own, view, &mut last);
        self.last_walk = last;
        outcome
    }

    /// [`Self::click_models`] against `last`, the last walk target the player's
    /// walk shares (`crate::walk::Walker::last_walk_mut`): a click after the
    /// keyboard walked is compared with the walk's last target, as the client
    /// does.
    #[allow(
        clippy::too_many_arguments,
        reason = "click_models' inputs and the shared global"
    )]
    pub fn click_shared(
        &mut self,
        ray: PickRay,
        map: &MapPick,
        agents: &[AgentTarget],
        models: &[Option<&PosedModel>],
        own: Option<[f32; 3]>,
        view: &mut GhostView<'_>,
        last: &mut LastWalk,
    ) -> ClickOutcome {
        self.click_shared_with(ray, map, agents, slice_hits(ray, models), own, view, last)
    }

    /// [`Self::click_shared`] with the model fallback asked of `model_hit`
    /// ([`pick_agent_with`]).
    #[allow(
        clippy::too_many_arguments,
        reason = "click_shared's inputs, the models as a closure"
    )]
    pub fn click_shared_with(
        &mut self,
        ray: PickRay,
        map: &MapPick,
        agents: &[AgentTarget],
        model_hit: impl FnMut(usize, f32) -> Option<f32>,
        own: Option<[f32; 3]>,
        view: &mut GhostView<'_>,
        last: &mut LastWalk,
    ) -> ClickOutcome {
        if let Some(id) = pick_agent_with(ray, map, agents, model_hit, own) {
            return ClickOutcome::Agent(id);
        }
        let Some((hit, plane)) = map.intersection(ray.origin, ray.dir) else {
            return ClickOutcome::Miss;
        };
        let dest = MapPoint::new(hit[0], hit[1], plane);
        self.marker
            .on_walk_pick(dest, |p, r| map.altitude(p, r), view);
        let order = self.dedup(dest, last);
        ClickOutcome::Walk { dest, order }
    }

    /// The dedup: the order goes unless `dest` is the last walk
    /// target.
    fn dedup(&mut self, dest: MapPoint, last: &mut LastWalk) -> Order {
        if last.is(dest.x, dest.y, dest.plane) {
            return Order::Deduped;
        }
        *last = LastWalk {
            x: dest.x,
            y: dest.y,
            plane: dest.plane,
        };
        self.walk_target = Some(dest);
        Order::Send
    }

    /// The last point that passed the dedup.
    #[must_use]
    pub const fn walk_target(&self) -> Option<MapPoint> {
        self.walk_target
    }
}

/// The agent pick over `agents`: the ray's length clipped by the terrain,
/// each model's cone hit within it, then the selection loop.
///
///
/// Also the hover's pick, which the client makes every fourth frame.
#[must_use]
pub fn pick_agent(
    ray: PickRay,
    map: &MapPick,
    agents: &[AgentTarget],
    models: &[Option<&PosedModel>],
    own: Option<[f32; 3]>,
) -> Option<u32> {
    pick_agent_with(ray, map, agents, slice_hits(ray, models), own)
}

/// Each model's cone hit, from models already posed.
fn slice_hits(
    ray: PickRay,
    models: &[Option<&PosedModel>],
) -> impl FnMut(usize, f32) -> Option<f32> {
    move |i, t_max| {
        models
            .get(i)
            .copied()
            .flatten()
            .and_then(|model| model.cone_hit(ray.origin, ray.dir, t_max))
    }
}

/// [`pick_agent`] with `model_hit(i, t_max)` measuring agent `i`'s model.
///
/// A cylinder winner is the answer whatever the models say (`find_agent`
/// prefers it), so no model is asked when one exists; nor is
/// an agent the mask refuses (`rank` `None`, which the loop skips).
#[must_use]
pub fn pick_agent_with(
    ray: PickRay,
    map: &MapPick,
    agents: &[AgentTarget],
    mut model_hit: impl FnMut(usize, f32) -> Option<f32>,
    own: Option<[f32; 3]>,
) -> Option<u32> {
    if agents.is_empty() {
        return None;
    }
    let mut t_max = AGENT_RAY_LENGTH;
    map.ground_clip(ray.origin, ray.dir, &mut t_max);
    let own = own.map(|p| self_distance(ray.origin, p));
    let mut candidates: Vec<Candidate> = agents.iter().map(|a| a.candidate).collect();
    if let Some(chosen) = find_agent(&candidates, ray.origin, ray.dir, t_max, own) {
        return agents.get(chosen).map(|a| a.id);
    }
    for (i, c) in candidates.iter_mut().enumerate() {
        if c.rank.is_some() {
            c.model_hit = model_hit(i, t_max);
        }
    }
    let chosen = find_agent(&candidates, ray.origin, ray.dir, t_max, own)?;
    agents.get(chosen).map(|a| a.id)
}
