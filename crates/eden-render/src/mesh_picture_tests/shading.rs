//! Light, fog and haze on a drawn mesh.

use super::{
    EXTENT, FOV, GAME_UP, VIEW_AXIS, box_mesh, depth_target_and_pass, measure, opaque_draw, render,
    upload,
};
use crate::camera::frame_bounding_box;
use crate::gpu_tests::{device_or_skip, write_bmp};
use crate::light::{
    CLEAR_COLOUR, DIAGNOSTIC_AMBIENT, OmniLight, PART_COLOURS, brightest_shaded,
    rig_uniform_from_scene_with_omni,
};
use crate::mesh::{MeshDraw, MeshPass};
use crate::offscreen::OffscreenTarget;

/// **THE OMNI PATH, ON A REAL DEVICE, WITH ITS OWN CONTROL.**
///
/// Every model light in the retail archive is omni — 47 of 47, measured by
/// `eden-assets`' `tests/real_model_lights.rs` — so this path is not a
/// generalisation of the directional one, it is *the* one that lights a game
/// scene. It is also the only new arithmetic in `mesh.frag`, and a uniform
/// block that grew from 80 to 320 bytes is exactly the change that can bind
/// wrong and still produce a plausible picture.
///
/// **The control is what makes this a measurement.** A test that only showed
/// "the frame got brighter when I added a light" cannot distinguish the omni
/// term from a mis-sized UBO shifting the *ambient* into a brighter slot. So
/// the same light is rendered twice more: once inside its cutoff and once
/// with its cutoff pulled below the distance to the geometry. The gated one
/// must come back **byte-identical to the no-omni frame** — which no UBO
/// mishap would produce, because a mis-bound block does not know about the
/// client's hard cutoff.
///
/// Fails if the omni loop is dead (no brightening), if the block is bound at
/// the wrong offsets (the gated frame stops matching), if the hard cutoff
/// becomes a fade (the gated frame brightens), or if the ambient floor stops
/// being unconditional (a black pixel appears).
#[test]
fn an_omni_light_brightens_the_frame_and_its_cutoff_switches_it_off() {
    let Some(device) = device_or_skip("the mesh omni light path") else {
        return;
    };

    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let camera = frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("framing");

    // On the camera's side of the box, so the lit faces are the visible ones.
    // The box spans y in [-25, 25], so this sits 35 units clear of its near
    // face and every distance below is comfortably finite.
    //
    // `+60`, not `-60`: this coordinate is CAMERA-RELATIVE, and `VIEW_AXIS` is
    // `+Y`. At `-60` the light sits behind the box and lights the faces the
    // camera cannot see, so the first assertion fails for a real reason — the
    // frame genuinely does not brighten.
    let position = [0.0, 60.0, -75.0];

    // `far = 3200` puts the reference distance at 3200/32 = 100, which is
    // beyond every surface in this fixture, so the near clamp holds the
    // attenuation at exactly 1.0 and the term is `colour * max(N.L, 0)`. That
    // is deliberate: it isolates the light from the falloff curve, which
    // `light.rs` tests separately in arithmetic where the numbers are exact.
    let lit = OmniLight {
        position,
        colour: [1.0, 1.0, 1.0],
        intensity: 1.0,
        far: Some(3200.0),
    };
    // The control: same light, same position, cutoff pulled to 1.0. Every
    // surface is more than 1.0 away, so the client's hard cutoff gates the
    // whole term to zero.
    let gated = OmniLight {
        far: Some(1.0),
        ..lit
    };

    let frame = |omni: &[OmniLight]| {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let rig = rig_uniform_from_scene_with_omni(&[], omni, DIAGNOSTIC_AMBIENT);
        let mut pass =
            MeshPass::with_rig(&device, target.subpass(), rig).expect("the mesh pass builds");
        let (vertices, indices) = box_mesh(min, max);
        let mesh = upload(&pass, &vertices, &indices, true);
        render(
            &target,
            &mut pass,
            &camera,
            &[opaque_draw(&mesh, PART_COLOURS[0])],
        )
    };

    let without = frame(&[]);
    let with = frame(&[lit]);
    let beyond = frame(&[gated]);

    let ink_without = measure(&without, EXTENT);
    let ink_with = measure(&with, EXTENT);
    let path = write_bmp(&with, EXTENT, "mesh-omni");
    println!(
        "omni: without {:?}\n      with    {:?}\n      -> {}",
        ink_without,
        ink_with,
        path.display()
    );

    // 1. The light must actually light something.
    assert!(
        ink_with.max_luminance > ink_without.max_luminance,
        "an omni light inside its cutoff did not brighten the frame ({} -> \
         {}), so the omni loop is dead or its count never reached the shader",
        ink_without.max_luminance,
        ink_with.max_luminance
    );

    // 2. THE CONTROL. Beyond the cutoff the client contributes exactly
    //    nothing, so the frame must be identical -- not merely similar.
    assert_eq!(
        beyond, without,
        "a light beyond its cutoff changed the picture; the cutoff gate is a \
         fade, or the uniform block is bound at the wrong offsets"
    );

    // 3. The floor stays unconditional: adding lights may not create a black
    //    pixel, and removing them may not either.
    for (name, pixels) in [("without", &without), ("with", &with)] {
        let ink = measure(pixels, EXTENT);
        assert!(
            ink.min_luminance > 0,
            "{name}: a drawn pixel is fully black, so the ambient floor is no \
             longer unconditional"
        );
    }
}

