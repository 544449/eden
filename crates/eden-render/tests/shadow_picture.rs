//! The sun shadow on the GPU: a floating quad casts onto flat terrain through
//! `ShadowMap::record` and `TerrainScene::record`. Needs a GPU device.
//!
//! The ground is flat at `z = 0` (up is `-Z`); the quad floats 200 units above
//! it; the sun travels `(0.6, 0, 0.8)`, so the shadow lands 150 units east of
//! the quad. Lit ground is `albedo * (sun * 0.8 + 0.2) = albedo`; shadowed
//! ground is `albedo * 0.2`: the sun term alone is removed, the ambient stays.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division
)]

use std::sync::Arc;

use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::mesh::{PaletteMatrix, PaletteRows};
use eden_render::shadow::{
    ShadowMap, caster::ShadowCaster, caster::ShadowCutout, caster::ShadowPalette,
    caster::ShadowStats, settings::ShadowMode, settings::ShadowSettings, uniform::ShadowFrame,
};
use eden_render::terrain::lightmap::{
    CORNER_BYTES_PER_CHUNK, ChunkBake, LightmapArray, SHADOW_BYTES_PER_CHUNK, bake_map,
};
use eden_render::terrain::pass::{CameraRelative, TerrainScene, TileLevels};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, TerrainMesh, build_textured};
use eden_render::{OffscreenTarget, RenderDevice, camera};
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, CopyBufferToImageInfo,
};
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::GpuFuture as _;

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [640, 480];
const SIDE: u32 = 17;
const CELL: f32 = 96.0;
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
/// The quad: centred over the ground's middle, 400 across, 200 up.
const QUAD_HALF: f32 = 200.0;
const QUAD_HEIGHT: f32 = -200.0;
/// Where the sun throws the quad's centre: 200 / 0.8 along the travel.
const THROW: f32 = 150.0;

fn one_tile() -> TileLevels {
    let mut levels = Vec::with_capacity(9);
    let mut side = 256_u32;
    for _ in 0..9 {
        levels.push(vec![255_u8; (side * side * 4) as usize]);
        side = (side / 2).max(1);
    }
    TileLevels::new(levels).expect("a tile")
}

fn flat_ground() -> TerrainMesh {
    flat_ground_of(SIDE)
}

