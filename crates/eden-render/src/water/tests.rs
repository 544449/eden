// Test scaffolding. The casts below are between a target extent and a pixel
// index, both far under 2^24; the divisions are by literal 2 and 4 on those
// extents; and the float comparisons are against literals this file also
// produced. The same block heads `sky/tests.rs`, for the same reasons.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing,
    clippy::similar_names
)]

//! The water pass's tests.
//!
//! # What each of these is for
//!
//! Every test is named for what it fails on: a test that draws water and
//! asserts blue pixels exist passes for a shader that draws anything blue. The
//! four that carry the weight:
//!
//! | test | what fails it |
//! |---|---|
//! | `the_fresnel_ramp_is_nine_levels_each_from_the_formula` | a linear or gentler falloff — uniformly half-opaque water |
//! | `water_is_more_opaque_at_a_grazing_angle_than_looking_down` | a **flipped up axis**, or the ramp read from the wrong channel |
//! | `the_plane_height_travels_in_the_push_block…` | a disc drawn at the buffer's build-time z instead of the live sea level |
//! | `the_descriptor_set_carries_no_light_binding` | water routed through a lit path — the zone-B rule broken |
//!
//! The grazing test does **not** catch *"a linear ramp"*: a linear ramp at
//! `fres = 0.894` still leaves the clear colour at 233 against a threshold of
//! 230, so the ordering survives. Only
//! `the_fresnel_ramp_is_nine_levels_each_from_the_formula` catches that one.
//!
//! The GPU half needs `EDEN_REQUIRE_VULKAN=1` to fail rather than skip; see
//! `crate::gpu_tests`.

use vulkano::{
    descriptor_set::layout::DescriptorType,
    pipeline::{
        Pipeline,
        graphics::{
            color_blend::{BlendFactor, BlendOp},
            depth_stencil::CompareOp,
            rasterization::{CullMode, FrontFace},
        },
    },
};

mod day;

use super::{
    PUSH_FLOATS, SHADING_FLOATS, WaterFrame, WaterPass, WaterShading, fresnel_ramp, validate_disc,
    water_sampler_info,
};
use crate::{
    camera::camera,
    device::RenderDevice,
    error::RenderError,
    gpu_tests::{device_or_skip, write_bmp},
    offscreen::OffscreenTarget,
    water::disc::{PlanePlacement, WaterDisc, build_water_disc},
};

// ---------------------------------------------------------------------------
// CPU
// ---------------------------------------------------------------------------

/// A frame with every scalar distinct, so a mis-ordered push shows up as a
/// value in the wrong slot rather than as two equal numbers.
fn distinct_frame() -> WaterFrame {
    WaterFrame {
        view_proj: [
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0],
        ],
        camera: [17.0, 18.0, 19.0],
        plane_z: 20.0,
        flow: [21.0, 22.0],
        time: 23.0,
        pattern_scroll_speed: 24.0,
        pattern_uv_scale: 25.0,
        fresnel_const: 26.0,
        perturb_uv_scale: 27.0,
        perturb_scroll_speed: 28.0,
        bump_env_scale: 29.0,
        technique: 30.0,
        noise_frame: None,
    }
}

