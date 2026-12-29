//! `OffscreenMap` renders what it is given, and nothing when it is given
//! nothing -- the headless half of the map viewer, on a real device.
//!
//! The retail half (a real map shot to a PNG) is `eden-cli`'s
//! `a_real_map_shot_headless_is_a_png_that_is_not_all_clear`; this is the
//! synthetic one that runs without the archive.

// Test scaffolding: a build failure other than a missing device is a test
// failure, and a readback texel is indexed within `chunks_exact(4)` or at
// the frame's centre (constant extents).
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use eden_render::SceneCamera;
use eden_render::WorldFrame;
use eden_render::light::rig_uniform;
use eden_render::offscreen_map::OffscreenMap;

use crate::common;

const EXTENT: [u32; 2] = [128, 96];
/// A clear no lit part can be: saturated magenta.
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];

fn framing() -> SceneCamera {
    SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, 1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    }
}

/// A map shot, or `None` after announcing a skip (`tests/common`).
fn map_or_skip() -> Option<OffscreenMap> {
    common::map_or_skip("the offscreen map", EXTENT, framing(), &rig_uniform())
}

/// Pixels that are not the clear colour.
fn covered(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| !(t[0] > 250 && t[1] < 5 && t[2] > 250))
        .count()
}

/// **A LOADED SUBJECT DRAWS; AN EMPTY MAP IS THE CLEAR COLOUR.**
///
/// Fails on: `OffscreenMap::render` not recording the scene (the loaded frame
/// comes back all clear); a clear that is not applied or a readback of the
/// wrong image (the empty frame is not all clear).
#[test]
fn a_loaded_subject_draws_and_an_empty_map_is_the_clear_colour() {
    let Some(mut empty) = map_or_skip() else {
        return;
    };
    let blank = empty.render(CLEAR).expect("render the empty map");
    assert_eq!(blank.len(), (EXTENT[0] * EXTENT[1] * 4) as usize);
    assert_eq!(
        covered(&blank),
        0,
        "nothing was loaded, so nothing may draw"
    );

    let mut loaded = map_or_skip().expect("a device, since the first built");
    loaded
        .scene()
        .load_placeholder()
        .expect("load the placeholder subject");
    let frame = loaded.render(CLEAR).expect("render the loaded map");
    // `EDEN_PICTURE_OUT=<dir>`: the frame kept as a PNG (the macOS CI's
    // headless shot, uploaded as an artifact).
    if let Some(dir) = std::env::var_os("EDEN_PICTURE_OUT") {
        let png = eden_render::png::rgba8_to_png(&frame, EXTENT).expect("encode the frame");
        std::fs::write(std::path::Path::new(&dir).join("offscreen_map.png"), png)
            .expect("write the frame");
    }
    let drawn = covered(&frame);
    assert!(
        drawn > 100,
        "the placeholder covered {drawn} pixels; the scene is not recorded"
    );
}

/// A quad in the `x`/`z` plane facing the framing's eye (`-y`), with UVs:
/// position, normal, texcoord (stride 32).
fn textured_quad(half: f32) -> (eden_assets::model::MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (-half, 0.0, 0.0, 0.0),
        (half, 0.0, 1.0, 0.0),
        (half, -2.0 * half, 1.0, 1.0),
        (-half, -2.0 * half, 0.0, 1.0),
    ] {
        for value in [x, 0.0, z, 0.0, -1.0, 0.0, u, v] {
            vertices.extend_from_slice(&f32::to_le_bytes(value));
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    let desc = eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(32).expect("32"), 6)
    };
    (desc, vertices, indices)
}

