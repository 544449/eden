//! The light of fires on the ground and on models (`point_light.glsl`), in
//! whole frames of an offscreen map: the falloff to the level, off as if it had
//! never been there, slopes, a cloth from behind, a blended model in the
//! transparency pair, the sun's shadow filled, the glint in wet ground, and the
//! highlights of fires and the sun on shiny parts; and all but the last on
//! parts the game's own shader programs draw.
//!
//! The eye stands 600 above the ground and looks straight down, so a pixel's
//! place on the ground is its offset from the middle times one factor.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division
)]

use eden_math::v3::{dot, normalize, scale, sub};
use eden_render::dx9s;
use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::point_lights::{Highlights, PointLight, PointLights};
use eden_render::shadow::settings::ShadowMode;
use eden_render::shadow::surface::SurfaceTerms;
use eden_render::terrain::pass::CameraRelative;
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{
    Blend, BlendFactor, DepthFunc, DepthRule, DrawBand, LaterPass, MAX_TSS_STAGES, PartAppearance,
    PartGeometry, PartId, RenderDevice, SceneCamera, ScenePose, StageDesc, StageMaterial,
    StageProgram, StageTexCoord, Subject, Transform, TssArg, TssChannel, TssOp, WorldFrame, camera,
};

use crate::common;
use common::device_or_skip;

const SIZE: u32 = 128;
const EXTENT: [u32; 2] = [SIZE, SIZE];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
/// The picture's up: the eye looks down the world's.
const UP: [f32; 3] = [0.0, 1.0, 0.0];
/// The middle of the picture on the ground, at `z` 0.
const MIDDLE: [f32; 3] = [384.0, -384.0, 0.0];
const EYE_HEIGHT: f32 = 600.0;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const AMBIENT: f32 = 0.1;
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
/// What `terrain.frag` draws the ground with when it samples no tiles.
const GROUND: [f32; 3] = [0.55, 0.58, 0.48];
/// The models' own colour.
const MODEL: [f32; 3] = [0.5, 0.5, 0.5];
const FACING_UP: [f32; 3] = [0.0, 0.0, -1.0];
/// Multiplied with what is there.
const TIMES: Option<Blend> = Some(Blend {
    src: BlendFactor::DestColour,
    dst: BlendFactor::Zero,
});

/// The light's height over the ground, its reach and its wrap.
const HEIGHT: f32 = 60.0;
const REACH: f32 = 240.0;
const WRAP: f32 = 0.4;

fn light(colour: [f32; 3]) -> PointLight {
    PointLight {
        position: [MIDDLE[0], MIDDLE[1], -HEIGHT],
        radius: REACH,
        colour,
        wrap: WRAP,
        share: 1.0,
        size: 0.0,
        narrow: false,
    }
}

fn lights(colour: [f32; 3], night: f32) -> PointLights {
    PointLights {
        lights: vec![light(colour)],
        night,
        ..PointLights::default()
    }
}

/// How much of the light a level surface at `z` 0 takes, `across` from the
/// point under it.
fn taken(across: f32) -> f32 {
    taken_at([across, 0.0, 0.0], FACING_UP, [0.0, 0.0, -HEIGHT])
}

/// How much of a light at `from` a surface takes at `at`, with the normal `n`
/// on the side that is seen, worked out from the source's formula.
fn taken_at(at: [f32; 3], n: [f32; 3], from: [f32; 3]) -> f32 {
    let to = sub(from, at);
    let d_sq = dot(to, to);
    let ratio = d_sq / (REACH * REACH);
    if ratio >= 1.0 {
        return 0.0;
    }
    let edge = 1.0 - ratio;
    // Where the surface faces up, the light's height counts and not the slope.
    let step = ((-n[2] - 0.12) / (0.5 - 0.12)).clamp(0.0, 1.0);
    let level = step * step * (3.0 - 2.0 * step);
    let facing = ((1.0 - level) * dot(n, to) - level * to[2]) / d_sq.sqrt();
    let visible = ((facing + WRAP) / (1.0 + WRAP)).clamp(0.0, 1.0);
    edge * edge / (1.0 + 16.0 * ratio) * visible
}

/// What a narrow light leaves there of what another does.
fn narrower(across: f32) -> f32 {
    let ratio = across.mul_add(across, HEIGHT * HEIGHT) / (REACH * REACH);
    let end = 1.0 + ratio;
    end * end * (1.0 + 16.0 * ratio) / (1.0 + 144.0 * ratio)
}

/// Where pixel `x` of the middle row sees a surface that rises to the right by
/// `slope` (a tangent) through the picture's middle, from that middle.
fn on_slope(slope: f32, x: u32) -> [f32; 3] {
    let half = SIZE as f32 / 2.0;
    let ray = (x as f32 + 0.5 - half) * unit() / EYE_HEIGHT;
    let under_eye = EYE_HEIGHT / (1.0 + slope * ray);
    let down = 0.5 * unit() / EYE_HEIGHT;
    [under_eye * ray, -under_eye * down, under_eye - EYE_HEIGHT]
}

/// World units a pixel covers on the ground.
fn unit() -> f32 {
    2.0 * EYE_HEIGHT * (FOV / 2.0).tan() / SIZE as f32
}

/// How far pixel `x` of the middle row is from the picture's middle.
fn across(x: u32) -> f32 {
    let half = SIZE as f32 / 2.0;
    let (dx, dy) = ((x as f32 + 0.5 - half) * unit(), 0.5 * unit());
    dx.hypot(dy)
}

/// Pixel `x` of the middle row.
fn pixel(frame: &[u8], x: u32) -> [f32; 3] {
    let at = usize::try_from((SIZE / 2 * SIZE + x) * 4).expect("an index");
    [0, 1, 2].map(|c| f32::from(frame[at + c]))
}

fn env(sun: f32) -> TerrainEnv {
    let day = AMBIENT + sun * SUN[2];
    TerrainEnv::unfogged(TerrainLight {
        ambient: [AMBIENT, AMBIENT, AMBIENT, 1.0],
        diffuse_plus_ambient: [day, day, day, 1.0],
        sun_colour: [sun; 3],
        sun_direction: SUN,
    })
}

/// An empty map under `env`, seen from above.
fn map(device: &RenderDevice, env: TerrainEnv, mode: ShadowMode) -> OffscreenMap {
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, 0.0, 1.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env, Vec::new()).rig();
    let mut map = OffscreenMap::new(device, EXTENT, framing, rig).expect("an offscreen map");
    map.set_shadow_mode(mode).expect("the shadow mode");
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

/// A level square, `half` to each side of `centre`, facing up.
fn square(map: &mut OffscreenMap, centre: [f32; 3], half: f32, blend: Option<Blend>) -> PartId {
    tilted(map, centre, half, (0.0, FACING_UP), blend)
}

/// A square, `half` to each side of `(x, y)` from above, that rises to the
/// right by `slope` through `z`, with the normal `n`.
fn tilted(
    map: &mut OffscreenMap,
    [x, y, z]: [f32; 3],
    half: f32,
    (slope, [nx, ny, nz]): (f32, [f32; 3]),
    blend: Option<Blend>,
) -> PartId {
    let mut vertices = Vec::new();
    for (dx, dy) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
        for v in [x + dx, y + dy, z - slope * dx, nx, ny, nz] {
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
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(24).expect("24"), 6)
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
                base_colour: MODEL,
                atlas: None,
                blend,
                alpha_test: None,
            },
        )
        .expect("a part")
}