/// The push block is the layout both shader stages declare, slot for slot.
///
/// Fails on a field reorder. That matters more here than in most passes because
/// **every** scalar after the matrix is a plain float with no type to separate
/// it: swapping `pattern_uv_scale` and `fresnel_const` compiles, runs, and
/// produces water that is textured at the wrong scale and Fresnel-shaded by a
/// UV scale — which reads as a shading choice rather than a bug.
#[test]
fn the_push_block_is_the_layout_both_shader_stages_declare() {
    // The float comparisons here are exact on purpose: every value asserted is
    // a literal this test also supplied, so an epsilon would hide a
    // mis-ordering rather than tolerate a rounding difference.
    let push = distinct_frame().push();
    assert_eq!(push.len(), PUSH_FLOATS);
    const {
        assert!(
            PUSH_FLOATS * 4 <= 128,
            "the push block must fit the 128 bytes every conforming Vulkan 1.0 \
             device guarantees for maxPushConstantsSize"
        );
    }

    // `mat4 view_proj`, column-major and flattened in column order.
    for (slot, want) in (1..=16).enumerate() {
        assert_eq!(push[slot], want as f32, "view_proj slot {slot}");
    }
    // `vec4 cam`.
    assert_eq!(
        &push[16..19],
        &[17.0, 18.0, 19.0],
        "cam.xyz is the whole eye"
    );
    assert_eq!(push[19], 20.0, "cam.w is the live sea level");
    // `vec4 anim`.
    assert_eq!(
        &push[20..22],
        &[21.0, 22.0],
        "anim.xy is the flow direction"
    );
    assert_eq!(push[22], 23.0, "anim.z is elapsed seconds");
    assert_eq!(push[23], 24.0, "anim.w is pattern_speed");
    // `vec4 params`.
    assert_eq!(push[24], 25.0, "params.x is pattern_uv_scale");
    assert_eq!(push[25], 26.0, "params.y is fresnel_const");
    assert_eq!(&push[26..28], &[0.0, 0.0], "params.zw: no reflection bound");
    // `vec4 params2`; `push()` binds no du/dv layer, so z is zero.
    assert_eq!(push[28], 27.0, "params2.x is perturb_uv_scale");
    assert_eq!(push[29], 28.0, "params2.y is perturb_scroll_speed");
    assert_eq!(push[30], 0.0, "params2.z is zero without a du/dv layer");
    assert_eq!(push[31], 30.0, "params2.w is the technique");
    let bound = distinct_frame().push_with([31.0, 32.0], true);
    assert_eq!(&bound[26..28], &[31.0, 32.0], "params.zw is 1 / extent");
    assert_eq!(bound[30], 29.0, "params2.z is bump_env_scale");
}

/// The body colour comes first and the reflection tint second.
///
/// **This is an easy bug to ship**: with no reflection a flat fallback that
/// used `absorb.rgb` renders the *reflection* tint as the water. Swapping the
/// two here compiles and gives water in a plausible but wrong colour on every
/// map, which is exactly the class a picture does not catch.
#[test]
fn the_shading_block_puts_the_body_colour_before_the_reflection_tint() {
    let shading = WaterShading::new([0.1, 0.2, 0.3, 0.4], [0.5, 0.6, 0.7, 0.8]);
    let uniform = shading.uniform();
    assert_eq!(uniform.len(), SHADING_FLOATS);
    assert_eq!(
        &uniform[0..4],
        &[0.1, 0.2, 0.3, 0.4],
        "the pattern constant, the BODY colour, is first"
    );
    assert_eq!(
        &uniform[4..8],
        &[0.5, 0.6, 0.7, 0.8],
        "the absorption constant, the REFLECTION tint, is second"
    );
}

/// **The ramp is the client's `255 / (1 + x/width)^8`**, not a linear or a
/// squared falloff (texel 128), falls all the way, carries the ramp in `.a`
/// alone and has four equal rows, so the shader may sample it at `(u, u)`.
///
/// **It is a nine-level chain, each level from the formula**: level 0
/// starts 255, 247, 239, 232, 225, 218, 211, 205, texel 128 is 9 and the last
/// eight are 1; level 1 (width 128) starts 255, 239, 225, 211; level 7
/// (width 2) is 255, 9; level 8 is 255. A chain filtered from level 0 would
/// not give level 7's 9.
#[test]
fn the_fresnel_ramp_is_nine_levels_each_from_the_formula() {
    let levels = fresnel_ramp();
    assert_eq!(levels.len(), 9);
    let alphas = |level: usize, width: usize| -> Vec<u8> {
        levels[level].as_chunks::<4>().0[..width]
            .iter()
            .map(|t| t[3])
            .collect()
    };
    let level0 = alphas(0, 256);
    assert_eq!(&level0[..8], &[255, 247, 239, 232, 225, 218, 211, 205]);
    assert_eq!(level0[128], 9);
    assert!(
        level0[248..].iter().all(|&a| a == 1),
        "{:?}",
        &level0[248..]
    );
    assert_eq!(&alphas(1, 4)[..], &[255, 239, 225, 211]);
    assert_eq!(alphas(7, 2), [255, 9]);
    assert_eq!(alphas(8, 1), [255]);
    // Extents: the width and the height halve, the height to at least 1.
    for (level, bytes) in levels.iter().enumerate() {
        let (w, h) = ((256 >> level).max(1), (4 >> level).max(1));
        assert_eq!(bytes.len(), w * h * 4, "level {level}");
    }
    // A ramp that rose anywhere would make water more opaque as the view turns
    // down.
    assert!(
        level0.windows(2).all(|pair| pair[1] <= pair[0]),
        "{level0:?}"
    );
    // A shader that samples `.rgb` by mistake gets black, not a likely grey.
    let ramp = &levels[0];
    assert!(ramp.as_chunks::<4>().0.iter().all(|t| t[..3] == [0, 0, 0]));
    let rows: Vec<_> = ramp.chunks(256 * 4).collect();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| *row == rows[0]), "the rows differ");
}

