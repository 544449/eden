//! OURS, beyond the client: what Day and Night draws on the map's own sky,
//! the sun or the moon, the stars, the northern lights and the clouds
//! ([`crate::world_order`]'s sky bracket). The map's sky itself is drawn by
//! the client's programs, tinted ([`crate::sky::SkyTint`]). With
//! [`DaySkyTerms::painted`] another build of the shader draws all of it before
//! a sky of its own, in the place of the map's. Only the build in use exists.
//!
//! One triangle on the far plane, in the world's pass at its sample count, so
//! a ridge in front of it is anti-aliased as before the client's sky. The
//! water's reflection draws it too, through the mirrored camera. Without
//! [`DaySkyTerms`] there is no pipeline and no buffer.
//!
//! The clouds, the stars and the northern lights are drawn from four images
//! ([`DayImages`]), made by code while the world runs: until all are there,
//! there is only the sun or the moon.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp` (`DrawSky`) and
//! `Shaders/sky.hlsli` (MIT).

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::AutoCommandBufferBuilder,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{
        sampler::{Sampler, SamplerAddressMode},
        view::ImageView,
    },
    pipeline::{
        PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::vertex_input::VertexInputState,
    },
    render_pass::Subpass,
};

use crate::{
    antialias::WorldPipeline,
    day_clouds::DayClouds,
    day_stars::DayStars,
    device::RenderDevice,
    error::RenderError,
    sky::{SkyFrame, SkyTint, upload_sky_texture, viewport},
    texture::{MipChain, linear_addressed_sampler, linear_clamped_sampler},
};

/// The numbers of the painted sky, in the order of the shader's block.
pub type PaintedTerms = [[f32; 4]; 10];

/// The sky of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DaySkyTerms {
    /// What the hour makes of the map's own sky, and of the clouds.
    pub tint: SkyTint,
    /// Toward the light, Z up; 0 under the horizon.
    pub light: [f32; 4],
    /// Dawn, day, dusk, night.
    pub phase: [f32; 4],
    /// [`Self::light`] and [`Self::phase`] for the clouds.
    pub cloud_light: [f32; 4],
    /// See [`Self::cloud_light`].
    pub cloud_phase: [f32; 4],
    /// The sun's or the moon's colour, how much of it the clouds let through.
    pub source: [f32; 4],
    /// The colour far clouds take on; 1 with a sun and a moon, 0 without.
    pub horizon: [f32; 4],
    /// The map's own sun shows.
    pub map_sun: bool,
    /// The fog's colour at the horizon, and how far the sky goes toward it.
    pub rim: [f32; 4],
    /// Dust in the air at a brightness of 1, and how much of it.
    pub dust: [f32; 4],
    /// How far the colours go toward grey.
    pub grey: f32,
    /// How far the clouds, the stars and the northern lights have come in;
    /// nothing until their images are there.
    pub fade: f32,
    /// `None`: no clouds.
    pub clouds: Option<DayClouds>,
    /// The stars, the moon and the northern lights.
    pub stars: DayStars,
    /// The sky drawn in the place of all of the map's; `None`: the map's own
    /// shows, tinted.
    pub painted: Option<PaintedTerms>,
}

impl DaySkyTerms {
    /// The sun and the moon are drawn.
    const fn has_sun(&self) -> bool {
        let [.., shown] = self.horizon;
        shown > 0.0
    }

    /// Whether anything is drawn on the map's sky.
    const fn draws(&self) -> bool {
        let [.., night] = self.phase;
        self.painted.is_some() || self.has_sun() || self.clouds.is_some() || night > 0.0
    }
}

/// An image of [`DayImages`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayImage {
    /// Three cloud families and the thin high clouds.
    Clouds,
    /// The other four families.
    CloudVariants,
    /// The Milky Way: the dome from below.
    Stars,
    /// The northern lights' two curtains, around the horizon.
    Aurora,
}

/// How many images a sky is drawn from.
pub const DAY_IMAGES: usize = 4;

/// One image for each [`DayImage`], in that order.
type Views = [Arc<ImageView>; DAY_IMAGES];

/// The images the day's sky is drawn from. They outlive the pass: a map
/// load, or the day switched off and on, does not make them again.
#[derive(Clone, Debug, Default)]
pub struct DayImages {
    /// By [`DayImage`].
    views: [Option<Arc<ImageView>>; DAY_IMAGES],
}

impl DayImages {
    /// The sheet of three cloud families.
    pub(crate) fn sheet(&self) -> Option<&Arc<ImageView>> {
        let [clouds, ..] = &self.views;
        clouds.as_ref()
    }