/// **A fire's light falls off as the source's formula says**: brightest
/// beneath it, nothing from its reach on, and as bright on a map that doubles
/// its light. Taken away again, or with an empty list, the picture is the one
/// from before, to the byte.
///
/// Fails with `edge * edge` as `edge` in `point_light.glsl` (at the quarter),
/// with the colour not divided on a doubling map (on the second) and with no
/// `reach < 0.0` (at the narrow one).
#[test]
fn a_light_is_brightest_beneath_it_and_ends_at_its_reach() {
    let Some(device) = device_or_skip("the light of a fire on the ground") else {
        return;
    };
    let colour = [1.5, 0.75, 0.0];
    for (doubled, narrow) in [(false, false), (true, false), (false, true)] {
        let mut map = map(&device, env(0.0).with_mod2x(doubled), ShadowMode::Baked);
        map.load_terrain(&ground(0.0), &[]).expect("the ground");
        let dark = map.render(BLACK).expect("no light");
        map.set_point_lights(Some(PointLights::default()))
            .expect("no fire near");
        assert!(
            map.render(BLACK).expect("a frame") == dark,
            "doubled {doubled}: an empty list changes the ground"
        );
        let mut fire = lights(colour, 1.0);
        fire.lights[0].narrow = narrow;
        map.set_point_lights(Some(fire)).expect("a fire");
        let lit = map.render(BLACK).expect("a frame");
        let mut last = f32::INFINITY;
        for x in SIZE / 2..SIZE {
            let (before, after) = (pixel(&dark, x), pixel(&lit, x));
            for c in 0..3 {
                let mut taken = taken(across(x));
                if narrow {
                    taken *= narrower(across(x));
                }
                let want = GROUND[c] * colour[c] * taken * 255.0;
                let got = after[c] - before[c];
                assert!(
                    (got - want).abs() < 2.0,
                    "doubled {doubled}, narrow {narrow}, {} away, channel {c}: {got}, not {want}",
                    across(x)
                );
            }
            assert!(after[0] <= last, "brighter further out, at {x}");
            last = after[0];
            if across(x) >= REACH {
                let [before, after] = [before, after].map(|pixel| pixel.map(f32::to_bits));
                assert!(before == after, "light past the reach, at {x}");
            }
        }
        assert!(across(SIZE - 1) > REACH, "the reach is in the picture");
        map.set_point_lights(None).expect("the box unticked");
        assert!(
            map.render(BLACK).expect("a frame") == dark,
            "doubled {doubled}: the light left something behind"
        );
    }
}

/// 120 to the right of the picture's middle, 40 degrees over the horizon.
const BESIDE: [f32; 3] = [91.9, 0.0, -77.1];

/// What a fire at [`BESIDE`] adds along the middle row to a surface of
/// `colour` that rises to the right by `slope`, where it is within `half` of
/// the middle, is what the source's formula gives a normal of `n`.
fn is_lit_as(map: &mut OffscreenMap, colour: [f32; 3], slope: f32, n: [f32; 3], half: f32) {
    let fire = [1.5, 0.75, 0.0];
    let dark = map.render(BLACK).expect("no light");
    let [x, y, z] = MIDDLE;
    let mut lights = lights(fire, 1.0);
    lights.lights[0].position = [x + BESIDE[0], y + BESIDE[1], z + BESIDE[2]];
    map.set_point_lights(Some(lights)).expect("a fire");
    let lit = map.render(BLACK).expect("a frame");
    let mut seen = 0;
    for x in 0..SIZE {
        let at = on_slope(slope, x);
        if at[0].abs() > half {
            continue;
        }
        seen += 1;
        let (before, after) = (pixel(&dark, x), pixel(&lit, x));
        for c in 0..3 {
            let want = colour[c] * fire[c] * taken_at(at, n, BESIDE) * 255.0;
            let got = after[c] - before[c];
            assert!(
                (got - want).abs() < 2.0,
                "slope {slope}, normal {n:?}, at {at:?}, channel {c}: {got}, not {want}"
            );
        }
    }
    assert!(seen > 8, "slope {slope}: {seen} pixels");
}

/// **A fire lights both sides of a bump in the ground alike**: where the
/// ground rises to it by 30 degrees and where it falls away as much, its
/// height counts, as in the source. By the slope the one would have half of
/// that light and the other a third more.
///
/// Fails on both with `facing` without its `mix` in `point_light.glsl`.
#[test]
fn a_fire_lights_both_sides_of_a_bump_alike() {
    let Some(device) = device_or_skip("the light of a fire on a slope") else {
        return;
    };
    let steepness = 30.0_f32.to_radians().tan();
    for slope in [steepness, -steepness] {
        let mut map = map(&device, env(0.0), ShadowMode::Baked);
        map.load_terrain(&ground(slope), &[]).expect("the ground");
        let up = normalize([-slope, 0.0, -1.0]);
        is_lit_as(&mut map, GROUND, slope, up, 300.0);
    }
}

/// **A cloth and a leaf take the light on the side that is seen**, though
/// their one normal belongs to the other: it is mirrored at the surface. The
/// cloth's stands on it; the leaf's points up, and up it stays.
///
/// Fails at the cloth's back when `game_seen_normal` gives `n`, and at the
/// leaf's when it gives `-n` from behind.
#[test]
fn a_cloth_is_lit_on_the_side_that_is_seen() {
    let Some(device) = device_or_skip("the light of a fire on a cloth") else {
        return;
    };
    let steepness = 70.0_f32.to_radians().tan();
    for slope in [steepness, -steepness] {
        let face = normalize([-slope, 0.0, -1.0]);
        for seen in [face, FACING_UP] {
            let behind = sub(seen, scale(face, 2.0 * dot(seen, face)));
            for normal in [seen, behind] {
                let mut map = map(&device, env(0.0), ShadowMode::Baked);
                tilted(&mut map, MIDDLE, 40.0, (slope, normal), None);
                is_lit_as(&mut map, MODEL, slope, seen, 36.0);
            }
        }
    }
}

/// **A torch leaves its bearer's colours to be seen**: a light on a body, four
/// times as bright as white, lights an upright part beside it by no more than
/// .9, shaded by its slope, where the source's formula ends past white; also
/// on a map that doubles its light. The ground keeps the source's light, but
/// for what is nearer to it than the light's own size.
///
/// Fails at the part when `game_point_soft` gives `falloff`, at the near ground
/// when `game_point_falloff_on` is without its `max`, and at the far ground
/// with no `level` in `game_point_soft`.
#[test]
fn a_torch_does_not_burn_out_its_bearer() {
    const CARRIED: f32 = 2.0;
    let Some(device) = device_or_skip("the light of a torch on its bearer") else {
        return;
    };
    let colour = [4.0, 2.0, 1.0];
    let upright = normalize([1.0, 0.0, -0.1]);
    for doubled in [false, true] {
        let cases = [
            (Some(upright), [50.0, 0.0, -20.0]),
            (None, [0.0, 0.0, -20.0]),
            (None, [0.0, 0.0, -HEIGHT]),
        ];
        for (part, from) in cases {
            let env = env(0.0).with_mod2x(doubled);
            let mut map = map(&device, env, ShadowMode::Baked);
            let (own, half) = if let Some(normal) = part {
                tilted(&mut map, MIDDLE, 40.0, (0.0, normal), None);
                // The map doubles no part without texture layers, so this one
                // shows half of the light.
                (scale(MODEL, if doubled { 0.5 } else { 1.0 }), 36.0)
            } else {
                map.load_terrain(&ground(0.0), &[]).expect("the ground");
                (GROUND, 200.0)
            };
            let dark = map.render(BLACK).expect("no light");
            let mut torch = lights(colour, 1.0);
            let [x, y, z] = MIDDLE;
            torch.lights[0].position = [x + from[0], y + from[1], z + from[2]];
            torch.lights[0].wrap = CARRIED;
            map.set_point_lights(Some(torch)).expect("a torch");
            let lit = map.render(BLACK).expect("a frame");
            for x in (0..SIZE).filter(|&x| on_slope(0.0, x)[0].abs() <= half) {
                let to = sub(from, on_slope(0.0, x));
                let d_sq = dot(to, to);
                let ratio = (d_sq / (REACH * REACH)).max(1.0 / 16.0);
                let falloff = (1.0 - ratio).max(0.0).powi(2) / (1.0 + 16.0 * ratio);
                let strength = colour[0] * falloff;
                let (taken, facing) = match part {
                    Some(n) if strength > 0.5 => {
                        let soft = 0.9 - 0.4 * ((0.5 - strength) / 0.4).exp();
                        (soft / colour[0], dot(n, to))
                    }
                    Some(n) => (falloff, dot(n, to)),
                    None => (falloff, -to[2]),
                };
                let visible = (facing / d_sq.sqrt() + CARRIED) / (1.0 + CARRIED);
                let (before, after) = (pixel(&dark, x), pixel(&lit, x));
                for c in 0..3 {
                    let light = colour[c] * taken * visible;
                    let want = (before[c] + own[c] * light * 255.0).min(255.0);
                    assert!(
                        (after[c] - want).abs() < 2.0,
                        "doubled {doubled}, {part:?}, {from:?}, {x}, {c}: {}, not {want}",
                        after[c]
                    );
                }
            }
        }
    }
}