/// **The haze height term reads the disc's model-space z, 0, for techniques
/// 3 and 4 and the plane's world z for 1 and 2**, as the client's fixed and
/// generated programs do. And the pattern is sampled without the du/dv offset.
#[test]
fn the_water_haze_height_follows_the_technique_and_the_pattern_is_not_displaced() {
    let vert = include_str!("../../shaders/water.vert");
    assert!(vert.contains("float haze_z = push.params2.w < 2.5 ? push.cam.w : 0.0;"));
    assert!(vert.contains("world_fog(clip.w, haze_z, shading.fog_params)"));
    let frag = include_str!("../../shaders/water.frag");
    assert!(frag.contains("texture(pattern_map, pattern_coord)"));
    assert!(!frag.contains("pattern_coord + reflect_shift"));
}

/// The absorption alpha clamp: bytes 0, 1, 254 and 255 upload as 1, 1, 254
/// and 254; every byte between is kept. The body colour's alpha is not clamped:
/// the client clamps one of the two.
#[test]
fn the_absorption_alpha_bytes_clamp_to_1_and_254() {
    let byte = |b: u8| {
        let shading = WaterShading::new([0.0; 4], [0.0, 0.0, 0.0, f32::from(b) / 255.0]);
        (shading.absorption()[3] * 255.0).round() as u8
    };
    assert_eq!([0, 1, 254, 255].map(byte), [1, 1, 254, 254]);
    assert!((2..=253).all(|b| byte(b) == b));
    let opaque_body = WaterShading::new([0.0, 0.0, 0.0, 1.0], [0.0; 4]);
    assert_eq!(opaque_body.pattern()[3], 1.0);
}

// ---------------------------------------------------------------------------
// Upload validation
// ---------------------------------------------------------------------------

/// The client's own disc, at a radius that sits inside the test frustum.
const FIXTURE_RADIUS: f32 = 1000.0;

fn fixture_disc(plane_z: f32) -> WaterDisc {
    let placement = PlanePlacement::game_water(plane_z).expect("a finite plane z");
    build_water_disc(FIXTURE_RADIUS, &placement).expect("a positive radius")
}

/// An index past the vertex count is refused before anything is recorded.
///
/// `draw_indexed` is `unsafe` because the GPU dereferences indices with no
/// bounds check of its own, so this is a soundness gate rather than a nicety.
#[test]
fn an_index_past_the_vertex_count_is_refused() {
    let disc = fixture_disc(0.0);
    let mut indices = disc.indices().to_vec();
    let last = disc.desc().vertex_count;
    indices[0..2].copy_from_slice(&u16::try_from(last).expect("under 65536").to_le_bytes());

    assert!(matches!(
        validate_disc(disc.desc(), disc.vertices(), &indices),
        Err(RenderError::MeshIndexOutOfRange { index, vertex_count })
            if index == last && vertex_count == last
    ));
}

/// A vertex block shorter than `vertex_count * stride` is refused.
///
/// The half a bounds-checked index does not give: an in-range index still
/// reads past the end of a block that is too short.
#[test]
fn a_truncated_vertex_block_is_refused() {
    let disc = fixture_disc(0.0);
    let short = &disc.vertices()[..disc.vertices().len() - 1];
    assert!(matches!(
        validate_disc(disc.desc(), short, disc.indices()),
        Err(RenderError::MeshBufferTooSmall {
            what: "vertices",
            ..
        })
    ));
}

/// A 32-bit index width is refused rather than adapted.
#[test]
fn an_unsupported_index_width_is_refused() {
    let disc = fixture_disc(0.0);
    let mut desc = disc.desc();
    desc.index_width = 4;
    assert!(matches!(
        validate_disc(desc, disc.vertices(), disc.indices()),
        Err(RenderError::UnsupportedIndexWidth { width: 4 })
    ));
}