    /// Uploads `image`: `width * height` RGBA8 texels, plain numbers.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `rgba` is not that long,
    /// [`RenderError::Vulkan`] if the upload fails.
    pub(crate) fn set(
        &mut self,
        device: &RenderDevice,
        image: DayImage,
        (size, rgba): ((u32, u32), &[u8]),
    ) -> Result<(), RenderError> {
        // One level: the shader reads the first.
        let view = upload_sky_texture(device, size, rgba, MipChain::Single)?;
        let [clouds, variants, stars, aurora] = &mut self.views;
        *match image {
            DayImage::Clouds => clouds,
            DayImage::CloudVariants => variants,
            DayImage::Stars => stars,
            DayImage::Aurora => aurora,
        } = Some(view);
        Ok(())
    }

    /// How many of the [`DAY_IMAGES`] are there.
    pub(crate) fn held(&self) -> usize {
        self.views.iter().flatten().count()
    }

    /// All of them.
    fn all(&self) -> Option<Views> {
        let [clouds, variants, stars, aurora] = self.views.clone();
        Some([clouds?, variants?, stars?, aurora?])
    }
}

/// `day_sky.frag`'s block, std140.
#[derive(Clone, Copy, Debug, BufferContents)]
#[repr(C)]
struct DaySkyUniform {
    view: [[f32; 4]; 3],
    tint: [[f32; 4]; 3],
    light: [f32; 4],
    phase: [f32; 4],
    cloud_light: [f32; 4],
    cloud_phase: [f32; 4],
    source: [f32; 4],
    horizon: [f32; 4],
    rim: [f32; 4],
    dust: [f32; 4],
    weather: [f32; 4],
    clouds: DayClouds,
    stars: DayStars,
    /// The plain build does not read it.
    painted: PaintedTerms,
}

impl DaySkyUniform {
    /// `width`: of the picture `view` is drawn into, in pixels.
    fn new(terms: &DaySkyTerms, view: &SkyFrame, width: u32) -> Self {
        let mut rays = view_rays(&view.view_proj);
        let [[.., pixel], ..] = &mut rays;
        *pixel = 2.0 * half_width(&view.view_proj) / extent_f32(width);
        Self {
            view: rays,
            tint: terms.tint.bands.map(|[r, g, b]| [r, g, b, 0.0]),
            light: terms.light,
            phase: terms.phase,
            cloud_light: terms.cloud_light,
            cloud_phase: terms.cloud_phase,
            source: terms.source,
            horizon: terms.horizon,
            rim: terms.rim,
            dust: terms.dust,
            weather: [terms.grey, terms.fade, 0.0, 0.0],
            clouds: terms.clouds.unwrap_or_default(),
            stars: terms.stars,
            painted: terms.painted.unwrap_or_default(),
        }
    }
}

/// The view rays of `view_proj` (column-major, the camera at the origin) as
/// the vertex stage adds them up, Z up: right, up, ahead.
///
/// The point `d` lands on the pixel `(x, y)` where `(row0 - x * row3) . d`
/// and `(row1 - y * row3) . d` are 0: along the cross product of the two.
pub(crate) fn view_rays(view_proj: &[[f32; 4]; 4]) -> [[f32; 4]; 3] {
    let [[ax, ay, _, aw], [bx, by, _, bw], [cx, cy, _, cw], _] = *view_proj;
    let (across, down, depth) = ([ax, bx, cx], [ay, by, cy], [aw, bw, cw]);
    let ahead = cross(across, down);
    // Along the view, not against it.
    let [px, py, pz] = ahead;
    let along = if px * aw + py * bw + pz * cw < 0.0 {
        -1.0
    } else {
        1.0
    };
    [cross(down, depth), cross(depth, across), ahead]
        .map(|[x, y, z]| [x * along, y * along, -z * along, 0.0])
}

/// Half the picture's width at distance 1 under `view_proj`: its edge is
/// where the first row is as large as the fourth.
fn half_width(view_proj: &[[f32; 4]; 4]) -> f32 {
    let [[ax, _, _, aw], [bx, _, _, bw], [cx, _, _, cw], _] = *view_proj;
    let length = |x: f32, y: f32, z: f32| (x * x + y * y + z * z).sqrt();
    length(aw, bw, cw) / length(ax, bx, cx)
}

/// A picture's side as a float, at least 1.
#[allow(
    clippy::cast_precision_loss,
    reason = "an image's side, far under 2^24"
)]
const fn extent_f32(side: u32) -> f32 {
    if side == 0 { 1.0 } else { side as f32 }
}

