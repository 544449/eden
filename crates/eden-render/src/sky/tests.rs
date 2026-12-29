// Test scaffolding. The casts below are between a target extent and a
// pixel index, both far under 2^24, and the float comparisons are against
// literals this file also produced.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::indexing_slicing
)]

//! Tests for the sky pass.
//!
//! # The fixture is not the game's shell
//!
//! `eden-assets` builds the real 264-vertex shell and `eden-render` may not name
//! it (the crate boundary rules; `SkyShell` is not in the seam set). So the shell
//! used below is a **three-ring can** built here to the same conventions:
//! `x = cos`, `y = sin`, `z = -(h·R)`, `u = 1 − i/23`, grey `= (1−v)²`, and the
//! same index winding.
//!
//! What the GPU tests assume of the fixture (every `z ≤ 0`, base ring at `z = 0`
//! with radius `R`, lid at `z = −R`, nothing capping the bottom) holds of the
//! real shell by `eden-assets`' `sky_shell.rs` tests
//! `the_shell_is_built_along_negative_z_with_the_base_ring_at_zero` and
//! `rings_zero_to_five_are_a_wall_and_five_to_ten_are_a_flat_lid`.
//!
//! The GPU tests need a Vulkan device and skip without one; no game file.

use std::{f32::consts::TAU, num::NonZeroU16};

use eden_assets::model::MeshDesc;
use vulkano::pipeline::graphics::{depth_stencil::CompareOp, rasterization::CullMode};

use super::{SHELL_DIFFUSE_OFFSET, SkyFrame, SkyPass, SunPass, check_layout, validate_shell};
use crate::{
    camera::camera,
    device::RenderDevice,
    error::RenderError,
    gpu_tests::{device_or_skip, write_bmp},
    mesh::{MeshDraw, MeshPass, Transform},
    offscreen::OffscreenTarget,
};

// ---------------------------------------------------------------------------
// The fixture
// ---------------------------------------------------------------------------

/// `{height fraction, radius fraction, v}`: the ring table at the smallest
/// resolution that still has a wall, a lid and an open bottom.
const FIXTURE_RINGS: [[f32; 3]; 3] = [
    // The base rim, at world z = 0 (sea level), full radius, v = 1.
    [0.0, 1.0, 1.0],
    // The top of the wall, at z = -R, still full radius, v = 0.25 as the real
    // shell's has.
    [1.0, 1.0, 0.25],
    // The lid's centre: same height, radius collapsed to zero.
    [1.0, 0.0, 0.0],
];

/// 24 vertices per ring.
const FIXTURE_SEGMENTS: u16 = 24;

/// The angle divisor: `2π·i/23`, so vertex 23 lands on vertex 0 and exists only
/// to carry the UV seam.
const FIXTURE_DIVISOR: f32 = 23.0;

/// The fixture's radius. Small enough that the whole scene sits comfortably
/// inside a `1 .. 100_000` frustum.
const FIXTURE_RADIUS: f32 = 1000.0;

const FIXTURE_VERTEX_COUNT: u32 = 3 * FIXTURE_SEGMENTS as u32;
const FIXTURE_INDEX_COUNT: u32 = 2 * (FIXTURE_SEGMENTS as u32 - 1) * 6;

/// The game's own shell descriptor: game vertex format `0x109`, stride 24,
/// position at 0, diffuse at 12, one texcoord at 16.
fn shell_desc(vertex_count: u32, index_count: u32) -> MeshDesc {
    MeshDesc {
        texcoord0_offset: NonZeroU16::new(16),
        ..MeshDesc::bare(
            vertex_count,
            NonZeroU16::new(24).expect("24 is not zero"),
            index_count,
        )
    }
}

/// The fixture shell's vertex and index bytes, in the game's layout.
fn fixture_shell(radius: f32) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for ring in FIXTURE_RINGS {
        let [height, radius_frac, v] = ring;
        let z = -(height * radius);
        let ring_radius = radius_frac * radius;
        let weight = 255.0 * (1.0 - v) * (1.0 - v);
        let grey = if weight < 1.0 { 1 } else { weight as u32 };
        let diffuse = 0xFF00_0000 | (grey << 16) | (grey << 8) | grey;
        for i in 0..FIXTURE_SEGMENTS {
            let t = f32::from(i) / FIXTURE_DIVISOR;
            let angle = TAU * t;
            for component in [angle.cos() * ring_radius, angle.sin() * ring_radius, z] {
                vertices.extend_from_slice(&component.to_le_bytes());
            }
            vertices.extend_from_slice(&diffuse.to_le_bytes());
            for component in [1.0 - t, v] {
                vertices.extend_from_slice(&component.to_le_bytes());
            }
        }
    }

    let mut indices = Vec::new();
    for r in 0..2_u16 {
        let r0 = r * FIXTURE_SEGMENTS;
        let r1 = r0 + FIXTURE_SEGMENTS;
        for j in 0..FIXTURE_SEGMENTS - 1 {
            let jn = j + 1;
            for index in [r0 + j, r1 + jn, r0 + jn, r0 + j, r1 + j, r1 + jn] {
                indices.extend_from_slice(&index.to_le_bytes());
            }
        }
    }
    (vertices, indices)
}

// ---------------------------------------------------------------------------
// CPU: the layout and the push block
// ---------------------------------------------------------------------------

#[test]
fn the_clients_own_shell_layout_is_accepted() {
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let desc = shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT);
    let decoded = validate_shell(desc, SHELL_DIFFUSE_OFFSET, &vertices, &indices)
        .expect("the fixture matches its own descriptor");
    assert_eq!(decoded.len(), FIXTURE_INDEX_COUNT as usize);
    // The positive control every refusal below is paired with: the real
    // descriptor differs from the fixture's only in its two counts.
    assert_eq!(
        check_layout(shell_desc(264, 1380), 12).expect("the real descriptor"),
        16
    );
}

#[test]
fn a_shell_with_no_texcoord_is_refused() {
    let mut desc = shell_desc(264, 1380);
    desc.texcoord0_offset = None;
    let err = validate_shell(desc, 12, &[0; 264 * 24], &[0; 1380 * 2])
        .expect_err("a sky shell with no UV cannot sample the ramp");
    assert!(matches!(err, RenderError::EmptyMesh { what: "texcoords" }));
}

#[test]
fn a_diffuse_running_past_the_stride_is_refused() {
    // 21 + 4 > 24. The diffuse is checked against ITS OWN four bytes, not
    // against a vec3's twelve, so 20 must still be accepted: 20 + 4 == 24
    // ends exactly at the stride and is legal.
    let desc = shell_desc(264, 1380);
    let err = validate_shell(desc, 21, &[0; 264 * 24], &[0; 1380 * 2])
        .expect_err("the diffuse runs past the stride");
    assert!(matches!(
        err,
        RenderError::AttributePastStride {
            offset: 21,
            stride: 24
        }
    ));
    assert_eq!(check_layout(desc, 20).expect("20 + 4 == 24 is legal"), 16);
}

#[test]
fn an_index_past_the_vertex_count_is_refused() {
    let desc = shell_desc(4, 6);
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 4] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let err = validate_shell(desc, 12, &[0; 4 * 24], &indices).expect_err("4 is not a vertex of 4");
    assert!(matches!(
        err,
        RenderError::MeshIndexOutOfRange {
            index: 4,
            vertex_count: 4
        }
    ));
}