/// A position attribute that runs past the stride is refused.
#[test]
fn a_position_running_past_the_stride_is_refused() {
    let disc = fixture_disc(0.0);
    let mut desc = disc.desc();
    desc.position_offset = 16;
    assert!(matches!(
        validate_disc(desc, disc.vertices(), disc.indices()),
        Err(RenderError::AttributePastStride {
            offset: 16,
            stride: 24
        })
    ));
}

// ---------------------------------------------------------------------------
// GPU
// ---------------------------------------------------------------------------

/// A square target, so the frustum's corner half-angle is the same in both
/// axes.
const EXTENT: [u32; 2] = [256, 256];

/// 60°.
const FOV_Y: f32 = std::f32::consts::FRAC_PI_3;

/// The game's world up, `−Z`.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// A high, near-overhead eye looking at the disc's centre.
///
/// **Tilted rather than straight down, and that is forced.** A view direction
/// of exactly `(0, 0, +1)` is antiparallel to [`GAME_UP`], which gives a
/// degenerate basis; `camera` refuses it with `NoView` rather than producing a
/// silently arbitrary roll, which is the right refusal and the reason this
/// constant exists. At `(0, −600, −1200)` the centre texel's view vector is
/// `(0, 600, 1200)`, so the Fresnel coordinate is `0.894` — still deep in the
/// ramp's clear end, which is what
/// `water_is_more_opaque_at_a_grazing_angle_than_looking_down` needs.
const OVERHEAD_EYE: [f32; 3] = [0.0, -600.0, -1200.0];

/// A clear colour no water fragment can produce: full magenta. The pass blends
/// straight alpha, so what survives is `clear * (1 - a)` — the greener a texel,
/// the more water is over it.
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];

/// The map colours these tests use: an opaque white body and an absorption
/// alpha well inside the client's clamp, so the Fresnel term is what varies.
fn test_shading(pattern_alpha: f32, absorption_alpha: f32) -> WaterShading {
    WaterShading::new(
        [1.0, 1.0, 1.0, pattern_alpha],
        [1.0, 1.0, 1.0, absorption_alpha],
    )
}

/// A 1×1 opaque white pattern layer, so the pattern contributes its full body
/// colour and nothing about the picture depends on a texture fixture's content.
const WHITE_TEXEL: [u8; 4] = [255, 255, 255, 255];

/// Builds a camera-relative frame: the eye is at the origin for `view_proj`
/// and travels to the shader in `camera`.
fn frame_for(eye: [f32; 3], target: [f32; 3], plane_z: f32) -> WaterFrame {
    let look = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
    let cam = camera([0.0; 3], look, GAME_UP, FOV_Y, 1.0, 1.0, 100_000.0)
        .expect("a camera looking somewhere");
    WaterFrame {
        view_proj: cam.view_projection().cols,
        camera: eye,
        plane_z,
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

/// Renders one water frame into a fresh depth target and returns its texels.
fn render_water(
    device: &RenderDevice,
    disc: &WaterDisc,
    frame: &WaterFrame,
    shading: WaterShading,
) -> Vec<u8> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let mut pass =
        WaterPass::new(device, target.subpass(), disc.desc()).expect("the water pass builds");
    pass.set_pattern(1, 1, &WHITE_TEXEL)
        .expect("bind a pattern");
    pass.set_shading(shading).expect("bind the shading");
    let mesh = pass
        .upload(disc.vertices(), disc.indices())
        .expect("upload the disc");

    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin the pass");
    pass.draw(&mut builder, EXTENT, &mesh, frame)
        .expect("record the water draw");
    target.finish(builder).expect("submit and read back")
}

fn texel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * EXTENT[0] + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// How many texels the water reached.
///
/// Measured on GREEN, not on red: the clear is magenta and the body colour is
/// white, so water blended over the clear can only *raise* green and cannot
/// lower red at all -- `t[0] < 250` counts nothing on a correct frame, which is
/// the shape of a check that passes for the wrong reason.
fn covered(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[1] > 8)
        .count()
}

