//! The glow against pixels drawn by GWToolbox's own `Glow.cpp` and
//! `glow_ps.hlsl` in Direct3D 9.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use std::sync::Arc;

use vulkano::command_buffer::{ClearAttachment, ClearRect, CopyBufferToImageInfo};
use vulkano::format::Format;
use vulkano::image::{Image, ImageCreateInfo, ImageUsage, view::ImageView};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::PipelineShaderStageCreateInfo;
use vulkano::pipeline::graphics::color_blend::AttachmentBlend;
use vulkano::pipeline::graphics::vertex_input::VertexInputState;
use vulkano::pipeline::graphics::viewport::Viewport;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{Pipeline, PipelineLayout};

use super::{Builder, Glow, GlowPass, quarter};
use crate::antialias::{AntiAlias, MsaaLevel, WorldPipeline};
use crate::device::RenderDevice;
use crate::error::RenderError;
use crate::gpu_tests::device_or_skip;
use crate::offscreen::OffscreenTarget;
use crate::render_scale::DownsamplePass;

/// The world's extent.
const WORLD: [u32; 2] = [128, 96];

/// What glows: left, top, width and height in the glow's texels, and its
/// colour.
const FLAMES: [([u32; 4], [u8; 3]); 4] = [
    ([2, 3, 6, 9], [0xff, 0x8c, 0x28]),
    ([20, 0, 5, 4], [0x30, 0xa0, 0xff]),
    ([27, 18, 5, 6], [0xff, 0xff, 0xff]),
    ([10, 14, 3, 2], [0x40, 0xff, 0x40]),
];

/// The setting the picture was drawn at, its default.
const STRENGTH: f32 = 0.8;

/// The world's modes, one sample last: without the resolve, a picture in the
/// other's old memory would show the right pixels.
const MODES: [AntiAlias; 2] = [AntiAlias::Msaa(MsaaLevel::X4), AntiAlias::None];

/// GWToolbox's glow of [`FLAMES`]: of every 4 by 4 texels the one at (1, 2),
/// `0xRRGGBB`.
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, reason = "one colour each, `0xRRGGBB`")]
const THEIRS: [[u32; 8]; 6] = [
    [0x41240a, 0x41240b, 0x2f1e0e, 0x1c1a17, 0x0f2231, 0x0d2941, 0x0a2032, 0x071622],
    [0x502c0d, 0x502e0d, 0x3a250e, 0x211a11, 0x0e191e, 0x0a1b28, 0x091621, 0x081119],
    [0x47280c, 0x472a0c, 0x34210b, 0x1d1609, 0x0b0e0d, 0x0a1014, 0x0e1317, 0x16191b],
    [0x2e1c08, 0x2e1f09, 0x231c08, 0x141407, 0x0a0e09, 0x111514, 0x222424, 0x363738],
    [0x110b03, 0x120e04, 0x0e0f04, 0x090d05, 0x0b0e0a, 0x212321, 0x474747, 0x727272],
    [0x050301, 0x050401, 0x040501, 0x040603, 0x0c0d0b, 0x2e2e2e, 0x646464, 0xa1a1a1],
];

/// The world's target under `mode` and its glow.
fn world_and_glow(device: &RenderDevice, mode: AntiAlias) -> (OffscreenTarget, GlowPass) {
    let world = OffscreenTarget::with_depth_aa(device, WORLD, mode).expect("a world");
    let depth = world.depth_format().expect("a depth format");
    let colour = OffscreenTarget::colour_format();
    let glow = GlowPass::new(device, colour, depth, world.subpass(), false).expect("the pass");
    (world, glow)
}

/// A prepass drawn at `extent`, in the corner of a larger image that is 0
/// elsewhere.
fn prepass(
    device: &RenderDevice,
    builder: &mut Builder,
    extent: [u32; 2],
    depth: impl Fn(u32, u32) -> f32,
) -> (Arc<ImageView>, [f32; 2]) {
    let [width, height] = extent.map(|side| side + 32);
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            format: Format::D32_SFLOAT,
            extent: [width, height, 1],
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("a depth image");
    let texels = (0..width * height).map(|i| {
        let (x, y) = (i % width, i / width);
        if x < extent[0] && y < extent[1] {
            depth(x, y)
        } else {
            0.0
        }
    });
    let texels = crate::host_buffer::staged(device.memory_allocator(), texels, "the texels")
        .expect("the texels");
    let copy = CopyBufferToImageInfo::buffer_image(texels, Arc::clone(&image));
    builder.copy_buffer_to_image(copy).expect("the copy");
    let view = ImageView::new_default(image).expect("a view");
    (view, extent.map(crate::shadow::extent_f32))
}