/// **A fully fogged blended pass fogs toward its row's identity colour**,
/// recorded direct and indirect.
///
/// The haze is on and `f = 0` everywhere. Control: the opaque box is the haze
/// colour. Then an additive (row 3, BLACK) and a modulate (row 13, WHITE) box
/// must leave the cleared frame unchanged; mod2x (row 14, 127-grey) within 1.
///
/// Fails on every draw fogging to the map haze (the additive box adds haze, the
/// modulate box tints the frame), the word not reaching one path, or the
/// control not fogging.
#[test]
fn a_fully_fogged_blended_pass_leaves_the_frame_unchanged() {
    use crate::mesh::{Blend, BlendFactor as F, DepthFunc, DepthRule, DrawBand};
    let Some(device) = device_or_skip("the mesh per-row fog colour") else {
        return;
    };
    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let camera = frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("framing");
    let haze = [0.8, 0.6, 0.4];
    let blended = DepthRule {
        test: true,
        write: false,
        func: DepthFunc::LessOrEqual,
    };
    let band = DrawBand::new(4).expect("a stored band");

    for direct in [true, false] {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
        pass.set_direct_record(direct);
        pass.set_fog([0.0; 4], [haze[0], haze[1], haze[2], 0.0])
            .expect("set the fog");
        let (vertices, indices) = box_mesh(min, max);
        let mesh = upload(&pass, &vertices, &indices, true);
        let mut frame = |blend: Option<Blend>| {
            let draw = MeshDraw {
                blend,
                depth: if blend.is_some() {
                    blended
                } else {
                    crate::DepthRule::OPAQUE
                },
                band: if blend.is_some() {
                    band
                } else {
                    crate::DrawBand::OPAQUE
                },
                ..opaque_draw(&mesh, PART_COLOURS[0])
            };
            let mut builder = target
                .begin_command_buffer()
                .expect("begin the command buffer");
            target
                .begin(&mut builder, CLEAR_COLOUR)
                .expect("begin the render pass");
            pass.record_bindless(&mut builder, target.extent(), &camera, &[draw])
                .expect("record the mesh draw");
            target.finish(builder).expect("submit and read back")
        };
        let pair = |src, dst| Some(Blend { src, dst });

        let opaque = frame(None);
        let clear = crate::gpu_tests::texel(&opaque, EXTENT, 0, 0);
        let centre = crate::gpu_tests::texel(&opaque, EXTENT, EXTENT[0] / 2, EXTENT[1] / 2);
        let want = haze.map(|c| (c * 255.0).round() as u8);
        for channel in 0..3 {
            assert!(
                centre[channel].abs_diff(want[channel]) <= 1,
                "direct {direct}: the control box is {centre:?}, not the haze {want:?}"
            );
        }
        for (row, blend) in [
            (3, pair(F::One, F::One)),
            (13, pair(F::DestColour, F::Zero)),
        ] {
            let pixels = frame(blend);
            let changed = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3] != clear[..3])
                .count();
            assert_eq!(
                changed, 0,
                "direct {direct}: row {row} changed {changed} pixels"
            );
        }
        let grey = frame(pair(F::DestColour, F::SrcColour));
        assert!(
            grey.as_chunks::<4>()
                .0
                .iter()
                .all(|p| (0..3).all(|c| p[c].abs_diff(clear[c]) <= 1)),
            "direct {direct}: row 14 moved the frame by more than 1"
        );
    }
}

