//! The character bar marker pass on the GPU (`eden_render::agent_markers`): drawn
//! through the same `AgentMarkerPass::draw` a host calls, after the terrain
//! where a test needs ground.
//!
//! The image is a synthetic 64×64 of four quadrants, so nothing depends on an
//! archive: top-left opaque white, top-right opaque blue, bottom-left fully
//! transparent, bottom-right white at alpha 128. A marker is a camera-facing
//! world-space quad whose two layers each sample one quadrant (or a span).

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
use eden_render::agent_markers::{
    AgentMarkerPass, MarkerDraw, MarkerFrame, MarkerStats, MarkerTexture, MarkerVertex,
    VERTEX_STRIDE,
};
use eden_render::light::{TerrainEnv, TerrainLight};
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
/// Where the camera looks: the grid's middle, 200 up (up is `-Z`).
const TARGET: [f32; 3] = [768.0, -768.0, -200.0];
/// The eye: 1000 south of the target, 400 up.
const EYE: [f32; 3] = [768.0, 232.0, -400.0];
/// A marker's half-width and half-height, world units.
const HALF: f32 = 100.0;
const IMAGE_SIDE: u32 = 64;
/// Quadrant centres, as `(u, v)`.
const WHITE: [f32; 2] = [0.25, 0.25];
const BLUE: [f32; 2] = [0.75, 0.25];
const CLEAR_TEXEL: [f32; 2] = [0.25, 0.75];
const HALF_WHITE: [f32; 2] = [0.75, 0.75];
const RED: u32 = 0xFFFF_0000;
/// A colour that leaves pass 0 as the texture.
const WHITE_ARGB: u32 = 0xFFFF_FFFF;

fn image() -> Vec<u8> {
    let mut rgba = Vec::with_capacity((IMAGE_SIDE * IMAGE_SIDE * 4) as usize);
    let half = IMAGE_SIDE / 2;
    for y in 0..IMAGE_SIDE {
        for x in 0..IMAGE_SIDE {
            rgba.extend_from_slice(match (x < half, y < half) {
                (true, true) => &[255, 255, 255, 255],
                (false, true) => &[0, 0, 255, 255],
                (true, false) => &[0, 0, 0, 0],
                (false, false) => &[255, 255, 255, 128],
            });
        }
    }
    rgba
}

fn view() -> CameraRelative {
    let toward = [TARGET[0] - EYE[0], TARGET[1] - EYE[1], TARGET[2] - EYE[2]];
    let aspect = EXTENT[0] as f32 / EXTENT[1] as f32;
    let up = [0.0, 0.0, -1.0];
    host_view(
        EYE,
        toward,
        up,
        60.0_f32.to_radians(),
        aspect,
        [10.0, 10_000.0],
    )
}

/// A world point's pixel, through the matrix the draw uses.
fn pixel_of(world: [f32; 3]) -> (u32, u32) {
    let [x, y] = pixel_at(&view(), world, EXTENT);
    (x, y)
}

