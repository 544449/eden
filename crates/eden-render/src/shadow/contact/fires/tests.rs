#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "test fixtures: small pictures of small scenes"
)]

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, ClearColorImageInfo, CommandBufferUsage, CopyBufferToImageInfo,
        CopyImageToBufferInfo,
    },
    format::{ClearColorValue, Format},
    image::{Image, ImageCreateInfo, ImageUsage, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    sync::GpuFuture as _,
};

use super::{FirePasses, FireShadows, Inputs};
use crate::{
    device::RenderDevice,
    point_lights::{PointLight, PointLightUniform, PointLights},
    shadow::math::{invert, narrow, widen_matrix},
    terrain::pass::CameraRelative,
};

pub(in crate::shadow::contact) const SIZE: [u32; 2] = [256, 192];
const EYE: [f32; 3] = [0.0, -600.0, -250.0];

/// A box from `.0` to `.1`; up is -z and the ground is at 0.
type Solid = ([f32; 3], [f32; 3]);

fn camera() -> CameraRelative {
    let view = crate::camera::camera(
        [0.0; 3],
        [0.0, 600.0, 230.0],
        [0.0, 0.0, -1.0],
        0.8,
        4.0 / 3.0,
        10.0,
        12_000.0,
    )
    .expect("a camera");
    CameraRelative::new(view.view_projection().cols, EYE)
}

pub(in crate::shadow::contact) fn inverse(camera: &CameraRelative) -> [[f32; 4]; 4] {
    invert(widen_matrix(camera.view_proj))
        .expect("invertible")
        .map(|column| column.map(narrow))
}

pub(in crate::shadow::contact) fn times(m: &[[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|r| (0..4).map(|c| m[c][r] * v[c]).sum())
}

/// How far along `dir` from the eye the first surface is, and its normal.
fn first(solids: &[Solid], dir: [f32; 3]) -> Option<(f32, [f32; 3])> {
    let ground = (dir[2] > 0.0).then(|| (-EYE[2] / dir[2], [0.0, 0.0, -1.0]));
    let of_box = |(low, high): &Solid| {
        let mut enters = (f32::MIN, 0);
        let mut leaves = f32::MAX;
        for axis in 0..3 {
            let a = (low[axis] - EYE[axis]) / dir[axis];
            let b = (high[axis] - EYE[axis]) / dir[axis];
            if a.min(b) > enters.0 {
                enters = (a.min(b), axis);
            }
            leaves = leaves.min(a.max(b));
        }
        let mut normal = [0.0; 3];
        normal[enters.1] = -dir[enters.1].signum();
        (enters.0 > 0.0 && enters.0 < leaves).then_some((enters.0, normal))
    };
    let hits = solids.iter().filter_map(of_box).chain(ground);
    hits.min_by(|a, b| a.0.total_cmp(&b.0))
}

/// `texels` as a sampled picture.
pub(in crate::shadow::contact) fn upload(
    device: &RenderDevice,
    format: Format,
    texels: &[[u8; 4]],
) -> Arc<ImageView> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            format,
            extent: [SIZE[0], SIZE[1], 1],
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("an image");
    let from = crate::host_buffer::staged(
        device.memory_allocator(),
        texels.iter().copied(),
        "a buffer",
    )
    .expect("a buffer");
    run(device, |builder| {
        let copy = CopyBufferToImageInfo::buffer_image(from, Arc::clone(&image));
        builder.copy_buffer_to_image(copy).expect("copies");
    });
    ImageView::new_default(image).expect("a view")
}

pub(in crate::shadow::contact) fn run(
    device: &RenderDevice,
    record: impl FnOnce(
        &mut AutoCommandBufferBuilder<vulkano::command_buffer::PrimaryAutoCommandBuffer>,
    ),
) {
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    record(&mut builder);
    let commands = builder.build().expect("build");
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), commands)
        .expect("submit")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
}