#[test]
fn a_truncated_vertex_block_is_refused() {
    let desc = shell_desc(264, 1380);
    let err = validate_shell(desc, 12, &[0; 264 * 24 - 1], &[0; 1380 * 2])
        .expect_err("one byte short of the declared count");
    assert!(matches!(
        err,
        RenderError::MeshBufferTooSmall {
            what: "vertices",
            expected: 6336,
            actual: 6335
        }
    ));
}

#[test]
fn the_push_block_carries_the_camera_z_and_cannot_carry_its_xy() {
    let frame = SkyFrame {
        view_proj: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        camera_z: -1234.0,
        haze_color: [0.1, 0.2, 0.3],
        haze_scale: [4.0, -0.25],
        cloud_scroll: 0.5,
        cloud_scroll_2: 0.75,
        cloud_shell_scale: 0.6,
        sky_weight: 0.625,
    };
    let push = frame.push();
    // The matrix occupies 0..16 and every scalar lands where the GLSL block
    // reads it. Asserted by index rather than by round-tripping through the
    // same function, which would agree with any offset.
    assert_eq!(&push[..16], frame.view_proj.as_flattened());
    assert_eq!(push[16], -1234.0, "sky.x is the eye's z");
    assert_eq!(push[17], 4.0, "sky.y is skyHazeScale.x");
    assert_eq!(push[18], -0.25, "sky.z is skyHazeScale.y");
    assert_eq!(push[19], 0.5, "sky.w is the cloud scroll phase");
    assert_eq!(&push[20..23], &[0.1, 0.2, 0.3], "haze colour");
    assert_eq!(push[23], 0.625, "haze_color.w is skyBlendWeights0");
    // The cloud shell's block is the same with layer 2's phase
    // in `sky.w` and its scale in `haze_color.w`.
    let shell = frame.cloud_shell_push();
    assert_eq!(&shell[..19], &push[..19]);
    assert_eq!(shell[19], 0.75, "sky.w is skyCloudScroll2");
    assert_eq!(&shell[20..23], &push[20..23]);
    assert_eq!(shell[23], 0.6, "haze_color.w is the shell's scale");
    assert_eq!(
        &shell[24..],
        &[0.625, 0.0, 0.0, 0.0],
        "blend.x is skyBlendWeights0"
    );
}

// ---------------------------------------------------------------------------
// GPU
// ---------------------------------------------------------------------------

/// A square target, so the frustum's corner half-angle is the same in both
/// axes and the coverage assertions below have one number to reason about.
const EXTENT: [u32; 2] = [256, 256];

/// 60°, i.e. a 30° half-angle vertically and — at aspect 1 — horizontally.
const FOV_Y: f32 = std::f32::consts::FRAC_PI_3;

/// The game's world up, `−Z`.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// A clear colour nothing in these tests can produce: full magenta.
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];

/// The haze colour the fog term fades the shell into.
const HAZE: [f32; 3] = [0.2, 0.4, 0.8];

fn frame_for(look: [f32; 3], up: [f32; 3], camera_z: f32, haze_scale: [f32; 2]) -> SkyFrame {
    // Eye at the ORIGIN: `view_proj` must be projection times a rotation-only
    // view, and the eye reaches the shader as `camera_z` alone.
    let cam =
        camera([0.0; 3], look, up, FOV_Y, 1.0, 1.0, 100_000.0).expect("a camera looking somewhere");
    SkyFrame {
        view_proj: cam.view_projection().cols,
        camera_z,
        haze_color: HAZE,
        haze_scale,
        cloud_scroll: 0.0,
        cloud_scroll_2: 0.0,
        cloud_shell_scale: 1.0,
        sky_weight: 1.0,
    }
}

/// Renders one sky frame into a fresh depth target and returns its texels.
fn render_sky(
    device: &RenderDevice,
    frame: &SkyFrame,
    ramp: Option<(u32, u32, Vec<u8>)>,
) -> Vec<u8> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let mut pass = SkyPass::new(
        device,
        target.subpass(),
        shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sky pass builds");
    if let Some((w, h, pixels)) = ramp {
        pass.set_ramp(w, h, &pixels).expect("bind the ramp");
    }
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let mesh = pass.upload(&vertices, &indices).expect("upload the shell");

    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin the pass");
    pass.draw(&mut builder, EXTENT, &mesh, frame)
        .expect("record the sky draw");
    target.finish(builder).expect("submit and read back")
}

fn texel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * EXTENT[0] + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn is_clear(t: [u8; 4]) -> bool {
    t[0] > 200 && t[1] < 60 && t[2] > 200
}

fn covered(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| !is_clear([t[0], t[1], t[2], t[3]]))
        .count()
}

