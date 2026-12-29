//! OURS, beyond the client and GWToolbox: the light that what glows in the
//! picture throws on what stands around it ([`super::Glow::alone`]), as far as
//! the world's own lights ([`crate::point_lights`]) do not give it already:
//! fires too far away to be one of them, or past the most there can be.
//!
//! Two passes at the glow's size, before the world's. The first takes from
//! what glows what the world's lights give, and how deep it is
//! ([`super::Drawn::deep`]); its picture is halved again and again, so that a
//! sample far out holds all it stands for, and each time smoothed, so that a
//! small flame fades from one texel into the next and its light does not
//! flicker as it moves. The second gathers the light; the finish multiplies it
//! with the surfaces' colour. What glows outside the picture gives none, and
//! nothing stands in the light's way. Of flames that share a texel, one before
//! the other, the light comes from their mean depth, by brightness.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
        view::{ImageView, ImageViewCreateInfo},
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{GraphicsPipeline, Pipeline, PipelineShaderStageCreateInfo},
    render_pass::{Framebuffer, RenderPass},
};

use super::{Builder, begin, end, first_subpass, framebuffer, full_screen};
use crate::{
    device::RenderDevice,
    error::RenderError,
    point_lights::{MAX_POINT_LIGHTS, PointLight},
    shadow::extent_f32,
    terrain::pass::CameraRelative,
};

/// Brighter than white, and with room for the depth in its alpha.
const FORMAT: Format = Format::R16G16B16A16_SFLOAT;
/// How far the light reaches: a portal is 400 units wide itself.
const REACH: f32 = 1000.0;
/// Its brightness at strength 1.
const GAIN: f32 = 18.0;
/// What gives off a light of the list is this share of its reach wide: a
/// quarter, and what flies around it.
const OWN_SHARE: f32 = 0.35;
/// The most levels of the first pass's picture: a texel of the last is as
/// wide as the farthest sample stands for.
const LEVELS: u32 = 7;

/// `ScreenLight` in `screen_light_from.frag`, std140; `screen_light.frag`
/// reads it up to `size`.
#[derive(Clone, Copy, Debug, PartialEq, BufferContents)]
#[repr(C)]
struct LightUniform {
    view: [[f32; 4]; 3],
    size: [f32; 4],
    listed: [[[f32; 4]; 2]; MAX_POINT_LIGHTS],
}

/// `Push` in `screen_light_from.frag`.
#[derive(Clone, Copy, Debug, BufferContents)]
#[repr(C)]
struct FromPush {
    count: f32,
}

/// `Push` in `screen_light_level.frag`.
#[derive(Clone, Copy, Debug, BufferContents)]
#[repr(C)]
struct LevelPush {
    off: [f32; 2],
}

/// `Push` in `screen_light.frag`.
#[derive(Clone, Copy, Debug, BufferContents)]
#[repr(C)]
struct LightPush {
    reach: f32,
    gain: f32,
}

/// Whether what glows can light the world on `device`: how deep it is adds up
/// by another rule than its colour, in one draw.
pub(crate) fn supported(device: &RenderDevice) -> bool {
    device.device().enabled_features().independent_blend
}

impl LightUniform {
    /// For a prepass of `prepass` pixels and a picture of `extent` texels
    /// under `camera`, beside the lights `listed`; and how many those are.
    fn new(
        (prepass, extent): ([f32; 2], [f32; 2]),
        camera: &CameraRelative,
        listed: &[PointLight],
    ) -> (Self, f32) {
        let [ex, ey, ez] = camera.camera_pos;
        let mut rows = [[[0.0; 4]; 2]; MAX_POINT_LIGHTS];
        let mut count = 0.0;
        for (row, light) in rows
            .iter_mut()
            .zip(listed.iter().filter(|l| l.radius > 0.0))
        {
            let [x, y, z] = light.position;
            *row = [
                [x - ex, y - ey, ez - z, light.radius * OWN_SHARE],
                [light.share.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            ];
            count += 1.0;
        }
        let ([columns, lines], [width, height]) = (prepass, extent);
        let block = Self {
            view: crate::day_finish::air::view_rows(&camera.view_proj),
            size: [columns, lines, width, height],
            listed: rows,
        };
        (block, count)
    }
}

/// The two passes' pictures for one extent.
struct Pictures {
    extent: [u32; 2],
    /// Every level of the first's.
    from: Arc<ImageView>,
    /// Its level 0.
    into_from: Arc<Framebuffer>,
    /// Each further one.
    levels: Vec<Level>,
    light: Arc<ImageView>,
    into_light: Arc<Framebuffer>,
}

/// A level of the first pass's picture but its first.
struct Level {
    /// The set with the one before.
    before: Arc<DescriptorSet>,
    push: LevelPush,
    into: Arc<Framebuffer>,
    extent: [u32; 2],
}

/// The passes and their pictures.
pub(crate) struct ScreenLightPass {
    device: RenderDevice,
    pass: Arc<RenderPass>,
    /// `screen_light_from.frag`.
    from: Arc<GraphicsPipeline>,
    /// `screen_light_level.frag`.
    level: Arc<GraphicsPipeline>,
    /// `screen_light.frag`.
    light: Arc<GraphicsPipeline>,
    nearest: Arc<Sampler>,
    linear: Arc<Sampler>,
    /// Linear between the levels too.
    levels: Arc<Sampler>,
    uniform: Subbuffer<LightUniform>,
    pictures: Option<Pictures>,
}

impl std::fmt::Debug for ScreenLightPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenLightPass").finish_non_exhaustive()
    }
}

