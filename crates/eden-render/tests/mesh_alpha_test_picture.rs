//! The cut-out path (`mesh.frag`'s `discard`), measured on a real device.
//!
//! This is the renderer half only; which reference a material asks for is
//! `eden_assets::material::alpha_test`'s question and is tested in
//! `eden-client`.
//!
//! A quad filling the frame samples an atlas of **uniform alpha**, so a
//! reference keeps the entire quad or discards it, and the measurement is a
//! pixel count against zero and against the untested count: no tolerance, and
//! nothing about where the quad landed.
//!
//! Five draws over one uploaded mesh:
//!
//! Five draws over one uploaded mesh, three of them variants of each other:
//!
//! | draw | test | expected |
//! |---|---|---|
//! | 1 | `None` | the full quad — the control |
//! | 2 | `GEQUAL 0x40` | the full quad: `0x80 >= 0x40` |
//! | 3 | `GEQUAL 0xC0` | **nothing**: `0x80 < 0xC0` |
//! | 4 | `LESSEQUAL 0xC0` | the full quad: `0x80 <= 0xC0` |
//! | 5 | `LESSEQUAL 0x40` | **nothing**: `0x80 > 0x40` |
//!
//! Draws 2 and 3 share a comparison and differ only in the reference, so
//! together they say the reference is READ rather than baked. Draws 2/3 and
//! 4/5 share references and differ only in the sign, so together they say the
//! sign selects the comparison — a shader that ignored `mode`'s sign would
//! pass 1–3 and fail 4–5, which is exactly the defect a single-direction test
//! cannot see.
//!
//! **The references are 0x40 and 0xC0**, well away from the texel's `0x80`, so
//! the test does not hang on how an exact equality rounds.
//!
//! The sixth draw says cut-out rather than on/off: a 2x2 atlas, half its
//! texels transparent, under `GEQUAL 0x80`. Its coverage must land strictly
//! between zero and the full quad's, which no whole-draw decision can produce.

// Test scaffolding: indexing into a read-back frame this file also sized, and
// the one cast of a literal clear colour into bytes.
#![allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::indexing_slicing
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::{AlphaTest, MeshDraw, MeshPass, OffscreenTarget, Transform, camera};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [256, 256];

/// The game's up axis, and an eye axis perpendicular to it.
///
/// The same pair `mesh_picture_tests`'s fixtures use. They are here as literals
/// rather than imported because `mesh_picture_tests` is a `#[cfg(test)]` module of
/// the library and an integration test cannot see it.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
const VIEW_AXIS: [f32; 3] = [0.0, 1.0, 0.0];
const FOV: f32 = std::f32::consts::FRAC_PI_6;

/// The uniform alpha both test pairs straddle: `0x80`, the reference the
/// cut-out materials ask for.
const UNIFORM_ALPHA: u8 = 0x80;

/// Vertex stride of the fixture: position at 0, normal at 12, texcoord at 24.
const STRIDE: u16 = 32;

/// Whether a read-back texel is the quad rather than the clear colour.
///
/// The clear is `(15, 0, 15)` and the quad's albedo is white through a rig
/// whose floor is the diagnostic ambient, so any drawn texel is far above
/// this and any cleared one far below. Stated as a function so the threshold
/// has one definition, and asserted against the clear colour below so it
/// cannot drift into counting the background.
fn is_quad(texel: [u8; 4]) -> bool {
    texel[0].max(texel[1]).max(texel[2]) > 60
}

fn covered(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|texel| is_quad([texel[0], texel[1], texel[2], texel[3]]))
        .count()
}