/// A flat `side x side`-vertex ground from the origin, `CELL` apart, `y` south.
fn flat_ground_of(side: u32) -> TerrainMesh {
    let heights = vec![0.0_f32; (side * side) as usize];
    let grid = HeightGrid::new(&heights, side, side).expect("a grid");
    let placement = GridPlacement::new(
        [0.0, 0.0, 0.0],
        [CELL, 0.0, 0.0],
        [0.0, -CELL, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a placement");
    let cells = side - 1;
    let layout = TerrainTextureLayout::new(&[1_u32], &[0_u8]).expect("a layout");
    let count = (cells * cells) as usize;
    let surface = TerrainSurface::new(layout, &vec![0_u8; count], &vec![1_u8; count], cells, cells)
        .expect("a surface");
    build_textured(&grid, &placement, &surface, 64).expect("a mesh")
}

fn centre() -> [f32; 3] {
    let half = (SIDE - 1) as f32 * CELL * 0.5;
    [half, -half, 0.0]
}

/// A camera as a host builds it: rotation-only matrix, eye beside it.
fn view() -> CameraRelative {
    let c = centre();
    let span = (SIDE - 1) as f32 * CELL;
    let eye = [c[0], c[1] - span * 0.3, c[2] - span * 0.8];
    look(eye, c, span * 4.0)
}

/// A camera at `eye` looking at `at`.
fn look(eye: [f32; 3], at: [f32; 3], far: f32) -> CameraRelative {
    let toward = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let cam = camera::camera(
        [0.0; 3],
        toward,
        [0.0, 0.0, -1.0],
        60.0_f32.to_radians(),
        EXTENT[0] as f32 / EXTENT[1] as f32,
        10.0,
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

/// World point to pixel, through the same matrix the draw used.
fn pixel_of(camera: &CameraRelative, world: [f32; 3]) -> (u32, u32) {
    let v = [
        world[0] - camera.camera_pos[0],
        world[1] - camera.camera_pos[1],
        world[2] - camera.camera_pos[2],
        1.0,
    ];
    let mut clip = [0.0_f32; 4];
    for (i, slot) in clip.iter_mut().enumerate() {
        *slot = (0..4).map(|j| camera.view_proj[j][i] * v[j]).sum();
    }
    // Behind the eye or off the frame: never wrapped or clamped onto it.
    if clip[3] <= 0.0 || clip[0].abs() > clip[3] || clip[1].abs() > clip[3] {
        return (u32::MAX, u32::MAX);
    }
    let x = (clip[0] / clip[3] * 0.5 + 0.5) * EXTENT[0] as f32;
    let y = (clip[1] / clip[3] * 0.5 + 0.5) * EXTENT[1] as f32;
    (x as u32, y as u32)
}

fn luma(pixels: &[u8], (x, y): (u32, u32)) -> f32 {
    let i = ((y * EXTENT[0] + x) * 4) as usize;
    (f32::from(pixels[i]) + f32::from(pixels[i + 1]) + f32::from(pixels[i + 2])) / 3.0
}

fn env() -> TerrainEnv {
    TerrainEnv::unfogged(TerrainLight {
        ambient: [0.2, 0.2, 0.2, 1.0],
        diffuse_plus_ambient: [1.0, 1.0, 1.0, 1.0],
        sun_colour: [1.0, 1.0, 1.0],
        sun_direction: SUN,
    })
}

fn settings(size: u32) -> ShadowSettings {
    ShadowSettings {
        size,
        ..ShadowSettings::SHIPPED
    }
}

struct Quad {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
}

/// Four corners, position then UV (stride 20); `u` runs west to east.
fn quad(device: &RenderDevice) -> Quad {
    let c = centre();
    let h = QUAD_HALF;
    let corners = [
        ([c[0] - h, c[1] - h, QUAD_HEIGHT], [0.0_f32, 0.0_f32]),
        ([c[0] + h, c[1] - h, QUAD_HEIGHT], [1.0, 0.0]),
        ([c[0] + h, c[1] + h, QUAD_HEIGHT], [1.0, 1.0]),
        ([c[0] - h, c[1] + h, QUAD_HEIGHT], [0.0, 1.0]),
    ];
    let mut bytes = Vec::new();
    for (p, uv) in corners {
        for v in p.into_iter().chain(uv) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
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
    .expect("quad vertices");
    let indices = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::INDEX_BUFFER,
            ..Default::default()
        },
        alloc(),
        [0_u16, 1, 2, 0, 2, 3],
    )
    .expect("quad indices");
    Quad { vertices, indices }
}

/// A 2x1 texture, opaque west, transparent east, sampled nearest.
fn half_cut_texture(device: &RenderDevice) -> (Arc<ImageView>, Arc<Sampler>) {
    cut_texture(device, [255, 255, 255, 255, 255, 255, 255, 0])
}

/// A 2x1 RGBA texture of `texels` (west, east), sampled nearest.
fn cut_texture(device: &RenderDevice, texels: [u8; 8]) -> (Arc<ImageView>, Arc<Sampler>) {
    let staging = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        texels,
    )
    .expect("staging");
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent: [2, 1, 1],
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("image");
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("builder");
    builder
        .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
            staging,
            Arc::clone(&image),
        ))
        .expect("copy");
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), builder.build().expect("build"))
        .expect("execute")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
    let view = ImageView::new_default(image).expect("view");
    let sampler = Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Nearest,
            min_filter: Filter::Nearest,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .expect("sampler");
    (view, sampler)
}

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// One frame: the caster pass, then the terrain receiving it.
fn frame(
    device: &RenderDevice,
    mode: ShadowMode,
    settings: ShadowSettings,
    cutout: Option<&(Arc<ImageView>, Arc<Sampler>)>,
    palette: Option<&[PaletteMatrix]>,
) -> (Vec<u8>, ShadowStats) {
    let mesh = flat_ground();
    let tiles = [one_tile()];
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut scene = TerrainScene::new(device, target.subpass(), &mesh, &tiles).expect("a scene");
    let mut shadow = ShadowMap::new(device, mode, settings).expect("a shadow map");
    scene.set_shadow(&shadow).expect("bind the shadow");
    let q = quad(device);
    let c = centre();
    let rows = palette.map(|palette| PaletteRows::new(device, &[palette]).expect("the rows"));
    let casters = [ShadowCaster {
        bounds: (
            [c[0] - QUAD_HALF, c[1] - QUAD_HALF, QUAD_HEIGHT],
            [c[0] + QUAD_HALF, c[1] + QUAD_HALF, QUAD_HEIGHT],
        ),
        // A posed box does not follow its palette here: never culled.
        cullable: palette.is_none(),
        posed: rows
            .as_ref()
            .and_then(|rows| rows.window(0))
            .map(|window| ShadowPalette {
                window,
                group_offset: None,
            }),
        ..caster(&q.vertices, &q.indices, 6, IDENTITY, cutout)
    }];
    let camera = view();
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    shadow.update(&camera, SUN).expect("fit");
    let stats = shadow
        .record(&mut builder, Some(&scene), &casters)
        .expect("record the casters");
    target.begin(&mut builder, CLEAR).expect("begin");
    scene
        .record(&mut builder, EXTENT, camera, [0.0; 4], env())
        .expect("record the terrain");
    (target.finish(builder).expect("finish"), stats)
}

/// Ground points: inside the thrown shadow, under the quad but out of its
/// shadow (the sun is oblique), and far from both.
fn probes() -> [[f32; 3]; 3] {
    let c = centre();
    [
        [c[0] + THROW, c[1], 0.0],
        [c[0] - QUAD_HALF + 60.0, c[1], 0.0],
        [c[0] - 500.0, c[1] + 300.0, 0.0],
    ]
}