/// The pixels of the picture `pick`ed from the glow of what `draw` records in
/// a [`WORLD`] seen as `(extent, depth)` by the prepass.
fn pixels(
    pass: &mut GlowPass,
    (extent, depth): ([u32; 2], impl Fn(u32, u32) -> f32),
    draw: impl FnOnce(&mut Builder, [u32; 2]) -> Result<(), RenderError>,
    pick: impl FnOnce(Glow) -> Arc<ImageView>,
) -> Vec<[u8; 4]> {
    let device = pass.device.clone();
    let target = OffscreenTarget::new(&device, quarter(WORLD)).expect("a target");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let (view, size) = prepass(&device, &mut builder, extent, depth);
    let glow = pass
        .record(&mut builder, (WORLD, STRENGTH), ([&view; 2], size), draw)
        .expect("the glow");
    let mut copy = DownsamplePass::new(&device, target.subpass()).expect("a copy pass");
    target.begin(&mut builder, [0.0; 4]).expect("the pass");
    copy.record(&mut builder, target.extent(), &pick(glow))
        .expect("the copy");
    let pixels = target.finish(builder).expect("the pixels");
    let prepass = Arc::downgrade(&view);
    drop(view);
    assert!(prepass.upgrade().is_none(), "the glow keeps the prepass");
    pixels.as_chunks::<4>().0.to_vec()
}

/// Draws `flames` through whatever is in front of them.
fn draw_flames(builder: &mut Builder, flames: &[([u32; 4], [u8; 3])]) -> Result<(), RenderError> {
    for &([x, y, width, height], [r, g, b]) in flames {
        let colour = [r, g, b, 0xff].map(|v| f32::from(v) / 255.0);
        let flame = ClearAttachment::Color {
            color_attachment: 0,
            clear_value: colour.into(),
        };
        let rect = ClearRect {
            offset: [x, y],
            extent: [width, height],
            array_layers: 0..1,
        };
        builder
            .clear_attachments([flame].into_iter().collect(), [rect].into_iter().collect())
            .map_err(RenderError::vulkan("draw a flame"))?;
    }
    Ok(())
}

#[test]
fn the_glow_is_gwtoolboxs() {
    let Some(device) = device_or_skip("the glow's pixels") else {
        return;
    };
    let sky = (WORLD, |_, _| 1.0);
    for mode in MODES {
        let (_, mut pass) = world_and_glow(&device, mode);
        let flames = |builder: &mut Builder, _| draw_flames(builder, &FLAMES);
        let ours = pixels(&mut pass, sky, flames, |glow| glow.blurred);
        let rows = ours.chunks(32).skip(2).step_by(4);
        assert_eq!(rows.len(), THEIRS.len());
        for (y, (row, theirs)) in rows.zip(THEIRS).enumerate() {
            for (x, (ours, theirs)) in row.iter().skip(1).step_by(4).zip(theirs).enumerate() {
                let [_, theirs @ ..] = theirs.to_be_bytes();
                for (ours, theirs) in ours.iter().zip(theirs) {
                    let apart = ours.abs_diff(theirs);
                    assert!(apart <= 1, "{mode:?} {x}, {y}: {ours} for {theirs}");
                }
            }
        }

        // What glowed is gone from the next frame.
        let dark = pixels(&mut pass, sky, |_, _| Ok(()), |glow| glow.blurred);
        assert!(dark.iter().all(|pixel| *pixel == [0, 0, 0, 0xff]));
    }
}

/// A pipeline of the world's: all of the target, additive, tested against the
/// depth.
fn light_pipeline(device: &RenderDevice, world: &OffscreenTarget) -> WorldPipeline {
    let vk = device.device();
    let stage = |name, spirv: &[u8]| {
        let entry = crate::shaders::entry_point(vk, name, spirv).expect("a shader");
        PipelineShaderStageCreateInfo::new(entry)
    };
    let stages = [
        stage("post.vert", include_bytes!("../../shaders/post.vert.spv")),
        stage("post.frag", include_bytes!("../../shaders/post.frag.spv")),
    ];
    let layout = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages)
        .into_pipeline_layout_create_info(Arc::clone(vk))
        .expect("a layout");
    let layout = PipelineLayout::new(Arc::clone(vk), layout).expect("a layout");
    let info = crate::pipeline_util::blended_overlay_info(
        stages,
        VertexInputState::new(),
        world.subpass(),
        &layout,
        AttachmentBlend::additive(),
    );
    WorldPipeline::new(vk, info).expect("a pipeline")
}

