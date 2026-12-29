//! Loading a chapter's ten birds into its [`SceneGeometry`]
//! (the chapter environments' bird loop at load; `crate::scene::birds` has
//! the client's account).
//!
//! The bird model is decoded once, as every scene model is, and its parts
//! are its first bird's; the other nine draw copies (the composition root's
//! `Scene::load_instance`). The rig is the same file and is never drawn
//! (`not_drawn`'s `BirdRig`), so its row stays skipped and the birds get a
//! row of their own, after every other model's.

use std::sync::Arc;

use eden_assets::model::Skeleton;
use eden_assets::pregame::{DrawCondition, DrawList, ModelRole, SceneDesc};
use eden_store::AssetSource;

use super::{
    CREATE_NO_HAZE, PartGate, SceneGeometry, SceneModelOutcome, decode_scene_model, role_name,
};
use crate::scene::birds::{
    BIRD_MODELS, BirdFlock, ClientRand, bird_phase, bird_rule, bird_scale, phase_step,
    seconds_to_ticks,
};

/// The bird model `load_scene` must warm for `chapter_pref`, if it has birds.
pub(super) fn bird_model(chapter_pref: u32) -> Option<u32> {
    bird_rule(chapter_pref).map(|rule| rule.file_id)
}

/// The draw step and creation row of the chapter's ten birds: the list and
/// condition they append under, and their model creation flags.
fn bird_step(desc: &SceneDesc, file_id: u32) -> (DrawList, DrawCondition, u32) {
    let step = desc
        .draw
        .steps()
        .iter()
        .find(|s| s.file_id == file_id && usize::from(s.instances) == BIRD_MODELS);
    let flags = desc
        .models
        .iter()
        .find(|m| m.file_id == file_id && m.role == ModelRole::BirdInstance)
        .map_or(0, |m| m.create_flags);
    match step {
        Some(step) => (step.list, step.condition, flags),
        None => (DrawList::Primary, DrawCondition::Always, flags),
    }
}

/// Decodes `chapter_pref`'s bird model into `out`, registers it posed, and
/// creates its ten birds with their load-time scale and phase
/// ([`ClientRand::STARTUP`]); records the row either way. A chapter with no
/// birds is left alone.
pub(super) fn load_birds(
    source: &dyn AssetSource,
    desc: &SceneDesc,
    chapter_pref: u32,
    out: &mut SceneGeometry,
) {
    let Some(rule) = bird_rule(chapter_pref) else {
        return;
    };
    let file_id = rule.file_id;
    let model_role = role_name(ModelRole::BirdInstance);
    let skipped = |reason| SceneModelOutcome {
        file_id,
        role: model_role,
        geosets: 0,
        skipped: Some(reason),
    };
    let start = out.parts.len();
    let (geosets, rig) = match decode_scene_model(source, file_id, &mut out.parts) {
        Ok((geosets, _lights, rig, _light_tables)) => (geosets, rig),
        Err(reason) => {
            out.models.push(skipped(reason));
            return;
        }
    };
    let Some(bytes) = rig.skeleton.clone().map(Arc::<[u8]>::from) else {
        out.parts.truncate(start);
        out.models.push(skipped("the bird model has no skeleton"));
        return;
    };
    let step = Skeleton::parse(&bytes).map_or(0.0, |s| phase_step(&s));
    let Some(mut flock) = BirdFlock::new(Arc::clone(&bytes), rule.rig_flags) else {
        out.parts.truncate(start);
        out.models.push(skipped("the bird rig will not parse"));
        return;
    };
    let parts = out.parts.get(start..).unwrap_or_default();
    if out
        .animation
        .add_model(file_id, parts, rig, (start, true))
        .is_none()
    {
        out.parts.truncate(start);
        out.models.push(skipped("the bird model will not pose"));
        return;
    }
    // As the scene's load does: per bird, one random draw for the scale, then
    // one for the phase.
    let mut rand = ClientRand::STARTUP;
    let first_prop = out.animation.instance_count();
    for k in 0..BIRD_MODELS {
        let scale = bird_scale(rand.next_u32());
        let phase = bird_phase(step, rand.next_u32());
        let prop_index = first_prop.saturating_add(k);
        if let Some(at) = out
            .animation
            .add_bird(file_id, prop_index, seconds_to_ticks(phase))
        {
            flock.add_bird(at, scale);
        }
    }
    let placed = flock.points().map_or(0, |points| points.len());
    if placed != BIRD_MODELS {
        // The client requires one position per bird model.
        tracing::warn!(file_id, placed, "pregame birds: the rig has not ten points");
    }
    out.animation.set_birds(flock);
    let (list, condition, flags) = bird_step(desc, file_id);
    out.gates.push(PartGate {
        start,
        count: out.parts.len().saturating_sub(start),
        list,
        condition,
        unhazed: flags & CREATE_NO_HAZE != 0,
        at: [0.0; 3],
        // No chapter scales its birds to the character.
        character_scale: false,
    });
    tracing::info!(file_id, geosets, placed, "pregame birds: ten instances");
    out.models.push(SceneModelOutcome {
        file_id,
        role: model_role,
        geosets,
        skipped: None,
    });
}

