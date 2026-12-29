//! A measurement on the archive: what one agent's pose costs, split into
//! the skeleton chunk's parse (`AgentModel::skeleton`, kept per model; a
//! re-parse is measured beside it) and the whole pose; and the retail checks
//! of the kept parse (it poses bit for bit, a link's frame) and of a linked
//! sword's flames (along its blade).
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test --release -p eden-client --lib -- --ignored --nocapture pose_cost
//! ```

#![allow(
    clippy::print_stdout,
    clippy::expect_used,
    clippy::cast_precision_loss,
    reason = "a retail measurement that reports by printing"
)]
#![allow(
    clippy::too_many_lines,
    clippy::integer_division,
    reason = "one linear measurement script; its mid tick halves the ticks"
)]

use super::{AgentKind, AgentModel, Placement};

/// `advance_links` poses each link's parent once for both of its frames:
/// the frame it keeps is still [`AgentScene::child_link_frame`]'s, on every
/// link the retail player skeleton has a point for. Fails when the one point
/// frame loses the link scale or the child's class-flag placement.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
fn a_links_frame_is_the_child_link_frame() {
    use super::{AgentFrame, AgentScene, sequences::DEFAULT_WIELD};
    let Some((source, _archive)) = super::survey::open() else {
        return;
    };
    let player = AgentKind::Player {
        appearance: crate::geometry::PREGAME_APPEARANCE_WORD,
        worn: Vec::new(),
    };
    let frame = |agent_id: u32, scale: f32| AgentFrame {
        agent_id,
        kind: player.clone(),
        placement: Placement {
            position: [10.0, -20.0, 5.0],
            facing: [0.6, 0.8],
            scale,
        },
        state: None,
        wield: DEFAULT_WIELD,
        cape: None,
    };
    let mut scene = AgentScene::default();
    scene.sync(
        |key| AgentModel::load(&source, &key.kind),
        // Twice the height: past `LINK_SCALE_BAND`, a link scale of 1.2.
        &[frame(1, 2.0), frame(2, 1.0)],
    );
    let mut checked = 0;
    for link in 0..super::link::LINK_POINTS.len() {
        scene.set_link(2, 1, link);
        scene.advance(0.016);
        let flags = scene
            .model(scene.agents[&2].model)
            .map_or(0, AgentModel::skeleton_class_flags);
        let kept = scene.agents[&2].link.as_ref().and_then(|l| l.frame);
        assert_eq!(kept, scene.child_link_frame(1, link, flags), "link {link}");
        if kept.is_some() {
            checked += 1;
        }
    }
    assert!(checked > 0, "no link point on the player skeleton");
    println!("link frames: {checked} links checked");
}

