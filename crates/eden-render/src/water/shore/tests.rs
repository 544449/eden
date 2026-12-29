// Test scaffolding: small pixel-index arithmetic and exact compares against
// literals this file supplies.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing
)]

//! The shore pass's tests. The GPU half needs `EDEN_REQUIRE_VULKAN=1` to fail
//! rather than skip; see `crate::gpu_tests`.

use vulkano::pipeline::graphics::{
    color_blend::{BlendFactor, BlendOp},
    depth_stencil::CompareOp,
    rasterization::{CullMode, FrontFace},
};

use super::{
    PUSH_FLOATS, ShoreDraw, ShoreFrame, ShoreTexture, ShoreUpload, VERTEX_STRIDE, validate,
};
use crate::{
    camera::camera,
    device::RenderDevice,
    error::RenderError,
    gpu_tests::device_or_skip,
    offscreen::OffscreenTarget,
    water::disc::{PlanePlacement, build_water_disc},
    water::{WaterFrame, WaterPass, WaterShading},
};

const EXTENT: [u32; 2] = [128, 128];
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const WHITE: [u8; 4] = [255, 255, 255, 255];
/// Land-edge alpha 0x80, white: `(0x80 << 24) | 0xFFFFFF`.
const COLOUR: u32 = 0x80FF_FFFF;

/// One flat quad, 4000 units across, at `z`, as ribbon bytes.
fn quad_bytes(z: f32) -> Vec<u8> {
    quad_bytes_at_v(z, 0.0)
}