#[cfg(test)]
mod tests {
    use super::super::load_scene;
    use crate::props::animation::FrameStep;
    use crate::scene::CHAPTER_PREFS;
    use crate::scene::birds::BIRD_MODELS;

    /// Each world position of the birds, from their roots.
    fn positions(animation: &crate::props::animation::PropAnimation) -> Vec<[f32; 3]> {
        let flock = animation.birds().expect("a flock");
        flock
            .birds()
            .iter()
            .filter_map(|&(at, _)| animation.root(at))
            .map(|root| root.rows.map(|row| row[3]))
            .collect()
    }

    /// **Chapters 1–3 load ten birds out of the retail archive, placed at
    /// the rig's ten points, and the rig flies them.** Skipped (and says so)
    /// without `EDEN_GAME_DAT`.
    ///
    /// **(a) What input makes this fail?** A bird row that does not draw, a
    /// rig whose two keys do not answer ten points, ten birds stacked at one
    /// point (the roots never set), or a flock that does not move in a second
    /// (the rig's clock not advanced by `update`). **(b) Could a CORRECT
    /// implementation fail it?** A content patch that moved the flight path
    /// would change the printed positions only.
    #[test]
    fn chapters_one_to_three_fly_ten_birds_along_the_rig() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let chain = match eden_store::bootstrap_legacy_archive(std::path::Path::new(&path)) {
            Ok(chain) => chain,
            Err(error) => {
                crate::retail_dat::skip(&format!("the archive will not open: {error}"));
                return;
            }
        };
        let source = chain.source();
        for &pref in &CHAPTER_PREFS[..3] {
            let scene = load_scene(source.as_ref(), pref);
            let row = scene.models().last().expect("rows");
            assert_eq!(row.role, "bird instance", "pref {pref}");
            assert!(
                row.skipped.is_none() && row.geosets > 0,
                "pref {pref}: {row:?}"
            );
            let mut animation = scene.animation().clone();
            let flock = animation.birds().expect("pref {pref}: a flock");
            assert_eq!(flock.birds().len(), BIRD_MODELS, "pref {pref}");
            let points = flock.points().expect("the rig places");
            assert_eq!(
                points.len(),
                BIRD_MODELS,
                "pref {pref}: every bird is placed"
            );
            let before = positions(&animation);
            assert_eq!(before.len(), BIRD_MODELS);
            assert!(before.iter().flatten().all(|v| v.is_finite()));
            for (i, a) in before.iter().enumerate() {
                for b in &before[i + 1..] {
                    assert_ne!(a, b, "pref {pref}: two birds at one point");
                }
            }
            let step = FrameStep {
                dt: 1.0,
                view_direction: None,
            };
            let _ = animation.update(step, |_| true, |_, _, _, _| {});
            let after = positions(&animation);
            let far = |a: &[f32; 3], b: &[f32; 3]| {
                a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() > 1.0
            };
            let moved = before.iter().zip(&after).filter(|(a, b)| far(a, b)).count();
            println!(
                "pref {pref}: rig tick {:?}, birds at {before:?}, after 1 s {after:?}",
                animation
                    .birds()
                    .and_then(crate::scene::birds::BirdFlock::tick)
            );
            // Chapter 1's two `0x23edd3` points (birds 8 and 9) hold within
            // 0.001 of where they are, every other bird travels hundreds of
            // units in the second.
            let expected = if pref == CHAPTER_PREFS[0] {
                BIRD_MODELS - 2
            } else {
                BIRD_MODELS
            };
            assert_eq!(moved, expected, "pref {pref}: the flock flies");
        }
        assert!(
            load_scene(source.as_ref(), CHAPTER_PREFS[3])
                .animation()
                .birds()
                .is_none()
        );
    }
}