/// **The quad casts, where the sun throws it, and only the sun term goes.**
/// Fails on: no caster pass, the map not bound, the box fitted to the wrong
/// eye, the throw on the wrong side (a flipped sun), the ambient darkened too
/// (shadow near black).
#[test]
fn a_floating_quad_shadows_the_ground_where_the_sun_throws_it() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let (pixels, stats) = frame(&device, ShadowMode::Dynamic, settings(1024), None, None);
    assert_eq!(stats.casters, 1, "{stats:?}");
    assert!(stats.terrain_patches > 0, "{stats:?}");
    let camera = view();
    let [shadowed, under, open] = probes();
    let lit = luma(&pixels, pixel_of(&camera, open));
    let dark = luma(&pixels, pixel_of(&camera, shadowed));
    let beside = luma(&pixels, pixel_of(&camera, under));
    // Lit: 255 * mean(0.55, 0.58, 0.48) = 136.9. Shadowed: ambient only, x0.2.
    assert!((lit - 136.9).abs() < 3.0, "lit ground {lit}");
    assert!((dark - 136.9 * 0.2).abs() < 3.0, "shadowed ground {dark}");
    assert!(
        (beside - lit).abs() < 3.0,
        "under the quad's west edge is out of the oblique shadow: {beside} vs {lit}"
    );

    // BAKED and OFF draw no shadow map: the same pixel is lit.
    for mode in [ShadowMode::Baked, ShadowMode::Off] {
        let (pixels, stats) = frame(&device, mode, settings(1024), None, None);
        assert_eq!(stats, ShadowStats::default(), "{mode:?} recorded casters");
        let there = luma(&pixels, pixel_of(&camera, shadowed));
        assert!((there - lit).abs() < 3.0, "{mode:?}: {there} vs {lit}");
    }
}

/// **A posed caster casts where its palette puts it** (an animated prop's
/// caster must read the colour pass's palette). The palette moves the quad 400
/// west; the shadow moves with it. Fails on: the caster ignoring the palette
/// (shadow at the rest spot), the window's base or rows transposed, the posed
/// pipeline not bound.
#[test]
fn a_posed_caster_casts_through_its_palette() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let west: [PaletteMatrix; 1] = [[
        [1.0, 0.0, 0.0, -400.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]];
    let (pixels, stats) = frame(
        &device,
        ShadowMode::Dynamic,
        settings(1024),
        None,
        Some(&west),
    );
    assert_eq!((stats.casters, stats.posed), (1, 1), "{stats:?}");
    let camera = view();
    let [shadowed, _, open] = probes();
    let lit = luma(&pixels, pixel_of(&camera, open));
    let moved = luma(
        &pixels,
        pixel_of(&camera, [shadowed[0] - 400.0, shadowed[1], 0.0]),
    );
    let rest = luma(&pixels, pixel_of(&camera, shadowed));
    assert!(
        (moved - lit * 0.2).abs() < 3.0,
        "posed shadow {moved} vs lit {lit}"
    );
    assert!(
        (rest - lit).abs() < 3.0,
        "the rest spot must be lit: {rest} vs {lit}"
    );
}

/// **The alpha-tested caster cuts the silhouette**: the quad's transparent east
/// half casts nothing. Fails on the cut-out pipeline ignoring the texture, or
/// the test inverted.
#[test]
fn a_cut_out_casts_only_its_opaque_half() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let texture = half_cut_texture(&device);
    let (pixels, stats) = frame(
        &device,
        ShadowMode::Dynamic,
        settings(1024),
        Some(&texture),
        None,
    );
    assert_eq!(stats.cutouts, 1);
    let camera = view();
    let c = centre();
    let lit = luma(&pixels, pixel_of(&camera, probes()[2]));
    // West half of the quad [c-200, c] throws to [c-50, c+150]; east to [c+150, c+350].
    let west = luma(&pixels, pixel_of(&camera, [c[0] + 50.0, c[1], 0.0]));
    let east = luma(&pixels, pixel_of(&camera, [c[0] + 260.0, c[1], 0.0]));
    assert!(
        west < lit * 0.4,
        "the opaque half must cast: {west} vs lit {lit}"
    );
    assert!(
        (east - lit).abs() < 3.0,
        "the cut half must not: {east} vs {lit}"
    );
}

/// Two quads in ONE pair of buffers, as `MeshPass::upload_mesh` pages meshes:
/// the first at offset 0, the second `QUAD_WEST` west at four vertices and six
/// indices in. Returns the buffers and the two (vertex, index) slices.
#[allow(
    clippy::type_complexity,
    reason = "a test fixture's pair of slice pairs"
)]
fn paged_quads(device: &RenderDevice) -> [(Subbuffer<[u8]>, Subbuffer<[u16]>); 2] {
    paged_pair(device, [0.0, 0.0], &[0, 1, 2, 0, 2, 3])
}

