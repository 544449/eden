//! The bindless path draws the same picture as the direct-record reference.
//!
//! One scene, drawn twice through one [`MeshPass`]: [`MeshPass::record_bindless`]
//! with [`MeshPass::set_direct_record`] (caller order, one `draw_indexed` per
//! draw) and without (packed, indirect). Twelve non-overlapping quads (so draw
//! order cannot change a pixel): six atlases of distinct colours, two vertex
//! layouts (so two arenas and two pipelines), alpha-tested draws, an untextured
//! one and a blended one last. The frames must be byte-identical.
//!
//! **Fails when** a texture index is off by one (every textured quad takes its
//! neighbour's colour), `firstInstance` is not the draw's slot (quads land at
//! another draw's transform), a base vertex or first index is wrong (quads draw
//! another mesh's geometry), or the alpha test or flags are read from the wrong
//! field.

#![allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::indexing_slicing
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::{
    AlphaTest, Blend, BlendFactor, MeshDraw, MeshPass, OffscreenTarget, Transform, camera,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [256, 192];

/// A quad `side` units, in the x / -z plane, with or without a texcoord.
fn quad(side: f32, textured: bool) -> (eden_assets::model::MeshDesc, Vec<u8>, Vec<u8>) {
    let corners: [([f32; 3], [f32; 2]); 4] = [
        ([0.0, 0.0, 0.0], [0.0, 1.0]),
        ([side, 0.0, 0.0], [1.0, 1.0]),
        ([0.0, 0.0, -side], [0.0, 0.0]),
        ([side, 0.0, -side], [1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, uv) in corners {
        for value in position.into_iter().chain([0.0, -1.0, 0.0]) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        if textured {
            for value in uv {
                vertices.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    let indices = [0_u16, 1, 2, 2, 1, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let desc = eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: if textured {
            std::num::NonZeroU16::new(24)
        } else {
            None
        },
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(if textured { 32 } else { 24 }).expect("stride"),
            6,
        )
    };
    (desc, vertices, indices)
}

#[test]
#[allow(clippy::too_many_lines, reason = "one A/B scene, set up step by step")]
fn the_bindless_path_draws_the_same_picture_as_the_direct_record() {
    let Some(device) = device_or_skip("the bindless mesh path") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("target");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("pass");

    // Five textured meshes of different sizes and one untextured: the
    // textured ones share an arena, the untextured one gets its own.
    let meshes: Vec<_> = (0..6)
        .map(|i| {
            let (desc, v, ix) = quad(8.0 + i as f32, i != 5);
            pass.upload_mesh(desc, &v, &ix).expect("mesh")
        })
        .collect();
    let atlases: Vec<_> = (0..6_u8)
        .map(|i| {
            // Alpha 0x60 on atlas 0, so the alpha-tested draws that name it
            // discard, and 0xFF elsewhere.
            let alpha = if i == 0 { 0x60 } else { 0xFF };
            pass.upload_atlas_now(1, 1, &[40 * i, 255 - 40 * i, 90 + 20 * i, alpha])
                .expect("atlas")
        })
        .collect();

    let draws: Vec<MeshDraw<'_>> = (0..12)
        .map(|i| {
            let (x, z) = ((i % 4) as f32 * 20.0, (i / 4) as f32 * 20.0);
            let mesh = &meshes[i % meshes.len()];
            MeshDraw {
                cull: eden_render::FaceCull::None,
                mesh,
                transform: Transform::from_rows([
                    [1.0, 0.0, 0.0, x],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, -z],
                ]),
                base_colour: [0.2 + 0.05 * i as f32, 0.9, 0.3],
                atlas: Some(atlases[(i * 5) % atlases.len()]),
                blend: (i == 11).then_some(Blend {
                    src: BlendFactor::SrcAlpha,
                    dst: BlendFactor::InvSrcAlpha,
                }),
                alpha_test: (i % 3 == 0).then_some(AlphaTest {
                    greater_equal: true,
                    reference: 0.5,
                }),
                palette: None,
                stages: None,
                depth: eden_render::DepthRule::OPAQUE,
                band: eden_render::DrawBand::OPAQUE,
                pass: 0,
                alpha: eden_render::DrawAlpha::FULL,
                lights: eden_render::NO_LIGHTS,
            }
        })
        .collect();

    let view = camera::frame_bounding_box(
        [0.0, 0.0, -60.0],
        [80.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        std::f32::consts::FRAC_PI_4,
        EXTENT[0] as f32 / EXTENT[1] as f32,
    )
    .expect("framing");

    let shoot = |pass: &mut MeshPass, bindless: bool| -> Vec<u8> {
        let mut builder = target.begin_command_buffer().expect("builder");
        target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
        pass.set_direct_record(!bindless);
        pass.record_bindless(&mut builder, EXTENT, &view, &draws)
            .expect("bindless record");
        pass.set_direct_record(false);
        target.finish(builder).expect("finish")
    };

    let direct = shoot(&mut pass, false);
    let bindless = shoot(&mut pass, true);
    let stats = pass.last_stats();

    let clear: [u8; 3] = std::array::from_fn(|c| (CLEAR_COLOUR[c] * 255.0).round() as u8);
    let (direct_px, _) = direct.as_chunks::<4>();
    let (bindless_px, _) = bindless.as_chunks::<4>();
    let covered = direct_px.iter().filter(|t| t[..3] != clear).count();
    assert!(
        covered > 2_000,
        "the direct frame drew only {covered} pixels"
    );
    let differing = direct_px
        .iter()
        .zip(bindless_px)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "{differing} pixels differ between the direct and indirect frames"
    );
    // Twelve draws, two vertex layouts and a blended draw: fewer commands
    // than draws.
    assert_eq!(stats.recorded, 12);
    assert!(
        stats.commands < 12,
        "{} indirect calls for 12 draws",
        stats.commands
    );
}

/// A scene over the texture capacity splits into
/// several arrays: twelve quads, each its own atlas, drawn with the arrays
/// capped at four textures (the white texel and three atlases, so four
/// arrays) must equal the uncapped frame byte for byte. **Fails if** a draw
/// indexes another array's slot (a quad takes a wrong colour), a run binds
/// the wrong array, or the split refuses or falls back.
#[test]
fn a_scene_over_the_texture_capacity_splits_into_several_arrays() {
    let Some(device) = device_or_skip("the bindless mesh path") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("target");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("pass");
    let meshes: Vec<_> = (0..3)
        .map(|i| {
            let (desc, v, ix) = quad(8.0 + i as f32, true);
            pass.upload_mesh(desc, &v, &ix).expect("mesh")
        })
        .collect();
    let atlases: Vec<_> = (0..12_u8)
        .map(|i| {
            pass.upload_atlas_now(1, 1, &[20 * i, 255 - 20 * i, 30 + 15 * i, 0xFF])
                .expect("atlas")
        })
        .collect();
    let draws: Vec<MeshDraw<'_>> = (0..12)
        .map(|i| MeshDraw {
            cull: eden_render::FaceCull::None,
            mesh: &meshes[i % meshes.len()],
            transform: Transform::from_rows([
                [1.0, 0.0, 0.0, (i % 4) as f32 * 20.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, -((i / 4) as f32 * 20.0)],
            ]),
            base_colour: [1.0, 1.0, 1.0],
            atlas: Some(atlases[(i * 7) % atlases.len()]),
            blend: None,
            alpha_test: None,
            palette: None,
            stages: None,
            depth: eden_render::DepthRule::OPAQUE,
            band: eden_render::DrawBand::OPAQUE,
            pass: 0,
            alpha: eden_render::DrawAlpha::FULL,
            lights: eden_render::NO_LIGHTS,
        })
        .collect();
    let view = camera::frame_bounding_box(
        [0.0, 0.0, -60.0],
        [80.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        std::f32::consts::FRAC_PI_4,
        EXTENT[0] as f32 / EXTENT[1] as f32,
    )
    .expect("framing");
    let mut shoot = |capacity: Option<u32>| {
        pass.set_texture_capacity(capacity);
        let mut builder = target.begin_command_buffer().expect("builder");
        target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
        pass.record_bindless(&mut builder, EXTENT, &view, &draws)
            .expect("bindless record");
        (
            target.finish(builder).expect("finish"),
            pass.last_stats().textures,
        )
    };
    let (whole, whole_textures) = shoot(None);
    let (split, split_textures) = shoot(Some(4));
    assert_eq!(whole_textures, 13, "one array: the white texel and 12");
    assert_eq!(split_textures, 16, "four arrays of the white texel and 3");
    let clear: [u8; 3] = std::array::from_fn(|c| (CLEAR_COLOUR[c] * 255.0).round() as u8);
    let (whole_px, _) = whole.as_chunks::<4>();
    let (split_px, _) = split.as_chunks::<4>();
    let covered = whole_px.iter().filter(|t| t[..3] != clear).count();
    assert!(covered > 2_000, "the frame drew only {covered} pixels");
    let differing = whole_px
        .iter()
        .zip(split_px)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "{differing} pixels differ between one texture array and four"
    );
}
