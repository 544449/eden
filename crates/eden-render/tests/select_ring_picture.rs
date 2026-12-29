//! The selection ring on the GPU: the ring pass drawn after the terrain, as a
//! lifted copy of the ground under the agent, on white terrain.
//!
//! The ground is flat at `z = 0` (up is `-Z`) except where a test raises a
//! ridge; the ring image is a synthetic opaque annulus at 0.375 of the image
//! width from the centre, so nothing depends on the game's files; the colour is
//! a selected enemy's, `0xC0FF0000`. Needs a GPU device.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division
)]

use eden_render::WorldFrame;
use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::select_ring::{
    RingFrame, RingImage, SelectArt, SelectRingPass, SelectionRing, VERTEX_STRIDE,
};
use eden_render::terrain::pass::{CameraRelative, TerrainScene};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{OffscreenTarget, RenderDevice};
use vulkano::pipeline::graphics::color_blend::BlendFactor;
use vulkano::pipeline::graphics::depth_stencil::CompareOp;
use vulkano::pipeline::graphics::rasterization::CullMode;

use crate::common;
use crate::shared::{host_view, one_tile, pixel_at};
use common::device_or_skip;

const EXTENT: [u32; 2] = [640, 480];
const SIDE: u32 = 17;
const CELL: f32 = 96.0;
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
/// The agent: on the grid's middle vertex.
const AGENT: [f32; 2] = [768.0, -768.0];
const RADIUS: f32 = 60.0;
/// The eye: 300 south of the agent, 600 up.
const EYE_OFFSET: [f32; 3] = [0.0, -300.0, -600.0];
/// A selected enemy's ring colour.
const ENEMY_SELECTED: u32 = 0xC0FF_0000;
/// The synthetic ring image's side, in texels.
const IMAGE_SIDE: u32 = 128;
/// Where its annulus sits, as a fraction of the side from the centre.
const ANNULUS_AT: f32 = 0.375;
/// Its half-width, in texels.
const ANNULUS_HALF_WIDTH: f32 = 6.0;
/// The grid row a ridge is raised on, and how far up.
const RIDGE_ROW: u32 = 10;
const RIDGE_HEIGHT: f32 = -900.0;

/// `SIDE x SIDE` vertices from the origin, `CELL` apart, `y` south, with
/// `heights(column, row)`.
fn ground(heights: impl Fn(u32, u32) -> f32) -> TerrainMesh {
    let values: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| heights(i % SIDE, i / SIDE))
        .collect();
    let grid = HeightGrid::new(&values, SIDE, SIDE).expect("a grid");
    let placement = GridPlacement::new(
        [0.0, 0.0, 0.0],
        [CELL, 0.0, 0.0],
        [0.0, -CELL, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a placement");
    let cells = SIDE - 1;
    let layout = TerrainTextureLayout::new(&[1_u32], &[0_u8]).expect("a layout");
    let count = (cells * cells) as usize;
    let surface = TerrainSurface::new(layout, &vec![0_u8; count], &vec![1_u8; count], cells, cells)
        .expect("a surface");
    build_textured(&grid, &placement, &surface, 64).expect("a mesh")
}

fn flat() -> TerrainMesh {
    ground(|_, _| 0.0)
}

/// A ridge across the view between the eye and the agent.
fn ridged() -> TerrainMesh {
    ground(|_, row| if row == RIDGE_ROW { RIDGE_HEIGHT } else { 0.0 })
}

fn view() -> CameraRelative {
    let eye = [
        AGENT[0] + EYE_OFFSET[0],
        AGENT[1] + EYE_OFFSET[1],
        EYE_OFFSET[2],
    ];
    let toward = [AGENT[0] - eye[0], AGENT[1] - eye[1], -eye[2]];
    let aspect = EXTENT[0] as f32 / EXTENT[1] as f32;
    let up = [0.0, 0.0, -1.0];
    host_view(
        eye,
        toward,
        up,
        60.0_f32.to_radians(),
        aspect,
        [10.0, 10_000.0],
    )
}

/// White, alpha 255 on a thin annulus and 0 elsewhere.
fn annulus() -> Vec<u8> {
    let mut rgba = Vec::with_capacity((IMAGE_SIDE * IMAGE_SIDE * 4) as usize);
    let half = IMAGE_SIDE as f32 * 0.5;
    for y in 0..IMAGE_SIDE {
        for x in 0..IMAGE_SIDE {
            let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let r = dx.hypot(dy);
            let on = (r - ANNULUS_AT * IMAGE_SIDE as f32).abs() <= ANNULUS_HALF_WIDTH;
            rgba.extend_from_slice(&[255, 255, 255, if on { 255 } else { 0 }]);
        }
    }
    rgba
}

fn enemy(art: SelectArt) -> SelectionRing {
    SelectionRing {
        centre: AGENT,
        radius: RADIUS,
        facing: [1.0, 0.0],
        colour_argb: ENEMY_SELECTED,
        art,
        plane: 0,
    }
}

/// Terrain, then the rings, through the production calls; the texels and
/// what the ring pass reported.
fn render(
    device: &RenderDevice,
    mesh: &TerrainMesh,
    rings: &[SelectionRing],
    time: f32,
) -> (Vec<u8>, eden_render::select_ring::RingStats) {
    render_in(device, mesh, rings, time, TerrainEnv::UNLIT)
}

fn render_in(
    device: &RenderDevice,
    mesh: &TerrainMesh,
    rings: &[SelectionRing],
    time: f32,
    env: TerrainEnv,
) -> (Vec<u8>, eden_render::select_ring::RingStats) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let scene = TerrainScene::new(device, target.subpass(), mesh, &[one_tile()]).expect("a scene");
    let mut pass = SelectRingPass::new(device, target.subpass()).expect("the ring pass builds");
    pass.set_image(RingImage::Pulse, IMAGE_SIDE, IMAGE_SIDE, &annulus())
        .expect("the image");
    pass.set_ground(mesh);
    let camera = view();
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin");
    scene
        .record(&mut builder, EXTENT, camera, [1.0, 1.0, 0.0, 0.0], env)
        .expect("the terrain");
    pass.draw(
        &mut builder,
        EXTENT,
        rings,
        &RingFrame::new(camera, time, &env),
    )
    .expect("the rings");
    let stats = pass.last_stats();
    (target.finish(builder).expect("read back"), stats)
}