/// [`paged_quads`] moved by `shift` (x, y), the second quad's indices being
/// `second` (relative to its own four vertices).
#[allow(
    clippy::type_complexity,
    reason = "a test fixture's pair of slice pairs"
)]
fn paged_pair(
    device: &RenderDevice,
    shift: [f32; 2],
    second: &[u16],
) -> [(Subbuffer<[u8]>, Subbuffer<[u16]>); 2] {
    let q = quad(device);
    let mut bytes = q.vertices.read().expect("read the quad").to_vec();
    for corner in 0..4 {
        for (axis, by) in shift.into_iter().enumerate() {
            let at = corner * 20 + axis * 4;
            let v = f32::from_le_bytes(bytes[at..at + 4].try_into().expect("an f32")) + by;
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    for corner in 0..4 {
        let mut vertex = bytes[corner * 20..corner * 20 + 20].to_vec();
        let x = f32::from_le_bytes(vertex[0..4].try_into().expect("an f32")) - QUAD_WEST;
        vertex[0..4].copy_from_slice(&x.to_le_bytes());
        bytes.extend_from_slice(&vertex);
    }
    let alloc = || AllocationCreateInfo {
        memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
            | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
        ..Default::default()
    };
    let vertices: Subbuffer<[u8]> = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::VERTEX_BUFFER,
            ..Default::default()
        },
        alloc(),
        bytes,
    )
    .expect("paged vertices");
    let indices: Subbuffer<[u16]> = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::INDEX_BUFFER,
            ..Default::default()
        },
        alloc(),
        [0_u16, 1, 2, 0, 2, 3]
            .into_iter()
            .chain(second.iter().copied())
            .collect::<Vec<_>>(),
    )
    .expect("paged indices");
    let end = 6 + second.len() as u64;
    [
        (vertices.clone().slice(0..80), indices.clone().slice(0..6)),
        (vertices.slice(80..160), indices.slice(6..end)),
    ]
}

/// How far west `paged_quads` puts its second quad.
const QUAD_WEST: f32 = 600.0;

