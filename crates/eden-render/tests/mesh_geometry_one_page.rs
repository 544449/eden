//! Parts reserved together share one geometry page, so the bindless record
//! draws them in one indirect command (`Scene::reserve_geometry`).
//!
//! The bindless record cuts its indirect stream at every page switch, and
//! vulkano's `build()` costs per command. Map 34270's props and foliage filled
//! five 16 MiB pages: 184 commands and 31.5 ms of `build()` a frame; reserved
//! into one page, 41 commands and 10.7 ms, md5-identical frames (headless
//! bench).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::{
    DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry, RecordStats, RenderDevice,
    Scene, SceneCamera, ScenePose, Subject, Transform,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const STRIDE: u16 = 32;
/// Vertices per part: 9.6 MB at the stride, so no two fit one 16 MiB page.
const VERTEX_COUNT: u32 = 300_000;
const PARTS: usize = 3;

/// A square facing the eye in the first four vertices, position + normal +
/// texcoord, padded with unused vertices to [`VERTEX_COUNT`].
fn big_square() -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, y, u, v) in [
        (-100.0, -100.0, 0.0, 0.0),
        (100.0, -100.0, 1.0, 0.0),
        (100.0, 100.0, 1.0, 1.0),
        (-100.0, 100.0, 0.0, 1.0),
    ] {
        for value in [x, y, 0.0_f32, 0.0, 0.0, -1.0, u, v] {
            vertices.extend_from_slice(&f32::to_le_bytes(value));
        }
    }
    let count = usize::try_from(VERTEX_COUNT).expect("a usize");
    vertices.resize(count * usize::from(STRIDE), 0);
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    (vertices, indices)
}

fn geometry<'a>(vertices: &'a [u8], indices: &'a [u8]) -> PartGeometry<'a> {
    PartGeometry {
        desc: eden_assets::model::MeshDesc {
            normal_offset: std::num::NonZeroU16::new(12),
            texcoord0_offset: std::num::NonZeroU16::new(24),
            ..eden_assets::model::MeshDesc::bare(
                VERTEX_COUNT,
                std::num::NonZeroU16::new(STRIDE).expect("32"),
                6,
            )
        },
        vertices,
        indices,
        min: [-100.0, -100.0, 0.0],
        max: [100.0, 100.0, 0.0],
    }
}

/// One bindless frame of [`PARTS`] big squares, reserved first or not.
fn frame(device: &RenderDevice, reserve: bool) -> RecordStats {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_3,
    };
    let depth = DepthAttachment::new(device).expect("depth");
    let mut scene = Scene::new(
        device,
        target.subpass(),
        depth,
        framing,
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    let (vertices, indices) = big_square();
    if reserve {
        scene
            .reserve_geometry((0..PARTS).map(|_| geometry(&vertices, &indices)))
            .expect("reserve");
    }
    for _ in 0..PARTS {
        scene
            .load(
                Subject::Props,
                geometry(&vertices, &indices),
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("a part");
    }
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -10.0, -1000.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let stats = scene.last_record_stats();
    target.finish(builder).expect("finish");
    stats
}

/// Position-only vertices (stride 12): the square, padded to `count`.
const POSITION_STRIDE: u16 = 12;
/// An odd count, so the stride-12 part's bytes are not a multiple of 32 and
/// the next stride-32 part needs `place`'s padding (20 bytes) before it.
const ODD_COUNT: u32 = 300_001;

/// A position-only square padded to [`ODD_COUNT`] vertices.
fn thin_square() -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, y) in [
        (-100.0_f32, -100.0_f32),
        (100.0, -100.0),
        (100.0, 100.0),
        (-100.0, 100.0),
    ] {
        for value in [x, y, 0.0] {
            vertices.extend_from_slice(&f32::to_le_bytes(value));
        }
    }
    let count = usize::try_from(ODD_COUNT).expect("a usize");
    vertices.resize(count * usize::from(POSITION_STRIDE), 0);
    let (_, indices) = big_square();
    (vertices, indices)
}

fn thin_geometry<'a>(vertices: &'a [u8], indices: &'a [u8]) -> PartGeometry<'a> {
    PartGeometry {
        desc: eden_assets::model::MeshDesc {
            vertex_count: ODD_COUNT,
            stride: std::num::NonZeroU16::new(POSITION_STRIDE).expect("12"),
            normal_offset: None,
            texcoord0_offset: None,
            ..geometry(vertices, indices).desc
        },
        ..geometry(vertices, indices)
    }
}

/// One bindless frame of a stride-12 part then two stride-32 parts (> one
/// 16 MiB page together), reserved first.
fn mixed_frame(device: &RenderDevice) -> RecordStats {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_3,
    };
    let depth = DepthAttachment::new(device).expect("depth");
    let mut scene = Scene::new(
        device,
        target.subpass(),
        depth,
        framing,
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    let (thin_vertices, thin_indices) = thin_square();
    let (vertices, indices) = big_square();
    let parts = || {
        std::iter::once(thin_geometry(&thin_vertices, &thin_indices))
            .chain((0..2).map(|_| geometry(&vertices, &indices)))
    };
    scene.reserve_geometry(parts()).expect("reserve");
    for part in parts() {
        scene
            .load(
                Subject::Props,
                part,
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("a part");
    }
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -10.0, -1000.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let stats = scene.last_record_stats();
    target.finish(builder).expect("finish");
    stats
}

/// **The reserve counts `place`'s alignment padding**: a stride-12 part of an
/// odd vertex count puts the next stride-32 part 20 bytes past its end, and the
/// page (sized to the batch, > 16 MiB) must still hold all three. Fails on: the
/// reserve summing bare `vertex_count * stride` -- the last part spills into a
/// second page (two binds).
#[test]
fn a_reserve_counts_the_padding_between_strides() {
    let Some(device) = device_or_skip("one geometry page, mixed strides") else {
        return;
    };
    let stats = mixed_frame(&device);
    assert_eq!(
        stats.buffer_binds, 1,
        "the padded batch shares one page: {stats:?}"
    );
}

/// **Reserved parts share one page: one indirect command, one buffer bind.**
///
/// Fails when `reserve_geometry` opens no page, or one sized short of the batch
/// (with `place`'s padding), so the parts spill into further pages and the
/// record cuts a command at each switch. The unreserved control (three pages,
/// three commands) catches a page that holds two parts anyway.
#[test]
fn reserved_parts_share_one_page_and_one_indirect_command() {
    let Some(device) = device_or_skip("one geometry page") else {
        return;
    };
    let spread = frame(&device, false);
    assert_eq!(
        (spread.recorded, spread.commands, spread.buffer_binds),
        (PARTS, PARTS, PARTS),
        "control: unreserved, each part opens its own page: {spread:?}"
    );
    let pooled = frame(&device, true);
    assert_eq!(
        (pooled.recorded, pooled.commands, pooled.buffer_binds),
        (PARTS, 1, 1),
        "reserved, the parts share one page: {pooled:?}"
    );
}