/// The three material states, asserted rather than left to read right.
#[test]
fn the_pipeline_blends_straight_alpha_and_tests_and_writes_depth() {
    // What is under one byte of alpha is discarded.
    let frag = include_str!("../../shaders/water.frag");
    assert!(frag.contains("const float ALPHA_TEST_MIN = 1.0 / 255.0;"));
    assert!(frag.contains("if (alpha < ALPHA_TEST_MIN) {\n        discard;"));
    let Some(device) = device_or_skip("inspect the water pipeline state") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let disc = fixture_disc(0.0);
    let pass =
        WaterPass::new(&device, target.subpass(), disc.desc()).expect("the water pass builds");

    let depth = pass
        .pipeline()
        .depth_stencil_state()
        .and_then(|state| state.depth.as_ref())
        .expect("the water pipeline declares a depth state");
    assert!(
        depth.write_enable,
        "what is under the surface and drawn after it stays hidden"
    );
    assert_eq!(depth.compare_op, CompareOp::LessOrEqual);

    // The legacy material culls CCW: back faces under D3D9's clockwise front face.
    assert_eq!(super::WATER_CULL, crate::FaceCull::Ccw);
    let raster = pass.pipeline().rasterization_state();
    assert_eq!(raster.cull_mode, CullMode::Back);
    assert_eq!(raster.front_face, FrontFace::Clockwise);

    let blend = pass
        .pipeline()
        .color_blend_state()
        .and_then(|state| state.attachments.first())
        .and_then(|attachment| attachment.blend.as_ref())
        .expect("the water pipeline declares a blend");
    assert_eq!(
        blend.src_color_blend_factor,
        BlendFactor::SrcAlpha,
        "the legacy material multiplies the rgb by alpha a second time at the blend"
    );
    assert_eq!(blend.dst_color_blend_factor, BlendFactor::OneMinusSrcAlpha);
    assert_eq!(blend.color_blend_op, BlendOp::Add);
    assert_eq!(blend.src_alpha_blend_factor, BlendFactor::SrcAlpha);
    assert_eq!(blend.dst_alpha_blend_factor, BlendFactor::OneMinusSrcAlpha);
}

/// The set holds the shading block and the two textures — and no light.
///
/// **This is the zone-B rule made mechanical.** Water is in a light zone whose
/// flags word is `1`, so it never falls back to the default zone and never sees
/// a point light; foliage, whose zone pointer is `NULL`, does. A fifth binding
/// appearing here is the moment that distinction was lost.
#[test]
fn the_descriptor_set_carries_no_light_binding() {
    let Some(device) = device_or_skip("inspect the water descriptor set") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let disc = fixture_disc(0.0);
    let pass =
        WaterPass::new(&device, target.subpass(), disc.desc()).expect("the water pass builds");

    let set_layout = pass
        .pipeline()
        .layout()
        .set_layouts()
        .first()
        .expect("the water pipeline declares set 0");
    let mut bindings: Vec<(u32, DescriptorType)> = set_layout
        .bindings()
        .iter()
        .map(|(index, binding)| (*index, binding.descriptor_type))
        .collect();
    bindings.sort_by_key(|(index, _)| *index);

    assert_eq!(
        bindings,
        vec![
            (0, DescriptorType::UniformBuffer),
            (1, DescriptorType::CombinedImageSampler),
            (2, DescriptorType::CombinedImageSampler),
            // The du/dv perturbation and the mirrored-camera reflection
            // (`water.frag` bindings 3-4).
            (3, DescriptorType::CombinedImageSampler),
            (4, DescriptorType::CombinedImageSampler),
            // The froxel fog the water stands in (`air_volume_map`).
            (5, DescriptorType::CombinedImageSampler),
        ],
        "water takes its two colours and its four textures, the fog and nothing else; a \
         light buffer here means the zone-B rule has been broken"
    );
}

