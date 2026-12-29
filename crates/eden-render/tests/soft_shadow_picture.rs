//! OURS: the soft edges of the sun's shadows (`shadow_sample.glsl`), in whole
//! frames of an offscreen map: wider the farther the shade falls, as dark in
//! sum as the hard edge, on level ground and on slopes, on the terrain and on
//! a model; and gone as if they had never been there. And the strength of a
//! shadow, which counts once however many casters throw it. Needs a GPU device.
//!
//! The eye stands 600 above the ground and looks straight down. A level square
//! throws the edge of its shade on the picture's middle, lit to the right.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division
)]

use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::shadow::ShadowWeather;
use eden_render::shadow::settings::ShadowMode;
use eden_render::terrain::pass::CameraRelative;
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{
    Blend, BlendFactor, PartAppearance, PartGeometry, RenderDevice, SceneCamera, ScenePose,
    Subject, Transform, WorldFrame, camera,
};

use crate::common;
use common::device_or_skip;

const SIZE: u32 = 256;
const FOV: f32 = std::f32::consts::FRAC_PI_6;
/// The picture's up: the eye looks down the world's.
const UP: [f32; 3] = [0.0, 1.0, 0.0];
/// The middle of the picture on the ground, at `z` 0.
const MIDDLE: [f32; 3] = [384.0, -384.0, 0.0];
const EYE_HEIGHT: f32 = 600.0;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
/// Softer than the game draws them, so the edge is many pixels wide.
const SOFT: Option<[f32; 2]> = Some([2.0, 0.05]);

/// World units a pixel covers on level ground.
fn unit() -> f32 {
    2.0 * EYE_HEIGHT * (FOV / 2.0).tan() / SIZE as f32
}

/// An empty map in the sun, seen from above.
fn map(device: &RenderDevice) -> OffscreenMap {
    let env = TerrainEnv::unfogged(TerrainLight {
        ambient: [0.1, 0.1, 0.1, 1.0],
        diffuse_plus_ambient: [0.9, 0.9, 0.9, 1.0],
        sun_colour: [1.0; 3],
        sun_direction: SUN,
    });
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, 0.0, 1.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env, Vec::new()).rig();
    let mut map = OffscreenMap::new(device, [SIZE, SIZE], framing, rig).expect("an offscreen map");
    map.set_shadow_mode(ShadowMode::Dynamic).expect("the mode");
    map.set_terrain_environment(env);
    let eye = [MIDDLE[0], MIDDLE[1], -EYE_HEIGHT];
    let [near, far] = camera::CLIENT_NEAR_FAR;
    let look = camera::camera([0.0; 3], [0.0, 0.0, 1.0], UP, FOV, 1.0, near, far).expect("a view");
    map.set_terrain_view(
        CameraRelative::new(look.view_projection().cols, eye),
        // The ground's own colour, no tiles.
        [0.0; 4],
    );
    map.scene().set_pose(Some(ScenePose {
        eye,
        target: MIDDLE,
    }));
    map
}

/// Ground through [`MIDDLE`] that rises to the right by `slope`.
fn ground(slope: f32) -> TerrainMesh {
    const SIDE: u32 = 9;
    let count = |side: u32| usize::try_from(side * side).expect("a count");
    let height = |i: u32| -slope * ((i % SIDE) as f32 * 96.0 - MIDDLE[0]);
    let heights: Vec<f32> = (0..SIDE * SIDE).map(height).collect();
    let grid = HeightGrid::new(&heights, SIDE, SIDE).expect("a grid");
    let placement = GridPlacement::new(
        [0.0; 3],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a placement");
    let cells = SIDE - 1;
    let layout = TerrainTextureLayout::new(&[1_u32], &[0_u8]).expect("a layout");
    let surface = TerrainSurface::new(
        layout,
        &vec![0_u8; count(cells)],
        &vec![1_u8; count(cells)],
        cells,
        cells,
    )
    .expect("a surface");
    build_textured(&grid, &placement, &surface, 4).expect("a mesh")
}

/// A model: a square, `half` to each side of `(x, y)` from above, that rises
/// to the right by `slope` through `z`.
fn square(map: &mut OffscreenMap, at: [f32; 3], half: f32, slope: f32) {
    square_of(map, at, half, slope, None);
}

/// [`square`], see-through with the texel `glass` (straight RGBA) if given.
fn square_of(
    map: &mut OffscreenMap,
    [x, y, z]: [f32; 3],
    half: f32,
    slope: f32,
    glass: Option<[u8; 4]>,
) {
    let atlas = glass.map(|texel| map.scene().upload_atlas(1, 1, &texel).expect("a texel"));
    let long = slope.hypot(1.0);
    let normal = [-slope / long, 0.0, -1.0 / long];
    let mut vertices = Vec::new();
    for (dx, dy) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
        let place = [x + dx, y + dy, z - slope * dx];
        for v in place.into_iter().chain(normal).chain([0.5; 2]) {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let rise = slope.abs() * half;
    let indices: Vec<u8> = [0_u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let desc = eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(32).expect("32"), 6)
    };
    map.scene()
        .load(
            Subject::Props,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [x - half, y - half, z - rise],
                max: [x + half, y + half, z + rise],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [0.5; 3],
                atlas,
                blend: atlas.map(|_| Blend {
                    src: BlendFactor::SrcAlpha,
                    dst: BlendFactor::InvSrcAlpha,
                }),
                alpha_test: None,
            },
        )
        .expect("a part");
}

