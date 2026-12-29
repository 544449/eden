//! The framebuffer blend equation, the game's depth-write rule and the banded,
//! back-to-front queue order on a real device, through [`Scene`] on **both** forms
//! of the bindless default — its packed indirect record and the direct-record
//! reference in caller order — so neither can drift from the other.
//!
//! # The instrument
//!
//! Unlit quads (no normal attribute, so `mesh.frag` writes the texel exactly)
//! facing the eye, each sampling a 1×1 texture of one pure colour at
//! alpha 128. With `SrcAlpha / InvSrcAlpha` a draw keeps ~50 % of what is under it,
//! so the ORDER two translucent draws landed in is readable straight off the
//! overlap pixel: the last one drawn contributes ~128, the first ~64.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use eden_render::{
    AlphaTest, Blend, BlendFactor, DepthAttachment, DepthRule, DrawBand, OffscreenTarget,
    PartAppearance, PartGeometry, RenderDevice, Scene, SceneCamera, ScenePose, Subject, Transform,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Position then texcoord 0; no normal, so the part draws unlit.
const STRIDE: u16 = 20;

const OVER: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};

fn desc() -> eden_assets::model::MeshDesc {
    eden_assets::model::MeshDesc {
        texcoord0_offset: std::num::NonZeroU16::new(12),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("20 is not zero"),
            6,
        )
    }
}

/// A 100 × 100 quad in the x / z plane at `y`, facing an eye on `-y`.
fn quad(y: f32) -> (Vec<u8>, Vec<u8>, [f32; 3], [f32; 3]) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (-50.0_f32, 50.0_f32, 0.0_f32, 1.0_f32),
        (50.0, 50.0, 1.0, 1.0),
        (-50.0, -50.0, 0.0, 0.0),
        (50.0, -50.0, 1.0, 0.0),
    ] {
        for value in [x, y, z, u, v] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    (vertices, indices, [-50.0, y, -50.0], [50.0, y, 50.0])
}

/// One quad to draw: its depth, colour, blend, alpha test and draw state.
#[derive(Clone, Copy)]
struct Card {
    y: f32,
    rgb: [u8; 3],
    blend: Option<Blend>,
    alpha_test: Option<AlphaTest>,
    write: bool,
    band: u8,
}

/// Loads `cards` in order into a fresh scene on the chosen path, draws one
/// frame from `(0, -1000, 0)` and returns the centre pixel (every card covers
/// it). `direct`: the bindless path's direct-record reference
/// (`Scene::set_direct_record`).
fn centre_pixel(device: &RenderDevice, direct: bool, cards: &[Card]) -> [u8; 3] {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let depth = DepthAttachment::new(device).expect("a depth format");
    let mut scene = Scene::new(
        device,
        target.subpass(),
        depth,
        SceneCamera {
            up: [0.0, 0.0, -1.0],
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    scene.set_direct_record(direct);
    for card in cards {
        let atlas = scene
            .upload_atlas(1, 1, &[card.rgb[0], card.rgb[1], card.rgb[2], 128])
            .expect("the texel uploads");
        let (vertices, indices, min, max) = quad(card.y);
        let id = scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc: desc(),
                    vertices: &vertices,
                    indices: &indices,
                    min,
                    max,
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: Some(atlas),
                    blend: card.blend,
                    alpha_test: card.alpha_test,
                },
            )
            .expect("the quad uploads");
        assert!(scene.set_draw_state(
            id,
            DepthRule {
                write: card.write,
                ..DepthRule::OPAQUE
            },
            DrawBand::new(card.band).expect("a band"),
        ));
    }
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, BLACK).expect("begin the pass");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let pixels = target.finish(builder).expect("read back");
    let at = ((EXTENT[1] / 2) * EXTENT[0] + EXTENT[0] / 2) as usize * 4;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