impl ScreenLightPass {
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pass, shader, pipeline, sampler or buffer
    /// failure.
    pub(crate) fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        // Its sets' pools go with it, as the glow's.
        let device = device.with_own_descriptor_sets();
        let vk = device.device();
        // Every texel is written.
        let pass = vulkano::single_pass_renderpass!(
            Arc::clone(vk),
            attachments: {
                light: { format: FORMAT, samples: 1, load_op: DontCare, store_op: Store },
            },
            pass: { color: [light], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the screen light pass"))?;
        let pipeline = |name, spirv: &[u8]| {
            let stage = |name, spirv| {
                crate::shaders::entry_point(vk, name, spirv).map(PipelineShaderStageCreateInfo::new)
            };
            crate::pipeline_util::fullscreen_pipeline(
                &device,
                [
                    stage("fxaa.vert", include_bytes!("../../shaders/fxaa.vert.spv"))?,
                    stage(name, spirv)?,
                ],
                &first_subpass(&pass)?,
                [
                    "derive a screen light layout",
                    "create a screen light layout",
                    "create a screen light pipeline",
                ],
            )
        };
        let from = pipeline(
            "screen_light_from.frag",
            include_bytes!("../../shaders/screen_light_from.frag.spv"),
        )?;
        let level = pipeline(
            "screen_light_level.frag",
            include_bytes!("../../shaders/screen_light_level.frag.spv"),
        )?;
        let light = pipeline(
            "screen_light.frag",
            include_bytes!("../../shaders/screen_light.frag.spv"),
        )?;
        let uniform = crate::host_buffer::written_sized::<LightUniform>(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            "allocate the screen light's block",
        )?;
        let levels = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: SamplerMipmapMode::Linear,
                lod: 0.0..=vulkano::image::sampler::LOD_CLAMP_NONE,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the screen light's sampler"))?;
        Ok(Self {
            pass,
            from,
            level,
            light,
            nearest: crate::texture::nearest_clamped_sampler(&device)?,
            linear: crate::texture::linear_clamped_sampler(&device)?,
            levels,
            uniform,
            pictures: None,
            device,
        })
    }

    /// The light of what glows, `alone` and how `deep`, at `strength`, over 0,
    /// on the surfaces of
    /// `prepass` (as [`super::GlowPass::record`] takes it), seen by `camera`,
    /// but for that of the lights `listed`. No render pass may be open.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation, set or recording failure.
    pub(crate) fn record(
        &mut self,
        builder: &mut Builder,
        ([alone, deep], strength): ([&Arc<ImageView>; 2], f32),
        ([solid, cloth], size): ([&Arc<ImageView>; 2], [f32; 2]),
        camera: &CameraRelative,
        listed: &[PointLight],
    ) -> Result<Arc<ImageView>, RenderError> {
        let [width, height, _] = alone.image().extent();
        let extent = [width, height];
        let held = match self.pictures.take() {
            Some(held) if held.extent == extent => held,
            _ => self.pictures_at(extent)?,
        };
        let (block, count) = LightUniform::new((size, extent.map(extent_f32)), camera, listed);
        self.device.frame_gate().write_value(
            &self.uniform,
            block,
            "write the screen light's block",
        )?;
        let image = |binding, view: &Arc<ImageView>, sampler: &Arc<Sampler>| {
            WriteDescriptorSet::image_view_sampler(binding, Arc::clone(view), Arc::clone(sampler))
        };
        let block = || WriteDescriptorSet::buffer(2, self.uniform.clone());

        let set = self.set(
            &self.from,
            [
                image(0, alone, &self.linear),
                image(1, deep, &self.nearest),
                block(),
            ],
        )?;
        begin(builder, &held.into_from, vec![None])?;
        full_screen(builder, &self.from, (&set, FromPush { count }), extent)?;
        end(builder)?;
        for level in &held.levels {
            begin(builder, &level.into, vec![None])?;
            let before = (&level.before, level.push);
            full_screen(builder, &self.level, before, level.extent)?;
            end(builder)?;
        }

        // Made each frame, as the glow's over the prepass.
        let set = self.set(
            &self.light,
            [
                image(0, &held.from, &self.levels),
                image(1, solid, &self.nearest),
                block(),
                image(4, cloth, &self.nearest),
            ],
        )?;
        begin(builder, &held.into_light, vec![None])?;
        let push = LightPush {
            reach: REACH,
            gain: strength * GAIN,
        };
        full_screen(builder, &self.light, (&set, push), extent)?;
        end(builder)?;
        let light = Arc::clone(&held.light);
        self.pictures = Some(held);
        Ok(light)
    }

    /// What gives the light, from the last record.
    #[cfg(test)]
    pub(crate) fn from(&self) -> Option<&Arc<Image>> {
        self.pictures.as_ref().map(|held| held.from.image())
    }

    /// Set 0 of `pipeline` with `writes`.
    fn set<const N: usize>(
        &self,
        pipeline: &Arc<GraphicsPipeline>,
        writes: [WriteDescriptorSet; N],
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let layouts = pipeline.layout().set_layouts();
        let layout = layouts.first().ok_or(RenderError::Vulkan {
            context: "take the screen light's set layout",
            source: "its shader declares no set 0".into(),
        })?;
        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(layout),
            writes,
            [],
        )
        .map_err(RenderError::vulkan("create the screen light's set"))
    }

