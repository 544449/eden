//! Draws one of Day and Night's includes over a small target, for their
//! tests.

use std::sync::Arc;

use vulkano::buffer::{BufferContents, BufferUsage};
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::image::sampler::Sampler;
use vulkano::pipeline::{Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo};

use crate::device::RenderDevice;
use crate::error::RenderError;
use crate::offscreen::OffscreenTarget;
use crate::texture::{MipChain, upload_rgba8};

/// Texels of a made-up texture, a side.
const TEXTURE_SIDE: u32 = 16;

/// A made-up texture for [`shot`], the same for the same `seed`.
pub(crate) fn noise(seed: u32) -> Vec<u8> {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        state.to_le_bytes()[2]
    };
    (0..TEXTURE_SIDE * TEXTURE_SIDE * 4)
        .map(|_| next())
        .collect()
}

/// The pixels of `frag` (its name and SPIR-V) with `scene` at binding 0 and
/// `textures` from binding 1 on.
pub(crate) fn shot<S: BufferContents, const N: usize>(
    device: &RenderDevice,
    extent: [u16; 2],
    frag: (&'static str, &[u8]),
    scene: S,
    textures: [(Vec<u8>, Arc<Sampler>); N],
) -> Result<Vec<[u8; 4]>, RenderError> {
    let vk = device.device();
    let stage = |name, spirv| {
        crate::shaders::entry_point(vk, name, spirv).map(PipelineShaderStageCreateInfo::new)
    };
    let stages = [
        stage("post.vert", include_bytes!("../shaders/post.vert.spv"))?,
        stage(frag.0, frag.1)?,
    ];
    let target = OffscreenTarget::new(device, extent.map(u32::from))?;
    let context = ["derive the layout", "the layout", "the pipeline"];
    let pipeline =
        crate::pipeline_util::fullscreen_pipeline(device, stages, target.subpass(), context)?;

    let mut builder = target.begin_command_buffer()?;
    let scene = crate::host_buffer::written_one(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        scene,
        "the uniforms",
    )?;
    let mut writes = vec![WriteDescriptorSet::buffer(0, scene)];
    for (binding, (texels, sampler)) in (1..).zip(textures) {
        let side = TEXTURE_SIDE;
        let view = upload_rgba8(device, &mut builder, side, side, &texels, MipChain::Single)?;
        writes.push(WriteDescriptorSet::image_view_sampler(
            binding, view, sampler,
        ));
    }
    let layouts = pipeline.layout().set_layouts();
    let set = DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(layouts.first().expect("one set")),
        writes,
        [],
    )
    .map_err(RenderError::vulkan("the set"))?;

    target.begin(&mut builder, [0.0; 4])?;
    builder
        .bind_pipeline_graphics(Arc::clone(&pipeline))
        .map_err(RenderError::vulkan("bind the pipeline"))?
        .bind_descriptor_sets(
            PipelineBindPoint::Graphics,
            Arc::clone(pipeline.layout()),
            0,
            set,
        )
        .map_err(RenderError::vulkan("bind the set"))?;
    // SAFETY: a full-screen triangle without vertex input; the pipeline's one
    // set is bound.
    unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("draw"))?;
    Ok(target.finish(builder)?.as_chunks::<4>().0.to_vec())
}