/// One frame of `casters` through the indirect record (`indirect`) or its
/// direct reference; `None` when the map has no indirect path.
fn frame_of(
    device: &RenderDevice,
    casters: &[ShadowCaster<'_>],
    indirect: bool,
) -> Option<(Vec<u8>, ShadowStats)> {
    frame_capped(device, casters, indirect, None)
}

/// [`frame_of`] with at most `capacity` cut-out textures a set 0.
fn frame_capped(
    device: &RenderDevice,
    casters: &[ShadowCaster<'_>],
    indirect: bool,
    capacity: Option<u32>,
) -> Option<(Vec<u8>, ShadowStats)> {
    let mesh = flat_ground();
    let tiles = [one_tile()];
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut scene = TerrainScene::new(device, target.subpass(), &mesh, &tiles).expect("a scene");
    // The single map: the command counts below are per run (or per caster)
    // of ONE box; cascades record each box's runs again.
    let single = ShadowSettings {
        cascades: 1,
        ..settings(1024)
    };
    let mut shadow = ShadowMap::new(device, ShadowMode::Dynamic, single).expect("a shadow map");
    if !shadow.set_direct_record(!indirect) {
        return None;
    }
    if let Some(capacity) = capacity {
        shadow.set_cutout_capacity(capacity);
    }
    scene.set_shadow(&shadow).expect("bind the shadow");
    let camera = view();
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    shadow.update(&camera, SUN).expect("fit");
    let stats = shadow
        .record(&mut builder, Some(&scene), casters)
        .expect("record the casters");
    target.begin(&mut builder, CLEAR).expect("begin");
    scene
        .record(&mut builder, EXTENT, camera, [0.0; 4], env())
        .expect("record the terrain");
    Some((target.finish(builder).expect("finish"), stats))
}

/// **The indirect caster path draws the classic path's map in one command per
/// run** (`shadow::indirect`): a cut-out and two rigid casters, two of them at
/// an offset inside shared buffers, give the same pixels both ways, with 2
/// commands (one per pipeline over the one buffer pair) against 3. Fails on:
/// casters still drawn one by one; a slice's offset lost (the west quad drawn
/// as the first, its shadow missing); a caster's matrix, cut-out rule or
/// texture index taken from another record; the indirect pipeline's bias or
/// cull differing from the classic one.
#[test]
fn indirect_casters_draw_the_classic_map_in_one_command_per_run() {
    let Some(device) = device_or_skip("the indirect shadow casters") else {
        return;
    };
    let texture = half_cut_texture(&device);
    let [(a_vertices, a_indices), (b_vertices, b_indices)] = paged_quads(&device);
    let mut south = IDENTITY;
    south[3][1] = -500.0;
    let caster = |vertices, indices, model, cutout: bool| {
        caster(vertices, indices, 6, model, cutout.then_some(&texture))
    };
    let casters = [
        caster(&a_vertices, &a_indices, IDENTITY, true),
        caster(&b_vertices, &b_indices, IDENTITY, false),
        caster(&a_vertices, &a_indices, south, false),
    ];
    let Some((indirect, on)) = frame_of(&device, &casters, true) else {
        eprintln!("skipping: the device has no bindless features");
        return;
    };
    let (classic, off) = frame_of(&device, &casters, false).expect("the direct reference");
    assert_eq!((on.casters, on.cutouts, on.commands), (3, 1, 2), "{on:?}");
    assert_eq!(
        (off.casters, off.cutouts, off.commands),
        (3, 1, 3),
        "{off:?}"
    );
    let camera = view();
    let c = centre();
    let lit = luma(&classic, pixel_of(&camera, probes()[2]));
    let west = luma(
        &classic,
        pixel_of(&camera, [c[0] + THROW - QUAD_WEST, c[1], 0.0]),
    );
    assert!(west < lit * 0.4, "the west quad must cast: {west} vs {lit}");
    let differing = indirect
        .as_chunks::<4>()
        .0
        .iter()
        .zip(classic.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "pixels differ between the two caster paths");
}

/// **Each indirect caster keeps its own indices, cut-out texture and
/// buffers**: a one-triangle caster whose index values differ from its page
/// neighbour's (`[0, 2, 3]` after `[0, 1, 2, 0, 2, 3]`), two cut-outs with
/// opposite masks, and a second buffer pair under the same pipeline key, all
/// identical to the direct path. With room for one cut-out texture a set 0 the
/// two masks land in two arrays, both at element 0, and the map is the same
/// byte for byte, every caster still indirect.
///
/// Fails on `first_index` 0 (the triangle drawn from the neighbour's first
/// three indices, the other half of its quad); every cut-out at array index 0
/// (the east-opaque caster cast through the west-opaque mask); runs split on
/// the key alone (the second pair's draw reading the first pair's buffers); the
/// second texture refused or drawn directly (casters or commands short); a run
/// spanning both arrays, or set 0 not rebound between them; the element index
/// left global (1, past the one-texture array).
#[test]
fn indirect_casters_keep_their_own_indices_textures_and_buffers() {
    let Some(device) = device_or_skip("the indirect shadow casters") else {
        return;
    };
    let west_opaque = half_cut_texture(&device);
    let east_opaque = cut_texture(&device, [255, 255, 255, 0, 255, 255, 255, 255]);
    let [(a_vertices, a_indices), (b_vertices, b_indices)] =
        paged_pair(&device, [0.0, 0.0], &[0, 2, 3]);
    let [(c_vertices, c_indices), _] = paged_pair(&device, [0.0, NORTH], &[0, 1, 2, 0, 2, 3]);
    let at = |dy: f32| {
        let mut model = IDENTITY;
        model[3][1] = dy;
        model
    };
    let casters = [
        caster(&a_vertices, &a_indices, 6, at(0.0), Some(&west_opaque)),
        caster(&a_vertices, &a_indices, 6, at(SOUTH), Some(&east_opaque)),
        caster(&b_vertices, &b_indices, 3, at(0.0), None),
        caster(&c_vertices, &c_indices, 6, at(0.0), None),
    ];
    let Some((indirect, on)) = frame_of(&device, &casters, true) else {
        eprintln!("skipping: the device has no bindless features");
        return;
    };
    let (classic, off) = frame_of(&device, &casters, false).expect("the direct reference");
    // Two cut-outs in one run; the rigid key over two buffer pairs: 3 runs.
    assert_eq!((on.casters, on.cutouts, on.commands), (4, 2, 3), "{on:?}");
    // The direct reference: one `draw_indexed` per indirect command (the two
    // cut-outs of one mesh are one instanced command).
    assert_eq!((off.casters, off.commands), (4, 3), "{off:?}");
    let differing = indirect
        .as_chunks::<4>()
        .0
        .iter()
        .zip(classic.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "pixels differ between the two caster paths");
    let (capped, split) = frame_capped(&device, &casters, true, Some(1)).expect("the capped frame");
    assert_eq!(
        (split.casters, split.cutouts, split.commands),
        (4, 2, 4),
        "{split:?}"
    );
    let differing = capped
        .as_chunks::<4>()
        .0
        .iter()
        .zip(indirect.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "the split frame's pixels differ from the whole one's"
    );
}

/// **Consecutive indirect casters of one mesh are one instanced sub-draw and
/// keep the direct map**: five rigid casters in one run (three of mesh A, then
/// mesh B, then A again) and two cut-outs of A with opposite masks draw 4
/// sub-draws (A x3, B, A; A x2 through two textures) in 2 commands, identical
/// to the direct reference's 4 draws.
///
/// Fails on one sub-draw per caster (7); a merge across the mesh change (B's
/// record drawn with A's mesh: B's shadow at A's place, 3 sub-draws); a merge
/// across a gap in the record positions or into another run's command; an
/// instance's record or cut-out texture taken from the command's first.
#[test]
fn instanced_indirect_casters_keep_the_classic_map() {
    let Some(device) = device_or_skip("the instanced indirect shadow casters") else {
        return;
    };
    let west_opaque = half_cut_texture(&device);
    let east_opaque = cut_texture(&device, [255, 255, 255, 0, 255, 255, 255, 255]);
    let [(a_vertices, a_indices), (b_vertices, b_indices)] = paged_quads(&device);
    let at = |dx: f32, dy: f32| {
        let mut model = IDENTITY;
        model[3][0] = dx;
        model[3][1] = dy;
        model
    };
    let a = |model, cutout| caster(&a_vertices, &a_indices, 6, model, cutout);
    let casters = [
        a(at(0.0, 0.0), None),
        a(at(0.0, SOUTH), None),
        a(at(0.0, NORTH), None),
        caster(&b_vertices, &b_indices, 6, at(0.0, 0.0), None),
        a(at(-QUAD_WEST, SOUTH), None),
        a(at(-QUAD_WEST, NORTH), Some(&west_opaque)),
        a(at(400.0, 0.0), Some(&east_opaque)),
    ];
    let Some((indirect, on)) = frame_of(&device, &casters, true) else {
        eprintln!("skipping: the device has no bindless features");
        return;
    };
    let (classic, off) = frame_of(&device, &casters, false).expect("the direct reference");
    assert_eq!(
        (on.casters, on.cutouts, on.commands, on.sub_draws),
        (7, 2, 2, 4),
        "{on:?}"
    );
    assert_eq!(
        (off.casters, off.commands, off.sub_draws),
        (7, 4, 0),
        "{off:?}"
    );
    // The merged command's third instance casts (its own record's matrix).
    let camera = view();
    let c = centre();
    // East of the north caster's throw and north of the east one's: no
    // caster here reaches it.
    let open = pixel_of(&camera, [c[0] + 500.0, c[1] + NORTH, 0.0]);
    let south = pixel_of(&camera, [c[0] + THROW, c[1] + SOUTH, 0.0]);
    assert_ne!(open, (u32::MAX, u32::MAX), "the open ground is in view");
    assert_ne!(south, (u32::MAX, u32::MAX), "the south shadow is in view");
    let lit = luma(&classic, open);
    let dark = luma(&indirect, south);
    assert!(
        dark < lit * 0.4,
        "the third instance must cast: {dark} vs {lit}"
    );
    let differing = indirect
        .as_chunks::<4>()
        .0
        .iter()
        .zip(classic.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "pixels differ between the two caster paths");
}

/// A never-culled caster of `index_count` indices at `model`, cut out by
/// `cutout` when given.
fn caster<'a>(
    vertices: &'a Subbuffer<[u8]>,
    indices: &'a Subbuffer<[u16]>,
    index_count: u32,
    model: [[f32; 4]; 4],
    cutout: Option<&'a (Arc<ImageView>, Arc<Sampler>)>,
) -> ShadowCaster<'a> {
    ShadowCaster {
        vertices,
        indices,
        index_count,
        stride: 20,
        position_offset: 0,
        model,
        bounds: ([0.0; 3], [0.0; 3]),
        cullable: false,
        agent: false,
        cull: eden_render::FaceCull::None,
        #[cfg(debug_assertions)]
        model_file: None,
        cutout: cutout.map(|(texture, sampler)| ShadowCutout {
            texture,
            sampler,
            uv_offset: 12,
            mode: 1.0,
            reference: 0.5,
            alpha_scale: 1.0,
            settled: true,
        }),
        posed: None,
        normal_offset: None,
    }
}

