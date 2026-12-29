//! Parts faded, hidden or lit one by one.

use super::super::types::{ScenePose, Subject};
use super::super::{DepthAttachment, Scene};
use super::order::{BLUE, QUAD_EYE, RED};
use super::{frame_pixels, framing, load, load_quad, quad_at, quad_scene};
use crate::gpu_tests::device_or_skip;
use crate::light::{OmniLight, rig_uniform};
use crate::offscreen::OffscreenTarget;

/// **A CLOTH FOLDED OVER ITSELF SHOWS ITS BACK FOLD THROUGH THE SOFT EDGE OF
/// THE FRONT ONE**: one mesh of two sheets by a translated pass that blends
/// and writes depth, the front one first in the index buffer. Where the front
/// sheet is soft, the back one is solid, so all of it is solid red over the
/// dark clear colour, with one sample and with eight.
///
/// Fails if the solid half is not drawn: half red where the front is soft.
#[test]
fn a_folded_cloth_shows_its_back_through_the_soft_edge() {
    use crate::antialias::{AntiAlias, MsaaLevel};
    use crate::dx9s::draw::tests::{quad, texel_material};
    use crate::mesh::{Blend, BlendFactor};
    const EXTENT: [u32; 2] = [320, 240];
    /// How far the back sheet is behind the front one.
    const BEHIND: f32 = 10.0;
    /// The pixels at each side of the cloth that are not looked at.
    const BORDER: usize = 6;
    let Some(device) = device_or_skip("a folded cloth") else {
        return;
    };
    let (mut desc, mut vertices, mut indices) = quad();
    let front = vertices.clone();
    for vertex in front.as_chunks::<20>().0 {
        let mut vertex = *vertex;
        vertex[4..8].copy_from_slice(&BEHIND.to_le_bytes());
        let u = f32::from_le_bytes([vertex[12], vertex[13], vertex[14], vertex[15]]);
        vertex[12..16].copy_from_slice(&(1.0 - u).to_le_bytes());
        vertices.extend_from_slice(&vertex);
    }
    for index in [4_u16, 5, 6, 6, 5, 7] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    (desc.vertex_count, desc.index_count) = (8, 12);
    // Soft for the first 12 texels of 32, solid after them.
    let texels: Vec<u8> = (0..32)
        .flat_map(|at| [255, 0, 0, if at < 12 { 128 } else { 255 }])
        .collect();
    for mode in [AntiAlias::None, AntiAlias::Msaa(MsaaLevel::X8)] {
        let target = OffscreenTarget::with_depth_aa(&device, EXTENT, mode).expect("a target");
        let depth = DepthAttachment::new(&device).expect("a depth format");
        let mut scene = Scene::new(&device, target.subpass(), depth, framing(), rig_uniform())
            .expect("a scene");
        let part = load(
            &mut scene,
            Subject::Props,
            (desc, &vertices, &indices),
            ([-50.0, 0.0, -50.0], [50.0, BEHIND, 50.0]),
            [0.0; 3],
            None,
        );
        let atlas = scene.upload_atlas(32, 1, &texels).expect("the texture");
        let mut material = texel_material(atlas);
        material.state.blend = Some(Blend {
            src: BlendFactor::SrcAlpha,
            dst: BlendFactor::InvSrcAlpha,
        });
        assert!(scene.set_dx9s(part, vec![material]).expect("prepares"));

        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("the pass begins");
        scene.record(&mut builder, EXTENT).expect("records");
        let rgba = target.finish(builder).expect("read back");
        // The back sheet, farther away, ends a few pixels inside the front
        // one: without that border every pixel of the cloth is solid.
        let rows: Vec<Vec<u8>> = rgba
            .as_chunks::<4>()
            .0
            .chunks(320)
            .map(|row| row.iter().map(|p| p[0]).filter(|&red| red > 20).collect())
            .filter(|row: &Vec<u8>| !row.is_empty())
            .collect();
        assert!(rows.len() > 100, "{mode:?}: {} rows of cloth", rows.len());
        for row in &rows[BORDER..rows.len() - BORDER] {
            assert!(row.len() > 100, "{mode:?}: {} pixels of cloth", row.len());
            let inside = &row[BORDER..row.len() - BORDER];
            assert!(inside.iter().all(|&red| red >= 245), "{mode:?}: {inside:?}");
        }
    }
}

/// The water reflection's fade rule per class: a plant draws anywhere inside
/// its keep radius (no fade), a prop or
/// an agent only unfaded. **Fails if** a fading plant is dropped (the
/// missing foliage) or a fading prop is drawn opaque.
#[test]
fn a_fading_plant_reflects_and_a_fading_prop_does_not() {
    use super::super::types::ReflectClass;
    assert!(ReflectClass::Foliage.reflects_at(0.25));
    assert!(!ReflectClass::Foliage.reflects_at(0.0));
    assert!(!ReflectClass::Props.reflects_at(0.25));
    assert!(ReflectClass::Props.reflects_at(1.0));
    assert!(!ReflectClass::Agents.reflects_at(0.5));
    assert!(ReflectClass::Agents.reflects_at(1.0));
}