/// What the shade falls on: the terrain or a model, by its slope.
#[derive(Clone, Copy, Debug)]
enum Floor {
    Terrain(f32),
    Model(f32),
}

/// `floor` under the edge of a square `height` above the middle.
fn scene(device: &RenderDevice, floor: Floor, height: f32) -> OffscreenMap {
    let mut map = map(device);
    match floor {
        Floor::Terrain(slope) => map.load_terrain(&ground(slope), &[]).expect("the ground"),
        Floor::Model(slope) => square(&mut map, MIDDLE, 300.0, slope),
    }
    // The sun throws it by .75 of its height to the right.
    let half = 150.0;
    let [x, y, _] = MIDDLE;
    let left = height * SUN[0] / SUN[2] + half;
    square(&mut map, [x - left, y, -height], half, 0.0);
    map
}

/// How light the picture is from `from` world units right of its middle on,
/// 0 in full shade to 1 in the sun: the mean of 16 rows for each pixel. The
/// edge runs along them, so they are alike: no pattern of dots.
fn row(frame: &[u8], from: f32) -> Vec<f32> {
    let at = |x: u32| {
        let rows = (SIZE / 2 - 8..SIZE / 2 + 8).map(|y| {
            let green = usize::try_from((y * SIZE + x) * 4 + 1).expect("an index");
            f32::from(frame[green])
        });
        let (low, high) = rows
            .clone()
            .fold((255.0_f32, 0.0_f32), |(l, h), v| (l.min(v), h.max(v)));
        assert!(high - low < 6.0, "a pattern at {x}: {low} to {high}");
        rows.sum::<f32>() / 16.0
    };
    let first = (0..SIZE)
        .find(|&x| (x as f32 + 0.5 - SIZE as f32 / 2.0) * unit() >= from)
        .expect("in the picture");
    let (dark, light) = (at(first), at(SIZE - 1));
    assert!(light > dark + 40.0, "shade and sun: {dark} {light}");
    (first..SIZE)
        .map(|x| (at(x) - dark) / (light - dark))
        .collect()
}

/// World units over which a row goes from shade to sun.
fn width(row: &[f32]) -> f32 {
    let part = row.iter().filter(|v| (0.03..=0.97).contains(*v)).count();
    part as f32 * unit()
}

/// The world units of shade in a row.
fn shade(row: &[f32]) -> f32 {
    row.iter().map(|v| 1.0 - v).sum::<f32>() * unit()
}