/// **Posed casters go indirect and keep the direct map**: two posed casters in
/// one buffer pair, each through its own palette (west, north), share one run;
/// a posed cut-out takes another. Identical to the direct path, with 2 commands
/// against 3.
///
/// Fails on posed casters still drawn one by one; every window read from row 0
/// (both through the west palette); the record's light matrix or origin not the
/// posed push's; the cut-out stage dropped from a posed key.
#[test]
fn posed_casters_go_indirect_and_keep_the_classic_map() {
    let Some(device) = device_or_skip("the indirect posed casters") else {
        return;
    };
    let texture = half_cut_texture(&device);
    let [(a_vertices, a_indices), (b_vertices, b_indices)] = paged_quads(&device);
    let shift = |dx: f32, dy: f32| -> [PaletteMatrix; 1] {
        [[
            [1.0, 0.0, 0.0, dx],
            [0.0, 1.0, 0.0, dy],
            [0.0, 0.0, 1.0, 0.0],
        ]]
    };
    let west = shift(-400.0, 0.0);
    let north = shift(QUAD_WEST, NORTH);
    let south = shift(0.0, SOUTH);
    let rows = PaletteRows::new(&device, &[&west, &north, &south]).expect("the rows");
    let casters = [
        with_palette(caster(&a_vertices, &a_indices, 6, IDENTITY, None), &rows, 0),
        with_palette(caster(&b_vertices, &b_indices, 6, IDENTITY, None), &rows, 1),
        with_palette(
            caster(&a_vertices, &a_indices, 6, IDENTITY, Some(&texture)),
            &rows,
            2,
        ),
    ];
    let Some((indirect, on)) = frame_of(&device, &casters, true) else {
        eprintln!("skipping: the device has no bindless features");
        return;
    };
    let (classic, off) = frame_of(&device, &casters, false).expect("the direct reference");
    assert_eq!(
        (on.casters, on.posed, on.cutouts, on.commands),
        (3, 3, 1, 2),
        "{on:?}"
    );
    assert_eq!((off.casters, off.posed, off.commands), (3, 3, 3), "{off:?}");
    let differing = indirect
        .as_chunks::<4>()
        .0
        .iter()
        .zip(classic.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "pixels differ between the two caster paths");
}

/// `caster` posed through palette `at` of `rows` (no group field: every vertex group 0).
fn with_palette<'a>(
    mut caster: ShadowCaster<'a>,
    rows: &'a PaletteRows,
    at: usize,
) -> ShadowCaster<'a> {
    caster.posed = rows.window(at).map(|window| ShadowPalette {
        window,
        group_offset: None,
    });
    caster
}

/// How far south the second cut-out sits, and north the second buffer pair.
const SOUTH: f32 = -500.0;
const NORTH: f32 = 450.0;

/// A one-chunk plate shadowed in every cell (`SHADOWED_FILL`, intensity 0),
/// and the environment that lays it over the ground: chunk-space is
/// `(x / 3072, -y / 3072)` from the grid origin, as `map_frame::terrain_plate`
/// places a map's.
fn dark_plate() -> (LightmapArray, TerrainEnv) {
    let corners = vec![255_u8; CORNER_BYTES_PER_CHUNK];
    let shadow = vec![0xFF_u8; SHADOW_BYTES_PER_CHUNK];
    let chunk = ChunkBake {
        corners: &corners,
        shadow: &shadow,
    };
    let plate = bake_map(2, 2, &[chunk; 4]).expect("a plate");
    let env = env().with_lightmap([0.0, 0.0], [1.0 / 3072.0, -1.0 / 3072.0], [2.0, 2.0]);
    (plate, env)
}