/// The mean RGB of the texels the red quad inked (red over blue by 40), and
/// how many.
fn red_mean(pixels: &[u8]) -> ([f32; 3], usize) {
    let mut sum = [0.0_f32; 3];
    let mut n = 0_usize;
    for p in pixels.as_chunks::<4>().0 {
        if i32::from(p[0]) > i32::from(p[2]) + 40 {
            for k in 0..3 {
                sum[k] += f32::from(p[k]);
            }
            n += 1;
        }
    }
    (sum.map(|s| s / n.max(1) as f32), n)
}

/// **a far-faded foliage draw reaches the picture half-faded mid-band**, on
/// each of the three routes the map's plants take: a lone mip 1..4 prop
/// (`set_prop_fade`, the eye 1,500 from its origin, the ramp 1,400..1,600), its
/// placed copy (`load_instance` + `set_prop_fade`), and the instanced grass
/// (`add_instance`, `set_keep_fade` over the last 200 of a 1,600 keep, the card
/// blended as the cluster material is). Each draws darker than the same quad
/// unfaded and is not gone. Fails on the opacity computed and dropped on a
/// route (the draw stays opaque, or vanishes).
#[test]
fn a_far_faded_plant_draws_half_faded_mid_band_on_every_route() {
    for direct in [true, false] {
        far_fade_routes(direct);
    }
}

/// [`a_far_faded_plant_draws_half_faded_mid_band_on_every_route`], recorded
/// direct (the reference) or indirect.
fn far_fade_routes(direct: bool) {
    let Some((target, mut scene)) = quad_scene("far fade routes") else {
        return;
    };
    scene.set_direct_record(direct);
    let extent = [320, 240];
    scene.set_pose(Some(ScenePose {
        eye: QUAD_EYE,
        target: [0.0, 0.0, -40.0],
    }));
    let part = load_quad(&mut scene, Subject::Props, (0.0, 0.0), RED);
    let (full, inked) = red_mean(&frame_pixels(&target, &mut scene, extent));
    assert!(inked > 100, "the quad draws: {inked} texels");
    let check = |what: &str, (mean, n): ([f32; 3], usize)| {
        assert!(n > 100, "{what}: the faded quad is gone ({n} texels)");
        assert!(
            mean[0] < full[0] - 20.0,
            "{what}: not faded, {mean:?} against unfaded {full:?}"
        );
    };

    // A lone mip 1..4 prop.
    assert!(scene.set_keep_radius(part, Some(1_600.0)));
    assert!(scene.set_prop_fade(part, Some(200.0)));
    check(
        "lone prop",
        red_mean(&frame_pixels(&target, &mut scene, extent)),
    );

    // Its placed copy, the original out of the way.
    let (transform, (min, max)) = quad_at(0.0, 0.0);
    let copy = scene
        .load_instance(part, transform, min, max)
        .expect("a copy");
    assert!(scene.set_prop_fade(copy, Some(200.0)));
    assert!(scene.set_hidden(part, true));
    check(
        "placed copy",
        red_mean(&frame_pixels(&target, &mut scene, extent)),
    );
    assert!(scene.set_hidden(copy, true));

    // The instanced grass: a blended card, its keep fade per instance.
    let grass = load_quad(&mut scene, Subject::Props, (0.0, 1.0e5), RED);
    assert!(scene.set_draw_state(
        grass,
        crate::DepthRule {
            write: false,
            ..crate::DepthRule::OPAQUE
        },
        crate::DrawBand::new(10).expect("the cluster band")
    ));
    scene.parts.last_mut().expect("grass").appearance.blend = Some(crate::Blend {
        src: crate::BlendFactor::SrcAlpha,
        dst: crate::BlendFactor::InvSrcAlpha,
    });
    assert!(scene.set_keep_radius(grass, Some(1_600.0)));
    assert!(scene.add_instance(grass, transform, min, max));
    let (unfaded, _) = red_mean(&frame_pixels(&target, &mut scene, extent));
    assert!(scene.set_keep_fade(grass, Some(200.0)));
    let faded = red_mean(&frame_pixels(&target, &mut scene, extent));
    assert!(faded.1 > 100, "grass: the faded card is gone ({})", faded.1);
    assert!(
        faded.0[0] < unfaded[0] - 20.0,
        "grass: not faded, {:?} against unfaded {unfaded:?}",
        faded.0
    );
}

