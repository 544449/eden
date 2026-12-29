//! OURS: a weather batch marked soft (`Scene::set_weather_particles`' flags,
//! `scene::particles::soft`) fades where it meets the scene behind it, over the
//! frame's scene depth: the OIT pair's copy once written, else the camera
//! prepass, and in both the see-through parts' own depth. Needs a GPU device.
//!
//! The scene (up is `-Z`): an opaque grey floor at z 0, a red weather billboard
//! (300 wide, centred on the floor 400 in front of the eye, eye height 60) and,
//! 50 behind the billboard's centre strip, a blue blended quad that writes
//! depth, posed as a cape is (in the scene depth and the OIT copy, never in the
//! prepass). Its edge half makes the frame take the pair.
//!
//! One `#[test]`: `switches::set` is process-global and this file is its own
//! test process.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use eden_render::WorldFrame;
use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::mesh::PaletteMatrix;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::scene::particles::{ParticleBatch, SlotClamp, Sprite, SpriteShape};
use eden_render::shadow::settings::ShadowMode;
use eden_render::terrain::pass::CameraRelative;
use eden_render::{
    Blend, BlendFactor, DepthRule, DrawBand, PartAppearance, PartGeometry, RenderDevice,
    SceneCamera, ScenePose, StageMaterial, StageProgram, Subject, Transform, camera, switches,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [96, 96];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const EYE: [f32; 3] = [-400.0, 0.0, -60.0];
const TARGET: [f32; 3] = [0.0, 0.0, -60.0];
const ALPHA: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};

const UNMOVED: PaletteMatrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A quad from four corners, normal `-X` (toward the eye) or `-Z` (up).
fn quad(corners: [[f32; 3]; 4], normal: [f32; 3]) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for corner in corners {
        for v in corner.into_iter().chain(normal) {
            vertices.extend_from_slice(&v.to_le_bytes());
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
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(24).expect("24"), 6)
    }
}

fn env() -> TerrainEnv {
    TerrainEnv::unfogged(TerrainLight {
        ambient: [0.8, 0.8, 0.8, 1.0],
        diffuse_plus_ambient: [0.8, 0.8, 0.8, 1.0],
        sun_colour: [0.0, 0.0, 0.0],
        sun_direction: [0.6, 0.0, 0.8],
    })
}

/// The prepass's camera: the scene pose's.
fn view() -> CameraRelative {
    let toward = [TARGET[0] - EYE[0], TARGET[1] - EYE[1], TARGET[2] - EYE[2]];
    let [near, far] = camera::CLIENT_NEAR_FAR;
    let cam = camera::camera([0.0; 3], toward, UP, FOV, 1.0, near, far).expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, EYE)
}