/// Red-dominant texels: the ring over white ground. Magenta clear has blue.
fn ring_texels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[0] > 200 && t[1] < 160 && t[2] < 160)
        .count()
}

/// The agent's pixel, through the matrix the draw used.
fn agent_pixel() -> (u32, u32) {
    let [x, y] = pixel_at(&view(), [AGENT[0], AGENT[1], 0.0], EXTENT);
    (x, y)
}

/// **A ring under a known target, nothing without one.** The ring's texels
/// sit around the agent's pixel and the agent's own pixel (the annulus's hole)
/// is ground; with no ring the frame is the terrain alone.
#[test]
fn a_ring_is_drawn_under_the_target_and_nothing_without_one() {
    let Some(device) = device_or_skip("the selection ring picture") else {
        return;
    };
    let mesh = flat();
    let (with, stats) = render(&device, &mesh, &[enemy(SelectArt::Pulse)], 0.0);
    let (without, none) = render(&device, &mesh, &[], 0.0);
    assert_eq!(stats.drawn, 1, "{stats:?}");
    assert!(stats.triangles >= 2, "{stats:?}");
    assert_eq!(none.drawn, 0);

    // For a look: `<target>/tmp/select_ring.bmp`.
    let bmp = eden_render::bmp::rgba8_to_bmp(&with, EXTENT).expect("encode");
    std::fs::write(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("select_ring.bmp"),
        bmp,
    )
    .expect("write the picture");

    let count = ring_texels(&with);
    assert!(
        count > 200,
        "a ring of a 60-unit radius is visible: {count} texels"
    );
    assert_eq!(ring_texels(&without), 0, "no target, no ring");

    // Every ring texel is within the footprint's screen box around the agent.
    let (ax, ay) = agent_pixel();
    let reach = 120_i64;
    for (i, t) in with.as_chunks::<4>().0.iter().enumerate() {
        if t[0] > 200 && t[1] < 160 && t[2] < 160 {
            let (x, y) = (
                i64::from(i as u32 % EXTENT[0]),
                i64::from(i as u32 / EXTENT[0]),
            );
            assert!(
                (x - i64::from(ax)).abs() < reach && (y - i64::from(ay)).abs() < reach,
                "a ring texel at ({x}, {y}) far from the agent at ({ax}, {ay})"
            );
        }
    }
    let centre = ((ay * EXTENT[0] + ax) * 4) as usize;
    assert_eq!(
        &with[centre..centre + 3],
        &without[centre..centre + 3],
        "the hole is ground"
    );
}

/// **Depth-tested against the ground:** a ridge between the eye and the
/// agent hides the ring, as it hides the ground under it.
#[test]
fn a_ridge_between_the_eye_and_the_agent_hides_the_ring() {
    let Some(device) = device_or_skip("the selection ring occlusion") else {
        return;
    };
    let (open, _) = render(&device, &flat(), &[enemy(SelectArt::Pulse)], 0.0);
    let (hidden, stats) = render(&device, &ridged(), &[enemy(SelectArt::Pulse)], 0.0);
    assert_eq!(stats.drawn, 1, "the ring is still drawn, and fails depth");
    assert!(ring_texels(&open) > 200);
    assert_eq!(ring_texels(&hidden), 0, "the ridge covers the footprint");
}