/// **The parts outside the camera prepass are
/// marked** (`Scene::mark_prepass`, flag word bit 512): the prepass draws
/// the opaque casters, so a blended cape is outside it and a body inside;
/// a part that stops casting leaves it at the next mark (the caster lists'
/// rebuild). The shaders then keep a character's outside part off the
/// screen masks (`shadow_sample.glsl` `game_reads_screen_masks`). Fails if no
/// part is marked (the cape). The last assert needs the mark redone after the
/// lists rebuild.
#[test]
fn a_part_outside_the_camera_prepass_is_marked() {
    let Some((_target, mut scene)) = quad_scene("prepass marks") else {
        return;
    };
    let body = load_quad(&mut scene, Subject::Props, (0.0, 0.0), RED);
    let cape = load_quad(&mut scene, Subject::Props, (0.0, 1.0), RED);
    scene.parts.last_mut().expect("cape").appearance.blend = Some(crate::Blend {
        src: crate::BlendFactor::SrcAlpha,
        dst: crate::BlendFactor::InvSrcAlpha,
    });
    let outside = |scene: &Scene, id| scene.part(id).expect("a part").mesh.outside_prepass();
    scene.mark_prepass();
    assert!(!outside(&scene, body), "the body is in the prepass");
    assert!(outside(&scene, cape), "the blended cape is not");
    assert!(scene.set_casts_shadow(body, false));
    scene.mark_prepass();
    assert!(outside(&scene, body), "a part that casts nothing is not");
}

/// A part under opacity 1 is outside the camera prepass (the ground seen
/// through it kept its shape without rain or snow) and still casts into the
/// sun's map; at 1 it is back. The prepass's kept plan is dropped at each
/// crossing, and at no other fade step. **Fails if** the prepass keeps a faded
/// part, its mark is not redone, or the sun's casters lose it.
#[test]
fn a_faded_part_leaves_the_camera_prepass_alone() {
    let Some((_target, mut scene)) = quad_scene("faded prepass") else {
        return;
    };
    let tree = load_quad(&mut scene, Subject::Props, (0.0, 0.0), RED);
    let prepass = |scene: &Scene| scene.shadow_casters_where(|_| true).len();
    let state = |scene: &mut Scene| {
        scene.mark_prepass();
        let part = scene.part(tree).expect("a part");
        let outside = part.mesh.outside_prepass();
        (prepass(scene), outside, scene.shadow_casters().len())
    };
    assert_eq!(state(&mut scene), (1, false, 1));
    let serials = |scene: &Scene| (scene.prepass_serial(), scene.placement_serial());
    let (whole, placed) = serials(&scene);
    assert!(scene.set_opacity(tree, 0.5));
    assert_eq!(state(&mut scene), (0, true, 1), "seen through");
    let (faded, _) = serials(&scene);
    assert_ne!(faded, whole);
    assert!(scene.set_opacity(tree, 0.0));
    assert_eq!(serials(&scene), (faded, placed), "no crossing");
    assert!(scene.set_opacity(tree, 1.0));
    assert_eq!(state(&mut scene), (1, false, 1), "whole again");
    assert_ne!(serials(&scene).0, faded);
    assert_eq!(serials(&scene).1, placed, "the sun's plan is kept");
}

/// **A PART'S LAMPS SWITCH ALONE** -- every part is lit by the map's lamps by
/// default (`part_lamps` `Some(true)`, its lamp word `draw_lights`');
/// `set_part_lamps(part, false)` empties that part's word (`NO_LIGHTS`) and
/// leaves its neighbour's; back on restores it. Fails on a default that drops a
/// lamp, the switch reaching another part, or an inverted flag. Skipped without
/// a device.
#[test]
fn a_parts_lamps_switch_alone() {
    let Some((_target, mut scene)) = quad_scene("part lamps") else {
        return;
    };
    let lamp = [OmniLight {
        position: [0.0, -120.0, -75.0],
        colour: [0.0, 1.0, 0.0],
        intensity: 1.0,
        far: Some(8000.0),
    }];
    let part = load_quad(&mut scene, Subject::Props, (0.0, 0.0), BLUE);
    let other = load_quad(&mut scene, Subject::Props, (100.0, 0.0), BLUE);
    let word = |scene: &Scene, id| {
        let held = scene.part(id).expect("a loaded part");
        super::super::record::part_lights(&lamp, held, held.bounds)
    };
    let lit = super::super::record::draw_lights(&lamp, scene.part(part).expect("loaded").bounds);
    assert_ne!(lit, crate::NO_LIGHTS, "the lamp reaches the quad");
    assert_eq!(scene.part_lamps(part), Some(true), "on by default");
    assert_eq!(word(&scene, part), lit);
    assert!(scene.set_part_lamps(part, false));
    assert_eq!(scene.part_lamps(part), Some(false));
    assert_eq!(word(&scene, part), crate::NO_LIGHTS);
    assert_eq!(
        scene.part_lamps(other),
        Some(true),
        "the neighbour keeps them"
    );
    assert_ne!(word(&scene, other), crate::NO_LIGHTS);
    assert!(scene.set_part_lamps(part, true));
    assert_eq!(word(&scene, part), lit);
}
