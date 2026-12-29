//! The sky is drawn after the opaque bands and under the translucent ones
//! (`world_order`; sky band 3, water band 5), through `OffscreenMap::render` on
//! both prop paths. Needs a GPU device.
//!
//! A sky recorded after every prop would make an additive, no-write part vanish
//! wherever only sky is behind it: z == w under `LESS_OR_EQUAL` passes wherever
//! nothing wrote depth.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use std::{f32::consts::TAU, num::NonZeroU16};

use eden_assets::model::MeshDesc;
use eden_render::WorldFrame;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::sky::SkyFrame;
use eden_render::{
    Blend, BlendFactor, DepthRule, DrawBand, PartAppearance, PartGeometry, SceneCamera, ScenePose,
    Subject, Transform,
};

use crate::common;

const EXTENT: [u32; 2] = [64, 64];
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const FOV_Y: f32 = std::f32::consts::FRAC_PI_6;
/// The portal's blend: `SRCALPHA / ONE`.
const ADDITIVE: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::One,
};

fn map_or_skip() -> Option<OffscreenMap> {
    let framing = SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV_Y,
    };
    common::map_or_skip(
        "the sky translucent order",
        EXTENT,
        framing,
        &eden_render::light::rig_uniform(),
    )
}

/// A can of radius 1000: a wall from z = 0 to z = -1000 and a lid, in the sky
/// shell's layout (stride 24: position, diffuse at 12, uv at 16).
/// `sky/tests.rs`' fixture, reduced.
fn shell() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    const SEGMENTS: u16 = 24;
    const R: f32 = 1000.0;
    let mut vertices = Vec::new();
    for [height, radius, v] in [[0.0_f32, 1.0, 1.0], [1.0, 1.0, 0.25], [1.0, 0.0, 0.0]] {
        for i in 0..SEGMENTS {
            let t = f32::from(i) / 23.0;
            let angle = TAU * t;
            for c in [
                angle.cos() * radius * R,
                angle.sin() * radius * R,
                -height * R,
            ] {
                vertices.extend_from_slice(&c.to_le_bytes());
            }
            vertices.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
            for c in [1.0 - t, v] {
                vertices.extend_from_slice(&c.to_le_bytes());
            }
        }
    }
    let mut indices = Vec::new();
    for r in 0..2_u16 {
        let (r0, r1) = (r * SEGMENTS, (r + 1) * SEGMENTS);
        for j in 0..SEGMENTS - 1 {
            for index in [r0 + j, r1 + j + 1, r0 + j + 1, r0 + j, r1 + j, r1 + j + 1] {
                indices.extend_from_slice(&index.to_le_bytes());
            }
        }
    }
    let desc = MeshDesc {
        texcoord0_offset: NonZeroU16::new(16),
        ..MeshDesc::bare(
            3 * u32::from(SEGMENTS),
            NonZeroU16::new(24).expect("24 is not zero"),
            u32::try_from(indices.len() / 2).expect("a small count"),
        )
    };
    (desc, vertices, indices)
}

/// A 100 × 100 unlit quad at y = 0 facing an eye on -y.
fn quad() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (-50.0_f32, 50.0_f32, 0.0_f32, 1.0_f32),
        (50.0, 50.0, 1.0, 1.0),
        (-50.0, -50.0, 0.0, 0.0),
        (50.0, -50.0, 1.0, 0.0),
    ] {
        for value in [x, 0.0, z, u, v] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let desc = MeshDesc {
        texcoord0_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(4, NonZeroU16::new(20).expect("20 is not zero"), 6)
    };
    (desc, vertices, indices)
}

/// One frame of a blue sky filling the view, with or without an additive,
/// no-write red quad in band 11 in front of it. `None` when the device cannot
/// take the bindless path; `direct`, its direct-record reference
/// (`Scene::set_direct_record`). Returns (centre, corner) texels.
fn frame(direct: bool, portal: bool) -> Option<([u8; 3], [u8; 3])> {
    let mut map = map_or_skip()?;
    map.scene().set_direct_record(direct);
    let (desc, vertices, indices) = shell();
    map.load_sky(desc, &vertices, &indices)
        .expect("the shell loads");
    map.set_sky_ramp(1, 1, &[0, 0, 255, 255])
        .expect("the ramp binds");
    // Eye at the origin, looking along +y from half-way up the can: the wall
    // fills a 30° view.
    let sky_camera = eden_render::camera::camera(
        [0.0; 3],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        FOV_Y,
        1.0,
        1.0,
        100_000.0,
    )
    .expect("a sky camera");
    map.set_sky_view(SkyFrame {
        view_proj: sky_camera.view_projection().cols,
        camera_z: -500.0,
        haze_color: [0.0, 0.0, 1.0],
        haze_scale: [0.0, 0.0],
        cloud_scroll: 0.0,
        cloud_scroll_2: 0.0,
        cloud_shell_scale: 1.0,
        sky_weight: 1.0,
    });

    let scene = map.scene();
    if portal {
        let atlas = scene
            .upload_atlas(1, 1, &[255, 0, 0, 128])
            .expect("the texel uploads");
        let (desc, vertices, indices) = quad();
        let id = scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [-50.0, 0.0, -50.0],
                    max: [50.0, 0.0, 50.0],
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: Some(atlas),
                    blend: Some(ADDITIVE),
                    alpha_test: None,
                },
            )
            .expect("the quad uploads");
        assert!(scene.set_draw_state(
            id,
            DepthRule {
                write: false,
                ..DepthRule::OPAQUE
            },
            DrawBand::new(11).expect("a band"),
        ));
    }
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, 0.0, 0.0],
    }));

    let pixels = map.render(CLEAR).expect("render the frame");
    let at = |x: u32, y: u32| {
        let i = ((y * EXTENT[0] + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    Some((at(EXTENT[0] / 2, EXTENT[1] / 2), at(1, 1)))
}

/// **An additive no-write part in front of the sky stays visible**, on both
/// prop paths.
///
/// Fails on the sky recorded after the translucent bands: it passes
/// `LESS_OR_EQUAL` wherever nothing wrote depth and replaces the quad with pure
/// sky.
#[test]
fn an_additive_no_write_part_in_front_of_the_sky_stays_visible() {
    for direct in [true, false] {
        let Some((sky, sky_corner)) = frame(direct, false) else {
            println!("path direct={direct} unavailable");
            continue;
        };
        let (portal, corner) = frame(direct, true).expect("the same device again");
        println!("direct={direct}: sky {sky:?} portal {portal:?} corner {corner:?}");
        assert!(
            sky[2] > 100 && sky[0] < 60,
            "the control must be blue sky: {sky:?}"
        );
        assert_eq!(corner, sky_corner, "outside the quad the sky is unchanged");
        assert!(
            portal[0] >= sky[0].saturating_add(60),
            "the portal added no red over the sky (direct={direct}): {portal:?} vs {sky:?}"
        );
        assert!(
            portal[2].saturating_add(10) >= sky[2],
            "additive keeps the sky under it: {portal:?} vs {sky:?}"
        );
    }
}
