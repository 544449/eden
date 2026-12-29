//! OURS, beyond the client: the disc as Day and Night draws it
//! (`water_day.frag.spv`, `water.frag` under `GAME_DAY`).
//!
//! Set 0 and the push block are the client's; set 1 holds the day's numbers
//! ([`DayWater`]) and the sheet of its clouds.

use std::sync::Arc;

use eden_assets::model::MeshDesc;
use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{
        sampler::{Sampler, SamplerAddressMode},
        view::ImageView,
    },
    pipeline::{GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo},
    render_pass::Subpass,
};

use super::{vertex_input_state, water_pipeline};
use crate::{
    day_water::DayWater,
    device::RenderDevice,
    error::RenderError,
    texture::{MipChain, linear_addressed_sampler},
};

/// The day's pipeline and its set.
#[derive(Debug)]
pub(super) struct DayDisc {
    device: RenderDevice,
    stages: [PipelineShaderStageCreateInfo; 2],
    pub(super) layout: Arc<PipelineLayout>,
    pub(super) pipeline: Arc<GraphicsPipeline>,
    uniform: Subbuffer<DayWater>,
    sampler: Arc<Sampler>,
    /// The clouds' sheet in the set; `None`: a black texel.
    sheet: Option<Arc<ImageView>>,
    pub(super) set: Arc<DescriptorSet>,
}

impl DayDisc {
    /// For discs of `desc` drawn in `subpass` through the client's `vertex`
    /// stage, with the clouds of `sheet`.
    pub(super) fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        (desc, vertex): (MeshDesc, &PipelineShaderStageCreateInfo),
        sheet: Option<&Arc<ImageView>>,
    ) -> Result<Self, RenderError> {
        let (stages, layout) = day_stages(device, vertex)?;
        let uniform = crate::host_buffer::written_sized::<DayWater>(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            "allocate the day water uniform",
        )?;
        let sampler = linear_addressed_sampler(device, [SamplerAddressMode::Repeat; 2])?;
        let pipeline = pipeline(device, subpass, desc, &stages, &layout)?;
        let set = day_set(device, &layout, &uniform, (sheet, &sampler))?;
        Ok(Self {
            device: device.clone(),
            stages,
            layout,
            pipeline,
            uniform,
            sampler,
            sheet: sheet.cloned(),
            set,
        })
    }

    /// The pipeline for `subpass`'s sample count.
    pub(super) fn set_subpass(
        &mut self,
        subpass: &Subpass,
        desc: MeshDesc,
    ) -> Result<(), RenderError> {
        self.pipeline = pipeline(&self.device, subpass, desc, &self.stages, &self.layout)?;
        Ok(())
    }

    /// The next frame's numbers. Without a `sheet` there are no clouds in the
    /// water, whatever `terms` say.
    pub(super) fn set(
        &mut self,
        mut terms: DayWater,
        sheet: Option<&Arc<ImageView>>,
    ) -> Result<(), RenderError> {
        if self.sheet.as_ref() != sheet {
            let bound = (sheet, &self.sampler);
            self.set = day_set(&self.device, &self.layout, &self.uniform, bound)?;
            self.sheet = sheet.cloned();
        }
        let [_, _, opacity, _] = &mut terms.cloud_shape;
        if sheet.is_none() {
            *opacity = 0.0;
        }
        self.device
            .frame_gate()
            .write_value(&self.uniform, terms, "write the day water")
    }
}

/// The day's two stages, the first the client's `vertex`, and their pipeline
/// layout.
pub(super) fn day_stages(
    device: &RenderDevice,
    vertex: &PipelineShaderStageCreateInfo,
) -> Result<([PipelineShaderStageCreateInfo; 2], Arc<PipelineLayout>), RenderError> {
    let vk = device.device();
    let fragment = crate::shaders::shader!(vk, "water_day.frag")?;
    let stages = [vertex.clone(), PipelineShaderStageCreateInfo::new(fragment)];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the day water pipeline layout",
            "create the day water pipeline layout",
        ],
    )?;
    Ok((stages, layout))
}

/// The disc's pipeline with the day's `stages`.
fn pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    desc: MeshDesc,
    stages: &[PipelineShaderStageCreateInfo; 2],
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    let input = (stages.clone(), vertex_input_state(desc)?);
    water_pipeline(device, subpass, input, layout)
}

/// Set 1: `uniform`, and `sheet` or a black texel.
fn day_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    uniform: &Subbuffer<DayWater>,
    (sheet, sampler): (Option<&Arc<ImageView>>, &Arc<Sampler>),
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().get(1).ok_or(RenderError::Vulkan {
        context: "take the day water set layout",
        source: "the day's water shader declares no set 1".into(),
    })?;
    let sheet = match sheet {
        Some(sheet) => Arc::clone(sheet),
        None => super::upload_texture(device, 1, 1, &[0; 4], MipChain::Single)?,
    };
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, uniform.clone()),
            WriteDescriptorSet::image_view_sampler(1, sheet, Arc::clone(sampler)),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the day water set"))
}
