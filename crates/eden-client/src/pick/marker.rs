//! The click-to-move marker: a ghost where the click walks to.
//!
//! One slot naming a ghost in the agent view's [`GhostList`]. A pick
//! **destroys the old ghost first**, then creates a new one when the agent-view
//! UI is visible: model 9097 at the hit's `(x, y)` on the altitude `(hit, 1.0)`
//! — never the hit's `z` — with duration `0`, so the ghost plays its sequence
//! once and is destroyed at the sequence's end (`agent_model::ghost`). Its
//! destruction empties the slot ([`WalkTargetMarker::on_destroyed`]). Nothing
//! else clears it.

use eden_pathing::MapPoint;

use crate::agent_model::AgentModel;
use crate::agent_model::ghost::{DURATION_SEQUENCE, GhostId, GhostList};

/// The marker model's two-unit file name, `{0x2488, 0x0100}`.
pub const WALK_MARKER_NAME: [u16; 2] = [0x2488, 0x0100];

/// The marker's model: [`WALK_MARKER_NAME`] through the path-to-file-id rule
/// (`eden_assets::animation::merge::file_id_from_name`), `n0 + n1·0xff00 −
/// 0xff00ff` = 9097 (a test holds the two together).
pub const WALK_MARKER_MODEL: u32 = 9097;

/// The sequence the walk-target selection asks for. No sequence of 9097 carries id
/// `0`, so the ghost takes index 0.
pub const WALK_MARKER_SEQUENCE: u32 = 0;

/// What a pick needs to create the marker: the agent view's ghosts, the
/// marker's model if it loaded, and whether the agent-view UI is visible.
#[derive(Debug)]
pub struct GhostView<'a> {
    /// The agent view's ghost list.
    pub ghosts: &'a mut GhostList,
    /// Model [`WALK_MARKER_MODEL`]; `None` creates a ghost with no sequence,
    /// gone on the next advance.
    pub model: Option<&'a AgentModel>,
    /// The agent view's UI is visible.
    pub ui_visible: bool,
}

/// The one-slot marker state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WalkTargetMarker {
    /// The marker's ghost.
    slot: Option<GhostId>,
}

impl WalkTargetMarker {
    /// The walk-target selection `(hit)`: called from the walk pick right after
    /// the hit and **before** the order's dedup and map-rect gate.
    ///
    /// `altitude(point, radius)` is the altitude
    /// ([`super::MapPick::altitude`]: `0.0` where nothing answers).
    pub fn on_walk_pick(
        &mut self,
        hit: MapPoint,
        altitude: impl Fn(MapPoint, f32) -> f32,
        view: &mut GhostView<'_>,
    ) {
        if let Some(old) = self.slot.take() {
            view.ghosts.destroy(old);
        }
        if !view.ui_visible {
            return;
        }
        let position = [hit.x, hit.y, altitude(hit, super::POINT_RADIUS)];
        let skeleton = view.model.and_then(AgentModel::skeleton);
        let sequence = skeleton
            .as_ref()
            .and_then(|s| s.sequence(WALK_MARKER_SEQUENCE));
        let length = view
            .model
            .and_then(|m| m.sequence_seconds(WALK_MARKER_SEQUENCE))
            .unwrap_or(0.0);
        self.slot = Some(view.ghosts.create(
            WALK_MARKER_MODEL,
            position,
            DURATION_SEQUENCE,
            sequence,
            length,
        ));
    }

    /// The ghost's destroy trigger fired. A ghost other than the marker's is
    /// ignored.
    pub fn on_destroyed(&mut self, ghost: GhostId) {
        if self.slot == Some(ghost) {
            self.slot = None;
        }
    }

    /// The agent view's frame for the ghosts: the trigger queue advances
    /// `dt` ([`GhostList::advance_with`], `stop` stops a ghost's emitters and
    /// gives its particles' tail) and every destroy start that fired is taken
    /// — for this marker's ghost, the slot empties.
    pub fn advance(&mut self, ghosts: &mut GhostList, dt: f32, stop: impl FnMut(GhostId) -> f32) {
        for fired in ghosts.advance_with(dt, stop) {
            self.on_destroyed(fired);
        }
    }

    /// The marker's ghost, if it is up.
    #[must_use]
    pub const fn ghost(&self) -> Option<GhostId> {
        self.slot
    }

    /// World teardown: the slot empties and the ghost goes with the list.
    pub fn clear(&mut self, ghosts: &mut GhostList) {
        if let Some(old) = self.slot.take() {
            ghosts.destroy(old);
        }
    }
}
