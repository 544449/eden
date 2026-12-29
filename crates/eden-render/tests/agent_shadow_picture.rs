//! The game's character shadows on the GPU (`eden_render::agent_shadow`): a
//! blob and an accurate silhouette laid on flat white terrain through the same
//! `SelectRingPass::draw` and `AgentShadowPass::record_casters` a host calls.
//!
//! The ground is flat at `z = 0` (up is `-Z`). The shadow blend keeps
//! `1 − texel · colour` of the ground, so a white texel under colour 128
//! halves it.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division
)]

use eden_render::agent_shadow::{AgentShadow, AgentShadowShape, Silhouette};
use eden_render::light::TerrainEnv;
use eden_render::mesh::{PaletteMatrix, PaletteRows};
use eden_render::select_ring::{RingFrame, SelectRingPass};
use eden_render::shadow::{caster::ShadowCaster, caster::ShadowPalette};
use eden_render::terrain::pass::{CameraRelative, TerrainScene};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{OffscreenTarget, RenderDevice};
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};

use crate::common;
use crate::shared::{host_view, one_tile, pixel_at};
use common::device_or_skip;

const EXTENT: [u32; 2] = [640, 480];
const SIDE: u32 = 17;
const CELL: f32 = 96.0;
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
/// The agent: on the grid's middle vertex.
const AGENT: [f32; 2] = [768.0, -768.0];
/// The eye: 300 south of the agent, 600 up.
const EYE_OFFSET: [f32; 3] = [0.0, -300.0, -600.0];
/// The synthetic blob's side; white within 0.4 of it from the centre.
const IMAGE_SIDE: u32 = 64;
/// Half the ground under a white texel.
const HALF: [u8; 3] = [128, 128, 128];
/// The pole: 20 wide (y), 100 tall, standing on the feet.
const POLE_HALF_WIDTH: f32 = 10.0;
const POLE_HEIGHT: f32 = 100.0;
/// A 45° sun: a height reaches its own length along `+X`.
const COT: f32 = 1.0;

fn flat() -> TerrainMesh {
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

/// The ground point `(x, y, 0)`'s pixel, through the draw's matrix.
fn pixel_of(x: f32, y: f32) -> usize {
    let [px, py] = pixel_at(&view(), [x, y, 0.0], EXTENT);
    (py * EXTENT[0] + px) as usize
}

fn red(pixels: &[u8], at: usize) -> u8 {
    pixels[at * 4]
}

/// A white disc of 0.4 of the side on black: 9087's shape, simplified.
fn disc() -> Vec<u8> {
    let half = IMAGE_SIDE as f32 * 0.5;
    let mut rgba = Vec::with_capacity((IMAGE_SIDE * IMAGE_SIDE * 4) as usize);
    for y in 0..IMAGE_SIDE {
        for x in 0..IMAGE_SIDE {
            let r = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half);
            let v = if r < 0.4 * IMAGE_SIDE as f32 { 255 } else { 0 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    rgba
}

/// The pole as a posed caster in model space: the quad `x = 0`, `y` across,
/// from the feet up; its one palette matrix puts it on the agent.
fn pole(device: &RenderDevice) -> (Subbuffer<[u8]>, Subbuffer<[u16]>) {
    let corners = [
        [0.0, -POLE_HALF_WIDTH, 0.0],
        [0.0, POLE_HALF_WIDTH, 0.0],
        [0.0, POLE_HALF_WIDTH, -POLE_HEIGHT],
        [0.0, -POLE_HALF_WIDTH, -POLE_HEIGHT],
    ];
    let bytes: Vec<u8> = corners
        .iter()
        .flatten()
        .flat_map(|v: &f32| v.to_le_bytes())
        .collect();
    let alloc = || AllocationCreateInfo {
        memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
            | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
        ..Default::default()
    };
    let vertices = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::VERTEX_BUFFER,
            ..Default::default()
        },
        alloc(),
        bytes,
    )
    .expect("pole vertices");
    let indices = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::INDEX_BUFFER,
            ..Default::default()
        },
        alloc(),
        [0_u16, 1, 2, 0, 2, 3],
    )
    .expect("pole indices");
    (vertices, indices)
}

/// The agent's world palette: model space moved onto the feet.
const ON_AGENT: [PaletteMatrix; 1] = [[
    [1.0, 0.0, 0.0, AGENT[0]],
    [0.0, 1.0, 0.0, AGENT[1]],
    [0.0, 0.0, 1.0, 0.0],
]];

/// Terrain, then the shadows (and their silhouettes first), through the
/// production calls; the texels and the pass's stats.
fn render(
    device: &RenderDevice,
    shadows: &[AgentShadow],
    silhouette: Option<(&Silhouette, bool)>,
    env: TerrainEnv,
) -> (Vec<u8>, eden_render::agent_shadow::AgentShadowStats) {
    let mesh = flat();
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let scene = TerrainScene::new(device, target.subpass(), &mesh, &[one_tile()]).expect("a scene");
    let mut pass = SelectRingPass::new(device, target.subpass()).expect("the ring pass builds");
    pass.set_ground(&mesh);
    pass.agent_shadows()
        .set_blob_image(IMAGE_SIDE, IMAGE_SIDE, &disc())
        .expect("the blob image");
    pass.agent_shadows().set_shadows(shadows, &[], 128);
    let (vertices, indices) = pole(device);
    let camera = view();
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    if let Some((silhouette, posed)) = silhouette {
        let rows = PaletteRows::new(device, &[&ON_AGENT]).expect("the rows");
        let caster = ShadowCaster {
            vertices: &vertices,
            indices: &indices,
            index_count: 6,
            stride: 12,
            position_offset: 0,
            model: [[0.0; 4]; 4],
            bounds: ([0.0; 3], [0.0; 3]),
            cullable: false,
            agent: false,
            cull: eden_render::FaceCull::None,
            #[cfg(debug_assertions)]
            model_file: None,
            cutout: None,
            posed: rows
                .window(0)
                .filter(|_| posed)
                .map(|window| ShadowPalette {
                    window,
                    group_offset: None,
                }),
            normal_offset: None,
        };
        pass.agent_shadows()
            .record_casters(&mut builder, &[(silhouette, vec![caster])])
            .expect("the silhouette");
    }
    target.begin(&mut builder, CLEAR).expect("begin");
    scene
        .record(&mut builder, EXTENT, camera, [1.0, 1.0, 0.0, 0.0], env)
        .expect("the terrain");
    pass.draw(
        &mut builder,
        EXTENT,
        &[],
        &RingFrame::new(camera, 0.0, &env),
    )
    .expect("the shadows");
    let stats = pass.agent_shadows().last_stats();
    (target.finish(builder).expect("read back"), stats)
}