/// One frame, the billboard `soft` or hard; RGBA8 pixels.
fn frame(device: &RenderDevice, soft: bool) -> Vec<u8> {
    let framing = SceneCamera {
        up: UP,
        axis: [1.0, 0.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let mut map = OffscreenMap::new(device, EXTENT, framing, rig).expect("an offscreen map");
    map.set_shadow_mode(ShadowMode::Dynamic)
        .expect("dynamic shadows");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    map.set_terrain_environment(env());
    let floor = quad(
        [
            [-1000.0, -1000.0, 0.0],
            [1000.0, -1000.0, 0.0],
            [1000.0, 1000.0, 0.0],
            [-1000.0, 1000.0, 0.0],
        ],
        [0.0, 0.0, -1.0],
    );
    let strip = quad(
        [
            [50.0, -40.0, 0.0],
            [50.0, 40.0, 0.0],
            [50.0, 40.0, -200.0],
            [50.0, -40.0, -200.0],
        ],
        [-1.0, 0.0, 0.0],
    );
    let scene = map.scene();
    for ((vertices, indices), (min, max), colour, blend) in [
        (
            floor,
            ([-1000.0, -1000.0, 0.0], [1000.0, 1000.0, 0.0]),
            [0.5; 3],
            None,
        ),
        (
            strip,
            ([50.0, -40.0, -200.0], [50.0, 40.0, 0.0]),
            [0.0, 0.0, 1.0],
            Some(ALPHA),
        ),
    ] {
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
                    base_colour: colour,
                    atlas: None,
                    blend,
                    alpha_test: None,
                },
            )
            .expect("a part");
        if blend.is_some() {
            assert!(scene.set_draw_state(id, DepthRule::OPAQUE, DrawBand::new(10).expect("10")));
            assert!(scene.set_palette(id, Some(&[UNMOVED])));
        }
    }
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let material = StageMaterial {
        program: StageProgram::LEGACY,
        textures: std::array::from_fn(|slot| (slot == 0).then_some(atlas)),
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let billboard = ParticleBatch {
        material,
        clamp: SlotClamp::WRAP,
        blend: Some(ALPHA),
        depth_write: false,
        depth_test: true,
        alpha_test: None,
        band: DrawBand::new(11).expect("11"),
        sprites: vec![Sprite {
            centre: [0.0, 0.0, 0.0],
            size: 300.0,
            colour: [255, 0, 0, 255],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            shape: SpriteShape::Billboard,
        }],
        triangles: Vec::new(),
        under: None,
    };
    scene.set_weather_particles(vec![billboard], vec![soft]);
    scene.set_pose(Some(ScenePose {
        eye: EYE,
        target: TARGET,
    }));
    map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame")
}

/// The red of the pixel where the ray through the billboard's plane (x 0)
/// at `(y, height above the floor)` crosses it.
fn red_at(pixels: &[u8], y: f32, height: f32) -> u8 {
    // The view looks along +x, level, from height 60: pixel offsets are
    // the tangent over the half-angle's.
    let t = (FOV / 2.0).tan();
    let distance = -EYE[0];
    let px = |v: f32, side: u32| ((v / distance / t * 0.5 + 0.5) * side as f32) as u32;
    let x = px(y, EXTENT[0]);
    let row = px(-(height + EYE[2]), EXTENT[1]);
    pixels[((row * EXTENT[0] + x) * 4) as usize]
}

/// **A soft weather billboard fades where it meets the scene, see-through
/// cloth too, with the OIT pair and without; a hard one does not.**
///
/// Fails on the soft flags ignored (nothing fades near the floor) and on the
/// soft draw reading the prepass alone (the billboard does not fade in front of
/// the blue strip, which the prepass lacks, and hides it). The probes are 5-12
/// and 50 units in front of the scene behind (the fade is 150); a point with
/// sky behind must be unchanged.
#[test]
fn a_soft_weather_billboard_fades_where_it_meets_the_scene() {
    let Some(device) = device_or_skip("soft weather particles") else {
        return;
    };
    if !device.device().enabled_features().independent_blend {
        println!("SKIPPED -- NOT A PASS: no independent blend, so no OIT pair");
        return;
    }
    // Heights over the floor at x 0: 4 (the floor ~30 behind: deep fade),
    // 100 (over the eye: the strip 50 behind in the strip's column, sky
    // beside it).
    for oit in ["1", "0"] {
        switches::set("EDEN_OIT", oit);
        let hard = frame(&device, false);
        let soft = frame(&device, true);
        let floor = (red_at(&hard, -110.0, 4.0), red_at(&soft, -110.0, 4.0));
        let strip = (red_at(&hard, 0.0, 100.0), red_at(&soft, 0.0, 100.0));
        let sky = (red_at(&hard, -110.0, 100.0), red_at(&soft, -110.0, 100.0));
        println!("EDEN_OIT={oit}: (hard, soft) floor {floor:?} strip {strip:?} sky {sky:?}");
        assert!(
            hard.iter().step_by(4).any(|&r| r > 200),
            "the control shows the red billboard"
        );
        assert!(
            u16::from(floor.1) + 60 < u16::from(floor.0),
            "EDEN_OIT={oit}: the soft billboard did not fade over the floor: {floor:?}"
        );
        assert!(
            sky.0.abs_diff(sky.1) <= 2,
            "EDEN_OIT={oit}: sky behind, unchanged: {sky:?}"
        );
        assert!(
            u16::from(strip.1) + 60 < u16::from(strip.0),
            "EDEN_OIT={oit}: the soft billboard did not fade in front of the blended strip: \
             {strip:?}"
        );
    }
}