#[test]
fn the_shell_draws_with_no_culling_no_depth_write_and_a_less_or_equal_test() {
    let Some(device) = device_or_skip("inspect the sky pipeline state") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let pass = SkyPass::new(
        &device,
        target.subpass(),
        shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sky pass builds");

    // This test is the only thing holding two of these three.
    //
    // `cull_mode: Back` or `write_enable: true` fails here and in no other test:
    // every rendered assertion still passes, and **reversing the fixture's index
    // winding changes not one pixel.** So under `CULL_NONE` a shell drawn
    // inside-out is unobservable, and no picture can defend this state.
    // `CULL_NONE` follows from the material flags words (`0xc0`, `0x1c1`,
    // `0x1c0`, none carrying the `0x4`/`0x8` cull bits).
    //
    // `LESS_OR_EQUAL` needs no defending: it is what lets `z == w` pass against
    // a depth buffer cleared to 1.0, and `LESS` deletes the sky from six tests
    // at once.
    assert_eq!(
        pass.pipeline().rasterization_state().cull_mode,
        CullMode::None
    );

    let depth = pass
        .pipeline()
        .depth_stencil_state()
        .and_then(|state| state.depth.as_ref())
        .expect("the sky pipeline declares a depth state");
    assert!(!depth.write_enable, "the sky must not write depth");
    assert_eq!(depth.compare_op, CompareOp::LessOrEqual);
}

#[test]
fn the_zenith_is_covered_and_the_nadir_is_not() {
    let Some(device) = device_or_skip("draw the sky at the zenith and the nadir") else {
        return;
    };
    // Halfway up inside the can. The lid's rim and the base rim are both 63.4°
    // off the vertical axis from here, and the frustum's corner half-angle at
    // 60° / aspect 1 is 39.2°, so each view is entirely inside one of them.
    let camera_z = -0.5 * FIXTURE_RADIUS;
    // `up` cannot be the game's own `−Z` here: it is the direction being looked
    // along, and `look_at` refuses a degenerate basis.
    let zenith = render_sky(
        &device,
        &frame_for([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], camera_z, [0.0, 0.0]),
        None,
    );
    let nadir = render_sky(
        &device,
        &frame_for([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], camera_z, [0.0, 0.0]),
        None,
    );
    write_bmp(&zenith, EXTENT, "sky-zenith");
    write_bmp(&nadir, EXTENT, "sky-nadir");

    let total = (EXTENT[0] * EXTENT[1]) as usize;
    assert_eq!(
        covered(&zenith),
        total,
        "the lid is at z = -R and up is -Z, so looking up must be entirely sky"
    );
    assert_eq!(
        covered(&nadir),
        0,
        "the shell has no floor: looking down must show the clear colour. \
         An inverted up axis swaps these two."
    );
}

/// The zenith texel of one frame with cloud layer 2 bound to opaque red.
fn zenith_with_cloud_shell(device: &RenderDevice, frame: &SkyFrame) -> [u8; 4] {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let mut pass = SkyPass::new(
        device,
        target.subpass(),
        shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sky pass builds");
    pass.set_cloud_shell(1, 1, &[255, 0, 0, 255])
        .expect("bind layer 2");
    assert!(pass.draws_cloud_shell());
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let mesh = pass.upload(&vertices, &indices).expect("upload the shell");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin the pass");
    pass.draw(&mut builder, EXTENT, &mesh, frame)
        .expect("record the sky draw");
    let pixels = target.finish(builder).expect("submit and read back");
    texel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2)
}

/// **THE CLOUD SHELL DRAWS LAYER 2 OVER THE ATMOSPHERE, ON ITS
/// OWN SCALED SHELL** (op 11 `ONE / INV_SRC_ALPHA`). Fog off (`skyHazeScale =
/// (0, 1)`), so the atmosphere's fallback is black and an opaque red layer 2 is
/// red where its shell is seen. Looking up from a quarter of the radius: at
/// scale 0.75 the shell's lid is above the eye (red), at 0.2 the whole shell is
/// below it (black). Fails on no second draw (black at 0.75), the scale ignored
/// (red at 0.2), or the blend not premultiplied over.
#[test]
fn the_cloud_shell_draws_layer_2_on_its_scaled_shell() {
    let Some(device) = device_or_skip("draw the cloud shell") else {
        return;
    };
    let mut frame = frame_for(
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        -0.25 * FIXTURE_RADIUS,
        [0.0, 1.0],
    );
    frame.cloud_shell_scale = 0.75;
    let seen = zenith_with_cloud_shell(&device, &frame);
    assert_eq!(&seen[..3], &[255, 0, 0], "the lid at 0.75 R: {seen:?}");
    frame.cloud_shell_scale = 0.2;
    let below = zenith_with_cloud_shell(&device, &frame);
    assert_eq!(
        &below[..3],
        &[0, 0, 0],
        "the shell under the eye: {below:?}"
    );
}

/// **TWO SELECTED SKIES CROSS-FADE BY `skyBlendWeights0`**. Fog off, looking up
/// from a quarter of the radius: the first sky's red ramp and the second's
/// green at weight 0.75 give 3/4 red + 1/4 green; adding the first sky's opaque
/// blue layer 2 (the second has none: transparent black) premultiplies 3/4 blue
/// over a quarter of that. Fails on the second sky's textures unbound or the
/// weight unpushed (pure red), the lerp reversed (1/4 red), or the shell drawn
/// by the first sky alone, or not at all. 1x1 textures, tolerance 2/255.
#[test]
fn two_selected_skies_cross_fade_by_the_first_ones_weight() {
    use super::SkySelect;
    let Some(device) = device_or_skip("cross-fade two skies") else {
        return;
    };
    let mut frame = frame_for(
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        -0.25 * FIXTURE_RADIUS,
        [0.0, 1.0],
    );
    frame.cloud_shell_scale = 0.75;
    frame.sky_weight = 0.75;
    let zenith = |skies: [Option<SkySelect>; 2]| {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
        let mut pass = SkyPass::new(
            &device,
            target.subpass(),
            shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
            SHELL_DIFFUSE_OFFSET,
        )
        .expect("the sky pass builds");
        for (key, rgba) in [
            (1, [255, 0, 0, 255]),
            (2, [0, 255, 0, 255]),
            (3, [0, 0, 255, 255]),
        ] {
            pass.add_texture(key, 1, 1, &rgba).expect("upload");
        }
        pass.select(skies).expect("select");
        let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
        let mesh = pass.upload(&vertices, &indices).expect("upload the shell");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin the pass");
        pass.draw(&mut builder, EXTENT, &mesh, &frame)
            .expect("record the sky draw");
        let pixels = target.finish(builder).expect("submit and read back");
        texel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2)
    };
    let near = |got: [u8; 4], want: [u8; 3]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2);
    let red = SkySelect {
        ramp: Some(1),
        ..SkySelect::default()
    };
    let green = SkySelect {
        ramp: Some(2),
        ..SkySelect::default()
    };
    let faded = zenith([Some(red), Some(green)]);
    assert!(near(faded, [191, 64, 0]), "3/4 red + 1/4 green: {faded:?}");
    let shelled = zenith([
        Some(SkySelect {
            cloud_shell: Some(3),
            ..red
        }),
        Some(green),
    ]);
    // (0, 0, 3/4) + (1 - 3/4) * (3/4, 1/4, 0).
    assert!(
        near(shelled, [48, 16, 191]),
        "blue over the fade: {shelled:?}"
    );
}

#[test]
fn the_horizon_drops_as_the_camera_climbs() {
    let Some(device) = device_or_skip("draw the sky from two altitudes") else {
        return;
    };
    // Looking along +X with the game's own up. At sea level the base rim passes
    // exactly through the eye, so the horizon is the image's centre row; from
    // R/2 up it is 26.6° below the eye, which at a 30° half-angle is 87% of
    // the way down the frame.
    let sea_level = render_sky(
        &device,
        &frame_for([1.0, 0.0, 0.0], GAME_UP, 0.0, [0.0, 0.0]),
        None,
    );
    let climbed = render_sky(
        &device,
        &frame_for([1.0, 0.0, 0.0], GAME_UP, -0.5 * FIXTURE_RADIUS, [0.0, 0.0]),
        None,
    );
    write_bmp(&sea_level, EXTENT, "sky-horizon-sea-level");
    write_bmp(&climbed, EXTENT, "sky-horizon-climbed");

    let horizon = |pixels: &[u8]| -> u32 {
        let centre = EXTENT[0] / 2;
        (0..EXTENT[1])
            .rfind(|y| !is_clear(texel(pixels, centre, *y)))
            .expect("some sky in the centre column")
    };
    let low = horizon(&sea_level);
    let high = horizon(&climbed);

    // Row 0 is the top of the image, so a LARGER row index is further down.
    assert!(
        low.abs_diff(EXTENT[1] / 2) <= 2,
        "at sea level the base rim is at eye level, so the horizon is the \
         centre row; it was row {low}"
    );
    assert!(
        high > low + 40,
        "climbing must push the horizon DOWN the frame: it moved from row \
         {low} to row {high}. A sign error on `camera_z`, or an up axis of \
         +Z instead of -Z, moves it the other way."
    );
}