fn cross([ax, ay, az]: [f32; 3], [bx, by, bz]: [f32; 3]) -> [f32; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

/// Which camera the sky is drawn through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SkyCamera {
    /// The frame's.
    Main,
    /// The water reflection's.
    Mirror,
}

/// One camera's constants and the set that binds them.
#[derive(Debug)]
struct Bound {
    uniform: Subbuffer<DaySkyUniform>,
    set: Arc<DescriptorSet>,
}

/// The pipeline and the constants of both cameras.
#[derive(Debug)]
pub struct DaySkyPass {
    device: RenderDevice,
    pipeline: WorldPipeline,
    layout: Arc<PipelineLayout>,
    main: Bound,
    mirror: Bound,
    /// One for each image, in their order.
    samplers: [Arc<Sampler>; DAY_IMAGES],
    /// The sets hold the images, not a black texel.
    has_images: bool,
    terms: DaySkyTerms,
}

impl DaySkyPass {
    /// Builds the pass for `subpass` with its first `terms`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout, pipeline, buffer or set
    /// failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        terms: DaySkyTerms,
        images: &DayImages,
    ) -> Result<Self, RenderError> {
        // Its sets' pools go with it.
        let device = &device.with_own_descriptor_sets();
        let vk = device.device();
        let vertex = crate::shaders::shader!(vk, "day_sky.vert")?;
        let fragment = if terms.painted.is_some() {
            crate::shaders::shader!(vk, "day_sky_painted.frag")?
        } else {
            crate::shaders::shader!(vk, "day_sky.frag")?
        };
        let stages = [
            PipelineShaderStageCreateInfo::new(vertex),
            PipelineShaderStageCreateInfo::new(fragment),
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the day sky pipeline layout",
                "create the day sky pipeline layout",
            ],
        )?;
        // The shell's: the far plane passes where nothing wrote.
        // The painted sky is opaque.
        let pipeline = WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                VertexInputState::new(),
                subpass,
                &layout,
                terms
                    .painted
                    .is_none()
                    .then_some(crate::pipeline_util::PREMULTIPLIED),
            ),
        )
        .map_err(RenderError::vulkan("create the day sky pipeline"))?;
        // The curtains go around the horizon, not over the zenith.
        let (around, up) = (SamplerAddressMode::Repeat, SamplerAddressMode::ClampToEdge);
        let clouds = linear_addressed_sampler(device, [around; 2])?;
        let samplers = [
            Arc::clone(&clouds),
            clouds,
            linear_clamped_sampler(device)?,
            linear_addressed_sampler(device, [around, up])?,
        ];
        let images = images.all();
        let has_images = images.is_some();
        // A set needs something in every place: a black texel until then.
        let views = if let Some(views) = images {
            views
        } else {
            let blank = upload_sky_texture(device, (1, 1), &[0; 4], MipChain::Single)?;
            std::array::from_fn(|_| Arc::clone(&blank))
        };
        Ok(Self {
            main: bound(device, &layout, (&views, &samplers))?,
            mirror: bound(device, &layout, (&views, &samplers))?,
            samplers,
            has_images,
            device: device.clone(),
            pipeline,
            layout,
            terms,
        })
    }

    /// Binds `images`, one of which is new, once all are there.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a set cannot be created.
    pub(crate) fn set_images(&mut self, images: &DayImages) -> Result<(), RenderError> {
        let Some(views) = images.all() else {
            return Ok(());
        };
        for bound in [&mut self.main, &mut self.mirror] {
            let buffer = bound.uniform.clone();
            bound.set = set(&self.device, &self.layout, buffer, (&views, &self.samplers))?;
        }
        self.has_images = true;
        Ok(())
    }

    /// Whether `terms` need the other build of the shader: a new pass.
    pub(crate) const fn is_for(&self, terms: &DaySkyTerms) -> bool {
        self.terms.painted.is_some() == terms.painted.is_some()
    }

    /// Whether it is drawn in the place of all of the map's sky.
    pub(crate) const fn is_painted(&self) -> bool {
        self.terms.painted.is_some()
    }

    /// The next frame's sky, one the pass [`Self::is_for`].
    pub(crate) const fn set_terms(&mut self, terms: &DaySkyTerms) {
        self.terms = *terms;
    }

    /// Whether the map's own sun is drawn.
    pub(crate) const fn map_sun(&self) -> bool {
        self.terms.map_sun
    }

    /// Writes this frame's constants for the cameras that draw, each with
    /// the width of its picture.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a buffer cannot be written.
    pub(crate) fn prepare(
        &self,
        main: Option<(&SkyFrame, u32)>,
        mirror: Option<(&SkyFrame, u32)>,
    ) -> Result<(), RenderError> {
        let mut terms = self.terms;
        if !self.has_images {
            terms.fade = 0.0;
        }
        for (view, bound) in [(main, &self.main), (mirror, &self.mirror)] {
            if let Some((view, width)) = view {
                self.device.frame_gate().write_value(
                    &bound.uniform,
                    DaySkyUniform::new(&terms, view, width),
                    "write the day sky uniform",
                )?;
            }
        }
        Ok(())
    }

    /// Records it over the map's atmosphere, after [`Self::prepare`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub(crate) fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        camera: SkyCamera,
    ) -> Result<(), RenderError> {
        if !self.terms.draws() {
            return Ok(());
        }
        let bound = match camera {
            SkyCamera::Main => &self.main,
            SkyCamera::Mirror => &self.mirror,
        };
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the day sky viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the day sky pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&self.layout),
                0,
                Arc::clone(&bound.set),
            )
            .map_err(RenderError::vulkan("bind the day sky set"))?;
        // SAFETY: the vertex stage reads no buffer, and the set it and the
        // fragment stage read is bound above.
        unsafe { builder.draw(3, 1, 0, 0) }
            .map_err(RenderError::vulkan("record the day sky draw"))?;
        Ok(())
    }

    /// The pipeline for `subpass`'s sample count (`crate::antialias`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if it will not build.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = self
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the day sky pipeline"))?;
        Ok(())
    }
}