fn texel_at(pixels: &[u8], world: [f32; 3]) -> [u8; 3] {
    let (x, y) = pixel_of(world);
    let at = ((y * EXTENT[0] + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

fn close(got: [u8; 3], want: [u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 3)
}

/// A quad in the plane `y = centre.y`, facing the eye, `HALF` either way of
/// `centre`; `uv0` / `uv1` give each layer's `(u, v)` at the left and right
/// edges (`v` is constant over the quad).
struct Quad {
    vertices: [MarkerVertex; 4],
}

const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

impl Quad {
    fn spanning(centre: [f32; 3], half: f32, uv0: [[f32; 2]; 2], uv1: [[f32; 2]; 2]) -> Self {
        let corner = |dx: f32, dz: f32, side: usize| MarkerVertex {
            position: [centre[0] + dx, centre[1], centre[2] + dz],
            uv0: uv0[side],
            uv1: uv1[side],
        };
        Self {
            vertices: [
                corner(-half, -half, 0),
                corner(half, -half, 1),
                corner(half, half, 1),
                corner(-half, half, 0),
            ],
        }
    }

    /// Each layer one texel position over the whole quad.
    fn flat(centre: [f32; 3], uv0: [f32; 2], uv1: [f32; 2]) -> Self {
        Self::spanning(centre, HALF, [uv0, uv0], [uv1, uv1])
    }

    fn draw(&self, argb: u32) -> MarkerDraw<'_> {
        MarkerDraw {
            texture: MarkerTexture::Bar,
            argb,
            vertices: &self.vertices,
            indices: &QUAD_INDICES,
        }
    }
}

/// Flat white ground at `z = 0`, `SIDE x SIDE` vertices from the origin.
fn ground() -> TerrainMesh {
    let values = vec![0.0_f32; (SIDE * SIDE) as usize];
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

/// Optionally the ground, then the markers, through the production calls.
fn render_in(
    device: &RenderDevice,
    terrain: Option<&TerrainMesh>,
    markers: &[MarkerDraw<'_>],
    env: TerrainEnv,
) -> (Vec<u8>, MarkerStats) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let mut pass = AgentMarkerPass::new(device, target.subpass()).expect("the marker pass builds");
    pass.set_image(MarkerTexture::Bar, IMAGE_SIDE, IMAGE_SIDE, &image())
        .expect("the image");
    pass.set_markers(markers);
    let camera = view();
    let scene = terrain.map(|mesh| {
        TerrainScene::new(device, target.subpass(), mesh, &[one_tile()]).expect("a scene")
    });
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin");
    if let Some(scene) = &scene {
        scene
            .record(&mut builder, EXTENT, camera, [1.0, 1.0, 0.0, 0.0], env)
            .expect("the terrain");
    }
    pass.draw(&mut builder, EXTENT, &MarkerFrame::new(camera, &env))
        .expect("the markers");
    let stats = pass.last_stats();
    (target.finish(builder).expect("read back"), stats)
}

fn render(device: &RenderDevice, markers: &[MarkerDraw<'_>]) -> (Vec<u8>, MarkerStats) {
    render_in(device, None, markers, TerrainEnv::UNLIT)
}

/// **Pass 0 is the texture times the colour; the colour's alpha does not
/// enter.** Layer 1 transparent: the quad is the submodel colour; the same
/// colour at alpha `0x10` draws the same frame. At texel alpha 128 the quad
/// is straight-alpha over the clear.
#[test]
fn pass_zero_is_the_texture_times_the_colour_without_its_alpha() {
    let Some(device) = device_or_skip("the marker modulate") else {
        return;
    };
    let quad = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    let (red, stats) = render(&device, &[quad.draw(RED)]);
    assert_eq!(stats.drawn, 1, "{stats:?}");

    // For a look: `<target>/tmp/agent_markers.bmp`.
    let bmp = eden_render::bmp::rgba8_to_bmp(&red, EXTENT).expect("encode");
    std::fs::write(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("agent_markers.bmp"),
        bmp,
    )
    .expect("write the picture");

    assert!(
        close(texel_at(&red, TARGET), [255, 0, 0]),
        "{:?}",
        texel_at(&red, TARGET)
    );
    let (faint, _) = render(&device, &[quad.draw(0x10FF_0000)]);
    assert_eq!(red, faint, "the colour's alpha does not enter");

    let half = Quad::flat(TARGET, HALF_WHITE, CLEAR_TEXEL);
    let (green, _) = render(&device, &[half.draw(0xFF00_FF00)]);
    // Green at 128/255 over the magenta clear.
    assert!(
        close(texel_at(&green, TARGET), [127, 128, 127]),
        "{:?}",
        texel_at(&green, TARGET)
    );
}

/// **Pass 1 is drawn over pass 0, unmodulated.** Opaque blue over red is
/// blue (a modulated pass 1 would be black); white at alpha 128 over red is
/// pink; over a transparent pass 0 it is over the clear.
#[test]
fn pass_one_is_drawn_over_pass_zero_unmodulated() {
    let Some(device) = device_or_skip("the marker fold") else {
        return;
    };
    let cases = [
        (WHITE, BLUE, [0, 0, 255]),
        (WHITE, HALF_WHITE, [255, 128, 128]),
        (CLEAR_TEXEL, HALF_WHITE, [255, 128, 255]),
    ];
    for (uv0, uv1, want) in cases {
        let quad = Quad::flat(TARGET, uv0, uv1);
        let (pixels, _) = render(&device, &[quad.draw(RED)]);
        let got = texel_at(&pixels, TARGET);
        assert!(
            close(got, want),
            "{uv0:?} under {uv1:?}: {got:?}, want {want:?}"
        );
    }
}

/// **Nothing where both layers are transparent:** the marker is drawn (and
/// counted) but leaves the frame as the clear.
#[test]
fn both_layers_transparent_leave_the_frame() {
    let Some(device) = device_or_skip("the marker discard") else {
        return;
    };
    let quad = Quad::flat(TARGET, CLEAR_TEXEL, CLEAR_TEXEL);
    let (pixels, stats) = render(&device, &[quad.draw(RED)]);
    let (bare, none) = render(&device, &[]);
    assert_eq!((stats.drawn, none.drawn), (1, 0));
    assert_eq!(pixels, bare);
}

/// **`CLAMP_TO_EDGE`:** `u` running 0 → 2 along the top row reads white,
/// blue, blue, blue by quarters: past 1 the edge texel holds. Mirror would
/// read white, blue, blue, white; repeat white, blue, white, blue.
#[test]
fn the_sampler_clamps() {
    let Some(device) = device_or_skip("the marker sampler") else {
        return;
    };
    let quad = Quad::spanning(
        TARGET,
        HALF,
        [[0.0, 0.25], [2.0, 0.25]],
        [CLEAR_TEXEL, CLEAR_TEXEL],
    );
    let (pixels, _) = render(&device, &[quad.draw(0xFFFF_FFFF)]);
    let want = [[255, 255, 255], [0, 0, 255], [0, 0, 255], [0, 0, 255]];
    for (quarter, want) in want.into_iter().enumerate() {
        // The quarter's middle: the quad is `2 · HALF` wide.
        let x = TARGET[0] - HALF + HALF * 0.25 * (2 * quarter + 1) as f32;
        let got = texel_at(&pixels, [x, TARGET[1], TARGET[2]]);
        assert!(
            close(got, want),
            "quarter {quarter}: {got:?}, want {want:?}"
        );
    }
}

/// **Drawn in order, depth never written:** a farther marker drawn second
/// still covers a nearer one drawn first; drawn first, it is covered.
#[test]
fn later_markers_draw_over_earlier_ones_and_write_no_depth() {
    let Some(device) = device_or_skip("the marker order") else {
        return;
    };
    let near = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    // 300 farther from the eye, and twice as big so it still covers the
    // target's pixel.
    let far = Quad::spanning(
        [TARGET[0], TARGET[1] - 300.0, TARGET[2]],
        HALF * 2.0,
        [BLUE, BLUE],
        [CLEAR_TEXEL, CLEAR_TEXEL],
    );
    let (far_last, _) = render(&device, &[near.draw(RED), far.draw(WHITE_ARGB)]);
    let (near_last, _) = render(&device, &[far.draw(WHITE_ARGB), near.draw(RED)]);
    assert!(
        close(texel_at(&far_last, TARGET), [0, 0, 255]),
        "{:?}",
        texel_at(&far_last, TARGET)
    );
    assert!(
        close(texel_at(&near_last, TARGET), [255, 0, 0]),
        "{:?}",
        texel_at(&near_last, TARGET)
    );
}

/// Red-dominant texels: a red marker over white ground and a magenta clear.
fn red_texels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[0] > 200 && t[1] < 60 && t[2] < 60)
        .count()
}

/// **Depth tested against the world:** a marker sunk under the ground is
/// hidden; the same marker above it shows.
#[test]
fn the_ground_hides_a_marker_below_it() {
    let Some(device) = device_or_skip("the marker depth test") else {
        return;
    };
    let mesh = ground();
    let above = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    let below = Quad::flat([TARGET[0], TARGET[1], 2.0 * HALF], WHITE, CLEAR_TEXEL);
    let (shown, _) = render_in(&device, Some(&mesh), &[above.draw(RED)], TerrainEnv::UNLIT);
    let (hidden, stats) = render_in(&device, Some(&mesh), &[below.draw(RED)], TerrainEnv::UNLIT);
    assert_eq!(stats.drawn, 1, "drawn, and fails depth");
    assert!(red_texels(&shown) > 1000, "{}", red_texels(&shown));
    assert_eq!(red_texels(&hidden), 0);
}

/// **Fogged as the ground:** under a fog that swallows everything a red
/// marker is the fog colour.
#[test]
fn a_fully_fogged_marker_is_the_fog_colour() {
    let Some(device) = device_or_skip("the marker fog") else {
        return;
    };
    let blue = [0.0, 0.0, 1.0];
    let env = TerrainEnv::new(TerrainLight::UNLIT, [0.0, 0.0, 0.0, 0.0], blue);
    let quad = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    let (pixels, stats) = render_in(&device, None, &[quad.draw(RED)], env);
    assert_eq!(stats.drawn, 1);
    assert!(
        close(texel_at(&pixels, TARGET), [0, 0, 255]),
        "{:?}",
        texel_at(&pixels, TARGET)
    );
}

/// A marker whose image was never set is counted, not drawn; so is one with
/// no whole triangle or an index past its vertices. A trailing partial
/// triangle is dropped and the rest drawn.
#[test]
fn markers_that_cannot_draw_are_counted_not_drawn() {
    let Some(device) = device_or_skip("the marker skips") else {
        return;
    };
    let quad = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    let arrow = MarkerDraw {
        texture: MarkerTexture::Arrow,
        ..quad.draw(RED)
    };
    let short = MarkerDraw {
        indices: &QUAD_INDICES[..2],
        ..quad.draw(RED)
    };
    let past = MarkerDraw {
        indices: &[0, 1, 4],
        ..quad.draw(RED)
    };
    let (pixels, stats) = render(&device, &[arrow, short, past]);
    assert_eq!(
        stats,
        MarkerStats {
            drawn: 0,
            no_image: 1,
            malformed: 2
        }
    );
    assert_eq!(red_texels(&pixels), 0);
    let ragged = MarkerDraw {
        indices: &[0, 1, 2, 0, 2, 3, 1],
        ..quad.draw(RED)
    };
    let (pixels, stats) = render(&device, &[ragged]);
    assert_eq!(stats.drawn, 1);
    assert!(close(texel_at(&pixels, TARGET), [255, 0, 0]));
}

/// **The host path:** `OffscreenMap` draws the markers after its world, on
/// the terrain's camera and fog; an empty list leaves the terrain alone.
#[test]
fn the_offscreen_map_draws_the_markers_after_the_world() {
    let framing = eden_render::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, 1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_6,
    };
    let rig = eden_render::light::rig_uniform();
    let Some(mut map) = common::map_or_skip("the marker host", EXTENT, framing, &rig) else {
        return;
    };
    map.load_terrain(&ground(), &[one_tile()])
        .expect("the terrain");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    map.set_marker_image(MarkerTexture::Bar, IMAGE_SIDE, IMAGE_SIDE, &image())
        .expect("the image");
    let bare = map.render(CLEAR).expect("a frame");
    let quad = Quad::flat(TARGET, WHITE, CLEAR_TEXEL);
    map.set_agent_markers(&[quad.draw(RED)]);
    let marked = map.render(CLEAR).expect("a frame");
    assert_eq!(map.marker_stats().drawn, 1, "{:?}", map.marker_stats());
    assert_eq!(red_texels(&bare), 0);
    assert!(red_texels(&marked) > 1000, "{}", red_texels(&marked));
    map.set_agent_markers(&[]);
    assert_eq!(
        map.render(CLEAR).expect("a frame"),
        bare,
        "no marker, the terrain alone"
    );
}

/// The material, asserted: depth tested and not written, cull none, and the
/// vertex stride the shader reads.
#[test]
fn the_pipeline_is_row_seven_depth_tested_unwritten_and_uncull() {
    let Some(device) = device_or_skip("the marker pipeline") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let pass = AgentMarkerPass::new(&device, target.subpass()).expect("the marker pass builds");
    let depth = pass
        .pipeline()
        .depth_stencil_state()
        .and_then(|s| s.depth.as_ref())
        .expect("a depth state");
    assert!(!depth.write_enable);
    assert_eq!(depth.compare_op, CompareOp::LessOrEqual);
    assert_eq!(
        pass.pipeline().rasterization_state().cull_mode,
        CullMode::None
    );
    let blend = pass
        .pipeline()
        .color_blend_state()
        .and_then(|s| s.attachments.first())
        .and_then(|a| a.blend.as_ref())
        .expect("a blend");
    assert_eq!(blend.src_color_blend_factor, BlendFactor::SrcAlpha);
    assert_eq!(blend.dst_color_blend_factor, BlendFactor::OneMinusSrcAlpha);
    assert_eq!(VERTEX_STRIDE, 28);
}