/// **Models take the light, also a blended one in the transparency pair**
/// (a cape, a translucent leaf): a solid square and a blended one, as far
/// from the fire, are lit alike and as the formula says.
///
/// Fails when `Program::with` gives the pair's plain program: the blended
/// square stays dark.
#[test]
fn a_cape_in_the_pair_is_lit() {
    let Some(device) = device_or_skip("the light of a fire on models") else {
        return;
    };
    let mut map = map(&device, env(0.0), ShadowMode::Baked);
    let [x, y, z] = MIDDLE;
    square(&mut map, [x - 80.0, y, z], 60.0, None);
    let over = Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::InvSrcAlpha,
    };
    let cape = square(&mut map, [x + 80.0, y, z], 60.0, Some(over));
    let no_write = DepthRule {
        write: false,
        ..DepthRule::OPAQUE
    };
    let band = DrawBand::new(11).expect("a band");
    assert!(map.scene().set_draw_state(cape, no_write, band));

    let dark = map.render(BLACK).expect("no light");
    let colour = [1.5, 0.75, 0.0];
    map.set_point_lights(Some(lights(colour, 1.0)))
        .expect("a fire");
    let lit = map.render(BLACK).expect("a frame");
    // The squares' middles, 80 to each side.
    let mirror = |x: u32| SIZE - 1 - x;
    let far = (SIZE / 2..SIZE)
        .find(|&x| across(x) >= 80.0)
        .expect("a pixel 80 away");
    for x in [mirror(far), far] {
        let (before, after) = (pixel(&dark, x), pixel(&lit, x));
        assert!(before[0] > 5.0, "a square is drawn at {x}: {before:?}");
        for c in 0..3 {
            let want = MODEL[c] * colour[c] * taken(across(x)) * 255.0;
            let got = after[c] - before[c];
            assert!((got - want).abs() < 2.0, "{x}, {c}: {got}, not {want}");
        }
    }
}

/// **A fire fills the sun's shadow around it**, more at night than by day:
/// the ground in a square's shadow takes back the share of the sun the
/// light's level gives, and the light itself on top.
///
/// Fails by night with `shade = occl` in `terrain.frag`.
#[test]
fn a_light_fills_the_suns_shadow() {
    let Some(device) = device_or_skip("a fire in a shadow") else {
        return;
    };
    let colour = [0.6; 3];
    let middle = |caster: bool, lights: Option<PointLights>| {
        let mut map = map(&device, env(0.5), ShadowMode::Dynamic);
        map.load_terrain(&ground(0.0), &[]).expect("the ground");
        if caster {
            // 200 up, and 150 toward the sun: its shadow lies in the middle.
            let [x, y, _] = MIDDLE;
            square(&mut map, [x - 150.0, y, -200.0], 60.0, None);
        }
        map.set_point_lights(lights).expect("the lights");
        pixel(&map.render(BLACK).expect("a frame"), SIZE / 2)
    };
    let (open, shaded) = (middle(false, None), middle(true, None));
    assert!(
        open[0] > shaded[0] + 20.0,
        "the middle is in the shadow: {open:?} {shaded:?}"
    );
    let level = colour[0] * taken(across(SIZE / 2));
    for (night, fill) in [(1.0, 0.25), (0.0, 2.0)] {
        let filled = middle(true, Some(lights(colour, night)));
        let share = level / (level + fill);
        for c in 0..3 {
            let want = shaded[c] + share * (open[c] - shaded[c]) + GROUND[c] * level * 255.0;
            assert!(
                (filled[c] - want).abs() < 3.0,
                "night {night}, channel {c}: {}, not {want}",
                filled[c]
            );
        }
    }
}