/// An IEEE half as an `f32`; what the mask holds is 0 or normal.
pub(in crate::shadow::contact) fn half(bits: u16) -> f32 {
    let exponent = i32::from((bits >> 10) & 0x1f);
    let part = f32::from(bits & 0x3ff) / 1024.0;
    if exponent == 0 {
        part * 2f32.powi(-14)
    } else {
        (1.0 + part) * 2f32.powi(exponent.saturating_sub(15))
    }
}

/// The contact mask, whose first three channels hold a half before the pass.
struct Left {
    texels: Vec<[u16; 4]>,
    camera: CameraRelative,
}

impl Left {
    /// What is left of the lights at `place`.
    fn at(&self, place: [f32; 3]) -> f32 {
        let to: [f32; 3] = std::array::from_fn(|k| place[k] - EYE[k]);
        let clip = times(&self.camera.view_proj, [to[0], to[1], to[2], 1.0]);
        let texel = |v: f32, side: u32| ((v / clip[3] * 0.5 + 0.5) * side as f32) as usize;
        let (x, y) = (texel(clip[0], SIZE[0]), texel(clip[1], SIZE[1]));
        assert!(x < SIZE[0] as usize && y < SIZE[1] as usize, "{place:?}");
        let mut rows = self.texels.chunks(SIZE[0] as usize);
        half(rows.nth(y).expect("a row")[x][3])
    }
}

/// From the eye through the middle of the texel `x`, `y`.
pub(in crate::shadow::contact) fn ray(inverse: &[[f32; 4]; 4], [x, y]: [u32; 2]) -> [f32; 3] {
    let ndc = |at: u32, side: u32| (at as f32 + 0.5) / side as f32 * 2.0 - 1.0;
    let far = times(inverse, [ndc(x, SIZE[0]), ndc(y, SIZE[1]), 1.0, 1.0]);
    [far[0] / far[3], far[1] / far[3], far[2] / far[3]]
}

/// The pass over `solids` on the ground, in the light of `lights`.
fn left(device: &RenderDevice, solids: &[Solid], lights: &[PointLight]) -> Left {
    let camera = camera();
    let inverse = inverse(&camera);
    let (mut depth, mut normals) = (Vec::new(), Vec::new());
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let dir = ray(&inverse, [x, y]);
            let (d, n) = first(solids, dir).map_or((1.0, [0; 4]), |(t, normal)| {
                let at = dir.map(|v| v * t);
                let clip = times(&camera.view_proj, [at[0], at[1], at[2], 1.0]);
                let [nx, ny, nz] = normal.map(|v| ((v * 0.5 + 0.5) * 255.0).round() as u8);
                (clip[2] / clip[3], [nx, ny, nz, 255])
            });
            depth.push(d.to_le_bytes());
            normals.push(n);
        }
    }
    let depth = upload(device, Format::R32_SFLOAT, &depth);
    let normals = upload(device, Format::R8G8B8A8_UNORM, &normals);
    let mask = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            format: super::MASK_FORMAT,
            extent: [SIZE[0], SIZE[1], 1],
            usage: ImageUsage::COLOR_ATTACHMENT
                | ImageUsage::TRANSFER_SRC
                | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("a mask");
    let lights = PointLights {
        lights: lights.to_vec(),
        night: 1.0,
        ..PointLights::default()
    };
    let block = PointLightUniform::new(&lights, (&camera, None), 1.0);
    let block = crate::shadow::resources::host_uniform(device, block).expect("the lights");
    let passes = FirePasses::new(device).expect("the render passes");
    let pipelines = passes.ready(device).expect("they build");
    let pass = FireShadows::new(
        device,
        &Inputs {
            depth: &depth,
            normals: &normals,
            sampler: &crate::shadow::resources::plain_sampler(device).expect("a sampler"),
            lights: &block,
            mask: &ImageView::new_default(Arc::clone(&mask)).expect("its view"),
        },
        SIZE,
        &passes,
        pipelines.expect("built here, not on a worker"),
    )
    .expect("the pass");
    assert_eq!(pass.size(), SIZE);
    let read = crate::host_buffer::read_back::<[u16; 4]>(
        device.memory_allocator(),
        SIZE.map(u64::from).iter().product(),
        "a readback buffer",
    )
    .expect("a readback buffer");
    run(device, |builder| {
        builder
            .clear_color_image(ClearColorImageInfo {
                clear_value: ClearColorValue::Float([0.5; 4]),
                ..ClearColorImageInfo::image(Arc::clone(&mask))
            })
            .expect("clears");
        pass.record(builder, &camera, inverse, None)
            .expect("records");
        let copy = CopyImageToBufferInfo::image_buffer(mask, read.clone());
        builder.copy_image_to_buffer(copy).expect("copies");
    });
    let texels = read.read().expect("read back").to_vec();
    assert!(
        texels.iter().all(|t| t[..3] == [0x3800; 3]),
        "only the mask's fourth channel is written"
    );
    Left { texels, camera }
}