fn blob(colour: [u8; 3]) -> AgentShadow {
    AgentShadow {
        centre: AGENT,
        plane: 0,
        colour,
        shape: AgentShadowShape::Blob { radius: 40.0 },
    }
}

/// **The blob darkens the ground by its colour.** Under colour 128 the white
/// ground at the feet keeps half; outside the disc and with no shadow it is
/// untouched; colour 0 (a shadow faded out) changes nothing. Fails on: any
/// blend but `ZERO / INVSRCCOLOR` (a straight alpha blend draws the disc's
/// white), the texgen's scale, the colour unused.
#[test]
fn a_blob_halves_the_ground_under_colour_128() {
    let Some(device) = device_or_skip("the agent shadow picture") else {
        return;
    };
    let env = TerrainEnv::UNLIT;
    let (with, stats) = render(&device, &[blob(HALF)], None, env);
    let (without, _) = render(&device, &[], None, env);
    let (faded, _) = render(&device, &[blob([0; 3])], None, env);
    assert_eq!(stats.blobs, 1, "{stats:?}");
    let bmp = eden_render::bmp::rgba8_to_bmp(&with, EXTENT).expect("encode");
    std::fs::write(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("agent_shadow_blob.bmp"),
        bmp,
    )
    .expect("write the picture");
    let feet = pixel_of(AGENT[0], AGENT[1]);
    let open = pixel_of(AGENT[0] + 80.0, AGENT[1]);
    let lit = red(&without, feet);
    assert!(lit > 200, "white ground: {lit}");
    let dark = red(&with, feet);
    assert!(
        (i32::from(dark) - i32::from(lit) / 2).abs() <= 3,
        "half under the blob: {dark} of {lit}"
    );
    assert_eq!(red(&with, open), red(&without, open), "outside the disc");
    assert_eq!(red(&faded, feet), lit, "colour 0 leaves the ground");
}

/// **The accurate shadow is the pole's silhouette thrown along `+X`.** A 45°
/// sun throws the 100-tall pole 0..100 east of the feet, 20 wide: the ground
/// there halves, beside it (inside the rectangle) and west of the feet it does
/// not. Fails on the slant's sign (the throw west), the oblique matrix not
/// matching the overlay's texgen (the dark band moves off the probe), the
/// palette unread (the pole at the origin, no shadow), `sy`'s sign.
#[test]
fn an_accurate_shadow_throws_the_silhouette_east() {
    let Some(device) = device_or_skip("the agent shadow picture") else {
        return;
    };
    let env = TerrainEnv::UNLIT;
    let rect = [-20.0, -20.0, POLE_HEIGHT * COT + 20.0, 20.0];
    let silhouette = Silhouette {
        tile: 3,
        parts: Vec::new(),
        feet: [AGENT[0], AGENT[1], 0.0],
        rect,
        cot: COT,
    };
    let shadow = AgentShadow {
        centre: AGENT,
        plane: 0,
        colour: HALF,
        shape: AgentShadowShape::Accurate { rect, tile: 3 },
    };
    let (with, stats) = render(&device, &[shadow], Some((&silhouette, true)), env);
    let (without, _) = render(&device, &[], None, env);
    assert_eq!((stats.accurate, stats.parts), (1, 1), "{stats:?}");
    let bmp = eden_render::bmp::rgba8_to_bmp(&with, EXTENT).expect("encode");
    std::fs::write(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("agent_shadow_accurate.bmp"),
        bmp,
    )
    .expect("write the picture");
    let lit = red(&without, pixel_of(AGENT[0] + 50.0, AGENT[1]));
    let thrown = red(&with, pixel_of(AGENT[0] + 50.0, AGENT[1]));
    assert!(
        (i32::from(thrown) - i32::from(lit) / 2).abs() <= 6,
        "the throw halves: {thrown} of {lit}"
    );
    let beside = red(&with, pixel_of(AGENT[0] + 50.0, AGENT[1] + 17.0));
    assert!(beside >= lit - 3, "beside the pole: {beside} of {lit}");
    let west = red(&with, pixel_of(AGENT[0] - 15.0, AGENT[1]));
    assert!(west >= lit - 3, "nothing west: {west} of {lit}");

    // Without a palette the part is not drawn: no silhouette, no shadow.
    let (bare, stats) = render(&device, &[shadow], Some((&silhouette, false)), env);
    assert_eq!((stats.accurate, stats.no_silhouette), (0, 1), "{stats:?}");
    assert_eq!(red(&bare, pixel_of(AGENT[0] + 50.0, AGENT[1])), lit);
}