/// The far-field ground: 64 cells, two plate chunks a side.
const FAR_SIDE: u32 = 65;

/// Low over the far ground's south edge, looking north across it.
fn far_view() -> CameraRelative {
    let half = (FAR_SIDE - 1) as f32 * CELL * 0.5;
    look([half, -200.0, -500.0], [half, -4000.0, 0.0], 20_000.0)
}

/// One frame over [`dark_plate`] with no casters: the map covers only what
/// `settings.distance` reaches. Returns the pixels and the fitted box.
fn plate_frame(
    device: &RenderDevice,
    mode: ShadowMode,
    settings: ShadowSettings,
) -> (Vec<u8>, Option<ShadowFrame>) {
    let mesh = flat_ground_of(FAR_SIDE);
    let tiles = [one_tile()];
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut scene = TerrainScene::new(device, target.subpass(), &mesh, &tiles).expect("a scene");
    let (plate, env) = dark_plate();
    scene.set_lightmap(&plate).expect("bind the plate");
    let mut shadow = ShadowMap::new(device, mode, settings).expect("a shadow map");
    scene.set_shadow(&shadow).expect("bind the shadow");
    let camera = far_view();
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let fitted = shadow.update(&camera, SUN).expect("fit");
    shadow
        .record(&mut builder, Some(&scene), &[])
        .expect("record the casters");
    target.begin(&mut builder, CLEAR).expect("begin");
    scene
        .record(&mut builder, EXTENT, camera, [0.0; 4], env)
        .expect("record the terrain");
    (target.finish(builder).expect("finish"), fitted)
}

/// Where a ground point sits against the box: `Some(true)` well inside it
/// (past the edge band), `Some(false)` outside it, `None` in the band.
fn covered(frame: &ShadowFrame, world: [f32; 3]) -> Option<bool> {
    let [light_x, light_y, depth] = frame.project(world);
    let (u, v) = (light_x * 0.5 + 0.5, light_y * 0.5 + 0.5);
    let edge = u.min(1.0 - u).min(v.min(1.0 - v));
    if !(0.0..1.0).contains(&depth) || edge < 0.0 {
        Some(false)
    } else if edge > 0.1 {
        Some(true)
    } else {
        None
    }
}

/// **DYNAMIC drops the bake everywhere, inside the map and beyond it** (see
/// `game_sun_light` in `shaders/shadow_sample.glsl`: the bake's edge against
/// the map reads as a hard cutoff). A fully shadowed plate lies under the whole
/// ground and nothing casts: DYNAMIC is lit on both sides of the map's box,
/// BAKED is the plate everywhere, OFF nothing anywhere. Fails on the plate
/// taken beyond the box, the plate multiplied into the covered field (double
/// darkening), or BAKED and OFF crossed.
#[test]
fn dynamic_drops_the_bake_inside_and_beyond_the_map() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    // A short reach, so the box ends on screen.
    let short = ShadowSettings {
        distance: 1500.0,
        ..settings(1024)
    };
    let (dynamic, fitted) = plate_frame(&device, ShadowMode::Dynamic, short);
    let fitted = fitted.expect("a fitted box");
    let (baked, _) = plate_frame(&device, ShadowMode::Baked, short);
    let (off, _) = plate_frame(&device, ShadowMode::Off, short);
    let camera = far_view();
    let (lit, dark) = (136.9, 136.9 * 0.2);
    let (mut near, mut far) = (0, 0);
    let span = (FAR_SIDE - 1) as f32 * CELL;
    for step_x in 1..48 {
        for step_y in 1..48 {
            let world = [
                span * step_x as f32 / 48.0,
                -span * step_y as f32 / 48.0,
                0.0,
            ];
            let at = pixel_of(&camera, world);
            if at.0 >= EXTENT[0] || at.1 >= EXTENT[1] {
                continue;
            }
            let Some(inside) = covered(&fitted, world) else {
                continue;
            };
            let got = luma(&dynamic, at);
            assert!(
                (got - lit).abs() < 4.0,
                "DYNAMIC at {world:?} (covered {inside}, light {:?}, pixel {at:?}): {got} vs \
                 {lit}",
                fitted.project(world)
            );
            let baked_luma = luma(&baked, at);
            assert!(
                (baked_luma - dark).abs() < 4.0,
                "BAKED at {world:?}: {baked_luma}"
            );
            let off_luma = luma(&off, at);
            assert!((off_luma - lit).abs() < 4.0, "OFF at {world:?}: {off_luma}");
            if inside {
                near += 1;
            } else {
                far += 1;
            }
        }
    }
    println!("probes: {near} covered, {far} beyond the map");
    assert!(
        near > 20 && far > 20,
        "both fields on screen: {near} / {far}"
    );
}

/// Pixels whose luma is strictly between the shadowed and lit levels.
fn partial_pixels(pixels: &[u8], lit: f32, dark: f32) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let l = (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / 3.0;
            l > dark + 0.1 * (lit - dark) && l < lit - 0.1 * (lit - dark)
        })
        .count()
}

