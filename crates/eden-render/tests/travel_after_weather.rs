//! Dropping the weather's occlusion map with the AO's contact pass on
//! (`EDEN_AO=1`: it exists in every shadow mode) must leave the receivers
//! valid: a contact mask left on the surface slots, under their compare
//! sampler, makes every descriptor set built afterwards fail, so the next map's
//! terrain never uploads. Needs a GPU device.
//!
//! Replayed on an offscreen map: dynamic shadows, a map, the weather's
//! occlusion map on and drawn, the weather ending, then the next map's terrain,
//! which must build and draw.
#![allow(clippy::integer_division, reason = "test arithmetic on small fixtures")]
#![allow(
    clippy::expect_used,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects
)]

use eden_render::WorldFrame;
use eden_render::light::{CLEAR_COLOUR, TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::shadow::settings::ShadowMode;
use eden_render::terrain::pass::CameraRelative;
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{SceneCamera, camera};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 48];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const SUN: [f32; 3] = [0.6, 0.0, 0.8];

/// A flat `side x side`-vertex ground at `z`, 96 apart from `origin`.
fn ground(origin: [f32; 2], z: f32, side: u32) -> TerrainMesh {
    let heights = vec![0.0_f32; usize::try_from(side * side).expect("a count")];
    let grid = HeightGrid::new(&heights, side, side).expect("a grid");
    let placement = GridPlacement::new(
        [origin[0], origin[1], z],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a placement");
    let cells = side - 1;
    let count = usize::try_from(cells * cells).expect("a count");
    let layout = TerrainTextureLayout::new(&[1_u32], &[0_u8]).expect("a layout");
    let surface = TerrainSurface::new(layout, &vec![0_u8; count], &vec![1_u8; count], cells, cells)
        .expect("a surface");
    build_textured(&grid, &placement, &surface, 4).expect("a mesh")
}

fn env() -> TerrainEnv {
    TerrainEnv::unfogged(TerrainLight {
        ambient: [0.5, 0.5, 0.5, 1.0],
        diffuse_plus_ambient: [1.0, 1.0, 1.0, 1.0],
        sun_colour: [0.5, 0.5, 0.5],
        sun_direction: SUN,
    })
}

/// From `eye`, looking at `target`.
fn view(eye: [f32; 3], target: [f32; 3]) -> CameraRelative {
    let toward = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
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

/// **A map loads after the weather drops its occlusion map with the AO's
/// contact pass on.** Weather on (the map built and drawn), weather off, then
/// the next map's terrain: it builds, and the frame draws it (its ground
/// covers pixels the clear colour does not).
///
/// Fails in `load_terrain` ("create the terrain descriptor set") when
/// `set_occlusion(false)` puts `receiver.contact.0` back on the surface slots.
#[test]
fn the_next_map_loads_after_the_weather_drops_its_occlusion_map() {
    let Some(device) = device_or_skip("the next map after the weather") else {
        return;
    };
    let framing = SceneCamera {
        up: UP,
        axis: [1.0, 0.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let mut map = OffscreenMap::new(&device, EXTENT, framing, rig).expect("an offscreen map");
    // The contact pass, as `EDEN_AO=1` gives it in every mode.
    map.set_shadow_mode(ShadowMode::Dynamic)
        .expect("dynamic shadows");
    map.set_terrain_environment(env());

    // The first map, under the weather.
    map.load_terrain(&ground([0.0, 0.0], 0.0, 9), &[])
        .expect("the first map's terrain");
    map.set_terrain_view(
        view([384.0, -384.0, -600.0], [384.0, -385.0, 0.0]),
        [1.0, 1.0, 0.0, 0.0],
    );
    map.set_occlusion(true)
        .expect("the weather's occlusion map");
    map.render(CLEAR_COLOUR).expect("a frame in the weather");

    // The weather ends (the travel's map has none).
    map.set_occlusion(false)
        .expect("the occlusion map dropped and the receivers rebound");
    map.render(CLEAR_COLOUR).expect("a frame after the weather");

    // The travel: the next map, elsewhere and lower.
    map.load_terrain(&ground([10_000.0, 10_000.0], -500.0, 9), &[])
        .expect("the next map's terrain builds its descriptor set");
    map.set_terrain_view(
        view([10_384.0, 9_616.0, -1_100.0], [10_384.0, 9_615.0, -500.0]),
        [1.0, 1.0, 0.0, 0.0],
    );
    let pixels = map.render(CLEAR_COLOUR).expect("a frame on the next map");
    let clear = CLEAR_COLOUR.map(|c| (c.clamp(0.0, 1.0) * 255.0).round());
    let drawn = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            p.iter()
                .take(3)
                .zip(clear)
                .any(|(&a, b)| (f32::from(a) - b).abs() > 4.0)
        })
        .count();
    assert!(
        drawn > pixels.len() / 4 / 2,
        "the next map's ground covers the view: {drawn} of {} pixels",
        pixels.len() / 4
    );
}
