//! GTAO's depth-aware blur (`gtao_blur.frag`) keeps the AO's sampling pattern
//! off the receivers: the grain is held under a threshold.
//!
//! The far-fade test's corner (a floor meeting a wall, ambient light only,
//! so the frame's luma IS the ambient times the screen AO), from the NEAR
//! eye, where the AO is full strength. Grain is the high-pass of the luma:
//! each pixel against its 3x3 mean, over the pixels the AO darkens.
//!
//! At half resolution the AO is widened by each pixel's own depth: the corner
//! again, with a panel hanging before it, against the full resolution.
//!
//! `switches::set` is process-global and this file is its own test process:
//! its tests take turns ([`SWITCHES`]).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss
)]

use std::sync::{Mutex, PoisonError};

use eden_render::WorldFrame;
use eden_render::light::{CLEAR_COLOUR, TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::shadow::settings::ShadowMode;
use eden_render::terrain::pass::CameraRelative;
use eden_render::{
    PartAppearance, PartGeometry, RenderDevice, SceneCamera, ScenePose, Subject, Transform, camera,
    switches,
};

use crate::common;
use common::device_or_skip;

/// Held while a test's switches are set.
static SWITCHES: Mutex<()> = Mutex::new(());

const EXTENT: [u32; 2] = [128, 96];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
/// The floor/wall corner the eye looks at.
const CORNER: [f32; 3] = [0.0, 0.0, 0.0];
/// ~108 from the corner: past the far fade (the AO at full strength).
const NEAR_EYE: [f32; 3] = [-90.0, 0.0, -60.0];
const AMBIENT: f32 = 0.8;

/// A quad from four corners and one normal, `(vertex bytes, index bytes)`.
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

/// Ambient alone: no sun colour, so neither the sun term nor a shadow moves
/// a pixel.
fn env() -> TerrainEnv {
    TerrainEnv::unfogged(TerrainLight {
        ambient: [AMBIENT, AMBIENT, AMBIENT, 1.0],
        diffuse_plus_ambient: [AMBIENT, AMBIENT, AMBIENT, 1.0],
        sun_colour: [0.0, 0.0, 0.0],
        sun_direction: SUN,
    })
}

/// The camera the prepass and the AO run with, from `eye` toward the corner.
fn view(eye: [f32; 3]) -> CameraRelative {
    let toward = [CORNER[0] - eye[0], CORNER[1] - eye[1], CORNER[2] - eye[2]];
    let [near, far] = camera::CLIENT_NEAR_FAR;
    let cam = camera::camera(
        [0.0; 3],
        toward,
        UP,
        FOV,
        EXTENT[0] as f32 / EXTENT[1] as f32,
        near,
        far,
    )
    .expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, eye)
}

/// The floor (x -200..0, y -150..150 at z 0, normal up) and the wall in
/// front of the eye (x 0, z 0..-100, normal toward the eye), with dynamic
/// shadows (the contact prepass and the AO ride them) from `eye`; with `panel`
/// a small one hangs askew between the eye and the corner.
fn map(device: &RenderDevice, eye: [f32; 3], panel: bool) -> OffscreenMap {
    let framing = SceneCamera {
        up: UP,
        axis: [1.0, 0.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let mut map = OffscreenMap::new(device, EXTENT, framing, rig).expect("an offscreen map");
    map.set_shadow_mode(ShadowMode::Dynamic)
        .expect("dynamic shadows");
    map.set_terrain_view(view(eye), [1.0, 1.0, 0.0, 0.0]);
    map.set_terrain_environment(env());
    let floor = quad(
        [
            [-200.0, -150.0, 0.0],
            [0.0, -150.0, 0.0],
            [0.0, 150.0, 0.0],
            [-200.0, 150.0, 0.0],
        ],
        [0.0, 0.0, -1.0],
    );
    let wall = quad(
        [
            [0.0, -150.0, 0.0],
            [0.0, 150.0, 0.0],
            [0.0, 150.0, -100.0],
            [0.0, -150.0, -100.0],
        ],
        [-1.0, 0.0, 0.0],
    );
    // No edge of it runs along a row or a column of the picture.
    let hanging = quad(
        [
            [-35.0, -9.0, -7.0],
            [-35.0, 16.0, -12.0],
            [-35.0, 10.0, -52.0],
            [-35.0, -14.0, -48.0],
        ],
        [-1.0, 0.0, 0.0],
    );
    let hanging = panel.then_some((hanging, ([-35.0, -14.0, -52.0], [-35.0, 16.0, -7.0])));
    for ((vertices, indices), (min, max)) in [
        (floor, ([-200.0, -150.0, 0.0], [0.0, 150.0, 0.0])),
        (wall, ([0.0, -150.0, -100.0], [0.0, 150.0, 0.0])),
    ]
    .into_iter()
    .chain(hanging)
    {
        map.scene()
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
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("a part");
    }
    map.scene().set_pose(Some(ScenePose {
        eye,
        target: CORNER,
    }));
    map
}

/// Per-pixel luma.
fn lumas(pixels: &[u8]) -> Vec<f32> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / 3.0)
        .collect()
}