/// A frame-filling quad in game world space, as `(vertex bytes, index bytes)`.
fn quad() -> (Vec<u8>, Vec<u8>) {
    // Up is `-Z`, so a quad laid out in the x / -z plane faces an eye on the
    // `+y` axis. UVs span the whole atlas, which is what makes a 2x2 atlas
    // split the quad in half.
    let corners: [([f32; 3], [f32; 3], [f32; 2]); 4] = [
        ([-50.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0]),
        ([50.0, 0.0, 0.0], [0.0, -1.0, 0.0], [1.0, 1.0]),
        ([-50.0, 0.0, -100.0], [0.0, -1.0, 0.0], [0.0, 0.0]),
        ([50.0, 0.0, -100.0], [0.0, -1.0, 0.0], [1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, normal, uv) in corners {
        for value in position.into_iter().chain(normal).chain(uv) {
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
        texcoord0_offset: std::num::NonZeroU16::new(24),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("32 is not zero"),
            6,
        )
    }
}

/// The cut-out path draws, discards, reads its reference and honours its sign.
///
/// Fails on a `mesh.frag` with the `discard` removed (draws 3 and 5 keep the
/// quad); one that hardcodes `0.5` instead of reading `texture_flag.z` (draw 3
/// keeps it, since `0x80 >= 0.5`); one that ignores the sign of
/// `texture_flag.y` (draws 4 and 5 invert); one that reads the reference as
/// `0..255` instead of `0..1` (every reference exceeds any alpha and draws 2
/// and 4 lose the quad); a `mesh.rs` that writes the mode and reference into
/// the wrong push-constant words; and the variant the last assertion covers — a
/// whole-draw decision instead of a per-pixel one.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: upload, six draws, measure"
)]
fn the_alpha_test_discards_per_pixel_reads_its_reference_and_honours_its_sign() {
    let Some(device) = device_or_skip("the mesh alpha-test lane") else {
        return;
    };

    // The threshold before the thing it measures: a frame of clear colour must
    // count as zero coverage, or every assertion below is vacuous.
    let clear_texel = [
        (CLEAR_COLOUR[0] * 255.0) as u8,
        (CLEAR_COLOUR[1] * 255.0) as u8,
        (CLEAR_COLOUR[2] * 255.0) as u8,
        255,
    ];
    assert!(
        !is_quad(clear_texel),
        "the clear colour {clear_texel:?} counts as coverage, so every count below is the whole \
         frame"
    );

    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass builds");

    // A 1x1 atlas: white, uniform alpha. One texel means no filtering,
    // no mip choice and no wrap mode can change what the shader sees.
    let opaque_half = pass
        .upload_atlas_now(1, 1, &[255, 255, 255, UNIFORM_ALPHA])
        .expect("the uniform atlas uploads");
    // A 2x2 atlas, half of it fully transparent: the cut-out subject.
    let cutout = pass
        .upload_atlas_now(
            2,
            2,
            &[
                255, 255, 255, 0, //
                255, 255, 255, 255, //
                255, 255, 255, 0, //
                255, 255, 255, 255,
            ],
        )
        .expect("the cut-out atlas uploads");

    let (vertices, indices) = quad();
    let mesh = pass
        .upload_mesh(desc(), &vertices, &indices)
        .expect("the quad uploads");
    assert!(mesh.has_texcoord(), "the descriptor names a texcoord at 24");

    let view = camera::frame_bounding_box(
        [-50.0, 0.0, -100.0],
        [50.0, 0.0, 0.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("the quad frames");

    let mut shoot = |atlas, alpha_test| -> usize {
        let draws = [MeshDraw {
            cull: eden_render::FaceCull::None,
            mesh: &mesh,
            transform: Transform::IDENTITY,
            base_colour: [1.0, 1.0, 1.0],
            atlas: Some(atlas),
            // The framebuffer blend stays OFF in every draw. This file
            // measures the cut-out, and a blended draw would make coverage a
            // function of the equation as well as the test.
            blend: None,
            alpha_test,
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
        let pixels = target.finish(builder).expect("submit and read back");
        covered(&pixels)
    };

    let geq = |reference: u8| {
        Some(AlphaTest {
            greater_equal: true,
            reference: f32::from(reference) / 255.0,
        })
    };
    let leq = |reference: u8| {
        Some(AlphaTest {
            greater_equal: false,
            reference: f32::from(reference) / 255.0,
        })
    };

    // Draw 1 — the control. Nothing below means anything if this is zero.
    let untested = shoot(opaque_half, None);
    assert!(
        untested > 0,
        "the untested quad drew nothing, so the frame is empty and no discard can be measured"
    );

    // Draws 2 and 3 — one comparison, two references.
    assert_eq!(
        shoot(opaque_half, geq(0x40)),
        untested,
        "GEQUAL 0x40 against alpha 0x80 must keep every texel"
    );
    assert_eq!(
        shoot(opaque_half, geq(0xC0)),
        0,
        "GEQUAL 0xC0 against alpha 0x80 must discard every texel; a kept quad means the reference \
         is not read"
    );

    // Draws 4 and 5 — the same two references, the other comparison.
    assert_eq!(
        shoot(opaque_half, leq(0xC0)),
        untested,
        "LESSEQUAL 0xC0 against alpha 0x80 must keep every texel"
    );
    assert_eq!(
        shoot(opaque_half, leq(0x40)),
        0,
        "LESSEQUAL 0x40 against alpha 0x80 must discard every texel; a kept quad means the sign of \
         the mode is ignored"
    );

    // Draw 6 — a CUT-OUT, not a switch. Half the atlas is transparent, so the
    // coverage must be neither the whole quad nor nothing.
    let carved = shoot(cutout, geq(UNIFORM_ALPHA));
    assert!(
        carved > 0 && carved < untested,
        "a half-transparent atlas under GEQUAL 0x80 covered {carved} of {untested}: the test is a \
         whole-draw decision, not a per-pixel one"
    );
}