#[test]
fn the_fog_term_puts_the_haze_colour_at_the_rim_and_the_ramp_at_the_zenith() {
    let Some(device) = device_or_skip("draw the sky's haze gradient") else {
        return;
    };
    // A solid white ramp, so the only thing separating the two samples below
    // is the fog factor `(1 - v)^2 / hazeHeight^2 - hazeBias`.
    let white = Some((1, 1, vec![255_u8, 255, 255, 255]));
    // hazeHeight = 0.5 => skyHazeScale.x = 1 / 0.25 = 4.
    let haze_scale = [4.0, 0.0];

    let zenith = render_sky(
        &device,
        &frame_for(
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            -0.5 * FIXTURE_RADIUS,
            haze_scale,
        ),
        white.clone(),
    );
    let level = render_sky(
        &device,
        &frame_for([1.0, 0.0, 0.0], GAME_UP, -0.05 * FIXTURE_RADIUS, haze_scale),
        white,
    );
    write_bmp(&zenith, EXTENT, "sky-haze-zenith");
    write_bmp(&level, EXTENT, "sky-haze-horizon");

    let up = texel(&zenith, EXTENT[0] / 2, EXTENT[1] / 2);
    assert!(
        up[0] > 240 && up[1] > 240 && up[2] > 240,
        "at the zenith the vertex weight is 1.0, so the factor saturates and \
         the ramp survives unfogged; got {up:?}"
    );

    // Two rows above the horizon, where v is still ~1 and the factor is ~0.
    let centre = EXTENT[0] / 2;
    let rim_row = (0..EXTENT[1])
        .rfind(|y| !is_clear(texel(&level, centre, *y)))
        .expect("some sky in the centre column")
        - 2;
    let rim = texel(&level, centre, rim_row);
    let want = [
        (HAZE[0] * 255.0) as u8,
        (HAZE[1] * 255.0) as u8,
        (HAZE[2] * 255.0) as u8,
    ];
    for (channel, (got, expect)) in rim.iter().zip(want).enumerate() {
        assert!(
            got.abs_diff(expect) <= 12,
            "the shell's bottom rim IS the haze colour -- that is how the client \
             guarantees no seam against the world's fog. Channel {channel} \
             was {got}, wanted about {expect}; whole texel {rim:?}"
        );
    }
}

#[test]
fn the_ramp_reaches_the_framebuffer_unscaled() {
    let Some(device) = device_or_skip("draw the sky with an unfogged ramp") else {
        return;
    };
    // Guards a uniform factor on the sky: with a second selected sky whose textures did not
    // resolve, the two-sky lerp `lerp(second, first, w)`, `w = skyBlendWeights0`, collapses
    // to `w` times the first.
    //
    // A uniform factor is invisible in a screenshot, which is why it is
    // asserted on an exact texel and not on a range.
    let ramp = vec![200_u8, 150, 100, 255];
    // hazeHeight = 0 => skyHazeScale.x = 1e8 => the fog factor saturates, so
    // the haze colour contributes nothing and the output is the ramp alone.
    let frame = frame_for(
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        -0.5 * FIXTURE_RADIUS,
        [1e8, 0.0],
    );
    let pixels = render_sky(&device, &frame, Some((1, 1, ramp)));

    let got = texel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2);
    assert_eq!(
        [got[0], got[1], got[2]],
        [200, 150, 100],
        "the decoded ramp texel must reach the framebuffer unscaled. Any \
         uniform factor lands here: a blend weight left in a one-sky path \
         (a 0.8x factor), a stray mod2x, or a premultiply \
         applied twice. 0.8000x of this would read [160, 120, 80]."
    );
}

#[test]
fn an_azimuthal_ramp_is_not_mirrored_by_the_sampler() {
    let Some(device) = device_or_skip("draw the sky with a u-varying ramp") else {
        return;
    };
    // Red rises with u. `u = 1 - i/23` decreases as azimuth increases, so +Y
    // (azimuth 90°, u ~ 0.75) must be brighter than -Y (azimuth 270°,
    // u ~ 0.25). A sampler or attribute that flipped u swaps them.
    let width = 64_u32;
    let mut pixels = Vec::with_capacity(width as usize * 4);
    for x in 0..width {
        let red = ((x as f32 + 0.5) / width as f32 * 255.0) as u8;
        pixels.extend_from_slice(&[red, 0, 0, 255]);
    }
    // hazeHeight = 0 => 1e8 => the factor saturates and no haze reaches the
    // sky: the authored "clear sky" switch.
    let clear_sky = [1e8, 0.0];
    let camera_z = -0.1 * FIXTURE_RADIUS;

    let east = render_sky(
        &device,
        &frame_for([0.0, 1.0, 0.0], GAME_UP, camera_z, clear_sky),
        Some((width, 1, pixels.clone())),
    );
    let west = render_sky(
        &device,
        &frame_for([0.0, -1.0, 0.0], GAME_UP, camera_z, clear_sky),
        Some((width, 1, pixels)),
    );
    write_bmp(&east, EXTENT, "sky-ramp-plus-y");
    write_bmp(&west, EXTENT, "sky-ramp-minus-y");

    let mid = (EXTENT[0] / 2, EXTENT[1] / 2);
    let plus_y = texel(&east, mid.0, mid.1);
    let minus_y = texel(&west, mid.0, mid.1);
    assert!(
        plus_y[0] > 150,
        "u ~ 0.75 toward +Y should read near the bright end: {plus_y:?}"
    );
    assert!(
        minus_y[0] < 105,
        "u ~ 0.25 toward -Y should read near the dark end: {minus_y:?}"
    );
    assert!(
        plus_y[0] > minus_y[0] + 60,
        "the ramp is mirrored: +Y read {} and -Y read {}",
        plus_y[0],
        minus_y[0]
    );
}

