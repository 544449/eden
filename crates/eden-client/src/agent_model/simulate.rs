//! One step of a model's cloth, particle clouds and lightning under a pose.

use super::{AgentModel, Held, PaletteRows, agent_pose, cloth, clouds, held_bone_matrices};

/// Steps `held`'s cloth pieces by `dt` under this frame's pose
/// (once per piece per frame).
pub(super) fn advance_cloths(model: &AgentModel, held: &mut Held, step: (f32, [f32; 3])) {
    if !cloths_due(model, &mut held.cloths, step) {
        return;
    }
    let pose = agent_pose(model, held, None);
    let bones = cloth_bones(model);
    let bones = if bones.is_empty() {
        Vec::new()
    } else {
        held_bone_matrices(model, held, &bones)
    };
    advance_cloths_posed(model, &mut held.cloths, (&pose.palettes, &bones), step);
}

/// The skeleton bones `model`'s cloth obstacles ride.
pub(super) fn cloth_bones(model: &AgentModel) -> Vec<u32> {
    model
        .cloths()
        .iter()
        .flat_map(|(_, record)| record.obstacles.iter().map(|o| o.bone))
        .collect()
}

/// Whether any of `cloths` steps by `step` this frame
/// ([`cloth::ClothSim::due`]). When none does, each has moved only its
/// accumulator here, and the caller builds no pose for them.
pub(crate) fn cloths_due(
    model: &AgentModel,
    cloths: &mut [cloth::ClothSim],
    step: (f32, [f32; 3]),
) -> bool {
    if cloths.iter().any(|sim| sim.due(step.0)) {
        return true;
    }
    for ((_, record), sim) in model.cloths().iter().zip(cloths) {
        sim.advance(record, step, &[], &|_| None);
    }
    false
}

/// [`advance_cloths`] under this frame's part palettes and obstacle bone
/// matrices, however posed.
pub(super) fn advance_cloths_posed(
    model: &AgentModel,
    cloths: &mut [cloth::ClothSim],
    (palettes, bones): (&[Vec<PaletteRows>], &[(u32, PaletteRows)]),
    step: (f32, [f32; 3]),
) {
    let bone = |id: u32| bones.iter().find(|(b, _)| *b == id).map(|(_, m)| *m);
    for ((part, record), sim) in model.cloths().iter().zip(cloths) {
        if let Some(palette) = palettes.get(*part) {
            sim.advance(record, step, palette, &bone);
        }
    }
}

/// [`advance_cloths`] for a model played by its own clock: posed at `tick`
/// (the rest pose for `None`) under `root`.
pub(super) fn advance_cloths_at(
    model: &AgentModel,
    cloths: &mut [cloth::ClothSim],
    (tick, root): (Option<i32>, eden_assets::model::PoseMatrix),
    step: (f32, [f32; 3]),
) {
    if !cloths_due(model, cloths, step) {
        return;
    }
    let palettes = model.palettes_at_root(tick, root);
    let bones = cloth_bones(model);
    let bones = if bones.is_empty() {
        Vec::new()
    } else {
        model.bone_matrices_at(tick.unwrap_or(i32::MIN), root, &bones)
    };
    advance_cloths_posed(model, cloths, (&palettes, &bones), step);
}

/// `held`'s live particles carried by its model's motion since the last
/// step (else an agent effect's particles stay where they spawned).
pub(super) fn carry_clouds(held: &mut Held, root: eden_assets::model::PoseMatrix) {
    if let Some(prev) = held.cloud_root
        && let Some(m) = clouds::motion(&prev, &root.rows)
    {
        held.clouds.carry(&m);
    }
    held.cloud_root = Some(root.rows);
}

/// Whether a model's particles live in each cloud's space
/// ([`clouds::CloudFrames`]): a linked item's, and a placed ghost's (a
/// projectile, an effect). A new projectile makes its model `(file, start, 2,
/// 0)` as a linked item is made, and animating it for drawing runs the same
/// action points: a cloud on a written slot (slot 0 holds the model's frame)
/// flies with it, a world-slot cloud trails.
///
/// A ghost following an agent too (assumed): the ghost's render sets its
/// position (the model position, slot 0) and animates it the same way, so its
/// slot-0 clouds ride it as the carry did, and a cloud under a slot no bone
/// writes stays where it was emitted: the wading ripples.
pub(super) const fn keeps_cloud_spaces(linked: bool, placed: bool) -> bool {
    linked || placed
}

/// `held`'s clouds and lightning one step under `root` at `tick` (the rest
/// pose's vis tick for `None`): a linked item's or a placed ghost's
/// emitters. Shape 2 (model vertices) spawns on `vertices` (its parent's
/// model, [`AgentScene::set_vertex_parent`]), else nothing.
/// `slot_zero`: what the model's world slot 0 holds before its bone loop
/// ([`AgentModel::cloud_frames_at`]); `None` frames each emitter on its
/// point. A linked item and a
/// projectile keep their particles in each cloud's space
/// ([`clouds::CloudFrames`]); a ghost following an agent keeps them in
/// world space, carried as [`AgentScene::set_placed`] says.
pub(super) fn advance_emitters_at(
    model: &AgentModel,
    held: &mut Held,
    (tick, root, slot_zero): (
        Option<i32>,
        eden_assets::model::PoseMatrix,
        Option<&[[f32; 4]; 3]>,
    ),
    (dt, vertices): (f32, Option<&dyn eden_particles::EmitterVertices>),
) {
    if model.clouds().is_empty() && model.lightnings().is_empty() {
        return;
    }
    let tick = tick.unwrap_or_else(|| model.rest_vis_tick());
    // One pose of the skeleton for the clouds' frames and the points
    // (`AgentModel::cloud_frames_at` and `action_point_frames_at` each posed
    // it, with the same arguments).
    let pose = model.skeleton().and_then(|skeleton| {
        eden_assets::model::Pose::at_tick_viewed(&skeleton, tick, root, None).ok()
    });
    let points = pose
        .as_ref()
        .map_or_else(Vec::new, |pose| model.action_points_of(pose));
    let framed = slot_zero
        .zip(pose.as_ref())
        .and_then(|(zero, pose)| model.cloud_frames_with(pose, zero, &points));
    let spaced_here = keeps_cloud_spaces(held.link.is_some(), held.placed.is_some());
    let framed = match framed {
        Some(spaced) if spaced_here => {
            held.cloud_root = None;
            Some(if held.link.is_some() {
                spaced.spread_along_rows()
            } else {
                spaced
            })
        }
        framed => {
            carry_clouds(held, root);
            framed.map(clouds::CloudFrames::into_world)
        }
    };
    let tracks = model.vis_tracks();
    let vis = tracks.as_ref().map(|tracks| clouds::VisFrame {
        tracks,
        lists: model.cloud_vis(),
        tick,
    });
    match framed {
        Some(spaced) => held
            .clouds
            .advance_framed(model.clouds(), vis, (dt, vertices), &spaced),
        None => held
            .clouds
            .advance(model.clouds(), vis, (dt, vertices), &points),
    }
    advance_lightnings(model, held, dt, &points);
}

/// The lightning animate's step, after the clouds': its enable masks, as a
/// prop's.
pub(super) fn advance_lightnings(
    model: &AgentModel,
    held: &mut Held,
    dt: f32,
    points: &[eden_particles::EmitterTransform],
) {
    let (sims, rng) = &mut held.lightnings;
    let clouds = &held.clouds;
    for (bolts, sim) in model.lightnings().iter().zip(sims) {
        sim.advance_gated(bolts, dt, points, rng, &|point| clouds.point_enabled(point));
    }
}