/// **A tall thing's shade is soft far from its foot and sharp near it**, on
/// the ground and on a model: about as wide as the disk that the spread makes
/// of the distance, never wider than 16 times the least.
///
/// Fails far off with `wide = least` in `shadow_sample.glsl` or
/// `GAME_SOFT_HEIGHT` 0, at the cap when `wide` is not held to `search`, and
/// draws no picture without `depth_write`.
#[test]
fn a_tall_caster_is_softer_far_from_its_foot() {
    let Some(device) = device_or_skip("the soft edge") else {
        return;
    };
    for floor in [Floor::Terrain(0.0), Floor::Model(0.0)] {
        let edge = |height: f32, soft| {
            let mut map = scene(&device, floor, height);
            map.set_soft_shadows(soft).expect("the soft edges");
            // Right of the square itself.
            width(&row(&map.render(BLACK).expect("a frame"), -0.6 * height))
        };
        let widths = [20.0, 200.0, 400.0].map(|height| edge(height, SOFT));
        // The disk lies across the light, so it is longer on the ground.
        let disk = |height: f32| 2.0 * 0.05 * height / SUN[2] / SUN[2];
        assert!(widths[0] < 8.0, "{floor:?}: at the foot {widths:?}");
        for (got, height) in widths.into_iter().zip([20.0, 200.0, 400.0]).skip(1) {
            let want = disk(height);
            assert!(
                got > 0.6 * want && got < 1.1 * want,
                "{floor:?}: {height} up {got}, for {want}"
            );
        }
        let capped = edge(400.0, Some([0.5, 0.05]));
        assert!(
            capped > 8.0 && capped < 26.0,
            "{floor:?}: no wider than 16 times the least: {capped}"
        );
        let hard = edge(400.0, None);
        assert!(hard < 5.0, "{floor:?}: hard {hard}");
    }
}

/// **A soft edge lies where the hard one does**: it takes from the sun's side
/// what it gives to the shade's, on slopes toward and away from the sun too.
///
/// Fails with `slope` 0 in `game_soft_tap` (the ground shades itself).
#[test]
fn a_soft_edge_lies_where_the_hard_one_does() {
    let Some(device) = device_or_skip("where the soft edge lies") else {
        return;
    };
    for slope in [0.0, 0.8, -0.6] {
        for floor in [Floor::Terrain(slope), Floor::Model(slope)] {
            let mut map = scene(&device, floor, 300.0);
            let mut shaded = |soft| {
                map.set_soft_shadows(soft).expect("the soft edges");
                shade(&row(&map.render(BLACK).expect("a frame"), -60.0))
            };
            let (hard, soft) = (shaded(None), shaded(SOFT));
            assert!(
                (hard - soft).abs() < 1.5,
                "{floor:?}: {soft} units of shade, hard {hard}"
            );
        }
    }
}

/// **A shadow of a set strength is as dark behind a solid caster, an opaque
/// see-through one and both**, on the ground and on a model; a half see-through
/// one alone stays paler, a coloured one keeps its colour.
///
/// Fails behind both when the see-through casters' light is weakened by the
/// strength on its own in `shadow_sample.glsl`.
#[test]
fn a_weak_shadow_is_not_darker_behind_two_casters() {
    const SOLID: Option<[u8; 4]> = Some([0, 0, 0, 255]);
    let Some(device) = device_or_skip("the strength behind two casters") else {
        return;
    };
    for floor in [Floor::Terrain(0.0), Floor::Model(0.0)] {
        let cast_on = |(solid, glass): (bool, Option<[u8; 4]>)| {
            let mut map = map(&device);
            match floor {
                Floor::Terrain(slope) => {
                    map.load_terrain(&ground(slope), &[]).expect("the ground");
                }
                Floor::Model(slope) => square(&mut map, MIDDLE, 300.0, slope),
            }
            let mut cast = |height: f32, glass| {
                let left = height * SUN[0] / SUN[2] + 150.0;
                let at = [MIDDLE[0] - left, MIDDLE[1], -height];
                square_of(&mut map, at, 150.0, 0.0, glass);
            };
            if solid {
                cast(200.0, None);
            }
            if glass.is_some() {
                cast(190.0, glass);
            }
            map
        };
        // The picture's colour in the shade, the mean of 8 by 8 pixels.
        let shade = |map: &mut OffscreenMap, strength: f32| {
            map.set_shadow_weather(ShadowWeather {
                strength_scale: strength,
                ..ShadowWeather::NONE
            });
            let frame = map.render(BLACK).expect("a frame");
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few pixels"
            )]
            let left = (60.0 / unit()) as u32;
            [0, 1, 2].map(|channel| {
                let sum: f32 = (0..64)
                    .map(|i| {
                        let (x, y) = (SIZE / 2 - left + i % 8, SIZE / 2 - 4 + i / 8);
                        let at = usize::try_from((y * SIZE + x) * 4).expect("an index");
                        f32::from(frame[at + channel])
                    })
                    .sum();
                sum / 64.0
            })
        };
        let red_glass = Some([255, 0, 0, 255]);
        // Each pair of casters once; only the strength changes between frames.
        let mut maps = [
            (true, None),
            (false, red_glass),
            (true, red_glass),
            (false, None),
            (false, SOLID),
            (true, SOLID),
            (false, Some([0, 0, 0, 128])),
        ]
        .map(cast_on);
        for strength in [1.0, 0.6] {
            let [dark, red_only, red_both, bare, glass, both, half] =
                maps.each_mut().map(|map| shade(map, strength));
            let [red, green, _] = red_only;
            assert!(red > green + 20.0, "{floor:?}: red glass {red} {green}");
            let same = red_both.iter().zip(dark).all(|(b, d)| (b - d).abs() < 1.5);
            let [lit, solid, glass, both, half] = [bare, dark, glass, both, half].map(|c| c[1]);
            let all = format!("{floor:?} at {strength}: {lit} {solid} {glass} {both} {half}");
            assert!(lit > solid + 30.0, "{all}");
            assert!((glass - solid).abs() < 1.5, "see-through: {all}");
            assert!((both - solid).abs() < 1.5, "both: {all}");
            let between = f32::midpoint(lit, solid);
            assert!((half - between).abs() < 3.0, "half: {all}");
            assert!(same, "red glass and a solid one: {all}");
        }
    }
}