/// [`quad_bytes`] with every vertex at texture `v`.
fn quad_bytes_at_v(z: f32, v: f32) -> Vec<u8> {
    let corners = [
        [-2000.0, -2000.0],
        [2000.0, -2000.0],
        [2000.0, 2000.0],
        [-2000.0, 2000.0],
    ];
    let mut out = Vec::new();
    for [x, y] in corners {
        for f in [x, y, z] {
            out.extend_from_slice(&f32::to_le_bytes(f));
        }
        out.extend_from_slice(&COLOUR.to_le_bytes());
        out.extend_from_slice(&0.0_f32.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Wound as the client's ribbons are: the face up, `-Z`.
const QUAD_INDICES: [u16; 6] = [0, 2, 1, 0, 3, 2];

fn still_draw() -> [ShoreDraw; 1] {
    [ShoreDraw {
        first_index: 0,
        index_count: 6,
        vertex_offset: 0,
        texture: 0,
        period: 0.0,
    }]
}

#[test]
fn the_push_block_carries_the_ride_clamped_to_the_sea_at_or_below_zero() {
    let frame = ShoreFrame {
        view_proj: [[1.0; 4]; 4],
        camera: [2.0, 3.0, 4.0],
        sea_level: -261.0,
        time: 5.0,
    };
    let push = frame.push(10.0);
    assert_eq!(push.len(), PUSH_FLOATS);
    const { assert!(PUSH_FLOATS * 4 <= 128) };
    assert_eq!(&push[16..20], &[2.0, 3.0, 4.0, -261.0]);
    assert_eq!(&push[20..24], &[5.0, 10.0, 0.0, 0.0]);
    let below = ShoreFrame {
        sea_level: 40.0,
        ..frame
    };
    assert_eq!(below.push(0.0)[19], 0.0, "min(seaLevel, 0)");
}

#[test]
fn the_shading_block_appends_the_ambient_share_and_the_shadow_strength() {
    let block = super::shading_block(
        [0.9, 0.8, 0.7],
        [0.3, 0.2, 0.1],
        [1.0, 2.0, 3.0, 4.0],
        [5.0, 6.0, 7.0, 8.0],
    );
    assert_eq!(block.len(), super::SHADING_FLOATS);
    // `shore.vert` / `shore.frag` `Shading`: tint, fog_params, fog_colour, ambient.
    assert_eq!(&block[0..4], &[0.9, 0.8, 0.7, 0.0]);
    assert_eq!(&block[4..8], &[1.0, 2.0, 3.0, 4.0]);
    assert_eq!(&block[8..12], &[5.0, 6.0, 7.0, 8.0]);
    assert_eq!(
        &block[12..16],
        &[0.3, 0.2, 0.1, super::FOAM_SHADOW_STRENGTH]
    );
}

#[test]
fn an_index_past_the_vertices_or_a_missing_texture_is_refused() {
    let bytes = quad_bytes(-1.0);
    let textures = [ShoreTexture {
        width: 1,
        height: 1,
        rgba: &WHITE,
        blocks: None,
    }];
    let mut draws = still_draw();
    draws[0].vertex_offset = 1;
    let upload = ShoreUpload {
        vertices: &bytes,
        indices: &QUAD_INDICES,
        draws: &draws,
        textures: &textures,
        tint: [1.0; 3],
        ambient: [0.0; 3],
    };
    assert!(matches!(
        validate(&upload),
        Err(RenderError::MeshIndexOutOfRange { index: 4, .. })
    ));
    let draws = still_draw();
    let no_texture = ShoreUpload {
        draws: &draws,
        textures: &[],
        ..upload
    };
    assert!(validate(&no_texture).is_err());
    let ok = ShoreUpload {
        draws: &draws,
        ..upload
    };
    assert!(validate(&ok).is_ok());
    assert_eq!(bytes.len(), 4 * VERTEX_STRIDE as usize);
}

fn frame() -> WaterFrame {
    // High, tilted eye over the origin; up is -Z.
    let eye = [0.0, -600.0, -1200.0];
    let look = [-eye[0], -eye[1], -eye[2]];
    let cam = camera([0.0; 3], look, [0.0, 0.0, -1.0], 1.0, 1.0, 1.0, 100_000.0).expect("a camera");
    WaterFrame {
        view_proj: cam.view_projection().cols,
        camera: eye,
        plane_z: 0.0,
        flow: [1.0, 0.0],
        time: 0.0,
        pattern_scroll_speed: 0.0,
        pattern_uv_scale: 1.0,
        fresnel_const: 1.0,
        perturb_uv_scale: 0.0,
        perturb_scroll_speed: 0.0,
        bump_env_scale: 0.0,
        technique: 3.0,
        noise_frame: None,
    }
}

/// Water disc, optionally with the quad ribbon on it; returns the centre texel.
fn render(device: &RenderDevice, with_shore: bool) -> [u8; 4] {
    let white = ShoreTexture {
        width: 1,
        height: 1,
        rgba: &WHITE,
        blocks: None,
    };
    render_foam(device, with_shore.then_some((0.0, 0.0, white)))
}

/// [`render`] with the ribbon at texture `v`, of `period` seconds, under
/// `texture`, at `t = 0`.
fn render_foam(device: &RenderDevice, shore: Option<(f32, f32, ShoreTexture<'_>)>) -> [u8; 4] {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let placement = PlanePlacement::game_water(0.0).expect("a plane");
    let disc = build_water_disc(1000.0, &placement).expect("a disc");
    let mut pass = WaterPass::new(device, target.subpass(), disc.desc()).expect("water pass");
    pass.set_pattern(1, 1, &[0, 0, 255, 255]).expect("pattern");
    pass.set_shading(WaterShading::new(
        [0.0, 0.0, 1.0, 0.6],
        [1.0, 1.0, 1.0, 0.5],
    ))
    .expect("shading");
    if let Some((v, period, texture)) = shore {
        let bytes = quad_bytes_at_v(-1.0, v);
        let mut draws = still_draw();
        draws[0].period = period;
        let textures = [texture];
        pass.set_shore(Some(&ShoreUpload {
            vertices: &bytes,
            indices: &QUAD_INDICES,
            draws: &draws,
            textures: &textures,
            tint: [1.0; 3],
            ambient: [0.0; 3],
        }))
        .expect("the shore uploads");
    }
    let mesh = pass
        .upload(disc.vertices(), disc.indices())
        .expect("upload");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin");
    pass.draw(&mut builder, EXTENT, &mesh, &frame())
        .expect("draw");
    // The shore is its own band-6 splice (`world_order`).
    pass.draw_shore(&mut builder, EXTENT, &frame())
        .expect("draw the shore");
    let pixels = target.finish(builder).expect("read back");
    let i = (((EXTENT[1] / 2) * EXTENT[0] + EXTENT[0] / 2) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn the_pipeline_is_row_7_culled_ccw_and_the_light_outlives_the_fog() {
    let Some(device) = device_or_skip("inspect the shore pipeline") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let bytes = quad_bytes(-1.0);
    let draws = still_draw();
    let textures = [ShoreTexture {
        width: 1,
        height: 1,
        rgba: &WHITE,
        blocks: None,
    }];
    let pass = super::ShorePass::new(
        &device,
        target.subpass(),
        &ShoreUpload {
            vertices: &bytes,
            indices: &QUAD_INDICES,
            draws: &draws,
            textures: &textures,
            tint: [1.0; 3],
            ambient: [0.0; 3],
        },
        crate::water::NO_FOG,
        [0.0; 4],
    )
    .expect("the shore pass builds");
    let blend = pass
        .pipeline()
        .color_blend_state()
        .and_then(|s| s.attachments.first())
        .and_then(|a| a.blend.as_ref())
        .expect("a blend");
    assert_eq!(blend.src_color_blend_factor, BlendFactor::SrcAlpha);
    assert_eq!(blend.dst_color_blend_factor, BlendFactor::OneMinusSrcAlpha);
    assert_eq!(blend.color_blend_op, BlendOp::Add);
    let depth = pass
        .pipeline()
        .depth_stencil_state()
        .and_then(|s| s.depth.as_ref())
        .expect("a depth state");
    assert!(!depth.write_enable);
    assert_eq!(depth.compare_op, CompareOp::LessOrEqual);
    // `D3DCULL_CCW` (`FaceCull::Ccw`).
    assert_eq!(
        pass.pipeline().rasterization_state().cull_mode,
        CullMode::Back
    );
    assert_eq!(
        pass.pipeline().rasterization_state().front_face,
        FrontFace::Clockwise
    );

    // The tint follows the light and the fog keeps it, in either order.
    let mut pass = pass;
    let (tint, ambient) = ([0.5, 0.25, 0.125], [0.25, 0.125, 0.0625]);
    let (fog_params, fog_colour) = ([1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]);
    let held = |pass: &super::ShorePass| {
        pass.shading.read().expect("the block")[..super::SHADING_FLOATS].to_vec()
    };
    pass.set_light(tint, ambient).expect("the light");
    assert_eq!(
        held(&pass),
        super::shading_block(tint, ambient, crate::water::NO_FOG, [0.0; 4])
    );
    pass.set_fog(fog_params, fog_colour).expect("the fog");
    assert_eq!(
        held(&pass),
        super::shading_block(tint, ambient, fog_params, fog_colour)
    );
    pass.set_light(ambient, tint).expect("another light");
    assert_eq!(
        held(&pass),
        super::shading_block(ambient, tint, fog_params, fog_colour)
    );
}

/// **Foam over water blends as the client's row 7, at t = 0.**
///
/// A still ribbon (period 0) sits at phase 0.5 on both layers: envelope byte
/// `floor(0.9 · 255) = 229`. With a white opaque texel and vertex alpha
/// 0x80, each layer is `l = 128/255 · 229/255` and the two fold to
/// `a = 1 − (1 − l)²`; the frame must equal `white · a + water · (1 − a)`.
/// A premultiplied blend, a single layer, or a missing envelope each miss it.
#[test]
fn foam_over_water_is_straight_alpha_of_two_layers() {
    let Some(device) = device_or_skip("render foam over water") else {
        return;
    };
    let water = render(&device, false);
    let foamed = render(&device, true);
    let l = (128.0 / 255.0) * (229.0 / 255.0);
    let a = 1.0 - (1.0 - l) * (1.0 - l);
    for c in 0..3 {
        let want = 255.0 * a + f32::from(water[c]) * (1.0 - a);
        let got = f32::from(foamed[c]);
        assert!(
            (got - want).abs() <= 2.0,
            "channel {c}: water {water:?}, foamed {foamed:?}, want {want:.1}"
        );
    }
    assert_ne!(water, foamed, "the ribbon drew at t = 0");
}

// The client's address modes and the animated V shift.
/// texFlags bit 7 / 8 = `D3DTADDRESS_CLAMP`: the foam (`0x2900`, `0x2962`) is U REPEAT, V
/// CLAMP. Fails on MIRROR on bit 8.
#[test]
fn the_foam_address_is_u_repeat_v_clamp_from_the_tex_flags() {
    use vulkano::image::sampler::SamplerAddressMode::{ClampToEdge, Repeat};
    assert_eq!(
        super::foam_address(super::FOAM_TEX_FLAGS),
        [Repeat, ClampToEdge]
    );
    assert_eq!(super::foam_address(0x2962), [Repeat, ClampToEdge]);
    assert_eq!(super::foam_address(0x180), [ClampToEdge, ClampToEdge]);
    assert_eq!(super::foam_address(0), [Repeat, Repeat]);
}

/// A 1×2 foam, row 0 (V = 0) clear, row 1 opaque, period 2 s at t = 0: layer A
/// (phase 0, crest 0) reads `v − 1`, layer B (phase 0.5, crest 1) `v + 0.0625`.
/// At `v = 0.9` only B shows (`a = 128/255 · 229/255`); at `v = 0.1` neither
/// does. Fails on MIRROR (A folds row 1 back in at `v = 0.1`), on A's shift
/// with the wrong sign (`v + 1`, which clamps to row 1 at both) and on a
/// flipped V (`1 − v`, which swaps the two pixels).
#[test]
fn the_foam_shifts_v_by_the_crest_and_clamps_past_row_0() {
    const EDGE: [u8; 8] = [255, 255, 255, 0, 255, 255, 255, 255];
    let Some(device) = device_or_skip("render the shifted foam") else {
        return;
    };
    let texture = || ShoreTexture {
        width: 1,
        height: 2,
        rgba: &EDGE,
        blocks: None,
    };
    let water = render_foam(&device, None);
    let water_side = render_foam(&device, Some((0.9, 2.0, texture())));
    let land_side = render_foam(&device, Some((0.1, 2.0, texture())));
    let l = (128.0 / 255.0) * (229.0 / 255.0);
    for c in 0..3 {
        let want = 255.0 * l + f32::from(water[c]) * (1.0 - l);
        let got = f32::from(water_side[c]);
        assert!(
            (got - want).abs() <= 2.0,
            "channel {c}: water {water:?}, v 0.9 {water_side:?}, want {want:.1}"
        );
    }
    assert_eq!(
        land_side, water,
        "v 0.1 reads the clear row 0 on both layers"
    );
}

/// The foam sampler takes the device's client anisotropy. Fails when the level
/// is dropped (trilinear) or fixed at x8. Without the device feature both are
/// `None`.
#[test]
fn the_foam_sampler_is_anisotropic_at_the_client_level() {
    let Some(device) = device_or_skip("inspect the foam sampler") else {
        return;
    };
    let sampler = super::foam_sampler(&device).expect("the foam sampler");
    assert_eq!(sampler.anisotropy(), device.sampler_anisotropy());
}

/// **A foam texture whose file stores the full chain
/// uploads those levels as blocks**, the scene textures' rule; a short chain,
/// no blocks, or a device that samples no blocks keeps the RGBA8 upload with
/// the generated chain. Fails when the upload is always RGBA8 with every level
/// past 0 generated.
#[test]
fn a_foam_with_its_full_stored_chain_uploads_its_blocks() {
    fn texture<'a>(rgba: &'a [u8], levels: Option<&'a [Vec<u8>]>) -> super::ShoreTexture<'a> {
        super::ShoreTexture {
            width: 4,
            height: 4,
            rgba,
            blocks: levels.map(|levels| crate::BlockImage {
                format: crate::BlockFormat::Bc1,
                width: 4,
                height: 4,
                levels,
            }),
        }
    }
    let block = vec![0_u8; 8];
    let full = [block.clone(), block.clone(), block.clone()];
    let rgba = [255_u8; 64];
    assert!(
        super::uploads_blocks(&texture(&rgba, Some(&full)), true),
        "its own levels"
    );
    assert!(
        !super::uploads_blocks(&texture(&rgba, Some(&full[..2])), true),
        "short: generated"
    );
    assert!(
        !super::uploads_blocks(&texture(&rgba, None), true),
        "RGBA-only format"
    );
    assert!(
        !super::uploads_blocks(&texture(&rgba, Some(&full)), false),
        "no block sampling"
    );
}

/// **With "Use best texture filtering" off the foam
/// keeps its own anisotropy 4 (`0x2900` carries `0x2000`) and is not raised
/// to the device level**; no bias; its mips LINEAR. Fails on POINT mips.
#[test]
fn with_best_filtering_off_the_foam_keeps_its_own_anisotropy_4() {
    use crate::anisotropy::{StageSampling, stage_sampling};
    assert_eq!(
        stage_sampling(super::FOAM_TEX_FLAGS, false, Some(16.0)),
        StageSampling {
            anisotropy: Some(4.0),
            ..StageSampling::LINEAR
        }
    );
    assert_eq!(
        stage_sampling(super::FOAM_TEX_FLAGS, true, Some(16.0)).anisotropy,
        Some(16.0)
    );
}