/// **3x3 PCF softens the edge**: the ramp between shadowed and lit is wider
/// with nine taps than with one. A 256 map makes a texel several pixels wide,
/// so the ramp is measurable. Fails on the kernel not reaching the shader (taps
/// ignored), or a point sampler.
#[test]
fn nine_taps_widen_the_shadow_edge() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let one = ShadowSettings {
        taps: 1,
        ..settings(256)
    };
    let (soft, _) = frame(&device, ShadowMode::Dynamic, settings(256), None, None);
    let (hard, _) = frame(&device, ShadowMode::Dynamic, one, None, None);
    let (lit, dark) = (136.9, 136.9 * 0.2);
    let wide = partial_pixels(&soft, lit, dark);
    let narrow = partial_pixels(&hard, lit, dark);
    println!("edge pixels: 9 taps {wide}, 1 tap {narrow}");
    assert!(
        wide as f32 > narrow as f32 * 1.5,
        "9-tap edge {wide} px vs 1-tap {narrow} px"
    );
}

/// Ground pixels darkened although nothing but the ground itself can shadow
/// them: west of the quad, where its shadow cannot reach.
fn acne(pixels: &[u8], camera: &CameraRelative, lit: f32) -> (usize, usize) {
    let c = centre();
    let mut dark = 0;
    let mut total = 0;
    for step_x in 0..24 {
        for step_y in 0..24 {
            let world = [
                c[0] - 700.0 + step_x as f32 * 20.0,
                c[1] - 240.0 + step_y as f32 * 20.0,
                0.0,
            ];
            let (x, y) = pixel_of(camera, world);
            if x >= EXTENT[0] || y >= EXTENT[1] {
                continue;
            }
            total += 1;
            if luma(pixels, (x, y)) < lit - 6.0 {
                dark += 1;
            }
        }
    }
    (dark, total)
}

/// **Without bias the lit ground shadows itself (acne).** The same frame with
/// the caster bias and the receiver bias zeroed. Fails when the bias does not
/// reach the caster rasterizer or the receiver. The zero-bias half depends on
/// the device's depth arithmetic, so it only asks for a tenth of the probes.
#[test]
fn without_bias_the_lit_ground_shadows_itself() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let camera = view();
    let lit = 136.9;
    let (biased, _) = frame(&device, ShadowMode::Dynamic, settings(1024), None, None);
    let unbiased_settings = ShadowSettings {
        depth_bias: 0.0,
        slope_bias: 0.0,
        ndc_bias: 0.0,
        ..settings(1024)
    };
    let (unbiased, _) = frame(&device, ShadowMode::Dynamic, unbiased_settings, None, None);
    let (with_bias, total) = acne(&biased, &camera, lit);
    let (without_bias, _) = acne(&unbiased, &camera, lit);
    println!("acne: biased {with_bias}/{total}, unbiased {without_bias}/{total}");
    assert!(total > 300, "the probe grid missed the frame: {total}");
    assert_eq!(with_bias, 0, "biased ground must be clean");
    assert!(
        without_bias * 10 > total,
        "zero bias should acne: {without_bias}/{total}"
    );
}

/// **A frame that skips `record` samples as lit, never last frame's map**:
/// `update` leaves the uniform inactive and only `record` activates it. Frame 1
/// records the quad; frame 2 only updates, and must be lit where frame 1 was
/// dark. Fails on: `update` activating the uniform (the stale map then
/// shadows).
#[test]
fn a_frame_that_skips_the_record_draws_lit_not_stale() {
    let Some(device) = device_or_skip("the shadow picture") else {
        return;
    };
    let mesh = flat_ground();
    let tiles = [one_tile()];
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut scene = TerrainScene::new(&device, target.subpass(), &mesh, &tiles).expect("a scene");
    let mut shadow =
        ShadowMap::new(&device, ShadowMode::Dynamic, settings(1024)).expect("a shadow map");
    scene.set_shadow(&shadow).expect("bind the shadow");
    let q = quad(&device);
    let c = centre();
    let casters = [ShadowCaster {
        bounds: (
            [c[0] - QUAD_HALF, c[1] - QUAD_HALF, QUAD_HEIGHT],
            [c[0] + QUAD_HALF, c[1] + QUAD_HALF, QUAD_HEIGHT],
        ),
        cullable: true,
        ..caster(&q.vertices, &q.indices, 6, IDENTITY, None)
    }];
    let camera = view();
    let [shadowed, _, open] = probes();
    let mut draw = |record: bool| {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        shadow.update(&camera, SUN).expect("fit");
        if record {
            shadow
                .record(&mut builder, Some(&scene), &casters)
                .expect("record");
        }
        target.begin(&mut builder, CLEAR).expect("begin");
        scene
            .record(&mut builder, EXTENT, camera, [0.0; 4], env())
            .expect("record the terrain");
        target.finish(builder).expect("finish")
    };
    let first = draw(true);
    let second = draw(false);
    let lit = luma(&first, pixel_of(&camera, open));
    assert!(luma(&first, pixel_of(&camera, shadowed)) < lit * 0.4);
    let there = luma(&second, pixel_of(&camera, shadowed));
    assert!((there - lit).abs() < 3.0, "stale shadow: {there} vs {lit}");
}
