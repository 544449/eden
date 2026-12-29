//! OURS: the weather's soft particles. A weather batch the caller
//! marks soft ([`super::ParticlePass::set_weather_soft`]) draws through
//! `particle_soft.frag` (`particle.frag` under `GAME_SOFT`): its alpha fades to
//! 0 over [`SOFT_FADE`] world units as it nears the scene behind it, so a
//! Sandstorm dust puff (a 500-unit billboard near the ground) meets the
//! terrain without a hard straight cut that slides as it moves.
//!
//! The depth is the air fog's (`crate::fog`): the OIT pair's copy of the
//! scene depth once the frame has written it (the soft draws are late, so
//! they run after the pair pass; [`crate::oit::OitPhase::scene_depth_copied`]),
//! else the camera prepass (`EDEN_OIT=0`, an MSAA world, a frame with nothing
//! for the pair). With no prepass this frame (shadows Baked or Off,
//! `EDEN_CONTACT=0`, no sun) the host hands none and every batch draws hard,
//! as before. The host hands the depth around the main record only
//! ([`super::super::Scene::set_soft_depth`]), so the reflection and probe
//! records, from other cameras, draw hard too.
//!
//! The prepass leaves see-through parts out (a cape), and the copy is made
//! before those that are see-through as a whole draw. Their own depth
//! (`crate::shadow::ShadowMap::cloth_depth`) is read beside either, the nearer
//! one counts: else a puff right before a cape fades only where the body is
//! close behind the cloth, and the body's outline shows through it.
//!
//! GWToolbox's weather has no fade (`WeatherModule.cpp`: its puffs are
//! depth-tested billboards): this is Eden's.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{sampler::Sampler, view::ImageView},
    pipeline::{PipelineLayout, PipelineShaderStageCreateInfo, layout::PipelineLayoutCreateInfo},
};

use crate::{device::RenderDevice, error::RenderError};

/// The fade's distance, world units (`untuned`).
pub const SOFT_FADE: f32 = 150.0;

/// The frame's depths a soft batch may read, at the main camera.
#[derive(Debug, Clone)]
pub(crate) struct SoftDepth {
    /// The camera prepass's depth.
    pub(crate) prepass: Arc<ImageView>,
    /// The OIT pair's scene depth copy, while the frame has the pair; read
    /// only once the phase says it was written.
    pub(crate) copy: Option<Arc<ImageView>>,
    /// The see-through parts' own depth, at the prepass's camera and size;
    /// `None`: none is in view.
    pub(crate) cloth: Option<Arc<ImageView>>,
    /// The prepass's plain sampler.
    pub(crate) sampler: Arc<Sampler>,
    /// Their clip to camera-relative world.
    pub(crate) inverse: [[f32; 4]; 4],
    /// The frame's extent, pixels: the copy's too, and the prepass's up to
    /// its fixed side (`prepass_texel.glsl`).
    pub(crate) frame: [u32; 2],
}

impl SoftDepth {
    /// The frame's soft depth from the air fog's prepass depth, the OIT
    /// pair's copy and the see-through parts' depth (`None` without a prepass: the batches draw hard), for a
    /// frame of `frame` pixels.
    pub(crate) fn of(
        prepass: Option<crate::fog::FogDepth>,
        [copy, cloth]: [Option<Arc<ImageView>>; 2],
        frame: [u32; 2],
    ) -> Option<Self> {
        prepass.map(|depth| Self {
            prepass: depth.view,
            copy,
            cloth,
            sampler: depth.sampler,
            inverse: depth.inverse,
            frame,
        })
    }
}

/// `Soft` in `particle.frag` under `GAME_SOFT`, std140: a `mat4` and two
/// `vec4`s.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub(super) struct SoftUniform {
    inv_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
    fade: [f32; 4],
}

impl SoftUniform {
    /// The block for `depth`, fading over `distance` world units.
    pub(super) fn new(depth: &SoftDepth, distance: f32) -> Self {
        let [w, h] = depth.frame.map(crate::shadow::extent_f32);
        Self {
            inv_view_proj: depth.inverse,
            size: [w, h, 1.0 / w.max(1.0), 1.0 / h.max(1.0)],
            fade: [1.0 / distance.max(1.0), 0.0, 0.0, 0.0],
        }
    }
}