    /// The pictures of `extent` texels.
    fn pictures_at(&self, extent: [u32; 2]) -> Result<Pictures, RenderError> {
        let [width, height] = extent;
        let image = |mip_levels, usage| -> Result<Arc<Image>, RenderError> {
            Image::new(
                self.device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format: FORMAT,
                    extent: [width, height, 1],
                    mip_levels,
                    usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | usage,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan("allocate a screen light picture"))
        };
        let view = |image| {
            ImageView::new_default(image)
                .map_err(RenderError::vulkan("view a screen light picture"))
        };
        let from = image(
            crate::texture::mip_level_count(width, height).min(LEVELS),
            // For the tests, which read it.
            ImageUsage::TRANSFER_SRC,
        )?;
        let one = |level: u32| {
            let mut info = ImageViewCreateInfo::from_image(&from);
            info.subresource_range.mip_levels = level..level.saturating_add(1);
            ImageView::new(Arc::clone(&from), info)
                .map_err(RenderError::vulkan("view a screen light picture"))
        };
        let at = |level: u32| extent.map(|side| (side >> level).max(1));
        let first = one(0)?;
        let levels = (1..from.mip_levels()).map(|level| {
            let before = level.saturating_sub(1);
            let sampler = Arc::clone(&self.linear);
            let read = WriteDescriptorSet::image_view_sampler(0, one(before)?, sampler);
            Ok(Level {
                before: self.set(&self.level, [read])?,
                push: LevelPush {
                    off: at(before).map(|side| 0.75 / extent_f32(side)),
                },
                into: framebuffer(&self.pass, vec![one(level)?])?,
                extent: at(level),
            })
        });
        let levels = levels.collect::<Result<_, RenderError>>()?;
        let light = view(image(1, ImageUsage::empty())?)?;
        Ok(Pictures {
            extent,
            from: view(from)?,
            into_from: framebuffer(&self.pass, vec![first])?,
            levels,
            into_light: framebuffer(&self.pass, vec![Arc::clone(&light)])?,
            light,
        })
    }
}

#[cfg(test)]
mod tests {
    /// Each level is drawn into a framebuffer of its own size, not the first
    /// level's.
    ///
    /// Fails when `super::super::framebuffer` leaves the extent to vulkano.
    #[test]
    fn a_level_has_a_framebuffer_of_its_own_size() {
        let Some(device) = crate::gpu_tests::device_or_skip("the light's levels") else {
            return;
        };
        let light = super::ScreenLightPass::new(&device).expect("the passes");
        let pictures = light.pictures_at([64, 48]).expect("the pictures");
        assert_eq!(pictures.into_from.extent(), [64, 48]);
        assert!(!pictures.levels.is_empty());
        for level in &pictures.levels {
            assert_eq!(level.into.extent(), level.extent);
        }
    }
}
