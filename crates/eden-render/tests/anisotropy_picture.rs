//! Anisotropic filtering reaches the frame: the game's forced sampler level
//! (`eden-render`'s `anisotropy` module), measured on a real device through the
//! real mesh pass.
//!
//! # The instrument
//!
//! A ground quad seen at a grazing angle, textured with one-texel black and
//! white columns that run AWAY from the eye. Along a screen row the columns
//! stay several pixels apart, so the stripes are resolvable; down the screen
//! the footprint is long. A trilinear sampler picks its mip from the long
//! axis and averages the columns to grey; an anisotropic one picks it from the
//! short axis and keeps them. The measure is per row: the mean absolute
//! difference between horizontal neighbours.

// Test scaffolding: indexing into a read-back frame this file also sized, the
// casts of literal colours and pixel counts, and a pixel index's row.
#![allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::indexing_slicing
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::{MeshDraw, MeshPass, OffscreenTarget, Transform, camera};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [256, 256];
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
/// Eye height over the ground and the point it looks at: grazing.
const EYE: [f32; 3] = [0.0, 0.0, -40.0];
const TARGET: [f32; 3] = [0.0, 600.0, 0.0];
const NEAR: f32 = 1.0;
const FAR: f32 = 10_000.0;

/// The quad: `HALF_WIDTH` either side of the eye, `LENGTH` away from it.
const HALF_WIDTH: f32 = 200.0;
const LENGTH: f32 = 4_000.0;
/// The texture's edge, in texels.
const TEXELS: u32 = 64;
/// Texture repeats along the quad, so a texel covers the same ground either
/// way (`LENGTH / (2 * HALF_WIDTH)`).
const V_REPEATS: f32 = 10.0;

/// Vertex stride: position at 0, texcoord at 12.
const STRIDE: u16 = 20;
const TEXCOORD_OFFSET: u16 = 12;

/// The far band: the first (topmost) covered rows, where the footprint is
/// longest.
const FAR_ROWS: usize = 24;
/// The far band's mean neighbour difference (of 255) must reach this.
/// On a desktop GPU: ~45 with anisotropy 16, 1.25 with the
/// trilinear sampler (`anisotropy: None`).
const MIN_FAR_CONTRAST: f32 = 25.0;
/// A row counts as covered with this many ground-pixel pairs (a quarter of
/// the width), and the frame needs this many covered rows to measure at all.
const MIN_ROW_PAIRS: i32 = 64;
const MIN_COVERED_ROWS: usize = 80;

/// One-texel columns, black and white, constant down each column.
fn stripes() -> Vec<u8> {
    let mut pixels = Vec::new();
    for _ in 0..TEXELS {
        for x in 0..TEXELS {
            let value = if x % 2 == 0 { 0 } else { 255 };
            pixels.extend_from_slice(&[value, value, value, 255]);
        }
    }
    pixels
}

/// The ground quad at elevation 0, `(vertex bytes, index bytes)`.
fn quad() -> (Vec<u8>, Vec<u8>) {
    let corners: [([f32; 3], [f32; 2]); 4] = [
        ([-HALF_WIDTH, 0.0, 0.0], [0.0, 0.0]),
        ([HALF_WIDTH, 0.0, 0.0], [1.0, 0.0]),
        ([-HALF_WIDTH, LENGTH, 0.0], [0.0, V_REPEATS]),
        ([HALF_WIDTH, LENGTH, 0.0], [1.0, V_REPEATS]),
    ];
    let mut vertices = Vec::new();
    for (position, uv) in corners {
        for value in position.into_iter().chain(uv) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    (vertices, indices)
}

fn desc() -> eden_assets::model::MeshDesc {
    eden_assets::model::MeshDesc {
        texcoord0_offset: std::num::NonZeroU16::new(TEXCOORD_OFFSET),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("20 is not zero"),
            6,
        )
    }
}

/// **A GRAZING SURFACE KEEPS ITS DETAIL: THE MESH SAMPLER IS ANISOTROPIC.**
///
/// **Fails when** `linear_repeat_sampler` has no `anisotropy` (the far band
/// goes grey: 1.25 against ~45), or the device is created without
/// `samplerAnisotropy` while the level is set (vulkano refuses the sampler and
/// the pass does not build). A device whose anisotropic filter is much weaker
/// than a desktop GPU's could fall under the bound; a device without the
/// feature skips (trilinear is then the game's behaviour too).
#[test]
fn a_grazing_surface_keeps_its_stripes_under_the_clients_anisotropy() {
    let Some(device) = device_or_skip("the anisotropic sampler") else {
        return;
    };
    if device.sampler_anisotropy().is_none() {
        println!("anisotropy: the device offers none of the client's levels; trilinear is right");
        return;
    }
    if !device.can_generate_rgba8_mipmaps() {
        println!("anisotropy: no generated mip chain on this device; nothing to measure");
        return;
    }
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
    let atlas = pass
        .upload_atlas_now(TEXELS, TEXELS, &stripes())
        .expect("the stripes upload");
    let (vertices, indices) = quad();
    let mesh = pass
        .upload_mesh(desc(), &vertices, &indices)
        .expect("the quad uploads");
    let view = camera::camera(EYE, TARGET, GAME_UP, FOV, 1.0, NEAR, FAR).expect("a grazing view");

    let draws = [MeshDraw {
        cull: eden_render::FaceCull::None,
        mesh: &mesh,
        transform: Transform::IDENTITY,
        base_colour: [1.0, 1.0, 1.0],
        atlas: Some(atlas),
        blend: None,
        alpha_test: None,
        palette: None,
        stages: None,
        depth: eden_render::DepthRule::OPAQUE,
        band: eden_render::DrawBand::OPAQUE,
        pass: 0,
        alpha: eden_render::DrawAlpha::FULL,
        lights: eden_render::NO_LIGHTS,
    }];
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), &view, &draws)
        .expect("record the draw");
    let frame = target.finish(builder).expect("submit and read back");

    let clear: [i32; 3] = std::array::from_fn(|c| (CLEAR_COLOUR[c] * 255.0).round() as i32);
    let background = |p: &[u8]| (0..3).all(|c| (i32::from(p[c]) - clear[c]).abs() <= 2);
    let width = EXTENT[0] as usize;
    // Per covered row, top to bottom: the mean neighbour difference.
    let mut rows = Vec::new();
    for row in frame.chunks_exact(width * 4) {
        let (mut sum, mut pairs) = (0_i32, 0_i32);
        for pair in row.as_chunks::<4>().0.iter().collect::<Vec<_>>().windows(2) {
            if background(pair[0]) || background(pair[1]) {
                continue;
            }
            // The stripes are grey levels: green carries them alone.
            sum += (i32::from(pair[0][1]) - i32::from(pair[1][1])).abs();
            pairs += 1;
        }
        if pairs >= MIN_ROW_PAIRS {
            rows.push(sum as f32 / pairs as f32);
        }
    }
    assert!(
        rows.len() > MIN_COVERED_ROWS,
        "the ground covered {} rows, too few to measure",
        rows.len()
    );
    let far = rows.iter().take(FAR_ROWS).sum::<f32>() / FAR_ROWS as f32;
    println!(
        "anisotropy {:?}: {} covered rows, far-band contrast {far:.2}",
        device.sampler_anisotropy(),
        rows.len()
    );
    assert!(
        far >= MIN_FAR_CONTRAST,
        "the far band's stripes average {far:.2} of 255 between neighbours, under \
         {MIN_FAR_CONTRAST}: the mesh sampler is not anisotropic (trilinear greys them out)"
    );
}