/// **A new haze or colour is written into the shading buffer the set
/// already names**: no buffer and no set are made per call (the zone blends
/// call it every frame a value moves), and the values land. Fails on a fresh
/// buffer and set per call.
#[test]
#[allow(clippy::float_cmp, reason = "the same values written and read back")]
fn new_shading_is_written_in_place() {
    use std::sync::Arc;
    let Some(device) = device_or_skip("rewrite the water shading") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let disc = fixture_disc(0.0);
    let mut pass =
        WaterPass::new(&device, target.subpass(), disc.desc()).expect("the water pass builds");
    let (buffer, set) = (Arc::as_ptr(pass.shading.buffer()), Arc::as_ptr(&pass.set));
    let shading = test_shading(0.25, 0.5);
    pass.set_shading(shading).expect("rewrite the shading");
    pass.set_fog([0.5, 0.25, 0.0, 0.0], [0.1, 0.2, 0.3, 0.0])
        .expect("rewrite the haze");
    assert_eq!(
        Arc::as_ptr(pass.shading.buffer()),
        buffer,
        "the same buffer"
    );
    assert_eq!(Arc::as_ptr(&pass.set), set, "the same set");
    device.frame_gate().apply().expect("the gate's writes");
    let held = pass.shading.read().expect("read the shading");
    let expected = super::with_air(
        &shading
            .with_fog([0.5, 0.25, 0.0, 0.0], [0.1, 0.2, 0.3, 0.0])
            .uniform(),
    );
    assert_eq!(&held[..], &expected[..]);
}

/// Water is on screen: an overhead camera over the sea sees the disc.
#[test]
fn the_disc_covers_the_view_from_a_camera_above_the_sea() {
    let Some(device) = device_or_skip("render the water disc") else {
        return;
    };
    let disc = fixture_disc(0.0);
    // Up is -Z, so the eye is ABOVE the plane at a more negative z.
    let frame = frame_for(OVERHEAD_EYE, [0.0, 0.0, 0.0], 0.0);
    let pixels = render_water(&device, &disc, &frame, test_shading(0.85, 0.8));

    let count = covered(&pixels);
    let total = (EXTENT[0] * EXTENT[1]) as usize;
    let path = write_bmp(&pixels, EXTENT, "water-overhead");
    assert!(
        count > total / 4,
        "the disc must cover a real part of the view, not a sliver: {count} of \
         {total} texels; see {}",
        path.display()
    );
    // And the covered texels must be the body colour rather than the clear.
    // The clear is magenta, the body colour is white, so a covered texel gains
    // green and loses nothing else — a shader drawing "anything" would not.
    let centre = texel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2);
    assert!(
        centre[1] > 80,
        "the centre texel must carry the white body colour blended over the \
         magenta clear, found {centre:?}; see {}",
        path.display()
    );
}

/// The plane's height comes from the push block, not from the vertex buffer.
///
/// Both directions, because either alone is passable by a wrong implementation:
///
/// * two discs **built at different reference heights**, drawn at one
///   `plane_z`, must be **byte-identical** — a shader reading `position.z`
///   fails here;
/// * one disc drawn at two different `plane_z` must **differ** — a shader that
///   ignores the push field entirely fails here, and would pass the first.
#[test]
fn the_plane_height_travels_in_the_push_block_and_not_in_the_vertex_buffer() {
    let Some(device) = device_or_skip("render the water disc twice") else {
        return;
    };
    let frame = frame_for(OVERHEAD_EYE, [0.0, 0.0, 0.0], 0.0);
    let shading = test_shading(0.85, 0.8);

    let at_zero = render_water(&device, &fixture_disc(0.0), &frame, shading);
    let at_minus_five_hundred = render_water(&device, &fixture_disc(-500.0), &frame, shading);
    assert_eq!(
        at_zero, at_minus_five_hundred,
        "the buffer's build-time z must not reach the picture: these two discs \
         differ by 500 units in the vertex block and were drawn at one sea level"
    );

    let raised = frame_for(OVERHEAD_EYE, [0.0, 0.0, 0.0], -800.0);
    let at_minus_eight_hundred = render_water(&device, &fixture_disc(0.0), &raised, shading);
    assert_ne!(
        at_zero, at_minus_eight_hundred,
        "the live sea level must reach the picture: raising the plane 800 units \
         toward the camera cannot leave the frame unchanged"
    );
}