fn light(position: [f32; 3], radius: f32, wrap: f32) -> PointLight {
    PointLight {
        position,
        radius,
        colour: [1.0; 3],
        wrap,
        share: 1.0,
        size: 0.25 * radius,
        narrow: false,
    }
}

/// **A post shades the ground behind it and nothing else**; the bare ground
/// has all its light, to the last bit, and so has what no light reaches.
///
/// Fails when the surface itself is not left out (the bare ground) or the hits
/// are not counted (behind the post).
#[test]
fn a_post_shades_the_ground_behind_it() {
    let Some(device) = crate::gpu_tests::device_or_skip("a post in a fire's light") else {
        return;
    };
    let fire = [light([0.0, 0.0, -60.0], 320.0, 0.3)];
    let bare = left(&device, &[], &fire);
    assert!(
        bare.texels.iter().all(|t| t[3] == 0x3c00),
        "the bare ground is lit whole"
    );
    let post = ([100.0, -8.0, -100.0], [116.0, 8.0, 0.0]);
    let with = left(&device, &[post], &fire);
    let behind = with.at([170.0, 0.0, 0.0]);
    assert!(behind < 0.2, "behind the post: {behind}");
    for open in [[-170.0, 0.0, 0.0], [0.0, 170.0, 0.0], [170.0, 90.0, 0.0]] {
        assert!(with.at(open) > 0.99, "{open:?}: {}", with.at(open));
    }
}

/// **What carries a light or holds it does not shade it**: a body as near as
/// a hand is to it casts nothing, where the same body before a fire does.
///
/// Fails when no more is kept clear for a carried light than for a fire.
#[test]
fn a_light_is_not_shaded_by_who_carries_it() {
    let Some(device) = crate::gpu_tests::device_or_skip("a torch's bearer") else {
        return;
    };
    let body = [([20.0, -10.0, -80.0], [40.0, 10.0, 0.0])];
    let behind = [58.0, 0.0, 0.0];
    let [torch, fire] = [1.5, 0.3].map(|wrap| {
        let light = light([0.0, 0.0, -45.0], 72.0, wrap);
        left(&device, &body, &[light]).at(behind)
    });
    assert!(torch > 0.99, "behind the bearer: {torch}");
    assert!(fire < 0.6, "behind the same before a fire: {fire}");
}

/// **What stands just past a flame's size hardly shades it**, as a bowl's rim;
/// the ground behind it stays lit.
///
/// Fails when all of it hides from the flame's size on.
#[test]
fn a_bowls_rim_does_not_swallow_the_light() {
    let Some(device) = crate::gpu_tests::device_or_skip("a bowl's rim") else {
        return;
    };
    let rim = ([70.0, -8.0, -100.0], [84.0, 8.0, 0.0]);
    let fire = light([0.0, 0.0, -60.0], 320.0, 0.3);
    let behind = left(&device, &[rim], &[fire]).at([170.0, 0.0, 0.0]);
    assert!(behind > 0.6 && behind < 1.0, "{behind}");
}