/// A light at depth .5 is seen past a wall at .25 whose edge is inside a
/// texel, with the world's own pipeline, at the world's sample counts, and
/// with a prepass of the world's extent and one squeezed to half of it.
#[test]
fn a_wall_hides_the_light_behind_it() {
    let Some(device) = device_or_skip("the glow's depth") else {
        return;
    };
    for mode in MODES {
        let (world, mut pass) = world_and_glow(&device, mode);
        let light = light_pipeline(&device, &world);
        for pixel in [1, 2] {
            let extent = WORLD.map(|side| side / pixel);
            let wall = |x, _| if x * pixel < 34 { 0.25 } else { 0.75 };
            let draw = |builder: &mut Builder, extent: [u32; 2]| {
                let viewport = Viewport {
                    offset: [0.0, 0.0],
                    extent: extent.map(crate::shadow::extent_f32),
                    depth_range: 0.5..=0.5,
                };
                builder
                    .set_viewport(0, [viewport].into_iter().collect())
                    .expect("the viewport")
                    .bind_pipeline_graphics(Arc::clone(&light))
                    .expect("the pipeline")
                    .push_constants(Arc::clone(light.layout()), 0, 0.4_f32)
                    .expect("the grey");
                // SAFETY: a full-screen triangle without vertex input or sets.
                unsafe { builder.draw(3, 1, 0, 0) }.expect("the light");
                Ok(())
            };
            let alone = pixels(&mut pass, (extent, wall), draw, |glow| glow.alone);
            for (i, [red, ..]) in alone.into_iter().enumerate() {
                let lit = if i % 32 < 8 { 0 } else { 102 };
                assert_eq!(red, lit, "{mode:?}, 1 of {pixel}: texel {}", i % 32);
            }
        }
    }
}

#[test]
fn the_glow_is_a_quarter_of_the_world() {
    assert_eq!(quarter([1920, 1080]), [480, 270]);
    assert_eq!(quarter([63, 3]), [15, 1]);

    let Some(device) = device_or_skip("the glow's size") else {
        return;
    };
    let (target, mut pass) = world_and_glow(&device, AntiAlias::None);
    for world in [[64, 32], [63, 3], [64, 32]] {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        let (view, size) = prepass(&device, &mut builder, world, |_, _| 1.0);
        let mut drawn_at = None;
        let glow = pass
            .record(
                &mut builder,
                (world, STRENGTH),
                ([&view; 2], size),
                |_, at| {
                    drawn_at = Some(at);
                    Ok(())
                },
            )
            .expect("the glow");
        let [width, height] = quarter(world);
        assert_eq!(drawn_at, Some([width, height]));
        for picture in [glow.alone, glow.blurred] {
            assert_eq!(picture.image().extent(), [width, height, 1]);
        }
    }
}

/// Which draws give off light: what adds and leaves the depth alone; an
/// agent's also when it writes depth or takes its source otherwise.
///
/// Fails when every draw gives light.
#[test]
fn what_adds_gives_light() {
    use crate::mesh::{Blend, BlendFactor as F};
    let light = |src, dst, depth_write: bool, agents| {
        super::gives_light(Some(Blend { src, dst }), !depth_write, agents)
    };
    for agents in [false, true] {
        for (src, dst) in [
            (F::One, F::One),
            (F::SrcAlpha, F::One),
            (F::One, F::InvSrcColour),
            (F::SrcAlpha, F::InvSrcColour),
        ] {
            assert!(light(src, dst, false, agents), "{src:?} {dst:?}");
            let writes = light(src, dst, true, agents);
            assert_eq!(writes, agents && dst == F::One, "{src:?} {dst:?}");
        }
        assert_eq!(light(F::DestColour, F::One, false, agents), agents);
        assert!(!light(F::SrcAlpha, F::InvSrcAlpha, false, agents));
        assert!(!light(F::DestColour, F::Zero, false, agents));
        assert!(!super::gives_light(None, true, agents));
    }
}
