//! One held agent's pose this frame, composed once and shared by its readers.

use super::{AgentModel, AgentPose, Held, PaletteRows, sample_share};

/// Everything [`AgentModel::placed_pose`] is a function of, beyond the model
/// file at `model`. A `NaN` never compares equal: it only recomposes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PlacedKey {
    model: usize,
    sequence: Option<u32>,
    tick: Option<i32>,
    blend: Option<(i32, f32)>,
    outgoing: Option<u32>,
    root: [[f32; 4]; 3],
}

impl PlacedKey {
    fn of(held: &Held) -> Self {
        let animator = &held.animator;
        Self {
            model: held.model,
            sequence: animator.sequence(),
            tick: animator.tick(),
            blend: animator.blend(),
            outgoing: animator.outgoing_sequence(),
            root: held.placement.root().rows,
        }
    }
}

/// The agent's last [`AgentModel::placed_pose`] and its key. A cache: a clone
/// starts empty.
#[derive(Debug, Default)]
pub(super) struct PlacedSlot(
    pub(super) std::sync::Mutex<Option<(PlacedKey, std::sync::Arc<eden_assets::model::Pose>)>>,
    /// This frame's shared samples ([`sample_share`]),
    /// set by [`AgentScene::advance_on`]; `None` evaluates alone.
    pub(super) Option<std::sync::Arc<sample_share::FrameSamples>>,
);

impl Clone for PlacedSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// `held`'s world-space pose, composed once while its key stands.
pub(super) fn placed_pose(
    model: &AgentModel,
    held: &Held,
) -> Option<std::sync::Arc<eden_assets::model::Pose>> {
    let key = PlacedKey::of(held);
    let mut slot = held
        .placed_pose
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((kept, pose)) = slot.as_ref()
        && *kept == key
    {
        return Some(std::sync::Arc::clone(pose));
    }
    let shared =
        held.placed_pose.1.as_deref().and_then(|share| {
            share.placed_pose(model, held.model, &held.animator, &held.placement)
        });
    let pose = std::sync::Arc::new(match shared {
        Some(pose) => pose,
        None => model.placed_pose(&held.animator, &held.placement)?,
    });
    *slot = Some((key, std::sync::Arc::clone(&pose)));
    Some(pose)
}

/// [`AgentModel::action_point_frames`] for `held`, from its shared pose; a
/// gadget's at its clip's tick, as it is drawn.
pub(super) fn placed_points(
    model: &AgentModel,
    held: &Held,
) -> Vec<eden_particles::EmitterTransform> {
    if let Some(clock) = &held.gadget {
        let tick = clock.tick().unwrap_or_else(|| model.rest_vis_tick());
        return model.action_point_frames_at(tick, held.placement.root());
    }
    placed_pose(model, held).map_or_else(Vec::new, |pose| model.action_points_of(&pose))
}

/// `held` is in a cross-fade, by `AgentModel::skinned_blended`'s own test.
pub(super) fn cross_fading(held: &Held) -> bool {
    held.animator.tick().is_some() && held.animator.blend().is_some()
}

/// A cross-fade whose faded-from skeleton is missing: `skinned_blended` gives
/// up and the root palettes draw, where the shared pose stays unblended.
pub(super) fn outgoing_missing(model: &AgentModel, held: &Held) -> bool {
    cross_fading(held)
        && model
            .skeleton_for(held.animator.outgoing_sequence())
            .is_none()
}

/// [`AgentModel::pose_viewed`] for `held`, from its shared pose where the two
/// are the same arithmetic: not with deformers (their own path); in a
/// cross-fade only under a view (with none, `skinned_blended` composes the
/// root afterwards, which is not bit-equal); under a view only when no
/// transform is a billboard, the one thing a view changes.
pub(super) fn agent_pose(
    model: &AgentModel,
    held: &Held,
    view: Option<&eden_assets::model::billboard::ViewBases>,
) -> AgentPose {
    if held.animator.deformers().is_empty()
        && (view.is_some() || !cross_fading(held))
        && !outgoing_missing(model, held)
        && let Some(pose) = placed_pose(model, held)
        && (view.is_none() || pose.billboard_count() == 0)
    {
        return model.pose_of(&pose, &held.placement);
    }
    model.pose_viewed(&held.animator, &held.placement, view)
}

/// `held` as it is drawn: a gadget by its clip, an agent by its animator.
pub(super) fn drawn_pose(
    model: &AgentModel,
    held: &Held,
    view: Option<&eden_assets::model::billboard::ViewBases>,
) -> AgentPose {
    let Some(clock) = &held.gadget else {
        return agent_pose(model, held, view);
    };
    AgentPose {
        palettes: model.palettes_at_root_viewed(clock.tick(), held.placement.root(), view),
        bounds: model.world_bounds(&held.placement),
    }
}

/// [`AgentModel::bone_matrices`] for `held`: its shared pose outside a
/// cross-fade (bone matrices never blend, the shared pose does).
pub(super) fn held_bone_matrices(
    model: &AgentModel,
    held: &Held,
    ids: &[u32],
) -> Vec<(u32, PaletteRows)> {
    if !cross_fading(held)
        && let Some(pose) = placed_pose(model, held)
    {
        return model.bone_matrices_of(&pose, ids);
    }
    model.bone_matrices(&held.animator, &held.placement, ids)
}