/// **Two rings in antiphase:** at `t = 0` layer 0 is at its smallest and
/// layer 1 at its largest, so the picture differs from `t = 0.75`, and
/// `t = 3` (one full per-layer period) repeats `t = 0`.
#[test]
fn the_rings_breathe_and_repeat_every_three_seconds() {
    let Some(device) = device_or_skip("the selection ring animation") else {
        return;
    };
    let mesh = flat();
    let ring = [enemy(SelectArt::Pulse)];
    let (zero, _) = render(&device, &mesh, &ring, 0.0);
    let (quarter, _) = render(&device, &mesh, &ring, 0.75);
    let (period, _) = render(&device, &mesh, &ring, 3.0);
    assert_ne!(zero, quarter, "the rings move");
    let differing = zero
        .as_chunks::<4>()
        .0
        .iter()
        .zip(period.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count();
    assert!(
        differing < 20,
        "t = 3 s repeats t = 0: {differing} texels differ"
    );
}

/// **Fogged as the ground:** under a fog that swallows everything, the ring
/// is the fog colour over fog-coloured ground, so no red is left. Unfogged it
/// would stay red.
#[test]
fn a_fully_fogged_ring_is_the_fog_colour() {
    let Some(device) = device_or_skip("the selection ring fog") else {
        return;
    };
    let blue = [0.0, 0.0, 1.0];
    let env = TerrainEnv::new(TerrainLight::UNLIT, [0.0, 0.0, 0.0, 0.0], blue);
    let (pixels, stats) = render_in(&device, &flat(), &[enemy(SelectArt::Pulse)], 0.0, env);
    assert_eq!(stats.drawn, 1);
    // The ground is pure fog blue, so any red at all is an unfogged ring.
    let red = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[0] > 32)
        .count();
    assert_eq!(red, 0, "the ring took the fog");
}

/// A ring of alpha 0 is skipped; an art whose image was never set is counted,
/// not drawn; a ring off the map finds no ground.
#[test]
fn rings_that_cannot_draw_are_counted_not_drawn() {
    let Some(device) = device_or_skip("the selection ring skips") else {
        return;
    };
    let mesh = flat();
    let invisible = SelectionRing {
        colour_argb: 0x00FF_0000,
        ..enemy(SelectArt::Pulse)
    };
    let off_map = SelectionRing {
        centre: [-10_000.0, 10_000.0],
        ..enemy(SelectArt::Pulse)
    };
    let (pixels, stats) = render(
        &device,
        &mesh,
        &[invisible, enemy(SelectArt::Spin), off_map],
        0.0,
    );
    assert_eq!(
        (
            stats.drawn,
            stats.zero_alpha,
            stats.no_image,
            stats.no_ground
        ),
        (0, 1, 1, 1),
        "{stats:?}"
    );
    assert_eq!(ring_texels(&pixels), 0);
}

/// **The host path:** `OffscreenMap` takes its ground from `load_terrain` and
/// draws the rings in the world's draw order, on the terrain's camera; an empty
/// ring list leaves the frame as the terrain alone.
#[test]
fn the_offscreen_map_draws_the_rings_through_its_world_order() {
    let framing = eden_render::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, 1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    let rig = eden_render::light::rig_uniform();
    let Some(mut map) = common::map_or_skip("the selection ring host", EXTENT, framing, &rig)
    else {
        return;
    };
    map.load_terrain(&flat(), &[one_tile()])
        .expect("the terrain");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    map.set_ring_image(RingImage::Pulse, IMAGE_SIDE, IMAGE_SIDE, &annulus())
        .expect("the image");
    let bare = map.render(CLEAR).expect("a frame");
    map.set_selection_rings(&[enemy(SelectArt::Pulse)], 0.0);
    let ringed = map.render(CLEAR).expect("a frame");
    assert_eq!(map.ring_stats().drawn, 1, "{:?}", map.ring_stats());
    assert_eq!(ring_texels(&bare), 0);
    assert!(ring_texels(&ringed) > 200, "{}", ring_texels(&ringed));
    map.set_selection_rings(&[], 0.0);
    assert_eq!(
        map.render(CLEAR).expect("a frame"),
        bare,
        "no ring, the terrain alone"
    );
}

/// The pipeline: depth tested and not written, back faces culled, source alpha
/// over, and the vertex stride the shader reads.
#[test]
fn the_pipeline_is_row_seven_depth_tested_unwritten_and_culls_back() {
    let Some(device) = device_or_skip("the selection ring pipeline") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let pass = SelectRingPass::new(&device, target.subpass()).expect("the ring pass builds");
    let depth = pass
        .pipeline()
        .depth_stencil_state()
        .and_then(|s| s.depth.as_ref())
        .expect("a depth state");
    assert!(!depth.write_enable);
    assert_eq!(depth.compare_op, CompareOp::LessOrEqual);
    assert_eq!(
        pass.pipeline().rasterization_state().cull_mode,
        CullMode::Back
    );
    let blend = pass
        .pipeline()
        .color_blend_state()
        .and_then(|s| s.attachments.first())
        .and_then(|a| a.blend.as_ref())
        .expect("a blend");
    assert_eq!(blend.src_color_blend_factor, BlendFactor::SrcAlpha);
    assert_eq!(blend.dst_color_blend_factor, BlendFactor::OneMinusSrcAlpha);
    assert_eq!(VERTEX_STRIDE, 16);
}