/// Three frames of a quad drawn with a green atlas, uploaded at once or
/// queued (`Scene::queue_atlas`), on the bindless path, indirect or its
/// direct-record reference (`Scene::set_direct_record`); `None` after a skip
/// (or no bindless path on this device).
fn textured_frames(queued: bool, direct: bool) -> Option<Vec<Vec<u8>>> {
    const HALF: f32 = 50.0;
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    let mut map = map_or_skip()?;
    map.scene().set_direct_record(direct);
    let texels = GREEN.repeat(4);
    let atlas = if queued {
        let atlas = map.scene().queue_atlas(2, 2, &texels).expect("queue");
        assert_eq!(map.scene().queued_atlas_count(), 1, "queued, not uploaded");
        atlas
    } else {
        map.scene().upload_atlas(2, 2, &texels).expect("upload")
    };
    let (desc, vertices, indices) = textured_quad(HALF);
    map.scene()
        .load(
            eden_render::Subject::Props,
            eden_render::PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-HALF, 0.0, -2.0 * HALF],
                max: [HALF, 0.0, 0.0],
            },
            eden_render::Transform::IDENTITY,
            eden_render::PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: Some(atlas),
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the quad loads");
    let frames = (0..3)
        .map(|_| map.render(CLEAR).expect("a frame"))
        .collect();
    assert_eq!(map.scene().queued_atlas_count(), 0, "the frame took it");
    Some(frames)
}

/// **A QUEUED ATLAS DRAWS ON ITS FIRST FRAME AS AN UPLOADED ONE DOES**, and
/// on the frames after it, once it has settled (untracked in the bindless
/// array).
///
/// Fails on: `OffscreenMap::render` not submitting the queue before its frame
/// (the quad samples an image never written, and the queue is not empty after
/// it), or a settled atlas left in a layout its descriptors do not name (the
/// later frames differ).
#[test]
fn a_queued_atlas_draws_from_its_first_frame_as_an_uploaded_one() {
    for direct in [true, false] {
        let (Some(uploaded), Some(queued)) = (
            textured_frames(false, direct),
            textured_frames(true, direct),
        ) else {
            continue;
        };
        assert!(
            covered(&uploaded[0]) > 100,
            "direct {direct}: the quad did not draw"
        );
        let centre = {
            let at = ((EXTENT[1] / 2 * EXTENT[0] + EXTENT[0] / 2) * 4) as usize;
            [uploaded[0][at], uploaded[0][at + 1], uploaded[0][at + 2]]
        };
        assert!(
            centre[1] > centre[0] && centre[1] > centre[2],
            "direct {direct}: the centre samples the green atlas: {centre:?}"
        );
        for (frame, (a, b)) in uploaded.iter().zip(&queued).enumerate() {
            assert!(a == b, "direct {direct}: frame {frame} differs");
        }
    }
}

/// **The map renderer's descriptor sets build and draw in every shadow mode, on
/// both prop paths.** A set write that names a binding the compiled
/// `mesh.frag` does not declare (`VUID-VkWriteDescriptorSet-dstBinding-00315`,
/// the `.spv` and the writes out of step) turns the window white. `WindowUi`
/// builds the same `Scene`/`MeshPass` sets and calls the same `set_shadow`, so
/// this is that path without a surface. Fails on: any set write/layout mismatch
/// at construction or on a mode switch, or a frame that no longer records.
#[test]
fn the_map_renderer_builds_and_draws_in_every_shadow_mode_on_both_paths() {
    use eden_render::shadow::settings::ShadowMode;
    for direct in [true, false] {
        let Some(mut map) = map_or_skip() else {
            return;
        };
        map.scene().set_direct_record(direct);
        map.scene()
            .load_placeholder()
            .expect("load the placeholder subject");
        for mode in [ShadowMode::Off, ShadowMode::Baked, ShadowMode::Dynamic] {
            map.set_shadow_mode(mode)
                .unwrap_or_else(|error| panic!("{mode:?}, direct {direct}: {error}"));
            assert_eq!(map.shadow_mode(), mode);
            let frame = map
                .render(CLEAR)
                .unwrap_or_else(|error| panic!("{mode:?}, direct {direct}: {error}"));
            assert!(
                covered(&frame) > 100,
                "{mode:?}, direct {direct}: the placeholder did not draw"
            );
        }
    }
}