/// The soft pipelines' layout: the particle layout's set 0 (the same set
/// layout, so the particle sets bind to both) and the soft depth's set 1.
pub(super) fn layout(
    device: &RenderDevice,
    particle: &Arc<PipelineLayout>,
    stages: &[PipelineShaderStageCreateInfo; 2],
) -> Result<Arc<PipelineLayout>, RenderError> {
    let vk = device.device();
    let derived = crate::pipeline_util::derived_layout(
        vk,
        stages,
        [
            "derive the soft particle layout",
            "create the soft particle layout",
        ],
    )?;
    let (Some(set0), Some(set1)) = (particle.set_layouts().first(), derived.set_layouts().get(1))
    else {
        return Err(RenderError::Vulkan {
            context: "take the soft particle set layouts",
            source: "particle.frag under GAME_SOFT declares no set 1".into(),
        });
    };
    PipelineLayout::new(
        Arc::clone(vk),
        PipelineLayoutCreateInfo {
            set_layouts: vec![Arc::clone(set0), Arc::clone(set1)],
            push_constant_ranges: particle.push_constant_ranges().to_vec(),
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the soft particle layout"))
}

/// The soft depth's block and its set 1 over each depth, kept across frames
/// and rebuilt when a view changes.
#[derive(Debug)]
pub(super) struct SoftSets {
    uniform: Subbuffer<SoftUniform>,
    prepass: SoftSet,
    copy: Option<SoftSet>,
}

/// A set 1 and the views it holds: the solid depth, then the see-through
/// parts' (the solid one again while there is none).
type SoftSet = ([Arc<ImageView>; 2], Arc<DescriptorSet>);

impl SoftSets {
    /// `held` brought to `depth`: the block written, a set built for each
    /// view it does not hold yet (`layout`'s set 1).
    pub(super) fn update(
        held: Option<&Self>,
        device: &RenderDevice,
        layout: &Arc<PipelineLayout>,
        depth: &SoftDepth,
    ) -> Result<Self, RenderError> {
        let uniform = match held {
            Some(sets) => sets.uniform.clone(),
            None => crate::host_buffer::written_one(
                device.memory_allocator(),
                BufferUsage::UNIFORM_BUFFER,
                SoftUniform::new(depth, SOFT_FADE),
                "allocate the soft particle uniform",
            )?,
        };
        // Behind the frame gate.
        device.frame_gate().write_value(
            &uniform,
            SoftUniform::new(depth, SOFT_FADE),
            "write the soft particle uniform",
        )?;
        let set_over =
            |view: &Arc<ImageView>, kept: Option<&SoftSet>| -> Result<SoftSet, RenderError> {
                let views = [view, depth.cloth.as_ref().unwrap_or(view)].map(Arc::clone);
                let same = |held: &[Arc<ImageView>; 2]| {
                    held.iter().zip(&views).all(|(a, b)| Arc::ptr_eq(a, b))
                };
                if let Some(kept) = kept.filter(|(held, _)| same(held)) {
                    return Ok(kept.clone());
                }
                let set_layout = layout.set_layouts().get(1).ok_or(RenderError::Vulkan {
                    context: "take the soft particle set layout",
                    source: "the soft layout has no set 1".into(),
                })?;
                let set = DescriptorSet::new(
                    device.descriptor_set_allocator(),
                    Arc::clone(set_layout),
                    [
                        WriteDescriptorSet::buffer(0, uniform.clone()),
                        WriteDescriptorSet::image_view_sampler(
                            1,
                            Arc::clone(&views[0]),
                            Arc::clone(&depth.sampler),
                        ),
                        WriteDescriptorSet::image_view_sampler(
                            2,
                            Arc::clone(&views[1]),
                            Arc::clone(&depth.sampler),
                        ),
                    ],
                    [],
                )
                .map_err(RenderError::vulkan("create a soft particle set"))?;
                Ok((views, set))
            };
        let prepass = set_over(&depth.prepass, held.map(|s| &s.prepass))?;
        let copy = match depth.copy.as_ref() {
            Some(view) => Some(set_over(view, held.and_then(|s| s.copy.as_ref()))?),
            None => None,
        };
        Ok(Self {
            uniform,
            prepass,
            copy,
        })
    }

    /// The set 1 to draw with: the copy's once `copied` (the frame wrote
    /// it), else the prepass's.
    pub(super) fn set(&self, copied: bool) -> &Arc<DescriptorSet> {
        match self.copy.as_ref().filter(|_| copied) {
            Some((_, set)) => set,
            None => &self.prepass.1,
        }
    }
}
