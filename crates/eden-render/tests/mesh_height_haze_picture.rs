//! The mesh pass's height haze, measured on a real device: `mesh.vert`'s
//! hazeMode 1.
//!
//! The height term in `mesh.vert` is a second copy of `terrain.vert`'s; a wrong
//! sign there fogs a prop on the other side of the band from the ground under
//! it. `terrain_n_dot_l_lighting.rs` measures the terrain copy; this measures
//! this one.
//!
//! A quad standing upright, spanning elevation 0 to 100 (world `z` 0 to
//! `-100`; up is `-Z`), is drawn twice: unfogged, then with a height band hazed
//! below elevation 40 and clear above 60. The depth haze is on (the game has no
//! height haze without it) and too thin to show. The band is 20 thick, so the
//! near ramp is spent within 40 units of view depth and the eye is ~190 out.
//!
//! So the fogged frame must be the **haze colour** on the lower part of the
//! quad and **identical to the unfogged frame** on the upper part, with the
//! hazed part lower on screen.
//!
//! # The split is 25 / 50, not 40 / 40
//!
//! The factor is computed per vertex and interpolated, as the game does it. The
//! quad's two vertex heights give `min(depth, height)` = `min(~2, 3)` at the
//! top and `-2` at the bottom, so the interpolated `f = -2 + 4t` clears at
//! `t >= 0.75` and hazes at `t <= 0.5`. Per pixel the split would be the band's
//! own 40 / 40. The assertion pins the per-vertex split, so moving the term
//! into the fragment stage fails here.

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

/// The game's up axis, and an eye axis perpendicular to it — as in
/// `mesh_alpha_test_picture.rs`.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
const VIEW_AXIS: [f32; 3] = [0.0, 1.0, 0.0];
const FOV: f32 = std::f32::consts::FRAC_PI_6;

/// Vertex stride: position at 0, normal at 12.
const STRIDE: u16 = 24;

/// Pure blue: "hazed" is then blue up AND red down, which a frame that merely
/// darkened cannot fake.
const HAZE: [f32; 4] = [0.0, 0.0, 1.0, 0.0];

/// The upright quad, `(vertex bytes, index bytes)`, facing an eye on `+y`.
fn quad() -> (Vec<u8>, Vec<u8>) {
    let corners: [([f32; 3], [f32; 3]); 4] = [
        ([-50.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([50.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([-50.0, 0.0, -100.0], [0.0, -1.0, 0.0]),
        ([50.0, 0.0, -100.0], [0.0, -1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, normal) in corners {
        for value in position.into_iter().chain(normal) {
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
        normal_offset: std::num::NonZeroU16::new(12),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("24 is not zero"),
            6,
        )
    }
}

/// `HazeRecord::fog_params` written out for a thin depth haze and a height
/// band clear above elevation `height_0` and hazed below `height_1`.
fn height_haze(height_0: f32, height_1: f32) -> [f32; 4] {
    let (start, end) = (100_000.0_f32, 200_000.0_f32);
    let (bottom, top) = (-height_0, -height_1);
    let z = 1.0 / (top - bottom);
    [-1.0 / (end - start), end / (end - start), z, top * z]
}

/// **A PROP IN THE BAND IS HAZED BELOW IT AND CLEAR ABOVE IT, THE RIGHT WAY UP.**
///
/// **Fails when** `mesh.vert` reads `wp.z` with the wrong sign (the whole quad
/// sits below the flipped band and hazes, so no pixel matches the unfogged
/// frame), the height term is dropped or gated off or `set_fog` writes only
/// `xy` into the camera uniform (no pixel is haze), the band is upside down
/// (the hazed part is the upper one), or the term is evaluated per pixel
/// (40 / 40 instead of 25 / 50, see the module docs). "Same" is within 2 per
/// channel of the unfogged frame, "haze" within 3 of pure blue, and each
/// fraction within 5 points of 25 % and 50 %.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one literal draw and its measured fractions; the draw's lights field took it past 100"
)]
fn a_prop_in_the_height_band_is_hazed_below_it_and_clear_above_it() {
    let Some(device) = device_or_skip("the mesh height haze") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");
    let (vertices, indices) = quad();
    let mesh = pass
        .upload_mesh(desc(), &vertices, &indices)
        .expect("the quad uploads");
    let view = camera::frame_bounding_box(
        [-50.0, 0.0, -100.0],
        [50.0, 0.0, 0.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("the quad frames");

    let mut shoot = |fog: [f32; 4]| -> Vec<u8> {
        pass.set_fog(fog, HAZE).expect("set the haze");
        let draws = [MeshDraw {
            cull: eden_render::FaceCull::None,
            mesh: &mesh,
            transform: Transform::IDENTITY,
            base_colour: [1.0, 1.0, 1.0],
            atlas: None,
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
        target.finish(builder).expect("submit and read back")
    };

    let plain = shoot([0.0, 1.0, 0.0, 0.0]);
    let banded = shoot(height_haze(60.0, 40.0));

    let clear = [
        (CLEAR_COLOUR[0] * 255.0).round() as i32,
        (CLEAR_COLOUR[1] * 255.0).round() as i32,
        (CLEAR_COLOUR[2] * 255.0).round() as i32,
    ];
    let width = EXTENT[0] as usize;
    let (mut covered, mut same, mut hazed) = (0_usize, 0_usize, 0_usize);
    let (mut same_rows, mut hazed_rows) = (0_usize, 0_usize);
    for (index, (p, f)) in plain
        .as_chunks::<4>()
        .0
        .iter()
        .zip(banded.as_chunks::<4>().0.iter())
        .enumerate()
    {
        let background = (0..3).all(|c| (i32::from(p[c]) - clear[c]).abs() <= 2);
        if background {
            continue;
        }
        covered += 1;
        let row = index / width;
        if (0..3).all(|c| (i32::from(p[c]) - i32::from(f[c])).abs() <= 2) {
            same += 1;
            same_rows += row;
        } else if f[0] < 3 && f[1] < 3 && f[2] > 252 {
            hazed += 1;
            hazed_rows += row;
        }
    }
    println!("mesh height haze: covered {covered}, clear {same}, hazed {hazed}");

    assert!(
        covered > 1_000,
        "the quad drew {covered} pixels, too few to measure"
    );
    // The lit quad must not itself look like haze, or "same" and "hazed" overlap.
    assert!(
        plain
            .as_chunks::<4>()
            .0
            .iter()
            .all(|t| !(t[0] < 3 && t[2] > 252))
    );
    let (same_share, hazed_share) = (same as f32 / covered as f32, hazed as f32 / covered as f32);
    assert!(
        (same_share - 0.25).abs() < 0.05,
        "{same} of {covered} quad pixels are unchanged, predicted 25 %: the part ABOVE \
         the band must stay clear, and per vertex it is the top quarter"
    );
    assert!(
        (hazed_share - 0.50).abs() < 0.05,
        "{hazed} of {covered} quad pixels are pure haze, predicted 50 %: the part BELOW \
         the band must be fully hazed, and per vertex it is the bottom half"
    );
    let (same_mean, hazed_mean) = (
        same_rows as f32 / same as f32,
        hazed_rows as f32 / hazed as f32,
    );
    assert!(
        hazed_mean > same_mean,
        "the hazed part is above the clear part on screen (mean rows {hazed_mean} vs \
         {same_mean}): the band is upside down"
    );
}