#[test]
fn the_sky_never_occludes_geometry_already_in_the_depth_buffer() {
    let Some(device) = device_or_skip("draw the sky behind an occluder") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let sky = SkyPass::new(
        &device,
        target.subpass(),
        shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sky pass builds");
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let shell = sky.upload(&vertices, &indices).expect("upload the shell");
    let frame = frame_for([1.0, 0.0, 0.0], GAME_UP, 0.0, [0.0, 0.0]);

    let mut mesh_pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
    let quad = mesh_pass
        .upload_mesh(occluder_desc(), &occluder_vertices(), &occluder_indices())
        .expect("upload the occluder");
    let mesh_camera = camera(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        GAME_UP,
        FOV_Y,
        1.0,
        1.0,
        100_000.0,
    )
    .expect("a camera looking along +X");

    // With the occluder, then without it. The pair is the control: the same
    // pixel must be the haze colour in the second image, or the first proves
    // nothing about the sky's depth policy.
    let with_occluder = {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin the pass");
        mesh_pass
            .record(
                &mut builder,
                EXTENT,
                &mesh_camera,
                &[MeshDraw {
                    cull: crate::FaceCull::None,
                    mesh: &quad,
                    transform: Transform::IDENTITY,
                    base_colour: [1.0, 1.0, 0.0],
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                    palette: None,
                    stages: None,
                    depth: crate::DepthRule::OPAQUE,
                    band: crate::DrawBand::OPAQUE,
                    pass: 0,
                    alpha: crate::DrawAlpha::FULL,
                    lights: crate::NO_LIGHTS,
                }],
            )
            .expect("record the occluder");
        sky.draw(&mut builder, EXTENT, &shell, &frame)
            .expect("record the sky draw");
        target.finish(builder).expect("submit and read back")
    };
    let without_occluder = render_sky(&device, &frame, None);
    write_bmp(&with_occluder, EXTENT, "sky-behind-occluder");

    let mid = (EXTENT[0] / 2, EXTENT[1] / 4);
    let control = texel(&without_occluder, mid.0, mid.1);
    assert!(
        !is_clear(control) && control[2] > 150,
        "the control frame must have sky at this pixel, or the test below \
         measures nothing; got {control:?}"
    );
    let occluded = texel(&with_occluder, mid.0, mid.1);
    assert!(
        occluded[2] < 120,
        "the sky emits z == w and must lose the depth test against anything \
         already drawn. This pixel was the occluder's and the sky painted \
         over it: {occluded:?}"
    );
}

/// A flat quad **5,000 units along +X, i.e. FIVE TIMES FURTHER OUT THAN THE
/// SHELL**, spanning ±3,000 in Y and Z so it covers the whole frame.
///
/// # The distance is the entire test and a nearer quad would prove nothing
///
/// The sky is not at its geometric distance: its vertex shader emits `z == w`,
/// so it lands on the far plane whatever the shell's radius is. An occluder
/// inside the shell would be in front of it on ordinary depth too. Putting the
/// quad outside the shell inverts the ordinary answer: with real depth the sky
/// wins and paints over it, and only the far-plane pin makes it lose.
///
/// The game's shell radius is 33,941 and a map reaches ±36,864, so terrain
/// does stand further out than the sky.
fn occluder_desc() -> MeshDesc {
    MeshDesc {
        normal_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(4, NonZeroU16::new(24).expect("24 is not zero"), 6)
    }
}

fn occluder_vertices() -> Vec<u8> {
    let mut out = Vec::new();
    for corner in [
        [5000.0_f32, -3000.0, -3000.0],
        [5000.0, 3000.0, -3000.0],
        [5000.0, -3000.0, 3000.0],
        [5000.0, 3000.0, 3000.0],
    ] {
        for component in corner {
            out.extend_from_slice(&component.to_le_bytes());
        }
        // Facing back down -X, at the camera.
        for component in [-1.0_f32, 0.0, 0.0] {
            out.extend_from_slice(&component.to_le_bytes());
        }
    }
    out
}

fn occluder_indices() -> Vec<u8> {
    let mut out = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        out.extend_from_slice(&index.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// The sun sprite
// ---------------------------------------------------------------------------

/// A sun quad in the game's vertex format, centred at `centre` and spanning
/// `half` in Y and Z.
///
/// **Hand-built, and it is not a second copy of the geometry.**
/// `eden_assets::map::sky_shell::SunSprite` builds the real quad from a sun
/// direction, and this crate may not name it — the fifth boundary, the same
/// reason `fixture_shell` exists. So the *placement* is asserted over there,
/// by `the_sun_sprite_sits_opposite_the_sun_at_the_shell_radius`, and what is
/// asserted here is the only thing that file cannot see: what the GPU does
/// with two coplanar `z == w` quads.
fn fixture_sun(centre: [f32; 3], half: f32) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (dy, dz, u, v) in [
        (-1.0_f32, 1.0_f32, 0.0_f32, 0.0_f32),
        (1.0, 1.0, 1.0, 0.0),
        (-1.0, -1.0, 0.0, 1.0),
        (1.0, -1.0, 1.0, 1.0),
    ] {
        for component in [centre[0], centre[1] + dy * half, centre[2] + dz * half] {
            vertices.extend_from_slice(&component.to_le_bytes());
        }
        vertices.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
        for component in [u, v] {
            vertices.extend_from_slice(&component.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    (vertices, indices)
}

/// **The sun draws over the sky.**
///
/// The shell and the sprite both emit `z == w`, so they are coplanar at depth
/// `1.0`. Fails on a `LESS` compare instead of `LESS_OR_EQUAL`, on depth writes
/// in either pass, or on the sun recorded before the shell: each gives a good
/// sky with no sun in it. Every input is a literal here and no map is read.
///
/// The alpha test is not asserted: under `SRC_ALPHA / INV_SRC_ALPHA` blending it
/// cannot change a pixel, since the texels it discards have alpha 0.
#[test]
fn the_sun_sprite_draws_over_the_shell_it_is_coplanar_with() {
    /// Looking along +X and slightly UP, from the origin, inside the shell.
    ///
    /// Not level: up is -Z, the fixture wall runs from z = 0 to z = -R, and a
    /// level view puts the frame centre exactly on the base rim. A game sun is
    /// above the horizon in any case.
    const LOOK: [f32; 3] = [0.957_826, 0.0, -0.287_348];

    /// Which passes are recorded, and in which order.
    enum Order {
        /// The shell alone.
        SkyOnly,
        /// The game's order: shell, then sprite.
        SkyThenSun,
        /// The game's order: shell, then sprite.
        SunThenSky,
    }

    let Some(device) = device_or_skip("draw the sun over the sky shell") else {
        return;
    };

    let frame = frame_for(LOOK, [0.0, 0.0, -1.0], 0.0, [1.0, 0.0]);
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");

    let sky = SkyPass::new(
        &device,
        target.subpass(),
        shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sky pass builds");
    let (shell_vertices, shell_indices) = fixture_shell(FIXTURE_RADIUS);
    let shell = sky
        .upload(&shell_vertices, &shell_indices)
        .expect("upload the shell");

    // The sprite sits at the shell's own radius (`dir * R`), so it is coplanar
    // in depth and interpenetrating in geometry, which is the case the far-plane
    // pin has to survive.
    let mut sun = SunPass::new(
        &device,
        target.subpass(),
        shell_desc(4, 6),
        SHELL_DIFFUSE_OFFSET,
    )
    .expect("the sun pass builds");
    // Opaque green: distinguishable from the magenta clear, from the shell's
    // blue haze and from the black zenith in every channel.
    sun.set_texture(1, 1, &[0, 255, 0, 255])
        .expect("bind the sun texture");
    // `dir * R`, straight down the view axis, so the frame centre is the sun's
    // own middle.
    let (sun_vertices, sun_indices) = fixture_sun(
        [
            LOOK[0] * FIXTURE_RADIUS,
            LOOK[1] * FIXTURE_RADIUS,
            LOOK[2] * FIXTURE_RADIUS,
        ],
        200.0,
    );
    let quad = sun
        .upload(&sun_vertices, &sun_indices)
        .expect("upload the sun");

    let render = |order: &Order| {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin the pass");
        if matches!(order, Order::SunThenSky) {
            sun.draw(&mut builder, EXTENT, &quad, &frame)
                .expect("record the sun draw");
        }
        sky.draw(&mut builder, EXTENT, &shell, &frame)
            .expect("record the sky draw");
        if matches!(order, Order::SkyThenSun) {
            sun.draw(&mut builder, EXTENT, &quad, &frame)
                .expect("record the sun draw");
        }
        target.finish(builder).expect("submit and read back")
    };

    let without = render(&Order::SkyOnly);
    let with = render(&Order::SkyThenSun);
    let centre = (EXTENT[0] / 2, EXTENT[1] / 2);

    let sky_texel = texel(&without, centre.0, centre.1);
    assert!(
        !is_clear(sky_texel),
        "the shell must cover the frame centre or this measures nothing: {sky_texel:?}"
    );
    let sun_texel = texel(&with, centre.0, centre.1);
    assert!(
        sun_texel[1] > 200 && sun_texel[0] < 60 && sun_texel[2] < 60,
        "the frame centre is {sun_texel:?}, not the sun's opaque green -- the \
         sprite lost to the shell it is coplanar with. Check the depth compare \
         (LESS_OR_EQUAL), the depth writes (off) and the record order (sun last)"
    );
    assert_ne!(
        sky_texel, sun_texel,
        "the two frames are identical, so nothing was drawn by the sun pass"
    );

    // And it is a SPRITE, not a full-screen fill: the shell is still there at
    // the frame edge, so the quad has bounds.
    let edge = texel(&with, 2, centre.1);
    assert_eq!(
        edge,
        texel(&without, 2, centre.1),
        "the sun changed a texel at the frame edge; it should be a bounded quad"
    );

    // THE NEGATIVE CONTROL, and it is here because the assertion above is
    // about ORDER and an assertion about order that only ever runs one order
    // has measured nothing. Reversed, the sprite must lose: it is coplanar
    // with the shell at depth 1.0, the compare is LESS_OR_EQUAL, and the shell
    // recorded second therefore paints over it.
    //
    // This also proves the positive result is not an accident of geometry --
    // if the quad simply sat nearer than the shell in real depth, it would win
    // in both orders and this would fail.
    let reversed = render(&Order::SunThenSky);
    let reversed_texel = texel(&reversed, centre.0, centre.1);
    assert_ne!(
        reversed_texel, sun_texel,
        "the sun survived being recorded FIRST, so the assertion above is not \
         measuring draw order at all -- the two quads are not coplanar in depth"
    );
    assert_eq!(
        reversed_texel, sky_texel,
        "recorded first the sun must be entirely painted over by the shell"
    );

    let path = write_bmp(&with, EXTENT, "sky-sun-sprite");
    println!("wrote {}", path.display());
}

/// **With "Use best texture filtering" off the sky's
/// samplers are not raised to the device level**: the atmosphere, cloud
/// shell, sun, cloud sheet and its cut carry no sampler bit, so each is
/// linear, no anisotropy, no bias, LINEAR mips; on, each takes the device
/// level (the pass's sampler set raises every sampler of a pass). Fails on a
/// sky texFlags with a sampler bit.
#[test]
fn with_best_filtering_off_the_sky_samplers_are_linear() {
    use crate::anisotropy::{StageSampling, stage_sampling};
    for flags in [
        super::ATMOSPHERE_TEX_FLAGS,
        super::CLOUD_SHELL_TEX_FLAGS,
        super::SUN_TEX_FLAGS,
        super::CLOUD_SHEET_TEX_FLAGS[0],
        super::CLOUD_SHEET_TEX_FLAGS[1],
    ] {
        assert_eq!(
            stage_sampling(flags, false, Some(16.0)),
            StageSampling::LINEAR,
            "{flags:#x}"
        );
        assert_eq!(
            stage_sampling(flags, true, Some(16.0)).anisotropy,
            Some(16.0),
            "{flags:#x}"
        );
    }
}

// ---------------------------------------------------------------------------
// Day and Night's sky in the bracket's place
// ---------------------------------------------------------------------------

/// A day that multiplies the map's sky by `colour` and hides the map's sun
/// and clouds, with nothing of its own.
fn plain_day(colour: [f32; 3]) -> crate::day_sky::DaySkyTerms {
    crate::day_sky::DaySkyTerms {
        tint: super::SkyTint {
            bands: [colour; 3],
            map_clouds: false,
            map_canopy: true,
            closed: 0.0,
        },
        light: [0.0; 4],
        phase: [0.0, 1.0, 0.0, 0.0],
        cloud_light: [0.0; 4],
        cloud_phase: [0.0, 1.0, 0.0, 0.0],
        source: [0.0; 4],
        horizon: [0.0, 0.0, 0.0, 1.0],
        map_sun: false,
        rim: [0.0; 4],
        dust: [0.0; 4],
        grey: 0.0,
        fade: 1.0,
        clouds: None,
        stars: crate::day_stars::DayStars::default(),
        painted: None,
    }
}

/// A painted sky of one colour in every direction, over a tint that would
/// show.
fn painted_day([r, g, b]: [f32; 3]) -> crate::day_sky::DaySkyTerms {
    let mut painted = crate::day_sky::PaintedTerms::default();
    // The horizon and the zenith.
    painted[0] = [r, g, b, 0.0];
    painted[2] = [r, g, b, 0.0];
    crate::day_sky::DaySkyTerms {
        rim: [r, g, b, 0.0],
        painted: Some(painted),
        ..plain_day([0.5; 3])
    }
}

/// Where the pictures of the day's sky look: up a little, at the sun.
const DAY_LOOK: [f32; 3] = [0.957_826, 0.0, -0.287_348];

/// A map with the fixture shell and a white ramp.
fn day_map(device: &RenderDevice) -> crate::offscreen_map::OffscreenMap {
    use crate::WorldFrame as _;
    let framing = crate::SceneCamera {
        up: GAME_UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV_Y,
    };
    let rig = crate::light::rig_uniform();
    let mut map = crate::offscreen_map::OffscreenMap::new(device, EXTENT, framing, rig)
        .expect("an offscreen map");
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let shell = shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT);
    map.load_sky(shell, &vertices, &indices).expect("the shell");
    map.set_sky_ramp(1, 1, &[255; 4]).expect("the ramp");
    map
}

/// The map's own sky is multiplied by the hour's three bands, by the height
/// of the pixel, and its haze only as far as that goes beyond the horizon's;
/// under the weather's clouds the haze keeps its colour.
///
/// Fails on `day_tint` without the middle band, `day_haze` without the
/// division, or `keep.w` not read.
#[test]
fn the_day_tints_the_maps_own_sky() {
    use crate::WorldFrame as _;
    let Some(device) = device_or_skip("the map's sky by the hour") else {
        return;
    };
    let mut map = day_map(&device);
    let mut terms = plain_day([0.0; 3]);
    // None of them green, which would be taken out.
    let bands = [[0.6, 0.3, 0.2], [0.2, 0.3, 0.5], [0.1, 0.2, 0.9]];
    terms.tint.bands = bands;
    let step = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // Straight up the clear shell has a hole at its last ring.
    for (up, clear, closed) in [
        (0.1, 1.0, 0.0),
        (0.35, 1.0, 0.0),
        (0.6, 1.0, 0.0),
        (0.6, 0.0, 0.0),
        (0.6, 0.0, 1.0),
        (0.35, 0.5, 0.5),
    ] {
        terms.tint.closed = closed;
        map.set_day_sky(Some(terms)).expect("the day");
        let look = [(1.0_f32 - up * up).sqrt(), 0.0, -up];
        map.set_sky_view(frame_for(look, GAME_UP, 0.0, [0.0, clear]));
        let got = texel(
            &map.render(CLEAR).expect("a frame"),
            EXTENT[0] / 2,
            EXTENT[1] / 2,
        );
        for channel in 0..3 {
            let [low, middle, high] = bands.map(|band| band[channel]);
            let tint = low + (middle - low) * step(0.0, 0.35, up);
            let tint = tint + (high - tint) * step(0.35, 0.8, up);
            let haze = HAZE[channel] * (tint / low * (1.0 - closed) + closed);
            let want = 255.0 * (haze + (tint - haze) * clear).min(1.0);
            let off = (f32::from(got[channel]) - want).abs();
            assert!(off < 3.0, "{up} {clear} {closed}: {got:?}, {want}");
        }
    }
}

/// **The tint makes no sky green**: what it adds goes, at the same brightness.
/// A map's green sky keeps its own, and with no tint every sky is itself.
///
/// Fails when `day_tinted` is the plain product, or lacks `own`.
#[test]
fn the_tint_makes_no_sky_green() {
    use crate::WorldFrame as _;
    const NOON: [f32; 3] = [0.72, 1.18, 1.4];
    let Some(device) = device_or_skip("no green from the tint") else {
        return;
    };
    let mut map = day_map(&device);
    map.set_sky_view(frame_for([0.8, 0.0, -0.6], GAME_UP, 0.0, [0.0, 1.0]));
    // By hand: 160 140 100 is 115 165 140 then, and may have 132 of green.
    let (tan, swamp) = ([160, 140, 100], [50, 115, 65]);
    for (sky, tint, want) in [
        (tan, NOON, [137, 156, 166]),
        (swamp, NOON, [36, 136, 91]),
        (tan, [1.0; 3], tan),
        (swamp, [1.0; 3], swamp),
    ] {
        let [r, g, b] = sky;
        map.set_sky_ramp(1, 1, &[r, g, b, 255]).expect("the ramp");
        map.set_day_sky(Some(plain_day(tint))).expect("the day");
        let got = texel(
            &map.render(CLEAR).expect("a frame"),
            EXTENT[0] / 2,
            EXTENT[1] / 2,
        );
        for (got, want) in got.iter().zip(want) {
            assert!(got.abs_diff(want) <= 2, "{sky:?} {tint:?}: {got} {want}");
        }
    }
}

/// The map's clouds and its canopy are drawn as the settings say, below and
/// above the eye, and its sun only without the day's; without a day all of it
/// is drawn again, to the byte.
///
/// A painted sky is there alone, whatever the settings show, and the tinted
/// one comes back after it.
///
/// Fails when `shows` is always true, the `filter` on the sun in
/// `compose::sky_draw` or the one on the sheet is dropped, `None` is not handed
/// on in `WorldLayer`, the return in `world_order::sky_splice` is dropped, or
/// `is_for` is always true.
#[test]
fn the_day_hides_what_it_replaces() {
    use crate::WorldFrame as _;
    let Some(device) = device_or_skip("the day's sky over the map's") else {
        return;
    };
    let mut map = day_map(&device);
    map.set_sky_cloud_shell(1, 1, &[0, 0, 90, 90])
        .expect("the cloud shell");
    let (vertices, indices) = fixture_sun(DAY_LOOK.map(|v| v * FIXTURE_RADIUS), 150.0);
    map.load_sun(shell_desc(4, 6), &vertices, &indices)
        .expect("the sun");
    map.set_sun_texture(1, 1, &[0, 255, 0, 255])
        .expect("the sun's texture");
    let (vertices, indices) = fixture_sun(DAY_LOOK.map(|v| v * 500.0), 30.0);
    let red = |canopy| super::SheetImages {
        texture: (1, 1, &[255, 0, 0, 255]),
        cut: None,
        canopy,
    };
    map.load_cloud_sheet(
        shell_desc(4, 6),
        (&vertices, &indices),
        &[red(false), red(true)],
    )
    .expect("the sheets");
    // Clear: the shell is as bright as the tint.
    let view = frame_for(DAY_LOOK, GAME_UP, 0.0, [0.0, 1.0]);
    map.set_sky_view(view);
    let day_with = |mut terms: crate::day_sky::DaySkyTerms,
                    [map_clouds, map_canopy, sun]: [_; 3]| {
        (terms.tint.map_clouds, terms.tint.map_canopy) = (map_clouds, map_canopy);
        terms.horizon[3] = if sun { 1.0 } else { 0.0 };
        terms.map_sun = !sun;
        terms
    };
    let mut look = |terms: Option<crate::day_sky::DaySkyTerms>, slot, z_from_eye| {
        map.set_day_sky(terms).expect("the day");
        map.set_cloud_sheet_view([
            Some(super::SheetFrame {
                slot,
                view_proj: view.view_proj,
                uv_scale: 1.0,
                uv_offset: [0.0; 2],
                alpha: 1.0,
                z_from_eye,
                cut: None,
            }),
            None,
        ]);
        map.render(CLEAR).expect("a frame")
    };
    let has = |pixels: &[u8], is: fn(&[u8; 4]) -> bool| {
        pixels.as_chunks::<4>().0.iter().filter(|t| is(t)).count() > 20
    };
    let sun = |t: &[u8; 4]| t[1] > 200 && t[0] < 60;
    let sheet = |t: &[u8; 4]| t[0] > 100 && t[1] < 60 && t[2] < 60;
    // Over the grey the shell's third of blue shows.
    let shell = |t: &[u8; 4]| t[2] > t[1].saturating_add(15) && t[1] > 60 && t[0] < 120;
    for z_from_eye in [-1.0, 1.0] {
        for (slot, canopy) in [(0, false), (1, true)] {
            let own = look(None, slot, z_from_eye);
            assert!(has(&own, sun) && has(&own, sheet), "{slot} {z_from_eye}");
            for day in [
                [false, false, true],
                [false, true, true],
                [true, false, true],
                [true, true, false],
            ] {
                let [clouds, branches, suns] = day;
                let got = look(Some(day_with(plain_day([0.5; 3]), day)), slot, z_from_eye);
                assert_eq!(has(&got, shell), clouds, "the shell: {day:?}");
                assert_eq!(has(&got, sun), !suns, "the sun: {day:?}");
                let shows = if canopy { branches } else { clouds };
                assert_eq!(has(&got, sheet), shows, "{slot} {z_from_eye}: {day:?}");
            }
            let painted = day_with(painted_day([0.2, 0.6, 0.4]), [true, true, false]);
            let got = look(Some(painted), slot, z_from_eye);
            let flat = |t: &[u8; 4]| {
                let off = [51, 153, 102]
                    .iter()
                    .zip(t)
                    .map(|(a, b): (&u8, _)| a.abs_diff(*b));
                off.max() <= Some(1)
            };
            let texels = got.as_chunks::<4>().0;
            let other = texels.iter().enumerate().find(|(_, t)| !flat(t));
            assert_eq!(other, None, "the painted sky alone");
            let tinted = day_with(plain_day([0.5; 3]), [true, true, false]);
            let got = look(Some(tinted), slot, z_from_eye);
            assert!(has(&got, shell) && has(&got, sun) && has(&got, sheet));
            // At night the map's sun goes with no other in its place.
            let night = crate::day_sky::DaySkyTerms {
                map_sun: false,
                ..tinted
            };
            let got = look(Some(night), slot, z_from_eye);
            assert!(has(&got, shell) && !has(&got, sun) && has(&got, sheet));
            let again = look(None, slot, z_from_eye);
            assert!(own == again, "the map's own again");
        }
    }
}

/// The day's sun is drawn in the world's samples: a ridge before its glow has
/// a soft edge with MSAA, and only then.
///
/// Fails when the sky is drawn after the resolve, or its pipeline is built for
/// one sample.
#[test]
fn a_ridge_before_the_day_sky_is_anti_aliased() {
    use crate::antialias::{AntiAlias, MsaaLevel, samples_for};
    const HALF: usize = 256 * 128;
    let Some(device) = device_or_skip("the day's sky behind a ridge") else {
        return;
    };
    let look = [1.0, 0.0, 0.0];
    let frame = frame_for(look, GAME_UP, 0.0, [0.0; 2]);
    let eye = camera([0.0; 3], look, GAME_UP, FOV_Y, 1.0, 1.0, 100_000.0).expect("a camera");
    let mut ridge = occluder_vertices();
    // Its upper edge slopes: the first two corners' heights.
    ridge[8..12].copy_from_slice(&(-300.0_f32).to_le_bytes());
    ridge[32..36].copy_from_slice(&300.0_f32.to_le_bytes());
    let between = |mode| {
        let target = OffscreenTarget::with_depth_aa(&device, EXTENT, mode).expect("a target");
        let mut meshes = MeshPass::new(&device, target.subpass()).expect("the mesh pass");
        let mesh = meshes
            .upload_mesh(occluder_desc(), &ridge, &occluder_indices())
            .expect("the ridge");
        // A glow that fills the picture.
        let terms = crate::day_sky::DaySkyTerms {
            light: [1.0, 0.0, 0.0, 1.0],
            source: [0.0, 0.0, 1e6, 1.0],
            ..plain_day([1.0; 3])
        };
        let images = crate::day_sky::DayImages::default();
        let sky = crate::day_sky::DaySkyPass::new(&device, target.subpass(), terms, &images)
            .expect("the day's sky");
        sky.prepare(Some((&frame, EXTENT[0])), None)
            .expect("its constants");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("begin the pass");
        let draw = MeshDraw {
            cull: crate::FaceCull::None,
            mesh: &mesh,
            transform: Transform::IDENTITY,
            base_colour: [1.0, 1.0, 0.0],
            atlas: None,
            blend: None,
            alpha_test: None,
            palette: None,
            stages: None,
            depth: crate::DepthRule::OPAQUE,
            band: crate::DrawBand::OPAQUE,
            pass: 0,
            alpha: crate::DrawAlpha::FULL,
            lights: crate::NO_LIGHTS,
        };
        meshes
            .record(&mut builder, EXTENT, &eye, &[draw])
            .expect("record the ridge");
        sky.draw(&mut builder, EXTENT, crate::day_sky::SkyCamera::Main)
            .expect("record the sky");
        let pixels = target.finish(builder).expect("submit and read back");
        // The sky's blue is 255, the ridge's 0.
        let count = |blue: core::ops::RangeInclusive<u8>| {
            // Under the horizon the glow fades by itself.
            let (texels, _) = pixels.as_chunks::<4>().0.split_at(HALF);
            texels.iter().filter(|t| blue.contains(&t[2])).count()
        };
        assert!(count(0..=5) > 100 && count(250..=255) > 100, "{mode:?}");
        count(20..=235)
    };
    assert_eq!(between(AntiAlias::None), 0);
    let msaa = AntiAlias::Msaa(MsaaLevel::X4);
    if samples_for(&device, msaa) != vulkano::image::SampleCount::Sample1 {
        assert!(between(msaa) > 10, "no soft edge");
    }
}

/// The stars are drawn once a pixel: with MSAA the night is the same picture.
///
/// Fails when the sky is shaded once a sample.
#[test]
fn the_stars_are_the_same_with_msaa() {
    use crate::antialias::{AntiAlias, MsaaLevel, samples_for};
    use crate::day_sky::{DayImage, DayImages, DaySkyPass, SkyCamera};
    let Some(device) = device_or_skip("the stars with MSAA") else {
        return;
    };
    let msaa = AntiAlias::Msaa(MsaaLevel::X8);
    if samples_for(&device, msaa) == vulkano::image::SampleCount::Sample1 {
        return;
    }
    let mut terms = plain_day([0.0; 3]);
    terms.phase = [0.0, 0.0, 0.0, 1.0];
    terms.stars.stars = [1.0, 0.0, 1.0, 0.0];
    let mut images = DayImages::default();
    for image in [
        DayImage::Clouds,
        DayImage::CloudVariants,
        DayImage::Stars,
        DayImage::Aurora,
    ] {
        images
            .set(&device, image, ((1, 1), &[0; 4]))
            .expect("a black image");
    }
    // Close enough for single stars.
    let look = [0.3, 0.5, -0.8];
    let eye = camera([0.0; 3], look, GAME_UP, 0.05, 1.0, 1.0, 100_000.0).expect("a camera");
    let frame = SkyFrame {
        view_proj: eye.view_projection().cols,
        ..frame_for(look, GAME_UP, 0.0, [0.0; 2])
    };
    let night = |mode| {
        let target = OffscreenTarget::with_depth_aa(&device, EXTENT, mode).expect("a target");
        let sky =
            DaySkyPass::new(&device, target.subpass(), terms, &images).expect("the day's sky");
        sky.prepare(Some((&frame, EXTENT[0])), None)
            .expect("its constants");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin the pass");
        sky.draw(&mut builder, EXTENT, SkyCamera::Main)
            .expect("record the sky");
        target.finish(builder).expect("submit and read back")
    };
    let plain = night(AntiAlias::None);
    let bright = plain
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[1] > 60)
        .count();
    assert!((3..2000).contains(&bright), "{bright} bright pixels");
    assert!(plain == night(msaa));
}

/// Water that keeps its last reflection (nothing else is mirrored) follows
/// the day's sky, tinted or painted, and has the map's own back once the day is off.
///
/// Fails without `day_sky` in `reflected` in `WorldLayer`, or `forget` in
/// `drop_day_sky`.
#[test]
fn the_water_mirrors_the_sky_of_the_hour() {
    use crate::water::disc::{PlanePlacement, build_water_disc};
    use crate::{SceneCamera, WorldFrame as _, offscreen_map::OffscreenMap};
    let Some(device) = device_or_skip("the day's sky in the water") else {
        return;
    };
    let framing = SceneCamera {
        up: GAME_UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV_Y,
    };
    let mut map = OffscreenMap::new(&device, EXTENT, framing, crate::light::rig_uniform())
        .expect("an offscreen map");
    let (vertices, indices) = fixture_shell(FIXTURE_RADIUS);
    let shell = shell_desc(FIXTURE_VERTEX_COUNT, FIXTURE_INDEX_COUNT);
    map.load_sky(shell, &vertices, &indices).expect("the shell");
    let placement = PlanePlacement::game_water(0.0).expect("a plane");
    let disc = build_water_disc(50_000.0, &placement).expect("a disc");
    let shading = crate::water::WaterShading::new([0.0, 0.0, 0.0, 0.5], [1.0, 1.0, 1.0, 0.8]);
    map.load_water(disc.desc(), disc.vertices(), disc.indices(), shading)
        .expect("the water");
    let down = frame_for([1.0, 0.0, 0.3], GAME_UP, 0.0, [1.0, 0.0]);
    map.set_sky_view(down);
    map.set_sky_ramp(1, 1, &[255; 4]).expect("the ramp");
    let up = frame_for([1.0, 0.0, -0.3], GAME_UP, 0.0, [0.0, 1.0]);
    map.set_water_reflection_view(Some(up));
    map.set_water_view(crate::water::WaterFrame {
        view_proj: down.view_proj,
        camera: [0.0, 0.0, -100.0],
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
    });
    map.scene().set_any_reflected(false);
    // Water just under the horizon, where it mirrors most.
    let mut water = |sky: Option<crate::day_sky::DaySkyTerms>| {
        map.set_day_sky(sky).expect("the sky");
        let pixels = map.render(CLEAR).expect("a frame");
        texel(&pixels, EXTENT[0] / 2, 70)
    };
    let own = water(None);
    for day in [plain_day, painted_day] {
        let red = water(Some(day([1.0, 0.0, 0.0])));
        let blue = water(Some(day([0.0, 0.0, 1.0])));
        // The water is half open: the picture behind it is the same in both.
        assert!(red[0] > blue[0].saturating_add(40), "{red:?} {blue:?}");
        assert!(blue[2] > red[2].saturating_add(40), "{red:?} {blue:?}");
    }
    assert_eq!(water(None), own, "the map's own again");
}