/// **A light at night makes no shadow brighter than the ground beside it**,
/// though that ground is nearer to white by day and takes less light: on the
/// terrain, on a mesh and on a translated part, by cold and warm lights, day,
/// dusk and night.
///
/// Fails with `by_day` from the shadowed light in `terrain.frag`,
/// `mesh_bindless.frag` or `dx9s_surface.frag`, each on its own surface.
#[test]
fn a_light_makes_no_shadow_brighter_than_its_surroundings() {
    let Some(device) = device_or_skip("a light on a shadow's edge") else {
        return;
    };
    let all = all_layers();
    let named = |name| (all.iter().find(|layers| layers.name == name)).expect("the layers");
    let (lit, glow) = (named("lit"), named("glow"));
    // The ground, then a mesh and a translated part, plain and with a glow; the
    // first three also on a map that doubles its light.
    for (layers, is_translated, both) in [
        (None, false, true),
        (Some(lit), false, true),
        (Some(lit), true, true),
        (Some(glow), false, false),
        (Some(glow), true, false),
    ] {
        for &doubled in &[false, true][..if both { 2 } else { 1 }] {
            let env = env(0.5).with_mod2x(doubled);
            // In the sun, and in a shadow.
            let mut maps = [false, true].map(|shaded| {
                let mut map = map(&device, env, ShadowMode::Dynamic);
                if let Some(layers) = layers {
                    let part = square(&mut map, MIDDLE, 20.0, None);
                    if is_translated {
                        translated(&mut map, part, layers);
                    } else {
                        layered(&mut map, part, layers.same.0, layers.same.1);
                    }
                } else {
                    map.load_terrain(&ground(0.0), &[]).expect("the ground");
                }
                if shaded {
                    let [x, y, _] = MIDDLE;
                    square(&mut map, [x - 150.0, y, -200.0], 60.0, None);
                }
                map
            });
            let mut see = |lights: Option<&PointLights>| {
                maps.each_mut().map(|map| {
                    map.set_point_lights(lights.cloned()).expect("a light");
                    pixel(&map.render(BLACK).expect("a frame"), SIZE / 2)
                })
            };
            let name = layers.map_or("ground", |layers| layers.name);
            let what = format!("{name}, translated {is_translated}, doubled {doubled}");
            let [open, shaded] = see(None);
            assert!(open[2] > shaded[2] + 10.0, "{what}: {open:?} {shaded:?}");
            for hour in [[0.2, 0.25, 0.4], [0.5; 3]] {
                for night in [0.0, 0.5, 1.0] {
                    // Cold, between, warm.
                    for colour in [[1.0, 2.0, 4.0], [4.0, 3.5, 3.12], [4.0, 2.0, 0.4]] {
                        let mut lights = lights(colour, night);
                        lights.hour = Some(hour);
                        let [open, shaded] = see(Some(&lights));
                        for c in 0..3 {
                            assert!(
                                shaded[c] <= open[c] + 1.0,
                                "{what}, {hour:?}, {night}, {colour:?}: {shaded:?} in the \
                                 shadow, {open:?} beside it"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// **A fire glints in wet ground, and most in a puddle**, on the terrain and
/// on a level model alike: where the ground mirrors it toward the eye it is
/// brighter than the fire's own light on wet ground can make it, away from
/// there it is not. As bright on a map that doubles its light, nothing past
/// the fire's reach, and nothing left once the fire is gone.
///
/// Fails at both places with no `game_point_glint` in `surface.glsl`, and on
/// the doubling map when it is without `head.z`.
#[test]
fn a_light_glints_in_a_puddle() {
    /// A pixel of the middle row whose ground is a full puddle at a full soak
    /// (`surface.glsl`'s noise), and one with a wet film alone.
    const PUDDLE: u32 = 24;
    const FILM: u32 = SIZE / 2;
    let Some(device) = device_or_skip("a fire in a puddle") else {
        return;
    };
    let colour = [0.5, 0.25, 0.0];
    let wet = SurfaceTerms {
        wet: 1.0,
        ..SurfaceTerms::default()
    };
    // From the middle of the picture to pixel `x`, along the row.
    let along = |x: u32| (x as f32 + 0.5 - SIZE as f32 / 2.0) * unit();
    // What the mirrored fire adds, on the map that does not double its light.
    let mut plain = [0.0_f32; 2];
    for (model, doubled) in [(false, false), (false, true), (true, false)] {
        // As bright a ground on both: the film shines more on bright ground.
        let level = if doubled { AMBIENT / 2.0 } else { AMBIENT };
        let env = TerrainEnv::unfogged(TerrainLight {
            ambient: [level, level, level, 1.0],
            diffuse_plus_ambient: [level, level, level, 1.0],
            sun_colour: [0.0; 3],
            sun_direction: SUN,
        });
        let mut map = map(&device, env.with_mod2x(doubled), ShadowMode::Baked);
        if model {
            square(&mut map, MIDDLE, 380.0, None);
        } else {
            map.load_terrain(&ground(0.0), &[]).expect("the ground");
        }
        // Surfaces are wet only with the map of what is under a roof.
        map.set_occlusion(true).expect("the occlusion map");
        // The least the mirrored fire adds, in levels: the film's lobe is
        // weaker than the pool's by its own strength and its gloss.
        for (i, (place, least)) in [(PUDDLE, 60.0), (FILM, 6.0)].into_iter().enumerate() {
            let what = format!("model {model}, doubled {doubled}, pixel {place}");
            // Where the fire must stand for `place` to mirror it to the eye.
            let foot = along(place) * (EYE_HEIGHT + HEIGHT) / EYE_HEIGHT;
            let mut fire = light(colour);
            fire.position[0] += foot;
            let fires = || {
                Some(PointLights {
                    lights: vec![fire],
                    night: 1.0,
                    ..PointLights::default()
                })
            };
            let mut frame = |terms: SurfaceTerms, lights: Option<PointLights>| {
                map.set_surface_terms(terms);
                map.set_point_lights(lights).expect("the lights");
                map.render(BLACK).expect("a frame")
            };
            let dry = frame(SurfaceTerms::default(), None);
            let dry_lit = frame(SurfaceTerms::default(), fires());
            let before = frame(wet, None);
            let lit = frame(wet, fires());
            assert!(before != dry, "{what}: the ground is not wet");

            // Wet ground gives back .55 of the light it takes, a pool less;
            // what is more than that is the mirrored fire.
            let more = |x: u32, c: usize| {
                let taken = pixel(&dry_lit, x)[c] - pixel(&dry, x)[c];
                pixel(&lit, x)[c] - pixel(&before, x)[c] - 0.55 * taken
            };
            let glint = more(place, 0);
            assert!(glint > least, "{what}: {glint}");
            if doubled {
                assert!(
                    (glint - plain[i]).abs() < 0.1 * plain[i] + 2.0,
                    "{what}: {glint}, not {}",
                    plain[i]
                );
            } else if !model {
                plain[i] = glint;
            }
            assert!(
                more(place, 2).abs() < 2.0,
                "{what}: the fire's own colour: {}",
                more(place, 2)
            );
            for x in 0..SIZE {
                let from_fire = (along(x) - foot).hypot(0.5 * unit());
                if from_fire.hypot(HEIGHT) >= REACH {
                    assert!(
                        pixel(&lit, x).map(f32::to_bits) == pixel(&before, x).map(f32::to_bits),
                        "{what}: light past the reach, at {x}"
                    );
                } else if (along(x) - along(place)).abs() > 100.0 {
                    assert!(more(x, 0) < 3.0, "{what}: a glint at {x}: {}", more(x, 0));
                }
            }
            assert!(
                frame(wet, None) == before,
                "{what}: the fire left something behind"
            );
        }
    }
}

/// **At night every light rolls off toward white, whatever its colour**
/// ([`rolled`]): the ground and a model take a white one as they take a fire's,
/// also where they are white by day, as snow is. By day or without an hour the
/// light is added whole, and at dusk it is between. A channel the light has
/// little of does not stop the others. Alike on a map or in a layer that
/// doubles its light.
///
/// Fails, in `point_light.glsl`, on white with `rolls` taken as false and at
/// dusk with the join without the night's `hour.w`; in `stage_program.glsl` on
/// the glow with `twin` starting from `cur.rgb`, and on "twice" with its
/// `MODULATE2X` not doubled.
#[test]
fn every_light_rolls_off_at_night() {
    let Some(device) = device_or_skip("a strong light at night") else {
        return;
    };
    // What the hour leaves: the map's own light is .5, .4 and .25.
    let hour = [0.2, 0.25, 0.4];
    // Here it is 1 in red, or in all three: the doubled ground is white then.
    let (reddest, brightest) = ([0.1, 0.25, 0.4], [0.1; 3]);
    let (white, fire) = ([4.0; 3], [4.0, 2.0, 0.4]);
    // Half way between cold and warm.
    let (green, between) = ([0.0, 4.0, 0.0], [4.0, 3.5, 3.12]);
    let greenish = [0.6, 4.0, 0.6];
    // The layers' texture, and the light that the second layer has.
    let (texture, glow) = (90.0 / 255.0, 0.3);
    for (surface, doubled, own, extra) in [
        ("ground", false, GROUND, 0.0),
        ("ground", true, GROUND, 0.0),
        ("model", false, MODEL, 0.0),
        ("glow", false, [texture; 3], glow),
        ("twice", false, [2.0 * texture; 3], 0.0),
    ] {
        let mut map = map(&device, env(0.0).with_mod2x(doubled), ShadowMode::Baked);
        if surface == "ground" {
            map.load_terrain(&ground(0.0), &[]).expect("the ground");
        } else {
            let part = square(&mut map, MIDDLE, 60.0, None);
            match surface {
                "glow" => layered(&mut map, part, TssOp::Modulate, extra),
                "twice" => layered(&mut map, part, TssOp::Modulate2x, extra),
                _ => {}
            }
        }
        let dark = pixel(&map.render(BLACK).expect("no light"), SIZE / 2);
        for (light, night, hour) in [
            (white, 1.0, None),
            (white, 0.0, Some(hour)),
            (white, 0.5, Some(hour)),
            (white, 1.0, Some(hour)),
            (white, 1.0, Some(brightest)),
            (green, 1.0, Some(reddest)),
            (greenish, 1.0, Some(reddest)),
            (between, 1.0, Some(hour)),
            (fire, 0.5, Some(hour)),
            (fire, 1.0, Some(hour)),
        ] {
            let mut lights = lights(light, night);
            lights.hour = hour;
            map.set_point_lights(Some(lights)).expect("a light");
            let lit = pixel(&map.render(BLACK).expect("a frame"), SIZE / 2);
            // Worked out: a byte's rounding would count tenfold by day.
            let twice = if doubled { 2.0 } else { 1.0 };
            let before = own.map(|v| extra + v * AMBIENT * twice);
            let added = [0, 1, 2].map(|c| own[c] * light[c] * taken(across(SIZE / 2)));
            let mut shares = [1.0_f32; 3];
            if hour.is_some() {
                shares = rolled(before, added).map(|share| 1.0 - night * (1.0 - share));
            }
            for c in 0..3 {
                let want = (before[c] + shares[c] * added[c]).min(1.0) * 255.0;
                assert!(
                    (lit[c] - want).abs() < 3.0 && lit[c] >= dark[c],
                    "{surface}, doubled {doubled}, {light:?} {night} {hour:?}, {c}: {}, not {want}",
                    lit[c]
                );
            }
        }
    }
}

/// The least of the `shares` that the channels of `added` leave; one that adds
/// less than half of the strongest counts less.
fn least(shares: [f32; 3], added: [f32; 3]) -> f32 {
    let most = added.into_iter().fold(0.0, f32::max);
    let mut least = 1.0_f32;
    for c in (0..3).filter(|&c| added[c] > 0.0) {
        let step = (2.0 * added[c] / most).min(1.0);
        let counts = step * step * (3.0 - 2.0 * step);
        least = least.min(1.0 + counts * (shares[c] - 1.0));
    }
    least
}

/// How much of each channel a light adds at night to a surface of `before`:
/// all up to .75, less and less toward white, and two thirds of the way by
/// the channel that is nearest to white.
fn rolled(before: [f32; 3], added: [f32; 3]) -> [f32; 3] {
    let soft = |c: f32| c.min(0.75) + 0.25 * (1.0 - (-4.0 * (c - 0.75).max(0.0)).exp());
    let own = [0, 1, 2].map(|c| {
        if added[c] > 0.0 {
            (soft(before[c] + added[c]) - soft(before[c])) / added[c]
        } else {
            1.0
        }
    });
    let hue = least(own, added);
    own.map(|own| hue + (own - hue) / 3.0)
}

/// **A strong fire at night rolls off toward white in its own hue**: up to .75
/// it is added whole, past that the ground gets brighter with it and is not
/// cut at white, and orange does not turn yellow. A surface that is bright
/// without it gets no darker where its reach ends.
///
/// Fails, in `point_light.glsl`, on the cut with `rolled` 1, on the hue with 1
/// for `1.0 / 3.0` in its last `mix`, and on the bright part with `without` for
/// `game_roll_off(without)`.
#[test]
fn a_strong_fire_rolls_off_in_its_own_hue() {
    let Some(device) = device_or_skip("a strong fire at night") else {
        return;
    };
    let at_night = |map: &mut OffscreenMap, strength: f32| {
        let mut lights = lights([strength, 0.56 * strength, 0.16 * strength], 1.0);
        lights.hour = Some([0.2, 0.25, 0.4]);
        map.set_point_lights(Some(lights)).expect("a fire");
        map.render(BLACK).expect("a frame")
    };
    let mut map = map(&device, env(0.0), ShadowMode::Baked);
    map.load_terrain(&ground(0.0), &[]).expect("the ground");
    let dark = pixel(&map.render(BLACK).expect("no light"), SIZE / 2);
    let under = taken(across(SIZE / 2));
    let mut last = 0.0;
    // To 1.35: much further on a byte has no brighter red left.
    for step in 1..=9_u8 {
        // What the fire adds to the ground in red, unrolled.
        let red = f32::from(step) * 0.15;
        let lit = pixel(&at_night(&mut map, red / GROUND[0] / under), SIZE / 2);
        let whole = dark[0] + red * 255.0;
        if whole < 0.74 * 255.0 {
            assert!((lit[0] - whole).abs() < 2.0, "{red}: {lit:?}, not {whole}");
        }
        assert!(lit[0] > last, "{red}: cut at {lit:?}");
        last = lit[0];
        let orange = (lit[1] - dark[1]) / (lit[0] - dark[0]);
        assert!(orange < 0.75, "{red}: yellow, {lit:?}");
    }
    assert!(last > 245.0, "as good as white in red: {last}");

    // As bright as white without a light.
    let mut bright = self::map(&device, env(0.0), ShadowMode::Baked);
    let part = square(&mut bright, MIDDLE, 300.0, None);
    layered(&mut bright, part, TssOp::Modulate, 0.9);
    let before = bright.render(BLACK).expect("no light");
    for strength in [0.2, 4.0] {
        let after = at_night(&mut bright, strength);
        for x in 0..SIZE {
            let (was, is) = (pixel(&before, x), pixel(&after, x));
            for c in 0..3 {
                assert!(
                    is[c] >= was[c] - 1.0,
                    "{strength}, {x}: {is:?} from {was:?}"
                );
            }
        }
    }
}

/// **On passes that are multiplied with each other a trace of red in a green
/// light does not stop the green**: there a cold light adds .86 of what the
/// surface lacks to white by day, and this one is white in red. With little red
/// the green is whole, and with more it falls slowly to none, without a jump.
///
/// Fails, in `point_light.glsl`, at the first step with `counts` 1 where
/// `added` is over `1e-4`, and on the whole green with `rolls` taken as true.
#[test]
fn a_trace_of_red_does_not_stop_the_green() {
    let Some(device) = device_or_skip("a green light at night") else {
        return;
    };
    let hour = [0.06, 0.25, 0.4];
    let mut map = map(&device, env(0.0), ShadowMode::Baked);
    let part = square(&mut map, MIDDLE, 60.0, None);
    // Doubled it is past white by day in red, where the hour leaves less.
    layered_on(&mut map, part, TssOp::Modulate2x, [200, 0]);
    multiplied(&mut map, part, 255);
    let dark = pixel(&map.render(BLACK).expect("no light"), SIZE / 2);
    let mut green = |percent: f32| {
        // As much blue as red: with less of it the light would be a warm one.
        let red = percent / 100.0;
        let light = [red, 1.0, red];
        let mut lights = lights(light, 1.0);
        lights.hour = Some(hour);
        map.set_point_lights(Some(lights)).expect("a light");
        let got = pixel(&map.render(BLACK).expect("a frame"), SIZE / 2)[1] - dark[1];
        let own = 2.0 * 200.0 / 255.0;
        let added = light.map(|v| own * v * taken(across(SIZE / 2)));
        let room = [0, 1, 2].map(|c: usize| {
            let lacks = (1.0 - own * (AMBIENT / hour[c]).min(1.0)).max(0.0);
            lacks / added[c].max(1e-4)
        });
        let want = 0.86 * least(room, added) * added[1] * 255.0;
        assert!((got - want).abs() < 3.0, "{percent} %: {got}, not {want}");
        got
    };
    let whole = green(0.0);
    assert!(whole > 70.0, "{whole}");
    let mut last = whole;
    for percent in 1..=60_u8 {
        let got = green(f32::from(percent));
        assert!(
            percent > 10 || (got - whole).abs() < 1.0,
            "{percent} %: {got}"
        );
        assert!(
            got <= last && last - got < 10.0,
            "{percent} %: {got} after {last}"
        );
        last = got;
    }
    assert!(last < 1.0, "as much as counts in full: {last}");
}

/// Draws `part` once more with a grey texture of `level`, multiplied with what
/// is there.
fn multiplied(map: &mut OffscreenMap, part: PartId, level: u8) {
    let scene = map.scene();
    let texel = scene.upload_atlas(1, 1, &[level, level, level, 255]);
    let channel = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(texel.expect("a texture"));
    let program = StageProgram::new(&[StageDesc {
        colour: channel,
        alpha: channel,
        texture: Some(0),
        tex_coord: StageTexCoord::Uv(0),
    }]);
    let pass = LaterPass {
        stages: StageMaterial {
            program: program.expect("a stage"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        },
        blend: TIMES,
        alpha_test: None,
        depth_func: DepthFunc::Equal,
        biased: false,
    };
    assert!(scene.set_later_passes(part, vec![pass]));
}

/// Gives `part` a grey texture of 90, lit by `op`, and over it a layer that
/// adds `glow` to it, whatever the light.
fn layered(map: &mut OffscreenMap, part: PartId, op: TssOp, glow: f32) {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a share of a byte"
    )]
    let bright = (glow * 255.0).round() as u8;
    layered_on(map, part, op, [90, bright]);
}

/// [`layered`] on a texture of the first of `levels`, the second is the glow.
fn layered_on(map: &mut OffscreenMap, part: PartId, op: TssOp, levels: [u8; 2]) {
    let scene = map.scene();
    let mut textures = [None; MAX_TSS_STAGES];
    for (slot, level) in textures.iter_mut().zip(levels) {
        let texel = [level, level, level, 255];
        *slot = Some(scene.upload_atlas(1, 1, &texel).expect("a texture"));
    }
    let layer = |texture, op, with| StageDesc {
        colour: TssChannel::new(op, TssArg::Texture, with),
        alpha: TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current),
        texture: Some(texture),
        tex_coord: StageTexCoord::Uv(0),
    };
    let program = StageProgram::new(&[
        layer(0, op, TssArg::Diffuse),
        layer(1, TssOp::Add, TssArg::Current),
    ]);
    assert!(scene.set_stages(
        part,
        Some(StageMaterial {
            program: program.expect("two stages"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        }),
    ));
}

/// How a square of [`translated`] takes its light, and what [`layered`] calls
/// the same: the pixel program after `tex t0`, what it asks of the light, and
/// whether that is painted into its texture.
struct Layers {
    name: &'static str,
    program: Vec<dx9s::Instruction>,
    request: u32,
    painted: bool,
    same: (TssOp, f32),
}

/// `op dst, sources` with every lane; `shift` 1 doubles.
fn ins(
    op: dx9s::Op,
    shift: i8,
    dst: (dx9s::File, u16),
    from: &[(dx9s::File, u16)],
) -> dx9s::Instruction {
    let reg = |(file, index)| dx9s::Reg { file, index };
    dx9s::Instruction {
        op,
        dst: dx9s::Dest {
            reg: reg(dst),
            mask: 0b1111,
            saturate: false,
            shift,
        },
        src: from
            .iter()
            .map(|&from| dx9s::Source {
                reg: reg(from),
                swizzle: [0, 1, 2, 3],
                modifier: dx9s::Modifier::None,
            })
            .collect(),
        co_issue: false,
        tex: dx9s::TexForm::Plain,
    }
}

/// The ways a translated pass takes light, each beside a mesh's layers. `c0`
/// is a glow of `GLOW`.
fn all_layers() -> Vec<Layers> {
    use dx9s::File::{Const, Input, Temp, Texture};
    use dx9s::Op::{Add, Mad, Mov, Mul};
    use dx9s::vertex::{LIGHT_HALVE, LIGHT_OD0, LIGHT_OD1};
    let out = (Temp, 0);
    let lit = |shift| ins(Mul, shift, out, &[(Texture, 0), (Input, 0)]);
    let layers = |name, program, request, same| Layers {
        name,
        program,
        request,
        painted: false,
        same,
    };
    vec![
        layers("lit", vec![lit(0)], LIGHT_OD0, (TssOp::Modulate, 0.0)),
        layers("twice", vec![lit(1)], LIGHT_OD0, (TssOp::Modulate2x, 0.0)),
        layers(
            "halved",
            vec![lit(1)],
            LIGHT_OD0 | LIGHT_HALVE,
            (TssOp::Modulate, 0.0),
        ),
        layers(
            "dual",
            vec![lit(0), ins(Mad, 0, out, &[(Texture, 0), (Input, 1), out])],
            LIGHT_OD0 | LIGHT_OD1,
            (TssOp::Modulate, 0.0),
        ),
        layers(
            "glow",
            vec![lit(0), ins(Add, 0, out, &[out, (Const, 0)])],
            LIGHT_OD0,
            (TssOp::Modulate, GLOW),
        ),
        layers(
            "unlit",
            vec![ins(Mov, 0, out, &[(Texture, 0)])],
            0,
            (TssOp::SelectArg1, 0.0),
        ),
        Layers {
            painted: true,
            ..layers(
                "painted",
                vec![ins(Mov, 0, out, &[(Texture, 0)])],
                0,
                (TssOp::SelectArg1, 0.0),
            )
        },
    ]
}

/// The glow of [`all_layers`], a whole byte.
const GLOW: f32 = 0.2;

/// Gives `part` a grey texture of 90 and the translated pass of `layers`.
fn translated(map: &mut OffscreenMap, part: PartId, layers: &Layers) {
    let pass = translated_pass(map, layers, None);
    let scene = map.scene();
    assert!(scene.set_dx9s(part, vec![pass]).expect("prepares"));
}

/// The translated pass of `layers` over a grey texture of 90, laid on by
/// `blend`.
fn translated_pass(
    map: &mut OffscreenMap,
    layers: &Layers,
    blend: Option<Blend>,
) -> dx9s::draw::Dx9sMaterial {
    let scene = map.scene();
    let texture = scene
        .upload_atlas(1, 1, &[90, 90, 90, 255])
        .expect("a texture");
    let mut instructions = vec![ins(dx9s::Op::TexLd, 0, (dx9s::File::Texture, 0), &[])];
    instructions.extend(layers.program.iter().cloned());
    let program = dx9s::Program {
        version: dx9s::Version { major: 1, minor: 1 },
        instructions,
        defs: Vec::new(),
        samplers: Vec::new(),
    };
    let state = dx9s::PassState {
        blend,
        alpha_test: None,
        fog: eden_render::FogTarget::Haze,
        samplers: vec![dx9s::SamplerState {
            address: [dx9s::AddressMode::Clamp; 2],
            mag: dx9s::Filter::Point,
            min: dx9s::Filter::Point,
            mip: None,
            anisotropic: false,
        }],
    };
    let options = dx9s::Options {
        dialect: dx9s::Dialect::D3d9,
        projected: 0,
        epilogue: state.epilogue(),
        plates: 0,
        sun: 0,
        ao: true,
        surface: false,
        air: true,
        painted: layers.painted,
        glow: false,
    };
    let module = dx9s::translate(&program, &options).expect("translates");
    let vertex = dx9s::vertex::VertexUniform::new(
        &[0],
        layers.request,
        module.colours,
        &dx9s::vertex::VertexInputs {
            uv_sets: 0,
            has_normal: true,
            has_frame: false,
            directional: 2,
            tex_trans: [[[0.0; 4]; 2]; 8],
        },
    )
    .expect("the pass is supported");
    let mut constants = [[0.0; 4]; 32];
    constants[0] = [GLOW, GLOW, GLOW, 0.0];
    dx9s::draw::Dx9sMaterial {
        translated: module,
        vertex,
        authored: None,
        post: false,
        constants,
        model_colour: 0,
        state,
        textures: vec![Some(texture)],
        cubes: vec![None],
        cull: eden_render::FaceCull::None,
        depth: DepthRule::OPAQUE,
        air: true,
        pass_flags: 0,
        output_alpha: Err(dx9s::caster::AlphaRefusal::Unresolved),
    }
}

/// **A fire's light does not roll off in a pass that another multiplies**: the
/// first pass of a dark wall is near white and the second makes it dark, so
/// the wall keeps the whole light; on a mesh and on a translated part.
///
/// Fails on the mesh with `set_layered` given `false` in
/// `Scene::set_later_passes`, and on the translated part with `CONFIG_LAYERED`
/// 0.
#[test]
fn a_wall_of_multiplied_passes_keeps_the_whole_light() {
    const TEXTURE: f32 = 90.0 / 255.0;
    let Some(device) = device_or_skip("a fire on a wall of two passes") else {
        return;
    };
    let all = all_layers();
    let layers = |name| (all.iter().find(|layers| layers.name == name)).expect("the layers");
    let (lit, over) = (layers("twice"), layers("unlit"));
    let fire = [3.1, 1.8, 0.4];
    for is_translated in [false, true] {
        let mut map = map(&device, env(0.0), ShadowMode::Baked);
        let part = square(&mut map, MIDDLE, 60.0, None);
        if is_translated {
            let passes = [(lit, None), (over, TIMES)]
                .map(|(layers, blend)| translated_pass(&mut map, layers, blend));
            let scene = map.scene();
            assert!(scene.set_dx9s(part, passes.to_vec()).expect("prepares"));
        } else {
            layered(&mut map, part, lit.same.0, 0.0);
            multiplied(&mut map, part, 90);
        }
        let mut lights = lights(fire, 1.0);
        lights.hour = Some([0.2, 0.25, 0.4]);
        map.set_point_lights(Some(lights)).expect("a fire");
        let got = pixel(&map.render(BLACK).expect("a frame"), SIZE / 2);
        for c in 0..3 {
            let light = fire[c].mul_add(taken(across(SIZE / 2)), AMBIENT);
            let first = (2.0 * TEXTURE * light).min(1.0);
            assert!(c > 0 || first > 0.95, "the first pass is near white");
            let want = first * TEXTURE * 255.0;
            assert!(
                (got[c] - want).abs() < 2.0,
                "translated {is_translated}, {c}: {got:?}, not {want}"
            );
        }
    }
}

/// The square of `layers` on two maps under `env`: as the mesh pass draws it,
/// and translated.
fn both_ways(
    device: &RenderDevice,
    env: TerrainEnv,
    mode: ShadowMode,
    (layers, half): (&Layers, f32),
) -> [OffscreenMap; 2] {
    [false, true].map(|is_translated| {
        let mut map = map(device, env, mode);
        let part = square(&mut map, MIDDLE, half, None);
        if is_translated {
            translated(&mut map, part, layers);
        } else {
            layered(&mut map, part, layers.same.0, layers.same.1);
        }
        map
    })
}

/// The widest difference of two frames in one channel, with its pixel.
fn widest(a: &[u8], b: &[u8]) -> (u8, usize) {
    let apart = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
    apart
        .zip(0..)
        .map(|(apart, at)| (apart, at / 4))
        .max_by_key(|&(apart, _)| apart)
        .unwrap_or_default()
}

/// **A translated part takes the light of a fire as a mesh with the same
/// layers does**, by day and by night, on a map that doubles its light, and
/// whether its pass halves its light or takes it in two parts. A pass that
/// takes no light takes none of a fire either, and one whose light is painted
/// into its texture takes it there. Without a fire, or with the fire gone, the
/// picture is the one from before, to the byte.
///
/// Fails with `game_dx9s_fires` in the module's epilogue alone, with 1 for
/// `GAME_PASS_HALVED`, or with both outputs taking the fire.
#[test]
fn a_translated_part_takes_a_fire_as_a_mesh_does() {
    let Some(device) = device_or_skip("a fire on translated parts") else {
        return;
    };
    let fire = [1.5, 0.75, 0.0];
    for doubled in [false, true] {
        let env = env(0.2).with_mod2x(doubled);
        for layers in all_layers() {
            let what = format!("{}, doubled {doubled}", layers.name);
            let mut maps = both_ways(&device, env, ShadowMode::Baked, (&layers, 300.0));
            let before = maps
                .each_mut()
                .map(|map| map.render(BLACK).expect("no light"));
            let (apart, at) = widest(&before[0], &before[1]);
            assert!(apart <= 1, "{what}: {apart} apart at {at} without a fire");
            for hour in [None, Some([0.2, 0.25, 0.4])] {
                let lit = maps.each_mut().map(|map| {
                    let mut lights = lights(fire, 1.0);
                    lights.hour = hour;
                    map.set_point_lights(Some(lights)).expect("a fire");
                    map.render(BLACK).expect("a frame")
                });
                if layers.name == "unlit" {
                    assert!(lit[1] == before[1], "{what}: it takes a light");
                }
                if layers.painted {
                    // Lit from both sides, by its own rule: beneath the fire
                    // the two are one.
                    let (was, is) = (pixel(&before[1], 64), pixel(&lit[1], 64));
                    let own = 90.0 * if doubled { 0.5 } else { 1.0 };
                    for c in 0..3 {
                        let want = (was[c] + own * fire[c] * taken(across(64))).min(255.0);
                        assert!((is[c] - want).abs() < 2.0, "{what}: {is:?}, not {want}");
                    }
                    continue;
                }
                let (apart, at) = widest(&lit[0], &lit[1]);
                assert!(apart <= 1, "{what}, {hour:?}: {apart} apart at {at}");
            }
            for lights in [Some(PointLights::default()), None] {
                let after = maps.each_mut().map(|map| {
                    map.set_point_lights(lights.clone()).expect("no fire");
                    map.render(BLACK).expect("a frame")
                });
                assert!(after == before, "{what}: a fire left something behind");
            }
        }
    }
}

/// **A translated part takes a cold light at night as a mesh does**, also where
/// a layer shines by itself, at dusk, and from a light half way between cold
/// and warm.
///
/// Fails with no `game_point_light_join` in `dx9s_surface.frag`.
#[test]
fn a_translated_part_takes_a_cold_light_as_a_mesh() {
    let Some(device) = device_or_skip("a cold light on translated parts") else {
        return;
    };
    for doubled in [false, true] {
        let env = env(0.0).with_mod2x(doubled);
        for layers in all_layers()
            .into_iter()
            .filter(|layers| layers.request != 0)
        {
            let mut maps = both_ways(&device, env, ShadowMode::Baked, (&layers, 60.0));
            for (colour, night) in [
                ([4.0, 4.0, 4.0], 1.0),
                ([4.0, 4.0, 4.0], 0.5),
                ([0.6, 4.0, 0.6], 1.0),
                ([4.0, 3.5, 3.12], 1.0),
            ] {
                let [mesh, part] = maps.each_mut().map(|map| {
                    let mut lights = lights(colour, night);
                    lights.hour = Some([0.2, 0.25, 0.4]);
                    map.set_point_lights(Some(lights)).expect("a light");
                    pixel(&map.render(BLACK).expect("a frame"), 64)
                });
                let what = format!("{}, doubled {doubled}, {colour:?} {night}", layers.name);
                for c in 0..3 {
                    let more = part[c] - mesh[c];
                    assert!(more.abs() < 3.0, "{what}, {c}: {part:?}, mesh {mesh:?}");
                }
            }
        }
    }
}

/// **So do leaves whose light is painted into their texture**: at night a grey
/// light rolls off on them too ([`rolled`]).
///
/// Fails with no `game_point_light_join` in `dx9s_surface.frag`.
#[test]
fn a_cold_light_rolls_off_on_a_painted_part() {
    const HOUR: [f32; 3] = [0.2, 0.25, 0.4];
    let Some(device) = device_or_skip("a cold light on painted parts") else {
        return;
    };
    let layers = all_layers().into_iter().find(|layers| layers.painted);
    let layers = layers.expect("a painted pass");
    for doubled in [false, true] {
        let env = env(0.0).with_mod2x(doubled);
        let night = MapLighting::from_env(&env, Vec::new()).rig();
        let [_, mut map] = both_ways(&device, env, ShadowMode::Baked, (&layers, 60.0));
        let rig = night.with_painted_light(HOUR);
        map.scene().set_rig(rig).expect("the night");
        let dark = pixel(&map.render(BLACK).expect("no light"), 64);
        for bright in [1.0, 4.0, 12.0] {
            let mut lights = lights([bright; 3], 1.0);
            lights.hour = Some(HOUR);
            map.set_point_lights(Some(lights)).expect("a light");
            let lit = pixel(&map.render(BLACK).expect("a frame"), 64);
            let own = 90.0 * if doubled { 0.5 } else { 1.0 };
            let added = own * bright * taken(across(64)) / 255.0;
            let share = rolled(dark.map(|v| v / 255.0), [added; 3]);
            for c in 0..3 {
                let want = dark[c] + share[c] * added * 255.0;
                assert!(
                    (lit[c] - want).abs() < 2.0,
                    "doubled {doubled}, {bright}, {c}: {lit:?}, not {want}, dark {dark:?}"
                );
            }
        }
    }
}

/// **A fire fills the sun's shadow on a translated part, and glints in it when
/// it is wet, as on a mesh.** Wet without a fire it has the mesh's puddles.
///
/// Fails in the shadow with `filled` 0, in the wet with `GAME_FIRES_LIT` not
/// defined in `dx9s_surface.frag`, and in the wet without a fire with no start
/// values in `game_dx9s_footprint`.
#[test]
fn a_fire_fills_the_shadow_and_glints_on_a_translated_part() {
    let Some(device) = device_or_skip("a fire on shaded and wet parts") else {
        return;
    };
    let layers = all_layers();
    for layers in layers
        .iter()
        .filter(|layers| ["lit", "halved", "dual"].contains(&layers.name))
    {
        // Wholly in the shadow: a translated part looks it up at its corners.
        let mut maps = both_ways(&device, env(0.5), ShadowMode::Dynamic, (layers, 20.0));
        let shaded = maps.each_mut().map(|map| {
            let open = pixel(&map.render(BLACK).expect("the sun"), 64);
            let [x, y, _] = MIDDLE;
            square(map, [x - 150.0, y, -200.0], 60.0, None);
            let shaded = pixel(&map.render(BLACK).expect("a shadow"), 64);
            assert!(open[0] > shaded[0] + 20.0, "{open:?} {shaded:?}");
            [1.0, 0.0].map(|night| {
                map.set_point_lights(Some(lights([0.6; 3], night)))
                    .expect("a fire");
                pixel(&map.render(BLACK).expect("a frame"), 64)
            })
        });
        for (mesh, part) in shaded[0].iter().zip(shaded[1]) {
            let apart = (mesh[0] - part[0]).abs();
            assert!(apart < 2.0, "{}: {part:?}, not {mesh:?}", layers.name);
        }

        let mut maps = both_ways(&device, env(0.0), ShadowMode::Baked, (layers, 380.0));
        let wet = maps.each_mut().map(|map| {
            map.set_occlusion(true).expect("the occlusion map");
            map.set_surface_terms(SurfaceTerms {
                wet: 1.0,
                ..SurfaceTerms::default()
            });
            let before = map.render(BLACK).expect("wet");
            map.set_point_lights(Some(lights([0.5, 0.25, 0.0], 1.0)))
                .expect("a fire");
            [before, map.render(BLACK).expect("a frame")]
        });
        let what = layers.name;
        let (apart, at) = widest(&wet[0][0], &wet[1][0]);
        assert!(apart <= 1, "{what}: {apart} apart at {at}, wet, no fire");
        let (apart, at) = widest(&wet[0][1], &wet[1][1]);
        assert!(apart <= 2, "{what}: {apart} apart at {at}, wet by a fire");
        let (more, _) = widest(&wet[1][0], &wet[1][1]);
        assert!(more > 20, "{what}: the fire shows: {more}");
    }
}

/// The gloss of [`plate`]'s texture.
const GLOSS: u8 = 128;

/// Gives `part` the game's layers of polished armour: a lit texture with
/// [`GLOSS`] in its alpha, and over it a black reflection, laid on by
/// `reflection`.
fn plate(map: &mut OffscreenMap, part: PartId, reflection: TssOp) {
    let scene = map.scene();
    let mut textures = [None; MAX_TSS_STAGES];
    let texels = [[90, 90, 90, GLOSS], [0, 0, 0, 255]];
    for (slot, texel) in textures.iter_mut().zip(texels) {
        *slot = Some(scene.upload_atlas(1, 1, &texel).expect("a texture"));
    }
    let texel = |op, light| StageDesc {
        colour: TssChannel::new(op, TssArg::Texture, light),
        alpha: TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current),
        texture: Some(0),
        tex_coord: StageTexCoord::Uv(0),
    };
    let over = StageDesc {
        colour: TssChannel::new(reflection, TssArg::Current, TssArg::Texture),
        alpha: TssChannel::new(TssOp::SelectArg1, TssArg::Current, TssArg::Current),
        texture: Some(1),
        ..texel(reflection, TssArg::Diffuse)
    };
    let program = StageProgram::new(&[texel(TssOp::Modulate, TssArg::Diffuse), over]);
    assert!(scene.set_stages(
        part,
        Some(StageMaterial {
            program: program.expect("two stages"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        }),
    ));
}

/// What `highlights` add to each pixel of the middle row that sees the square
/// within `half` of the middle, whose slope is `slope`, with where it is.
fn added(
    map: &mut OffscreenMap,
    lights: &PointLights,
    highlights: Highlights,
    (slope, half): (f32, f32),
) -> Vec<([f32; 3], [f32; 3])> {
    let mut shoot = |highlights| {
        let lights = PointLights {
            highlights,
            ..lights.clone()
        };
        map.set_point_lights(Some(lights)).expect("the lights");
        map.render(BLACK).expect("a frame")
    };
    let (without, with) = (shoot(Highlights::default()), shoot(highlights));
    (0..SIZE)
        .map(|x| (on_slope(slope, x), sub(pixel(&with, x), pixel(&without, x))))
        .filter(|(at, _)| at[0].abs() < half)
        .collect()
}

/// **A shiny part catches a fire where it mirrors it**: sharp beneath the
/// light, in its hue, as strong as the texture is glossy and the setting
/// says, and alike on a map that doubles its light. A part with the same
/// textures and no reflection over the light catches nothing.
///
/// Fails on the plain part when `program_shines` is always true, and on the
/// second map with the block's `doubling` left out.
#[test]
fn a_shiny_part_catches_a_fire() {
    let Some(device) = device_or_skip("the highlight of a fire") else {
        return;
    };
    let highlights = Highlights {
        strength: 1.5,
        sun: [0.0; 3],
    };
    let (warm, cold) = ([0.12, 0.06, 0.0], [0.06, 0.12, 0.09]);
    // Where a cold light joins the night, its highlight comes on top.
    let night = Some([0.2, 0.25, 0.4]);
    for (doubled, colour, hour) in [
        (false, warm, None),
        (true, warm, None),
        (false, cold, night),
    ] {
        for (reflection, shiny) in [(TssOp::ModulateAlphaAddColour, true), (TssOp::Add, false)] {
            let env = env(0.0).with_mod2x(doubled);
            let mut map = map(&device, env, ShadowMode::Baked);
            let part = square(&mut map, MIDDLE, 150.0, None);
            plate(&mut map, part, reflection);
            let lights = PointLights {
                hour,
                ..lights(colour, 1.0)
            };
            let seen = added(&mut map, &lights, highlights, (0.0, 140.0));
            let mut brightest = 0.0_f32;
            for (at, got) in seen {
                let to_light = sub([0.0, 0.0, -HEIGHT], at);
                let to_eye = normalize(sub([0.0, 0.0, -EYE_HEIGHT], at));
                let ratio = dot(to_light, to_light) / (REACH * REACH);
                let to_light = normalize(to_light);
                let half = normalize(sub(to_light, scale(to_eye, -1.0)));
                let falloff = (1.0 - ratio).powi(2) / (1.0 + 16.0 * ratio);
                let lobe = dot(half, FACING_UP).powi(20);
                let facing = (4.0 * dot(to_light, FACING_UP)).clamp(0.0, 1.0);
                let gloss = f32::from(GLOSS) / 255.0;
                for c in 0..3 {
                    let light = if shiny { colour[c] } else { 0.0 };
                    let want = gloss * light * falloff * lobe * facing * 6.0 * 1.5 * 255.0;
                    assert!(
                        (got[c] - want).abs() < 2.0,
                        "doubled {doubled}, shiny {shiny}, {at:?}, {c}: {}, not {want}",
                        got[c]
                    );
                    brightest = brightest.max(got[c]);
                }
            }
            assert!(shiny == (brightest > 40.0), "{shiny}: {brightest}");
        }
    }
}

/// **A shiny part catches the sun where it mirrors it**, and not in the sun's
/// shadow.
///
/// Fails on the second with the shadow left out of `game_sun_highlight`.
#[test]
fn a_shiny_part_catches_the_sun_but_not_in_its_shadow() {
    let Some(device) = device_or_skip("the highlight of the sun") else {
        return;
    };
    // Tilted so that its middle mirrors the sun into the eye.
    let to_sun = scale(SUN, -1.0);
    let n = normalize(sub(to_sun, scale(FACING_UP, -1.0)));
    let slope = n[0] / n[2];
    let sun = [0.3, 0.2, 0.1];
    let highlights = Highlights { strength: 1.0, sun };
    for shaded in [false, true] {
        let mut map = map(&device, env(0.5), ShadowMode::Dynamic);
        let part = tilted(&mut map, MIDDLE, 40.0, (slope, n), None);
        plate(&mut map, part, TssOp::ModulateAlphaAddColour);
        if shaded {
            // Between the square and the sun, out of the eye's way.
            let [x, y, _] = MIDDLE;
            square(&mut map, [x - 150.0, y, -200.0], 80.0, None);
        }
        for (at, got) in added(&mut map, &PointLights::default(), highlights, (slope, 30.0)) {
            let ray = normalize(sub(at, [0.0, 0.0, -EYE_HEIGHT]));
            let mirrored = sub(ray, scale(n, 2.0 * dot(ray, n)));
            let lobe = dot(mirrored, to_sun).max(0.0).powi(16);
            for c in 0..3 {
                let light = if shaded { 0.0 } else { sun[c] };
                let want = f32::from(GLOSS) * light * lobe * 1.5;
                assert!(
                    (got[c] - want).abs() < 2.0,
                    "shaded {shaded}, {at:?}, {c}: {}, not {want}",
                    got[c]
                );
            }
        }
    }
}