/// **Where two lights change places among the strongest, nothing jumps**, the
/// one shaded, the other not.
///
/// Fails when the strongest light past the four is not taken off them.
#[test]
fn a_light_joins_the_strongest_at_nothing() {
    let Some(device) = crate::gpu_tests::device_or_skip("a fifth light") else {
        return;
    };
    let post = [([100.0, -8.0, -100.0], [116.0, 8.0, 0.0])];
    let at = [190.0, 0.0, 0.0];
    let shaded = |strength: f32, others: usize| {
        let above = |k: usize| PointLight {
            colour: [0.2; 3],
            ..light([190.0, 0.0, -100.0 - k as f32], 320.0, 0.3)
        };
        let mut lights: Vec<_> = (0..others).map(above).collect();
        // As far from the place as the shaded one, with nothing between.
        lights.push(light([190.0, 190.0, -60.0], 320.0, 0.3));
        let mut hidden = light([0.0, 0.0, -60.0], 320.0, 0.3);
        hidden.colour = [strength; 3];
        lights.push(hidden);
        left(&device, &post, &lights).at(at)
    };
    let [under, over] = [0.98, 1.02].map(|strength| shaded(strength, 3));
    assert!((under - over).abs() < 0.01, "{under}, {over}");
    // Much stronger it is one of the four, and its shadow shows.
    let strong = shaded(6.0, 3);
    assert!(strong < over - 0.1, "{strong}, {over}");
}

/// **What the picture does not show is open**: a wall far before a ray hides
/// it from the eye, not the light from the ground.
///
/// Fails when whatever lies behind a surface counts as hidden.
#[test]
fn a_ray_far_behind_a_wall_is_open() {
    let Some(device) = crate::gpu_tests::device_or_skip("a wall before a ray") else {
        return;
    };
    let wall = [([-20.0, -10.0, -70.0], [20.0, 0.0, 0.0])];
    let fire = [light([110.0, 100.0, -20.0], 320.0, 0.3)];
    let across = left(&device, &wall, &fire).at([-110.0, 100.0, 0.0]);
    assert!(across > 0.95, "{across}");
}

/// **No line runs along an edge.** A panel out of the light's reach hangs before
/// ground that a post shades: left of it, where the rays to the light do not pass
/// behind it, the ground is as dark as without it but for a mean of fewer
/// texels, and the panel is open up to its last texel.
///
/// Fails when `widened` keeps every texel, whatever its depth.
#[test]
fn the_shadow_keeps_to_its_surface_at_an_edge() {
    let Some(device) = crate::gpu_tests::device_or_skip("an edge before a shadow") else {
        return;
    };
    let post = ([100.0, -60.0, -100.0], [116.0, 60.0, 0.0]);
    let panel = ([88.0, -301.0, -145.0], [112.0, -300.0, -105.0]);
    let fire = [light([0.0, 0.0, -60.0], 320.0, 0.3)];
    let bare = left(&device, &[post], &fire);
    let left = left(&device, &[post, panel], &fire);
    let inverse = inverse(&left.camera);
    // Whether the texel's ray ends on the panel, and where on the ground.
    let seen = |x: u32, y: u32| {
        let dir = ray(&inverse, [x, y]);
        let (t, _) = first(&[post, panel], dir)?;
        let place: [f32; 3] = std::array::from_fn(|k| EYE[k] + dir[k] * t);
        Some((place[1] < -250.0, place[2] > -1.0))
    };
    let of = |picture: &Left, x: u32, y: u32| half(picture.texels[(y * SIZE[0] + x) as usize][3]);
    let hangs = |x, y| seen(x, y).is_some_and(|(hangs, _)| hangs);
    let (mut ground, mut hung) = (0, 0);
    for y in 1..SIZE[1] - 1 {
        for x in 1..SIZE[0] - 1 {
            let value = of(&left, x, y);
            if hangs(x, y) {
                assert!(value > 0.99, "the panel at {x} {y}: {value}");
                hung += 1;
            } else if hangs(x + 1, y) && seen(x, y).is_some_and(|(_, ground)| ground) {
                let without = of(&bare, x, y);
                if without < 0.8 {
                    assert!(
                        (value - without).abs() < 0.15,
                        "{x} {y}: {value} for {without}"
                    );
                    ground += 1;
                }
            }
        }
    }
    assert!(ground > 10 && hung > 20, "{ground} and {hung} texels");
}