/// **An unhazed part keeps its colour under a full haze**, recorded direct
/// and indirect (`Scene::set_unhazed`, for a material carrying flag `0x100`,
/// which the client does not haze). With `f = 0` everywhere the hazed box is
/// the haze; the unhazed box draws exactly as it does with no haze set.
///
/// Fails on the word not reaching one path (`FogTarget::draw_word`), or
/// `mesh.frag` fogging regardless of it.
#[test]
fn an_unhazed_part_keeps_its_colour_under_full_haze() {
    let Some(device) = device_or_skip("the mesh unhazed part") else {
        return;
    };
    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let camera = frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("framing");
    let haze = [0.8, 0.6, 0.4];
    for direct in [true, false] {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
        pass.set_direct_record(direct);
        let (vertices, indices) = box_mesh(min, max);
        let mut mesh = upload(&pass, &vertices, &indices, true);
        let frame = |pass: &mut MeshPass, mesh: &crate::mesh::GpuMesh| {
            let draw = opaque_draw(mesh, PART_COLOURS[0]);
            let mut builder = target
                .begin_command_buffer()
                .expect("begin the command buffer");
            target
                .begin(&mut builder, CLEAR_COLOUR)
                .expect("begin the render pass");
            pass.record_bindless(&mut builder, target.extent(), &camera, &[draw])
                .expect("record the mesh draw");
            target.finish(builder).expect("submit and read back")
        };
        let clear_sky = frame(&mut pass, &mesh);
        pass.set_fog([0.0; 4], [haze[0], haze[1], haze[2], 0.0])
            .expect("set the fog");
        let hazed = frame(&mut pass, &mesh);
        mesh.set_unhazed(true);
        let unhazed = frame(&mut pass, &mesh);
        let centre = |p: &[u8]| crate::gpu_tests::texel(p, EXTENT, EXTENT[0] / 2, EXTENT[1] / 2);
        let want = haze.map(|c| (c * 255.0).round() as u8);
        for channel in 0..3 {
            assert!(
                centre(&hazed)[channel].abs_diff(want[channel]) <= 1,
                "direct {direct}: the hazed box is {:?}, not the haze {want:?}",
                centre(&hazed)
            );
        }
        assert_eq!(
            unhazed, clear_sky,
            "direct {direct}: the unhazed box under full haze is not the box with no haze"
        );
    }
}

/// The `normal_offset: None` path draws at **flat full colour, a fixed shade
/// of 1.0**.
///
/// **Flat is correct for this path.** It does not reproduce the
/// *drew-but-unshaded* state, because the fallback is flat **at a shade no
/// lit surface can reach** — the rig's own maximum is `ambient + 0.505` ≈
/// `0.755` of the base colour — so it is distinguishable by **brightness**
/// rather than by variance, and a viewer cannot mistake it for real shading.
///
/// Fails on a fallback that shades the aliased position attribute as if it were
/// a normal (which would produce plausible-looking but meaningless shading); a
/// fallback to black; a part silently skipped; or any lit path that can reach
/// full colour, which would collapse the distinction this relies on.
#[test]
fn a_geoset_with_no_normal_draws_at_flat_full_colour() {
    let Some(device) = device_or_skip("the mesh absent-normal path") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);

    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let (vertices, indices) = box_mesh(min, max);
    let mesh = upload(&pass, &vertices, &indices, false);
    assert!(!mesh.has_normal());

    // A diagonal eye axis, so more than one face is visible. It is not needed
    // for the flatness claim -- the fallback is flat from every angle -- but
    // it makes the test discriminating: a fallback that DID shade would vary
    // here, and would not on a square-on view.
    let diagonal = [
        core::f32::consts::FRAC_1_SQRT_2,
        -core::f32::consts::FRAC_1_SQRT_2,
        0.0,
    ];
    let camera = frame_bounding_box(min, max, GAME_UP, diagonal, FOV, 1.0).expect("framing");
    let base = PART_COLOURS[0];
    let pixels = render(&target, &mut pass, &camera, &[opaque_draw(&mesh, base)]);
    let ink = measure(&pixels, EXTENT);
    println!("no-normal fallback: {ink:?}");

    assert!(ink.inked > 0, "a geoset with no normal drew nothing");
    assert_eq!(
        ink.distinct_luminance, 1,
        "the fallback must be FLAT: {} distinct luminances means it is shading \
         something, and the only thing available to shade with is the aliased \
         POSITION attribute",
        ink.distinct_luminance
    );

    // Full colour: brighter than the lit path's own maximum, which is what
    // makes it unmistakable rather than merely different.
    let full: u16 = base
        .iter()
        .map(|c| u16::from((c * 255.0) as u8))
        .sum::<u16>();
    let brightest_lit: u16 = brightest_shaded(base, DIAGNOSTIC_AMBIENT)
        .iter()
        .map(|c| u16::from((c * 255.0) as u8))
        .sum::<u16>();
    assert!(
        i32::from(ink.max_luminance) >= i32::from(full) - 3,
        "the fallback rendered at {} against a full-colour {full}",
        ink.max_luminance
    );
    assert!(
        ink.min_luminance > brightest_lit,
        "the fallback ({}) must be brighter than ANYTHING the lit path can \
         produce ({brightest_lit}), or the two are not distinguishable in the \
         picture",
        ink.min_luminance
    );
}