/// **A caster nearer the sun than the shadow map reaches shades like a near
/// one**, a solid one and a see-through one.
///
/// Both fail with `ShadowSettings::pancake` off.
#[test]
fn a_caster_past_the_maps_reach_still_shades() {
    let Some(device) = device_or_skip("a caster past the map's reach") else {
        return;
    };
    let middle = |height: Option<f32>, glass| {
        let mut map = map(&device);
        map.load_terrain(&ground(0.0), &[]).expect("the ground");
        if let Some(height) = height {
            let left = height * SUN[0] / SUN[2];
            let at = [MIDDLE[0] - left, MIDDLE[1], -height];
            square_of(&mut map, at, 150.0, 0.0, glass);
        }
        let frame = map.render(BLACK).expect("a frame");
        let at = usize::try_from((SIZE / 2 * SIZE + SIZE / 2) * 4 + 1).expect("an index");
        i32::from(frame[at])
    };
    let lit = middle(None, None);
    for glass in [None, Some([0, 0, 0, 255])] {
        let (near, far) = (middle(Some(200.0), glass), middle(Some(20_000.0), glass));
        assert!(lit > near + 30, "{glass:?}: lit {lit}, near {near}");
        assert!((far - near).abs() < 2, "{glass:?}: near {near}, far {far}");
    }
}

/// **Without a spread the picture is the one from before**, to the byte, also
/// after a soft one; and where nothing casts a shade a soft picture is that
/// too. An overcast's wider taps count where they are the wider.
///
/// Fails (black) when the lights' block is not written for the soft pipelines,
/// and in [`row`] with a disk turned from pixel to pixel.
#[test]
fn the_hard_path_is_unchanged() {
    let Some(device) = device_or_skip("the hard edge") else {
        return;
    };
    for floor in [Floor::Terrain(0.4), Floor::Model(0.4)] {
        let mut map = scene(&device, floor, 200.0);
        let hard = map.render(BLACK).expect("a frame");
        let mut with = |soft, spacing| {
            map.set_shadow_weather(ShadowWeather {
                pcf_spacing: spacing,
                ..ShadowWeather::NONE
            });
            map.set_soft_shadows(soft).expect("the soft edges");
            map.render(BLACK).expect("a frame")
        };
        assert!(with(SOFT, 1.0) != hard, "{floor:?}: soft");
        assert!(with(None, 1.0) == hard, "{floor:?}: hard again");
        assert!(with(Some([0.3, 0.0]), 1.0) == hard, "{floor:?}: no spread");
        let thin = Some([0.3, 0.0001]);
        let (clear, grey) = (with(thin, 1.0), with(thin, 24.0));
        let [grey, clear] = [grey, clear].map(|frame| width(&row(&frame, -40.0)));
        assert!(
            grey > clear + 4.0,
            "{floor:?}: {grey} under an overcast, {clear} without"
        );
    }
    let mut open = map(&device);
    open.load_terrain(&ground(0.8), &[]).expect("the ground");
    square(&mut open, MIDDLE, 40.0, 0.8);
    let hard = open.render(BLACK).expect("a frame");
    open.set_soft_shadows(SOFT).expect("the soft edges");
    assert!(
        open.render(BLACK).expect("a frame") == hard,
        "open ground is lit as ever"
    );
}
