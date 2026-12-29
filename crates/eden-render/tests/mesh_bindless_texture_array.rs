//! The bindless texture array holds what the scene's parts name, not every
//! atlas the scene ever uploaded (`mesh::bindless`, set 2).
//!
//! A `Scene` never frees an atlas (`Scene::upload_atlas`: an `AtlasId` is
//! never recycled), and the map viewer keeps one `Scene` across map switches.
//! With every upload in set 2, vulkano tracked every element on every
//! indirect draw and again at `build`: 2,000 unused atlases in the array took map 34270
//! from 6 to 36 ms of record and from 49 to 282 ms a frame.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::{
    DepthAttachment, MAX_TSS_STAGES, OffscreenTarget, PartAppearance, PartGeometry, PartId,
    RecordStats, RenderDevice, Scene, SceneCamera, ScenePose, StageDesc, StageMaterial,
    StageProgram, StageTexCoord, Subject, Transform, TssArg, TssChannel, TssOp,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
/// Superseded uploads before the drawn one: an earlier map's textures.
const SUPERSEDED: usize = 40;

/// A horizontal square facing the eye, position + normal + texcoord.
fn square(half: f32) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, y, u, v) in [
        (-half, -half, 0.0, 0.0),
        (half, -half, 1.0, 0.0),
        (half, half, 1.0, 1.0),
        (-half, half, 0.0, 1.0),
    ] {
        for value in [x, y, 0.0, 0.0, 0.0, -1.0, u, v] {
            vertices.extend_from_slice(&f32::to_le_bytes(value));
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    (vertices, indices)
}

fn desc() -> eden_assets::model::MeshDesc {
    eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(32).expect("32"), 6)
    }
}

fn load_square(scene: &mut Scene, atlas: eden_render::AtlasId) -> PartId {
    load_square_at(scene, atlas, Transform::IDENTITY)
}

fn load_square_at(scene: &mut Scene, atlas: eden_render::AtlasId, at: Transform) -> PartId {
    let (vertices, indices) = square(100.0);
    scene
        .load(
            Subject::Props,
            PartGeometry {
                desc: desc(),
                vertices: &vertices,
                indices: &indices,
                min: [-100.0, -100.0, 0.0],
                max: [100.0, 100.0, 0.0],
            },
            at,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: Some(atlas),
                blend: None,
                alpha_test: None,
            },
        )
        .expect("a part")
}

/// One bindless frame of a red-textured square. With `history`, the scene
/// first uploads [`SUPERSEDED`] green atlases and loads and clears a green
/// part, as a map switch in the viewer does.
fn frame(device: &RenderDevice, history: bool) -> (Vec<u8>, RecordStats) {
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
    if history {
        let mut last = None;
        for _ in 0..SUPERSEDED {
            last = Some(
                scene
                    .upload_atlas(1, 1, &GREEN)
                    .expect("a superseded atlas"),
            );
        }
        let _ = load_square(&mut scene, last.expect("an atlas"));
        scene.clear_subject(Subject::Props);
    }
    let red = scene
        .upload_atlas(2, 2, &RED.repeat(4))
        .expect("the drawn atlas");
    let _ = load_square(&mut scene, red);
    (shoot(&target, &mut scene), scene.last_record_stats())
}

/// Records `scene` from above the squares and reads the frame back.
fn shoot(target: &OffscreenTarget, scene: &mut Scene) -> Vec<u8> {
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -10.0, -1000.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    target.finish(builder).expect("finish")
}

/// The centre pixel's RGB.
fn centre_rgb(pixels: &[u8]) -> [u8; 3] {
    let centre = ((EXTENT[1] / 2 * EXTENT[0] + EXTENT[0] / 2) * 4) as usize;
    [pixels[centre], pixels[centre + 1], pixels[centre + 2]]
}

/// **Superseded atlases leave the texture array, and the picture does not
/// change.**
///
/// Fails when set 2 is built from every atlas the pass uploaded (the array is
/// `1 + 41 + 1` with the history), or a remap points the red part at a green
/// slot or the white texel (the pictures differ, the centre is not red). It
/// also pins the cost: an atlas no live part names must not stay.
#[test]
fn the_texture_array_holds_only_what_live_parts_name() {
    let Some(device) = device_or_skip("the bindless texture array") else {
        return;
    };
    let (fresh, fresh_stats) = frame(&device, false);
    let (switched, switched_stats) = frame(&device, true);
    assert_eq!(fresh_stats.textures, 2, "white + the red atlas");
    assert_eq!(
        switched_stats.textures, 2,
        "the superseded atlases stay out of the array: {switched_stats:?}"
    );
    let [r, g, b] = centre_rgb(&fresh);
    assert!(
        r > 32 && r > g && r > b,
        "the square samples red: {r} {g} {b}"
    );
    assert!(fresh == switched, "the history changed the picture");
}

/// Other live parts' atlases after the drawn ones: where an unremapped slot
/// word (`1 + AtlasId`) lands once superseded atlases shifted the array.
const DISTRACTORS: u8 = 4;
/// How far east each distractor sits: out of the frame, still a live part.
const FAR: f32 = 10_000.0;

/// **Stage slots 1-6 are remapped into the array like slot 0**: after
/// a superseded atlas, a 2-stage program reads slot 0 (red) and then
/// replaces it with slot 1 (blue), so the square must be blue.
///
/// Fails on: slot 0 remapped and slots 1-6 left as raw `1 + AtlasId` words
/// (`bindless::draw_data`): slot 1 then names the next array element, a yellow
/// distractor some other live part names.
#[test]
fn a_later_stage_slot_is_remapped_after_a_map_switch() {
    let Some(device) = device_or_skip("the bindless stage slots") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let depth = DepthAttachment::new(&device).expect("depth");
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_3,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    let superseded = scene
        .upload_atlas(1, 1, &GREEN)
        .expect("a superseded atlas");
    let _ = load_square(&mut scene, superseded);
    scene.clear_subject(Subject::Props);
    let red = scene.upload_atlas(1, 1, &RED).expect("slot 0's atlas");
    let blue = scene.upload_atlas(1, 1, &BLUE).expect("slot 1's atlas");
    let id = load_square(&mut scene, red);
    for k in 1..=DISTRACTORS {
        let yellow = scene.upload_atlas(1, 1, &YELLOW).expect("a distractor");
        let far = Transform::from_rows([
            [1.0, 0.0, 0.0, FAR * f32::from(k)],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        let _ = load_square_at(&mut scene, yellow, far);
    }
    let texel = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let stage = |slot: u8| StageDesc {
        colour: texel,
        alpha: texel,
        texture: Some(slot),
        tex_coord: StageTexCoord::Uv(0),
    };
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(red);
    textures[1] = Some(blue);
    assert!(scene.set_stages(
        id,
        Some(StageMaterial {
            program: StageProgram::new(&[stage(0), stage(1)]).expect("a two-stage program"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        }),
    ));
    let pixels = shoot(&target, &mut scene);
    let [r, g, b] = centre_rgb(&pixels);
    println!("slot 1 after a superseded atlas: {r} {g} {b}");
    assert!(
        b > 32 && b > r && b > g,
        "the square samples slot 1's blue: {r} {g} {b}"
    );
}