/// Water is more opaque at a grazing angle than looking straight down.
///
/// **This is the test a flipped up axis fails.** The ramp coordinate is
/// `normalize(world − camera).z · waterFresnel`, and the game's up is `−Z`, so an eye
/// above the sea is at a *more negative* z and looking straight down gives a
/// large **positive** `v_rel.z` — the clear end of the ramp. Negating that
/// component, which is what porting a Y-up reference verbatim does, sends both
/// views to the ramp's opaque end and this ordering collapses.
///
/// It is also what a ramp sampled from `.r` instead of `.a` fails, since the
/// colour channels are zero. It is **not** what a *linear* ramp fails: that
/// leaves the clear colour at 233 against this test's threshold of 230, and
/// only the ramp's own test catches it.
#[test]
fn water_is_more_opaque_at_a_grazing_angle_than_looking_down() {
    let Some(device) = device_or_skip("render water at two view angles") else {
        return;
    };
    let disc = fixture_disc(0.0);
    // Pattern alpha 0: the surface's whole opacity is then the Fresnel term,
    // and nothing else can carry this assertion.
    let shading = test_shading(0.0, 0.8);

    // Straight down from 1,200 units up: the centre texel's view vector is
    // (0, 0, +1200), so `fres = 1.0` — the ramp's clear end.
    let down = frame_for(OVERHEAD_EYE, [0.0, 0.0, 0.0], 0.0);
    // Nearly along the surface from 60 units up and 1,500 out: the centre
    // texel's view vector is (0, +1500, +60), so `fres ≈ 0.04`.
    let grazing = frame_for([0.0, -1500.0, -60.0], [0.0, 0.0, 0.0], 0.0);

    let down_pixels = render_water(&device, &disc, &down, shading);
    let grazing_pixels = render_water(&device, &disc, &grazing, shading);
    let down_centre = texel(&down_pixels, EXTENT[0] / 2, EXTENT[1] / 2);
    let grazing_centre = texel(&grazing_pixels, EXTENT[0] / 2, EXTENT[1] / 2);
    let down_path = write_bmp(&down_pixels, EXTENT, "water-looking-down");
    let grazing_path = write_bmp(&grazing_pixels, EXTENT, "water-grazing");

    // With pattern alpha 0 the shader returns `rgb = 0`, so the blend leaves
    // `clear * (1 - a)`: more coverage is a DARKER magenta.
    assert!(
        down_centre[0] > 230,
        "looking straight down, the Fresnel ramp is at its clear end and the \
         clear colour must survive almost intact, found {down_centre:?}; see {}",
        down_path.display()
    );
    assert!(
        grazing_centre[0] < 160,
        "at a grazing angle the ramp is near its opaque end and must take most \
         of the clear colour, found {grazing_centre:?}; see {}",
        grazing_path.display()
    );
    assert!(
        grazing_centre[0] + 60 < down_centre[0],
        "grazing water must be substantially more opaque than water seen from \
         above: {grazing_centre:?} against {down_centre:?}"
    );
}

/// **The legacy material's samplers: MAG/MIN LINEAR, MIP POINT, no
/// anisotropy**, whatever "Use best texture filtering" says; the wrap pair
/// (perturb, pattern) repeats and the clamp pair (reflection, Fresnel ramp)
/// clamps. Fails on LINEAR mips or the device anisotropy coming back.
#[test]
fn the_water_samplers_are_linear_with_point_mips_and_no_anisotropy() {
    use vulkano::image::sampler::{Filter, SamplerAddressMode, SamplerMipmapMode};
    for address in [SamplerAddressMode::Repeat, SamplerAddressMode::ClampToEdge] {
        let info = water_sampler_info(address);
        assert_eq!(
            (info.mag_filter, info.min_filter),
            (Filter::Linear, Filter::Linear)
        );
        assert_eq!(info.mipmap_mode, SamplerMipmapMode::Nearest, "{address:?}");
        assert_eq!(info.anisotropy, None, "{address:?}");
        assert_eq!(info.address_mode, [address; 3]);
    }
}

/// **The haze is clamped per vertex**: `water.vert` clamps the factor before
/// it is interpolated and `water.frag` reads it as it arrives. Fails if the
/// clamp moves to the fragment stage.
#[test]
fn the_water_haze_is_clamped_per_vertex() {
    let vert = include_str!("../../shaders/water.vert");
    assert!(
        vert.contains("v_fog = clamp(world_fog(clip.w, haze_z, shading.fog_params), 0.0, 1.0);")
    );
    let frag = include_str!("../../shaders/water.frag");
    assert!(frag.contains("float fog = v_fog;"));
    assert!(!frag.contains("clamp(v_fog"));
}