/// The images and their samplers.
type Textures<'a> = (&'a Views, &'a [Arc<Sampler>; DAY_IMAGES]);

/// A buffer for one camera's constants, and its set.
fn bound(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    textures: Textures<'_>,
) -> Result<Bound, RenderError> {
    let uniform = crate::host_buffer::written_sized::<DaySkyUniform>(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        "allocate the day sky uniform",
    )?;
    let set = set(device, layout, uniform.clone(), textures)?;
    Ok(Bound { uniform, set })
}

/// The set of one camera's constants and the images.
fn set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    uniform: Subbuffer<DaySkyUniform>,
    (views, samplers): Textures<'_>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let images = (1..).zip(views.iter().zip(samplers));
    let images = images.map(|(binding, (view, sampler))| {
        WriteDescriptorSet::image_view_sampler(binding, Arc::clone(view), Arc::clone(sampler))
    });
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "take the day sky set layout",
        source: "the day sky shader declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        std::iter::once(WriteDescriptorSet::buffer(0, uniform)).chain(images),
        [],
    )
    .map_err(RenderError::vulkan("create the day sky set"))
}

#[cfg(test)]
mod tests {
    use super::{half_width, view_rays};
    use crate::camera::camera;

    /// The ray of a pixel is the direction the camera draws there, looking
    /// down and, as the water's mirror does, up; the picture is as wide as
    /// the camera's angle and shape make it.
    ///
    /// Fails when right and up are swapped, the height's sign is left, or the
    /// height is taken for the width.
    #[test]
    fn the_ray_of_a_pixel_lands_on_it() {
        for look in [[0.6, 0.7, 0.4], [0.6, 0.7, -0.4]] {
            let up = [0.0, 0.0, -1.0];
            let view = camera([0.0; 3], look, up, 0.9, 1.5, 48.0, 90_000.0).expect("a camera");
            let view_proj = view.view_projection().cols;
            let half = 1.5 * 0.45_f32.tan();
            assert!((half_width(&view_proj) - half).abs() < 1e-3, "{half}");
            let [right, down, ahead] = view_rays(&view_proj);
            for (x, y) in [(0.0, 0.0), (0.8, -0.3), (-0.5, 0.9)] {
                let along = |i: usize| ahead[i] + x * right[i] + y * down[i];
                // The game's height points down.
                let ray = [along(0), along(1), -along(2)];
                let clip = |row: usize| (0..3).map(|c| view_proj[c][row] * ray[c]).sum::<f32>();
                let depth = clip(3);
                assert!(depth > 0.0, "behind the camera");
                let (px, py) = (clip(0) / depth, clip(1) / depth);
                assert!((px - x).abs() < 1e-3, "{look:?}: {px} for {x}");
                assert!((py - y).abs() < 1e-3, "{look:?}: {py} for {y}");
            }
        }
    }
}