/// The mean |luma - its 3x3 mean| over the interior pixels where `ao` is
/// darker than `open` by more than 2 levels (the AO's own pixels), and
/// their count.
fn grain(ao: &[f32], open: &[f32]) -> (f32, usize) {
    let (w, h) = (EXTENT[0] as usize, EXTENT[1] as usize);
    let (mut sum, mut count) = (0.0_f32, 0_usize);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if open[i] - ao[i] <= 2.0 {
                continue;
            }
            let mut mean = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    mean += ao[(y + dy - 1) * w + x + dx - 1];
                }
            }
            sum += (ao[i] - mean / 9.0).abs();
            count += 1;
        }
    }
    (if count == 0 { 0.0 } else { sum / count as f32 }, count)
}

/// The grain limit, levels: a blurred AO measured 0.255 here, an unblurred
/// one over 0.51.
const GRAIN_MAX: f32 = 0.4;

/// **The AO is smooth and live.** Near eye, the default AO against
/// `EDEN_AO=0`: (a) over 100 pixels darker than no AO; (b) their grain
/// under [`GRAIN_MAX`] levels.
///
/// Fails (b) when the blur's horizontal dispatch is skipped and the resolve's
/// threshold is negative.
#[test]
fn the_ao_darkens_the_corner_without_grain() {
    let Some(device) = device_or_skip("the AO grain") else {
        return;
    };
    let _turn = SWITCHES.lock().unwrap_or_else(PoisonError::into_inner);
    switches::set("EDEN_AO_HALF", "0");
    let shot = |ao: &str| {
        switches::set("EDEN_AO", ao);
        let mut corner = map(&device, NEAR_EYE, false);
        lumas(&corner.render(CLEAR_COLOUR).expect("a frame"))
    };
    let ao = shot("1");
    let open = shot("0");
    let (grain, darkened) = grain(&ao, &open);
    assert!(
        darkened > 100,
        "the AO darkens the corner: {darkened} pixels"
    );
    assert!(
        grain < GRAIN_MAX,
        "the AO's grain: {grain:.3} (limit {GRAIN_MAX})"
    );
}

/// How far, in levels, a pixel's AO at half resolution may be from the full
/// one's.
const HALF_MAX: f32 = 10.0;

/// **At half resolution no line runs along an edge.** The panel is open and the
/// corner behind it dark: a pixel that takes the AO of the surface beside it is
/// far from the full resolution's.
///
/// Fails when `widened` keeps every tap, or returns the nearest texel.
#[test]
fn the_ao_at_half_resolution_keeps_to_its_surface() {
    let Some(device) = device_or_skip("the AO at half resolution") else {
        return;
    };
    let _turn = SWITCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let shot = |ao: &str, half: &str| {
        switches::set("EDEN_AO", ao);
        switches::set("EDEN_AO_HALF", half);
        let mut corner = map(&device, NEAR_EYE, true);
        lumas(&corner.render(CLEAR_COLOUR).expect("a frame"))
    };
    let (open, full, half) = (shot("0", "0"), shot("1", "0"), shot("1", "1"));
    let dark = open.iter().zip(&full).filter(|(o, f)| *o - *f > 30.0);
    assert!(dark.count() > 100, "the corner behind the panel is dark");
    let width = EXTENT[0] as usize;
    let (at, off) = full
        .iter()
        .zip(&half)
        .map(|(f, h)| (f - h).abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("pixels");
    assert!(
        off <= HALF_MAX,
        "{off} levels apart at {} {}",
        at % width,
        at.div_euclid(width)
    );
}