/// A linked Dragon Sword's flames run along its blade. The
/// clouds spawn at points on the blade's `+Y` with a base velocity of `(0,
/// 30..50, 0)` in their space, unrotated, so the sprites line up with the
/// emitters' `+Y` in world. Prints, then asserts the spread's main axis within
/// 20° of the blade, and that every cloud's texture slot clamps U and V.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
#[allow(clippy::many_single_char_names, reason = "vector components")]
fn a_linked_swords_flames_run_along_its_blade() {
    use super::{AgentFrame, AgentScene, sequences::DEFAULT_WIELD};
    const SWORD: u32 = 350_071;
    let Some((source, _archive)) = super::survey::open() else {
        return;
    };
    let frame = |agent_id: u32, kind: AgentKind| AgentFrame {
        agent_id,
        kind,
        placement: Placement {
            position: [10.0, -20.0, 5.0],
            facing: [0.6, 0.8],
            scale: 1.0,
        },
        state: None,
        wield: DEFAULT_WIELD,
        cape: None,
    };
    let player = AgentKind::Player {
        appearance: crate::geometry::PREGAME_APPEARANCE_WORD,
        worn: Vec::new(),
    };
    let sword = AgentKind::Npc {
        model_file_id: SWORD,
    };
    let mut scene = AgentScene::default();
    scene.sync(
        |key| AgentModel::load(&source, &key.kind),
        &[frame(1, player), frame(2, sword)],
    );
    scene.set_link(2, 1, super::link::LINK_1);
    for _ in 0..90 {
        scene.advance(1.0 / 60.0);
    }
    let held = &scene.agents[&2];
    let model = scene.model(held.model).expect("the sword");
    let blade = |space: &[[f32; 4]; 3], local: [f32; 3]| -> [f32; 3] {
        let v = space.map(|r| r[0] * local[0] + r[1] * local[1] + r[2] * local[2]);
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
            .sqrt()
            .max(f32::MIN_POSITIVE);
        v.map(|c| c / n)
    };
    if let Some(pose) = scene.link_pose(2) {
        for (part, palette) in pose.palettes.iter().enumerate() {
            let axes: Vec<[f32; 3]> = palette.iter().map(|m| blade(m, [0.0, 1.0, 0.0])).collect();
            println!("sword part {part}: palette +Y axes {axes:?}");
        }
    }
    // Every flame cloud's texture clamps both axes (layer
    // texFlags 0x1C2), so a triangle sprite's oversized corners
    // (texcoords -1..1.5) sample the clear edge instead of a repeat.
    for (i, cloud) in model.clouds().iter().enumerate() {
        let program = cloud.look.stages.get(false).expect("a cloud program");
        let slot = program.slot_addresses()[0];
        assert!(slot.clamp_u && slot.clamp_v, "cloud {i}: {slot:?}");
    }
    let mut checked = 0;
    for draw in scene.cloud_draws(2) {
        let space = held
            .clouds
            .space(draw.cloud)
            .expect("a linked item's cloud keeps its space");
        let axis = blade(&space, [0.0, 1.0, 0.0]);
        let n = draw.sprites.len();
        if n < 8 {
            continue;
        }
        #[allow(clippy::cast_precision_loss, reason = "a sprite count")]
        let count = n as f32;
        let mean = draw.sprites.iter().fold([0.0_f32; 3], |m, s| {
            [
                m[0] + s.centre[0] / count,
                m[1] + s.centre[1] / count,
                m[2] + s.centre[2] / count,
            ]
        });
        // The spread's main axis: power iteration on the covariance.
        let mut dir = [0.3_f32, 0.5, 0.8];
        for _ in 0..32 {
            let mut next = [0.0_f32; 3];
            for s in &draw.sprites {
                let d = [
                    s.centre[0] - mean[0],
                    s.centre[1] - mean[1],
                    s.centre[2] - mean[2],
                ];
                let k = d[0] * dir[0] + d[1] * dir[1] + d[2] * dir[2];
                for (o, c) in next.iter_mut().zip(d) {
                    *o += k * c;
                }
            }
            let len = (next[0] * next[0] + next[1] * next[1] + next[2] * next[2])
                .sqrt()
                .max(f32::MIN_POSITIVE);
            dir = next.map(|c| c / len);
        }
        let cos = (dir[0] * axis[0] + dir[1] * axis[1] + dir[2] * axis[2]).abs();
        let degrees = cos.min(1.0).acos().to_degrees();
        // The space's row-0 length (the sprite scale), the sprite sizes and the
        // spread across the blade.
        let row0 = space[0][..3].iter().map(|c| c * c).sum::<f32>().sqrt();
        let (lo, hi) = draw
            .sprites
            .iter()
            .fold((f32::MAX, 0.0_f32), |(lo, hi), s| {
                (lo.min(s.size), hi.max(s.size))
            });
        let across = draw
            .sprites
            .iter()
            .map(|s| {
                let d = [0, 1, 2].map(|i| s.centre[i] - mean[i]);
                let a = d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
                let p = [0, 1, 2].map(|i| d[i] - a * axis[i]);
                (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]) / count
            })
            .sum::<f32>()
            .sqrt();
        println!(
            "sword cloud {} of {}: {n} sprites, spread axis {dir:?}, blade +Y {axis:?}, \
             {degrees:.1} deg; row 0 {row0:.3}, size {lo:.2}..{hi:.2}, across rms {across:.2}",
            draw.cloud,
            model.clouds().len()
        );
        assert!(
            degrees < 20.0,
            "cloud {} leaves the blade at {degrees:.1} deg",
            draw.cloud
        );
        checked += 1;
    }
    assert!(checked > 0, "no cloud with sprites");
}
