//! OURS, beyond the client: the client's own sky as Day and Night draws it
//! (`sky_tint.glsl`, the `GAME_DAY` builds of its three programs).
//!
//! Set 0 and the push blocks are the client's; set 1 holds the tint. Without
//! one nothing here is built, and the client's programs draw the sky.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    pipeline::{PipelineLayout, PipelineShaderStageCreateInfo},
    render_pass::Subpass,
};

use crate::{antialias::WorldPipeline, device::RenderDevice, error::RenderError};

/// What the hour makes of the map's own sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyTint {
    /// How many times as bright each channel is: at the horizon, over it,
    /// overhead.
    pub bands: [[f32; 3]; 3],
    /// The map's own clouds show.
    pub map_clouds: bool,
    /// The branches across the map's sky show.
    pub map_canopy: bool,
    /// How far the weather has closed the sky: its haze then has no tint.
    pub closed: f32,
}

impl SkyTint {
    /// Whether a layer shows, which is the map's `canopy` or its clouds.
    pub(crate) const fn shows(&self, canopy: bool) -> bool {
        if canopy {
            self.map_canopy
        } else {
            self.map_clouds
        }
    }

    /// The uniform for a sky whose first and second cloud shell are, or are
    /// not, a canopy.
    fn uniform(&self, canopies: [bool; 2]) -> TintUniform {
        let [horizon, middle, zenith] = self.bands.map(|[r, g, b]| [r, g, b, 0.0]);
        let keep = |canopy| if self.shows(canopy) { 1.0 } else { 0.0 };
        let [first, second] = canopies.map(keep);
        TintUniform {
            horizon,
            middle,
            zenith,
            keep: [keep(false), first, second, self.closed],
        }
    }
}

/// `sky_tint.glsl`'s block, std140.
#[derive(Clone, Copy, Debug, BufferContents)]
#[repr(C)]
struct TintUniform {
    horizon: [f32; 4],
    middle: [f32; 4],
    zenith: [f32; 4],
    keep: [f32; 4],
}

/// A SPIR-V module and its name.
pub(super) type Stage<'a> = (&'static str, &'a [u8]);

/// One of the client's sky pipelines with the day's stages.
#[derive(Debug)]
pub(super) struct Tinted {
    pub(super) pipeline: WorldPipeline,
    pub(super) layout: Arc<PipelineLayout>,
    /// Set 1.
    pub(super) set: Arc<DescriptorSet>,
}

impl Tinted {
    /// `plain` with `stages`, vertex and fragment, and the tint of `uniform`.
    fn new(
        device: &RenderDevice,
        plain: &WorldPipeline,
        stages: [Stage<'_>; 2],
        uniform: &Subbuffer<TintUniform>,
    ) -> Result<Self, RenderError> {
        let vk = device.device();
        let [vertex, fragment] =
            stages.map(|(name, words)| crate::shaders::entry_point(vk, name, words));
        let stages = [
            PipelineShaderStageCreateInfo::new(vertex?),
            PipelineShaderStageCreateInfo::new(fragment?),
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive a tinted sky's pipeline layout",
                "create a tinted sky's pipeline layout",
            ],
        )?;
        let pipeline = plain
            .with_stages(stages, &layout)
            .map_err(RenderError::vulkan("create a tinted sky's pipeline"))?;
        let set_layout = layout.set_layouts().get(1).ok_or(RenderError::Vulkan {
            context: "take a tinted sky's set layout",
            source: "the day's sky shader declares no set 1".into(),
        })?;
        let set = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [WriteDescriptorSet::buffer(0, uniform.clone())],
            [],
        )
        .map_err(RenderError::vulkan("create a tinted sky's set"))?;
        Ok(Self {
            pipeline,
            layout,
            set,
        })
    }
}

/// `N` of the client's sky pipelines in the day's form, under one tint.
#[derive(Debug)]
pub(super) struct Day<const N: usize> {
    device: RenderDevice,
    pub(super) passes: [Tinted; N],
    uniform: Subbuffer<TintUniform>,
    pub(super) tint: SkyTint,
}

impl<const N: usize> Day<N> {
    /// Each plain pipeline with its day stages, under `tint`.
    pub(super) fn new(
        device: &RenderDevice,
        plain: [(&WorldPipeline, [Stage<'_>; 2]); N],
        tint: SkyTint,
    ) -> Result<Self, RenderError> {
        // Its sets' pools go with it.
        let device = &device.with_own_descriptor_sets();
        let uniform = crate::host_buffer::written_sized::<TintUniform>(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            "allocate a sky's tint",
        )?;
        let mut passes = Vec::with_capacity(N);
        for (plain, stages) in plain {
            passes.push(Tinted::new(device, plain, stages, &uniform)?);
        }
        let passes = passes.try_into().map_err(|_| RenderError::Vulkan {
            context: "build a tinted sky",
            source: "not every pipeline was built".into(),
        })?;
        Ok(Self {
            device: device.clone(),
            passes,
            uniform,
            tint,
        })
    }

    /// The next frame's tint, for a sky whose cloud shells are `canopies`.
    pub(super) fn set(&mut self, tint: SkyTint, canopies: [bool; 2]) -> Result<(), RenderError> {
        self.tint = tint;
        self.device.frame_gate().write_value(
            &self.uniform,
            tint.uniform(canopies),
            "write a sky's tint",
        )
    }

    /// The pipelines for `subpass`'s sample count.
    pub(super) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        for pass in &mut self.passes {
            pass.pipeline = pass
                .pipeline
                .rebuilt(subpass)
                .map_err(RenderError::vulkan("rebuild a tinted sky's pipeline"))?;
        }
        Ok(())
    }
}