/// Runs `cards` on both paths (the bindless default's indirect record and its
/// direct-record reference), checks the two agree, and returns the pixel.
fn on_both_paths(device: &RenderDevice, cards: &[Card]) -> [u8; 3] {
    let direct = centre_pixel(device, true, cards);
    let indirect = centre_pixel(device, false, cards);
    assert_eq!(
        direct, indirect,
        "the indirect record and the direct reference disagree"
    );
    indirect
}

const fn card(y: f32, rgb: [u8; 3]) -> Card {
    Card {
        y,
        rgb,
        blend: Some(OVER),
        alpha_test: None,
        write: false,
        band: 11,
    }
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// **(a) A translucent part blends over an opaque one.**
///
/// With the translucent card's `blend: None` the overlap is pure red and the
/// green underneath is gone.
#[test]
fn a_translucent_part_blends_over_an_opaque_one() {
    let Some(device) = device_or_skip("translucent over opaque") else {
        return;
    };
    let opaque = Card {
        blend: None,
        write: true,
        band: 2,
        ..card(0.0, GREEN)
    };
    let pixel = on_both_paths(&device, &[card(-100.0, RED), opaque]);
    println!("(a) {pixel:?}");
    assert!(
        pixel[0] > 100 && pixel[1] > 100,
        "red over green at 50 % must keep both: {pixel:?}"
    );
}

/// **(b) Translucent parts draw far to near whatever order they were loaded
/// in.** Near red and far blue: drawn far-first the red lands last and keeps
/// ~128 against blue's ~64.
///
/// With the painter sort removed, near-first submission draws red first and
/// blue wins.
#[test]
fn translucent_parts_draw_far_to_near_whatever_their_submission_order() {
    let Some(device) = device_or_skip("far to near") else {
        return;
    };
    let near_first = on_both_paths(&device, &[card(-100.0, RED), card(0.0, BLUE)]);
    let far_first = on_both_paths(&device, &[card(0.0, BLUE), card(-100.0, RED)]);
    println!("(b) near-first {near_first:?} far-first {far_first:?}");
    for pixel in [near_first, far_first] {
        assert!(
            pixel[0] > pixel[2].saturating_add(30),
            "the NEAR red must be drawn last and dominate: {pixel:?}"
        );
    }
}

/// **(c) A translucent part that does not write depth does not occlude a
/// later one.** Band order puts the NEAR red (band 4) before the FAR blue
/// (band 11); with red's depth write off, blue still lands on top.
///
/// With red's `write: true`, blue fails the depth test and the overlap has no
/// blue.
#[test]
fn a_part_that_does_not_write_depth_does_not_occlude_a_later_one() {
    let Some(device) = device_or_skip("no depth write") else {
        return;
    };
    let near = Card {
        band: 4,
        ..card(-100.0, RED)
    };
    let pixel = on_both_paths(&device, &[near, card(0.0, BLUE)]);
    println!("(c) {pixel:?}");
    assert!(
        pixel[2] > 100,
        "the far blue, drawn after the near red, must show: {pixel:?}"
    );
}

/// **(d) A cut-out still discards** on both paths, next to a lower reference
/// that keeps the same texel.
///
/// With the alpha test dropped from the bindless per-draw data, the cut-out is
/// drawn (both forms read the same per-draw data).
#[test]
fn a_cut_out_still_discards_on_both_paths() {
    let Some(device) = device_or_skip("cut-out") else {
        return;
    };
    let cut = |reference: f32| Card {
        blend: None,
        alpha_test: Some(AlphaTest {
            greater_equal: true,
            reference,
        }),
        write: true,
        band: 2,
        ..card(0.0, GREEN)
    };
    let discarded = on_both_paths(&device, &[cut(0.75)]);
    let kept = on_both_paths(&device, &[cut(0.25)]);
    println!("(d) discarded {discarded:?} kept {kept:?}");
    assert_eq!(discarded, [0, 0, 0], "alpha 0.5 under GEQUAL 0.75 is cut");
    assert!(
        kept[1] > 200,
        "alpha 0.5 under GEQUAL 0.25 is kept: {kept:?}"
    );
}
