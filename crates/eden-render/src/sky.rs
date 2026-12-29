//! The sky: the game's atmosphere shell, drawn.
//!
//! The atmosphere programs in `shaders/sky.vert` / `shaders/sky.frag` draw what
//! each map's sky names in Gw.dat; its material flags word `0xc0` (no blend, and
//! so `CULL_NONE`) comes from the same file. The `z == w` far-plane pin and the
//! shell's alpha 1.0 are Eden's own. The shell geometry is built in
//! `eden-assets`.
//!
//! # ⚠ Do not swap `sin` and `cos` in the shell's vertex table
//!
//! A table with them swapped draws the sky rotated 90° and mirror-handed. Eden's
//! shell is built in `eden-assets`, which has this right; this module consumes
//! bytes and never generates them.
//!
//! # What this draws, and what it does not
//!
//! The **atmosphere shell** for **one** sky: the 264-vertex closed cylinder
//! with a flat lid, textured by an elevation ramp with one cloud layer over
//! it, faded into the map's haze colour at the horizon; and, when the sky
//! names a second cloud layer, the **cloud shell**
//! ([`SkyPass::set_cloud_shell`]): the same mesh drawn again at `0.5 + 0.5 *
//! min(s, 0.95)` (`s`: the sky's cloud shell scale) with layer 2 and its own
//! scroll, premultiplied `ONE / INV_SRC_ALPHA`. The sun sprite is
//! [`SunPass`]: a separate quad, a separate blend and an alpha test, drawn after
//! both shells. Also:
//!
//! * **Two-sky cross-fade.** Eden draws the two skies the host selects
//!   ([`SkyPass::select`]).
//!
//!   **⚠ There is a trap here.** The TWO-sky pixel shader is
//!   `ramp = lerp(second, first, w)`; with a second sky selected whose textures
//!   did not resolve, `second` is the `1x1` transparent-black stand-in and the
//!   lerp collapses to `w * first`: a sky at a clean `0.8000x`.
//!
//!   One pixel shader covers both variants **only at `w = 1` with sky 1's slots
//!   bound to sky 0's textures**. Miss either half and you have a uniform scale
//!   that no screenshot shows. `the_ramp_reaches_the_framebuffer_unscaled`
//!   asserts the identity and fails on that collapse.
//! * **The overhead cloud sheet** is [`CloudSheetPass`]: a separate 169-vertex
//!   world-locked disc at `z = -altitude`, drawn after the sun at its true
//!   depth. Up to two clouds draw a frame, heaviest first ([`SheetFrames`]),
//!   each with its uv scale, the wind scroll, an altitude fade and, where it has
//!   one, its terrain cut.
//!
//! # The textures
//!
//! [`SkyPass::set_ramp`] and [`SkyPass::set_cloud`] take **scalars** — a
//! width, a height and RGBA8 bytes — so nothing about them reaches into
//! `eden-assets`. `eden_client::map_content::sky` resolves both out of the map's own
//! archive records and is the intended caller.
//!
//! Until one is bound, both slots hold what the game draws for a sky with no
//! authored textures: a `1x1` solid transparent-black texture, which comes out
//! as the haze colour at the horizon falling to black at the zenith.
//!
//! # Why this module names no shell type
//!
//! The crate boundary rules let this crate name `eden-assets` only for
//! the declared seam set, and `SkyShell` is not in it.
//! So [`SkyPass::upload`] takes the two byte blocks and a [`MeshDesc`], and
//! the caller — `eden-client` — is the one that names
//! `eden_assets::map::sky_shell`. That has a cost worth stating rather than
//! hiding: **this crate's own tests cannot use the game's real shell**, and
//! the fixture below is a minimal can built to the same conventions instead.

use std::{collections::HashMap, num::NonZeroU16, sync::Arc};

use eden_assets::model::MeshDesc;
use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::AutoCommandBufferBuilder,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        sampler::{Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::{
            color_blend::AttachmentBlend,
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::Viewport,
        },
    },
    render_pass::Subpass,
};

mod tint;
pub use tint::SkyTint;

use crate::{device::RenderDevice, error::RenderError, texture};

/// Bytes in a `vec3` of `f32`.
const VEC3_BYTES: u16 = 12;
/// Bytes in a `vec2` of `f32`.
const VEC2_BYTES: u16 = 8;
/// Bytes in a packed `D3DCOLOR` diffuse.
const COLOR_BYTES: u16 = 4;

/// The `+0x0c` diffuse offset in game vertex format `0x109`.
///
/// A default rather than a constant of this module: [`SkyPass::new`] takes the
/// offset, because a renderer that grows a second format-`0x109` consumer must
/// not have this number in two places. It is here so a caller that has only a
/// [`MeshDesc`] — which carries no colour offset — has one thing to pass.
pub const SHELL_DIFFUSE_OFFSET: u16 = 0x0c;

/// The shell radius, `33941.0`.
///
/// It is exported here because the value belongs with the thing that draws at
/// that scale, and because the map haze's distances are in the same units.
pub const SHELL_RADIUS: f32 = 33941.0;

/// Everything the sky pass needs for one frame that is not geometry.
///
/// A value type, `Copy`, so it can be built and asserted without a device —
/// which is what lets [`SkyFrame::push`] have a CPU test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyFrame {
    /// `projection * view`, column-major, **built with the camera at the
    /// origin** — the same matrix
    /// [`TerrainDraw::view_proj`](crate::terrain::pass::TerrainDraw) takes, and
    /// for the same numerical reason.
    pub view_proj: [[f32; 4]; 4],
    /// The eye's game world `z`, and **nothing else about the eye**.
    ///
    /// # The camera is XY-zeroed, and the type is the guard
    ///
    /// The camera is always on the shell's own axis (`eye = (0, 0, eyeZ)`):
    /// panning and walking move nothing, and only climbing does. That is what
    /// makes the horizon sit still while the player runs and drop while they
    /// climb.
    ///
    /// A `[f32; 3]` here would compile, look right and be wrong in a way no
    /// still frame shows — so the field is a scalar and there is nowhere for
    /// an x or a y to arrive.
    ///
    /// Up is `-Z`, so a camera above sea level has a
    /// **negative** `z` and the shell's lid is at `-R`.
    pub camera_z: f32,
    /// `grHazeColor` — `haze.color`, linear `0..=1`.
    ///
    /// **This must be the same colour the world's fog uses.** The shell's bottom
    /// rim *is* the haze colour and distant terrain fogs to it. Two sources for
    /// one colour is a visible seam.
    pub haze_color: [f32; 3],
    /// `skyHazeScale.xy`, exactly as
    /// `eden_assets::map::sky::SkyRecord::haze_scale` produces it:
    /// `x = 1 / hazeHeight²` with `1e8` substituted when `hazeHeight` is zero,
    /// `y = -hazeBias`.
    ///
    /// Named in prose rather than as an intra-doc link on purpose: a link is a
    /// name this crate resolves, and `SkyRecord` is not in the seam set.
    ///
    /// The `1e8` is the authored *"clear sky"* switch and not a guard: it
    /// saturates the fog factor so no haze colour reaches the sky at all. A
    /// naive `1 / (h * h)` yields `+inf` instead.
    pub haze_scale: [f32; 2],
    /// The cloud layer's scroll phase, `frac(accumulator / 2π)`.
    ///
    /// The accumulator adds `rate * dt * 0.03125`, and only `.x` is ever
    /// non-zero: the clouds rotate azimuthally and there is no V pan.
    pub cloud_scroll: f32,
    /// Cloud layer 2's phase, `skyCloudScroll2.x`: the same rule over its own
    /// accumulator and rate.
    pub cloud_scroll_2: f32,
    /// The cloud shell's uniform scale, `0.5 + 0.5 * min(s, 0.95)`, `s` the
    /// sky's cloud shell scale.
    pub cloud_shell_scale: f32,
    /// `skyBlendWeights0.w`: the first selected sky's weight, which both
    /// two-sky programs lerp the second sky's textures toward.
    /// `1.0` with one
    /// sky ([`SkyPass::select`]).
    pub sky_weight: f32,
}

impl SkyFrame {
    /// The cloud shell's push block (`cloud_shell.vert`): [`SkyFrame::push`]'s
    /// layout with `sky.w` = [`SkyFrame::cloud_scroll_2`] and
    /// `haze_color.w` = [`SkyFrame::cloud_shell_scale`], then
    /// `blend.x` = [`SkyFrame::sky_weight`]. 112 bytes.
    #[must_use]
    pub fn cloud_shell_push(&self) -> [f32; 28] {
        let sky = [
            self.camera_z,
            self.haze_scale[0],
            self.haze_scale[1],
            self.cloud_scroll_2,
        ];
        let haze = [
            self.haze_color[0],
            self.haze_color[1],
            self.haze_color[2],
            self.cloud_shell_scale,
        ];
        let blend = [self.sky_weight, 0.0, 0.0, 0.0];
        let mut values = self
            .view_proj
            .into_iter()
            .flatten()
            .chain(sky)
            .chain(haze)
            .chain(blend);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }

    /// The push block both shader stages declare: `mat4`, `vec4`, `vec4`.
    ///
    /// 96 bytes, against a guaranteed `maxPushConstantsSize` of 128, so this
    /// fits a conforming floor device with room to spare.
    ///
    /// Built by iterator rather than by offset arithmetic, for
    /// [`TerrainDraw`](crate::terrain::pass::TerrainDraw)'s reason: a
    /// hand-written offset here is a silent mis-push, not a compile error.
    #[must_use]
    pub fn push(&self) -> [f32; 24] {
        let sky = [
            self.camera_z,
            self.haze_scale[0],
            self.haze_scale[1],
            self.cloud_scroll,
        ];
        // `.w`: `sky.frag`'s two-sky weight.
        let haze = [
            self.haze_color[0],
            self.haze_color[1],
            self.haze_color[2],
            self.sky_weight,
        ];
        let mut values = self.view_proj.into_iter().flatten().chain(sky).chain(haze);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }
}

/// A sky shell resident on the device.
#[derive(Debug)]
pub struct SkyMesh {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    index_count: u32,
}

impl SkyMesh {
    /// How many indices the draw issues.
    #[must_use]
    pub const fn index_count(&self) -> u32 {
        self.index_count
    }
}

/// The sky pipeline, its two texture slots and its descriptor set.
#[derive(Debug)]
pub struct SkyPass {
    device: RenderDevice,
    desc: MeshDesc,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    /// The two selected skies' ramp and cloud layer 1, `[first, second]`; the
    /// second is [`SkyPass::solid`] with one sky.
    ramp: [Arc<ImageView>; 2],
    cloud: [Arc<ImageView>; 2],
    /// The 1x1 transparent black, every absent slot.
    solid: Arc<ImageView>,
    /// Every sky texture the map uploaded, by the caller's key
    /// ([`SkyPass::add_texture`]); [`SkyPass::select`] binds from here.
    library: HashMap<u64, Arc<ImageView>>,
    set: Arc<DescriptorSet>,
    /// The cloud shell: layer 2 on the same mesh, scaled, premultiplied over
    /// the atmosphere ([`SkyPass::set_cloud_shell`]).
    shell: CloudShell,
    /// The two pipelines as Day and Night draws them ([`Self::set_day`]).
    day: Option<tint::Day<2>>,
}

/// One selected sky's three layers, as keys of [`SkyPass::add_texture`];
/// `None` (or an unknown key) binds transparent black.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkySelect {
    /// The ramp.
    pub ramp: Option<u64>,
    /// Cloud layer 1.
    pub cloud: Option<u64>,
    /// Cloud layer 2, the cloud shell's.
    pub cloud_shell: Option<u64>,
    /// It is branches across the sky, not clouds; only the tinted sky asks
    /// ([`SkyTint`]).
    pub canopy: bool,
}

/// The second shell's pipeline, its sampler and, once a selected sky has a
/// layer 2, its set: any selected sky's layer 2 being present gates the draw.
#[derive(Debug)]
struct CloudShell {
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    /// The two selected skies' layer 2, `None` = absent.
    views: [Option<Arc<ImageView>>; 2],
    set: Option<Arc<DescriptorSet>>,
    /// Which of the two is branches across the sky.
    canopies: [bool; 2],
}

/// The sky materials' stage texFlags, for the world
/// sampler rule (`anisotropy::stage_sampling`; none carries a sampler bit).
/// The sky's atmosphere material: `0x300` on all four
/// layers.
const ATMOSPHERE_TEX_FLAGS: u32 = 0x300;

/// The sky's cloud material: `0x300`.
const CLOUD_SHELL_TEX_FLAGS: u32 = 0x300;

/// The sky's sun: `0x180`.
const SUN_TEX_FLAGS: u32 = 0x180;

/// The cloud's material: the sheet `0xe00`, the alpha
/// cut `0x980`.
const CLOUD_SHEET_TEX_FLAGS: [u32; 2] = [0xe00, 0x980];

impl CloudShell {
    /// The sky's cloud material: op 11
    /// (`ONE / INV_SRC_ALPHA`, `crate::pipeline_util::PREMULTIPLIED`), flags `0x1c1` (no cull bit),
    /// texFlags `0x300`: `0x100` clamps V, U wraps; depth as the atmosphere's,
    /// at the far plane.
    fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        vertex_input_state: VertexInputState,
    ) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "cloud_shell.vert")?,
            crate::shaders::stage!(vk, "cloud_shell.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the cloud shell pipeline layout",
                "create the cloud shell pipeline layout",
            ],
        )?;
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state,
                subpass,
                &layout,
                crate::pipeline_util::PREMULTIPLIED,
            ),
        )
        .map_err(RenderError::vulkan("create the cloud shell pipeline"))?;
        // The atmosphere sampler's: U repeats, V clamps (texFlags 0x300).
        let sampler = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: device.stage_sampling(CLOUD_SHELL_TEX_FLAGS).mipmap_mode(),
                anisotropy: device.stage_sampling(CLOUD_SHELL_TEX_FLAGS).anisotropy,
                lod: 0.0..=LOD_CLAMP_NONE,
                address_mode: [
                    SamplerAddressMode::Repeat,
                    SamplerAddressMode::ClampToEdge,
                    SamplerAddressMode::ClampToEdge,
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the cloud shell sampler"))?;
        Ok(Self {
            pipeline,
            layout,
            sampler,
            views: [None, None],
            set: None,
            canopies: [false; 2],
        })
    }
}

impl SkyPass {
    /// Builds the pipeline for `subpass` against one shell layout.
    ///
    /// `desc` describes the shell's vertex block — position and one texcoord —
    /// and `diffuse_offset` the packed `D3DCOLOR` that [`MeshDesc`] has no
    /// field for ([`SHELL_DIFFUSE_OFFSET`]).
    ///
    /// # The three states that matter
    ///
    /// * **`CULL_NONE`.** The sky's three flags words (`0xc0`, `0x1c1`, `0x1c0`)
    ///   carry neither the `0x4` nor the `0x8` cull bit. A dome drawn inside-out
    ///   with culling off looks almost correct, so this is asserted by a test
    ///   rather than left to read right.
    /// * **Depth write off, compare `LESS_OR_EQUAL`.** The shell emits
    ///   `z == w`, i.e. depth exactly `1.0`, against a buffer cleared to
    ///   `1.0`. With `LESS` — vulkano's `DepthState::simple()` — the sky
    ///   vanishes completely, and with depth writes on it would stamp the far
    ///   plane over the buffer for no reason.
    /// * **No blending.** The atmosphere shell's flags word `0xc0` selects
    ///   blending disabled.
    ///
    /// # Errors
    ///
    /// [`RenderError::EmptyMesh`] if the descriptor has no texcoord,
    /// [`RenderError::AttributePastStride`] if an attribute does not fit the
    /// stride, and [`RenderError::Vulkan`] for any pipeline, texture or
    /// descriptor failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        desc: MeshDesc,
        diffuse_offset: u16,
    ) -> Result<Self, RenderError> {
        let vertex_input_state = vertex_input_state(desc, diffuse_offset)?;
        let shell = CloudShell::new(device, subpass, vertex_input_state.clone())?;

        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "sky.vert")?,
            crate::shaders::stage!(vk, "sky.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the sky pipeline layout",
                "create the sky pipeline layout",
            ],
        )?;

        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state,
                subpass,
                &layout,
                None,
            ),
        )
        .map_err(RenderError::vulkan("create the sky pipeline"))?;

        // U repeats and V clamps, and the two halves have different reasons.
        // U is azimuth and the cloud layer scrolls in it without bound, so it
        // must wrap. V is elevation and spans the texture exactly once, with
        // the rim at `v = 1.0` — where a repeating sample would blend the
        // ramp's first row into the horizon, the one place a seam must not
        // appear. All four layers of the sky's atmosphere material carry
        // texFlags 0x300, and 0x100 clamps V, 0x80 (U) unset.
        let sampler = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                // Mipmapped, and the image and the sampler are two halves of
                // one fix: `MipChain::Generated` below builds the chain, and
                // without these two lines vulkano's default `lod: 0..=0`
                // clamps every sample to level 0 and nothing changes. A
                // retail ramp is 1024x256 wrapped around the whole horizon,
                // so the minified case is most of the screen.
                mipmap_mode: device.stage_sampling(ATMOSPHERE_TEX_FLAGS).mipmap_mode(),
                anisotropy: device.stage_sampling(ATMOSPHERE_TEX_FLAGS).anisotropy,
                lod: 0.0..=LOD_CLAMP_NONE,
                address_mode: [
                    SamplerAddressMode::Repeat,
                    SamplerAddressMode::ClampToEdge,
                    SamplerAddressMode::ClampToEdge,
                ],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the sky sampler"))?;

        let solid = solid_texture(device)?;
        let ramp = [Arc::clone(&solid), Arc::clone(&solid)];
        let cloud = [Arc::clone(&solid), Arc::clone(&solid)];
        let set = descriptor_set(device, &layout, &sampler, &ramp, &cloud)?;

        Ok(Self {
            device: device.clone(),
            desc,
            pipeline,
            layout,
            sampler,
            ramp,
            cloud,
            solid,
            library: HashMap::new(),
            set,
            shell,
            day: None,
        })
    }

    /// Uploads one shell's vertex and index bytes.
    ///
    /// The bytes are in the game's own layout: 24-byte vertices and little-endian
    /// `u16` indices. They are produced by
    /// `eden_assets::map::sky_shell::SkyShell`, which this crate may not name
    /// — see the module docs, and note that even the mention above is prose
    /// rather than an intra-doc link, which would resolve the path.
    ///
    /// # Errors
    ///
    /// [`RenderError::UnsupportedIndexWidth`], [`RenderError::EmptyMesh`],
    /// [`RenderError::MeshBufferTooSmall`] or
    /// [`RenderError::AttributePastStride`] for a descriptor the bytes do not
    /// match, and [`RenderError::Vulkan`] for an allocation failure.
    pub fn upload(&self, vertices: &[u8], indices: &[u8]) -> Result<SkyMesh, RenderError> {
        let decoded = validate_shell(self.desc, SHELL_DIFFUSE_OFFSET, vertices, indices)?;
        let index_count = u32::try_from(decoded.len()).unwrap_or(u32::MAX);

        let vertex_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices.iter().copied(),
            "allocate the sky vertex buffer",
        )?;

        let index_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            decoded,
            "allocate the sky index buffer",
        )?;

        Ok(SkyMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count,
        })
    }

    /// Binds an elevation ramp, replacing the fallback.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `pixels` does not match the
    /// extent, and [`RenderError::Vulkan`] for any upload failure.
    pub fn set_ramp(&mut self, width: u32, height: u32, pixels: &[u8]) -> Result<(), RenderError> {
        self.ramp[0] = self.upload_texture(width, height, pixels)?;
        self.rebuild_set()
    }

    /// Uploads one sky texture under the caller's `key` for
    /// [`SkyPass::select`]; a key already held is not uploaded again.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`].
    pub fn add_texture(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        if !self.library.contains_key(&key) {
            let view = self.upload_texture(width, height, pixels)?;
            self.library.insert(key, view);
        }
        Ok(())
    }

    /// Binds the selected skies' layers from [`SkyPass::add_texture`]'s
    /// library, heaviest first: an absent layer or second
    /// sky is transparent black, and the cloud shell draws while either sky has
    /// a layer 2. [`SkyFrame::sky_weight`] weighs the first.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a descriptor set will not build.
    pub fn select(&mut self, skies: [Option<SkySelect>; 2]) -> Result<(), RenderError> {
        let view = |key: Option<u64>| key.and_then(|k| self.library.get(&k)).cloned();
        let mut shell = [None, None];
        for (k, sky) in skies.iter().enumerate() {
            let sky = sky.unwrap_or_default();
            let solid = || Arc::clone(&self.solid);
            if let (Some(ramp), Some(cloud), Some(at)) = (
                self.ramp.get_mut(k),
                self.cloud.get_mut(k),
                shell.get_mut(k),
            ) {
                *ramp = view(sky.ramp).unwrap_or_else(solid);
                *cloud = view(sky.cloud).unwrap_or_else(solid);
                *at = view(sky.cloud_shell);
            }
        }
        self.shell.views = shell;
        self.shell.canopies = skies.map(|sky| sky.is_some_and(|sky| sky.canopy));
        if let Some(day) = self.day.as_mut() {
            day.set(day.tint, self.shell.canopies)?;
        }
        self.rebuild_set()?;
        self.rebuild_shell_set()
    }

    /// Binds a cloud layer, replacing the fallback.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`].
    pub fn set_cloud(&mut self, width: u32, height: u32, pixels: &[u8]) -> Result<(), RenderError> {
        self.cloud[0] = self.upload_texture(width, height, pixels)?;
        self.rebuild_set()
    }

    /// Binds cloud layer 2: from here on [`SkyPass::draw`] draws the cloud
    /// shell after the atmosphere (only while layer 2's name is present).
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`].
    pub fn set_cloud_shell(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        let view = self.upload_texture(width, height, pixels)?;
        self.shell.views[0] = Some(view);
        self.rebuild_shell_set()
    }

    /// The cloud shell's set over [`CloudShell::views`], `None` while
    /// neither selected sky has a layer 2.
    fn rebuild_shell_set(&mut self) -> Result<(), RenderError> {
        if self.shell.views.iter().all(Option::is_none) {
            self.shell.set = None;
            return Ok(());
        }
        let set_layout = self
            .shell
            .layout
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "find the cloud shell descriptor set layout",
                source: "the cloud shell pipeline declares no set 0".into(),
            })?;
        let writes = (0_u32..).zip(&self.shell.views).map(|(binding, view)| {
            WriteDescriptorSet::image_view_sampler(
                binding,
                Arc::clone(view.as_ref().unwrap_or(&self.solid)),
                Arc::clone(&self.shell.sampler),
            )
        });
        let set = DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            writes,
            [],
        )
        .map_err(RenderError::vulkan("create the cloud shell descriptor set"))?;
        self.shell.set = Some(set);
        Ok(())
    }

    /// Whether the cloud shell draws (layer 2 bound).
    #[must_use]
    pub const fn draws_cloud_shell(&self) -> bool {
        self.shell.set.is_some()
    }

    /// Records one shell draw over the whole of a target of `extent`.
    ///
    /// An extent rather than a `Viewport`, matching
    /// [`MeshPass::record`](crate::MeshPass::record): a caller that already
    /// cannot name vulkano's command-buffer type should not additionally have
    /// to name its viewport type to say "all of it".
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if `extent` exceeds any supported viewport
    /// dimension, or for any recording failure.
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frame: &SkyFrame,
    ) -> Result<(), RenderError> {
        self.draw_atmosphere(builder, extent, mesh, frame)?;
        self.draw_shell(builder, extent, mesh, frame)
    }

    /// The first shell alone: the ramp and cloud layer 1.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::draw`].
    pub(crate) fn draw_atmosphere<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frame: &SkyFrame,
    ) -> Result<(), RenderError> {
        let day = self.day.as_ref().map(|day| {
            let [atmosphere, _] = &day.passes;
            atmosphere
        });
        let pass = Bound {
            pipeline: &self.pipeline,
            layout: &self.layout,
            set: &self.set,
            day,
        };
        pass.draw(builder, extent, mesh, frame.push())
    }

    /// The second shell alone, cloud layer 2, after
    /// [`Self::draw_atmosphere`]; nothing without one.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::draw`].
    pub(crate) fn draw_shell<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frame: &SkyFrame,
    ) -> Result<(), RenderError> {
        let shell = &self.shell;
        let Some(set) = shell.set.as_ref() else {
            return Ok(());
        };
        let day = self.day.as_ref();
        let layers = shell.views.iter().zip(shell.canopies);
        if day.is_some_and(|day| {
            !layers
                .into_iter()
                .any(|(view, canopy)| view.is_some() && day.tint.shows(canopy))
        }) {
            return Ok(());
        }
        let pass = Bound {
            pipeline: &shell.pipeline,
            layout: &shell.layout,
            set,
            day: day.map(|day| {
                let [_, shell] = &day.passes;
                shell
            }),
        };
        pass.draw(builder, extent, mesh, frame.cloud_shell_push())
    }

    /// Tints the sky and hides what `tint` does not show, from the next frame
    /// on; `None`: the sky's own programs draw it.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline will not build or the buffer
    /// cannot be written.
    pub(crate) fn set_day(&mut self, tint: Option<&SkyTint>) -> Result<(), RenderError> {
        let Some(tint) = tint else {
            self.day = None;
            return Ok(());
        };
        let day = match self.day.take() {
            Some(day) => day,
            None => tint::Day::new(
                &self.device,
                [
                    (
                        &self.pipeline,
                        [
                            (
                                "sky_day.vert",
                                include_bytes!("../shaders/sky_day.vert.spv"),
                            ),
                            (
                                "sky_day.frag",
                                include_bytes!("../shaders/sky_day.frag.spv"),
                            ),
                        ],
                    ),
                    (
                        &self.shell.pipeline,
                        [
                            (
                                "cloud_shell_day.vert",
                                include_bytes!("../shaders/cloud_shell_day.vert.spv"),
                            ),
                            (
                                "cloud_shell_day.frag",
                                include_bytes!("../shaders/cloud_shell_day.frag.spv"),
                            ),
                        ],
                    ),
                ],
                *tint,
            )?,
        };
        self.day.insert(day).set(*tint, self.shell.canopies)
    }

    /// The pipeline, for a caller that needs to inspect its state.
    #[must_use]
    pub fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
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
            .map_err(RenderError::vulkan("rebuild a sky pipeline"))?;
        self.shell.pipeline = self
            .shell
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the cloud shell pipeline"))?;
        if let Some(day) = self.day.as_mut() {
            day.set_subpass(subpass)?;
        }
        Ok(())
    }

    fn upload_texture(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<Arc<ImageView>, RenderError> {
        let mips = texture::MipChain::Generated;
        upload_sky_texture(&self.device, (width, height), pixels, mips)
    }

    fn rebuild_set(&mut self) -> Result<(), RenderError> {
        self.set = descriptor_set(
            &self.device,
            &self.layout,
            &self.sampler,
            &self.ramp,
            &self.cloud,
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The sun sprite -- the sky's sun
// ---------------------------------------------------------------------------

/// The sun billboard: one quad, one texture, drawn last in the sky bracket.
///
/// # Why a second pass and not a second draw on [`SkyPass`]
///
/// Three states differ from the atmosphere shell's: the shell has **blending
/// disabled** (flags `0xc0`) and the sun has `SRC_ALPHA / INV_SRC_ALPHA` plus
/// an **alpha test** (flags `0x1c0`, op `7`). A pipeline's blend state is baked
/// in at creation, so a second blend means a second pipeline whatever shape the
/// code takes; giving it its own type is then free, and it keeps `SkyPass`'s
/// two-texture descriptor set from growing a third binding nothing else uses.
///
/// The sun's material has op `7`, texture flags `0x180` and flags `0x1c0`.
/// Assumed: the blend that op `7` selects.
///
/// # It shares the camera with [`SkyPass`] by sharing [`SkyFrame`]
///
/// The quad's centre is `-sunDirection * R` in the same shell-centred space
/// the atmosphere lives in, so it must take the same transform. Rather than a
/// second push type that a call site could fill differently,
/// [`SunPass::draw`] takes the very [`SkyFrame`] the shell was drawn with and
/// pushes `SkyFrame::push` unchanged. `sun.vert` declares the block field for
/// field and reads only `view_proj` and `sky.x`.
///
/// # Order is load-bearing and is the caller's
///
/// The sun is rendered last in the sky bracket, after the atmosphere and
/// cloud shells. Both the shell and the sprite emit `z == w`, so they
/// are **coplanar at depth 1.0**; with `LESS_OR_EQUAL` and depth writes off,
/// whichever is recorded second wins. Record this after [`SkyPass::draw`] or
/// the sun is behind the sky.
#[derive(Debug)]
pub struct SunPass {
    device: RenderDevice,
    desc: MeshDesc,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    texture: Arc<ImageView>,
    set: Arc<DescriptorSet>,
}

impl SunPass {
    /// Builds the sprite pipeline for `subpass` against the quad's layout.
    ///
    /// `desc` is `eden_assets::map::sky_shell::SunSprite`'s — named in prose
    /// because it is not in the seam set — and it is the **same vertex format
    /// as the shell**, `0x109`, so [`SHELL_DIFFUSE_OFFSET`] applies.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::new`].
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        desc: MeshDesc,
        diffuse_offset: u16,
    ) -> Result<Self, RenderError> {
        let vertex_input_state = vertex_input_state(desc, diffuse_offset)?;

        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "sun.vert")?,
            crate::shaders::stage!(vk, "sun.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the sun pipeline layout",
                "create the sun pipeline layout",
            ],
        )?;

        // CULL_NONE, for the sky's reason: the sprite's flags word
        // `0x1c0` carries neither the `0x4` nor the `0x8` bit that
        // the final blending stage derives a cull mode from.
        // It also matters more here than on the shell -- the
        // quad's winding depends on which side of the sky the sun is
        // on, so a culled sprite would appear on some maps and not
        // others.
        // The shell's depth state exactly: `z == w` lands on the far
        // plane, `LESS_OR_EQUAL` lets it pass against a buffer cleared
        // to 1.0 AND against the shell already sitting there, and
        // writes stay off so the sprite stamps nothing.
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state,
                subpass,
                &layout,
                AttachmentBlend::alpha(),
            ),
        )
        .map_err(RenderError::vulkan("create the sun pipeline"))?;

        // CLAMP in both axes, and unlike the shell's sampler both halves have
        // the same reason: the quad's uv spans `0..1` exactly once and there
        // is nothing outside it. A repeating mode would tile the sun's own
        // glow back across the corners under bilinear filtering at the edge.
        let sampler = Sampler::new(
            Arc::clone(vk),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: device.stage_sampling(SUN_TEX_FLAGS).mipmap_mode(),
                anisotropy: device.stage_sampling(SUN_TEX_FLAGS).anisotropy,
                lod: 0.0..=LOD_CLAMP_NONE,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the sun sampler"))?;

        // The 1x1 transparent black again -- and here it is not merely a
        // neutral value, it is *invisible*: every texel has alpha 0, so the
        // alpha test discards the whole quad. A sun whose texture did not
        // resolve therefore draws nothing rather than a white square.
        let texture = solid_texture(device)?;
        let set = sun_descriptor_set(device, &layout, &sampler, &texture)?;

        Ok(Self {
            device: device.clone(),
            desc,
            pipeline,
            layout,
            sampler,
            texture,
            set,
        })
    }

    /// Uploads the quad's vertex and index bytes.
    ///
    /// The same validation the shell gets, against the same descriptor rules —
    /// four vertices and six indices rather than 264 and 1,380.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::upload`].
    pub fn upload(&self, vertices: &[u8], indices: &[u8]) -> Result<SkyMesh, RenderError> {
        let decoded = validate_shell(self.desc, SHELL_DIFFUSE_OFFSET, vertices, indices)?;
        let index_count = u32::try_from(decoded.len()).unwrap_or(u32::MAX);

        let vertex_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices.iter().copied(),
            "allocate the sun vertex buffer",
        )?;

        let index_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            decoded,
            "allocate the sun index buffer",
        )?;

        Ok(SkyMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count,
        })
    }

    /// Binds the map's sun texture, replacing the invisible fallback.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`].
    pub fn set_texture(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        let mips = texture::MipChain::Generated;
        self.texture = upload_sky_texture(&self.device, (width, height), pixels, mips)?;
        self.set = sun_descriptor_set(&self.device, &self.layout, &self.sampler, &self.texture)?;
        Ok(())
    }

    /// Records the sprite draw. **Call this after [`SkyPass::draw`]** — see
    /// the type docs on why the order is the whole depth resolution.
    ///
    /// `frame` is the one the shell was drawn with, unchanged.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::draw`].
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frame: &SkyFrame,
    ) -> Result<(), RenderError> {
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the sun viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the sun pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(&self.layout),
                0,
                Arc::clone(&self.set),
            )
            .map_err(RenderError::vulkan("bind the sun descriptor set"))?
            .push_constants(Arc::clone(&self.layout), 0, frame.push())
            .map_err(RenderError::vulkan("push the sun constants"))?
            .bind_vertex_buffers(0, mesh.vertices.clone())
            .map_err(RenderError::vulkan("bind the sun vertices"))?
            .bind_index_buffer(mesh.indices.clone())
            .map_err(RenderError::vulkan("bind the sun indices"))?;

        // SAFETY: as `SkyPass::draw` -- `validate_shell` proved every index is
        // inside the vertex count the same descriptor declares, and that the
        // vertex buffer is long enough for that count at that stride.
        unsafe { builder.draw_indexed(mesh.index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record the sun draw"))?;
        Ok(())
    }

    /// The pipeline, for a caller that needs to inspect its state.
    #[must_use]
    pub fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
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
            .map_err(RenderError::vulkan("rebuild a sky pipeline"))?;
        Ok(())
    }
}

/// One frame of one overhead cloud sheet: the sky's matrix and the cloud's
/// per-frame scalars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SheetFrame {
    /// Which loaded cloud ([`CloudSheetPass::add_sheet`]'s index).
    pub slot: usize,
    /// [`SkyFrame::view_proj`]: the camera at the origin.
    pub view_proj: [[f32; 4]; 4],
    /// The texture transform's scale (the map cloud's uv scale).
    pub uv_scale: f32,
    /// The texture transform's offset, already scaled and wrapped to `0..1`:
    /// `frac((scroll + eye.xy / 56144) * uv_scale)`, which world-locks it.
    pub uv_offset: [f32; 2],
    /// The model alpha over 255: the byte `trunc(fade^2 * opacity * weight *
    /// 255)` with `fade = min(|eye alt - alt| / 500, 1)`.
    pub alpha: f32,
    /// The sheet's z relative to the eye: `-altitude - eye_z` (raw eye z, not
    /// the sky's clamped one).
    pub z_from_eye: f32,
    /// The terrain cut's transform (stage 1 over the disc's local xy):
    /// `[1 / extent_x, 1 / extent_y, (eye.x - x0) / extent_x,
    /// (eye.y - y0) / extent_y]`, `v` flipped in the shader; `None` draws no
    /// cut (the two-stage form).
    pub cut: Option<[f32; 4]>,
}

impl SheetFrame {
    /// The push block both `cloud_sheet` stages declare: `mat4` and three
    /// `vec4`s, 112 bytes.
    #[must_use]
    pub fn push(&self) -> [f32; 28] {
        let sheet = [
            self.uv_scale,
            self.uv_offset[0],
            self.uv_offset[1],
            self.alpha,
        ];
        let pos = [
            self.z_from_eye,
            if self.cut.is_some() { 1.0 } else { 0.0 },
            0.0,
            0.0,
        ];
        let cut = self.cut.unwrap_or([0.0; 4]);
        let mut values = self
            .view_proj
            .into_iter()
            .flatten()
            .chain(sheet)
            .chain(pos)
            .chain(cut);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }
}

/// The overhead cloud sheet pipeline: blend `SRC_ALPHA` /
/// `INV_SRC_ALPHA` with an alpha test of 1 in 255 (the material's layer op 7),
/// cull none, the cloud sampled wrapping (texture flags `0xe00`) and the
/// terrain cut clamped (`0x980`). Depth test on with no write: the sheet is
/// at its true depth, so terrain in front hides it. One disc mesh serves
/// every cloud; each loaded cloud has its own descriptor set.
#[derive(Debug)]
pub struct CloudSheetPass {
    device: RenderDevice,
    desc: MeshDesc,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    cut_sampler: Arc<Sampler>,
    /// The solid stand-in for a cloud with no cut.
    no_cut: Arc<ImageView>,
    /// One descriptor set per loaded cloud ([`SheetFrame::slot`]).
    slots: Vec<Slot>,
    /// The pipeline as Day and Night draws it ([`Self::set_day`]).
    day: Option<tint::Day<1>>,
}

/// A loaded cloud.
#[derive(Debug)]
struct Slot {
    set: Arc<DescriptorSet>,
    /// It is branches across the sky.
    canopy: bool,
}

/// One cloud's images for [`CloudSheetPass::add_sheet`]: the sheet texture
/// and its terrain cut, RGBA8 `(width, height, pixels)`.
#[derive(Clone, Copy, Debug)]
pub struct SheetImages<'a> {
    /// The sheet texture.
    pub texture: (u32, u32, &'a [u8]),
    /// The terrain cut (white, alpha only); `None` draws the two-stage form.
    pub cut: Option<(u32, u32, &'a [u8])>,
    /// As [`SkySelect::canopy`].
    pub canopy: bool,
}

/// The clouds drawn this frame, heaviest first; a
/// `None` slot draws nothing.
pub type SheetFrames = [Option<SheetFrame>; 2];

/// A cloud sheet layer's sampler: linear, mipped, addressed `address` on
/// every axis, filtered by the world rule for its stage's `tex_flags`
/// (`RenderDevice::stage_sampling`).
fn sheet_sampler(
    device: &RenderDevice,
    tex_flags: u32,
    address: SamplerAddressMode,
) -> Result<Arc<Sampler>, vulkano::Validated<vulkano::VulkanError>> {
    let stage = device.stage_sampling(tex_flags);
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: stage.mipmap_mode(),
            anisotropy: stage.anisotropy,
            lod: 0.0..=LOD_CLAMP_NONE,
            address_mode: [address; 3],
            ..Default::default()
        },
    )
}

impl CloudSheetPass {
    /// Builds the sheet pipeline for `subpass` against the disc's layout
    /// (format `0x109`, as the shell).
    ///
    /// # Errors
    ///
    /// As [`SkyPass::new`].
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        desc: MeshDesc,
        diffuse_offset: u16,
    ) -> Result<Self, RenderError> {
        let vertex_input_state = vertex_input_state(desc, diffuse_offset)?;
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "cloud_sheet.vert")?,
            crate::shaders::stage!(vk, "cloud_sheet.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the cloud sheet pipeline layout",
                "create the cloud sheet pipeline layout",
            ],
        )?;
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            crate::pipeline_util::blended_overlay_info(
                stages,
                vertex_input_state,
                subpass,
                &layout,
                AttachmentBlend::alpha(),
            ),
        )
        .map_err(RenderError::vulkan("create the cloud sheet pipeline"))?;
        // Wrapping in both axes: the uv is world-locked and runs past 0..1.
        let sampler = sheet_sampler(device, CLOUD_SHEET_TEX_FLAGS[0], SamplerAddressMode::Repeat)
            .map_err(RenderError::vulkan("create the cloud sheet sampler"))?;
        // The cut CLAMPs (stage flags 0x980): it spans the map once.
        let cut_sampler = sheet_sampler(
            device,
            CLOUD_SHEET_TEX_FLAGS[1],
            SamplerAddressMode::ClampToEdge,
        )
        .map_err(RenderError::vulkan("create the cloud sheet cut sampler"))?;
        let no_cut = solid_texture(device)?;
        Ok(Self {
            device: device.clone(),
            desc,
            pipeline,
            layout,
            sampler,
            cut_sampler,
            no_cut,
            slots: Vec::new(),
            day: None,
        })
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
            .map_err(RenderError::vulkan("rebuild the cloud sheet pipeline"))?;
        if let Some(day) = self.day.as_mut() {
            day.set_subpass(subpass)?;
        }
        Ok(())
    }

    /// As [`SkyPass::set_day`].
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_day`].
    pub(crate) fn set_day(&mut self, tint: Option<&SkyTint>) -> Result<(), RenderError> {
        let Some(tint) = tint else {
            self.day = None;
            return Ok(());
        };
        let day = match self.day.take() {
            Some(day) => day,
            None => tint::Day::new(
                &self.device,
                [(
                    &self.pipeline,
                    [
                        (
                            "cloud_sheet_day.vert",
                            include_bytes!("../shaders/cloud_sheet_day.vert.spv"),
                        ),
                        (
                            "cloud_sheet_day.frag",
                            include_bytes!("../shaders/cloud_sheet_day.frag.spv"),
                        ),
                    ],
                )],
                *tint,
            )?,
        };
        // No shells here; each sheet is kept or not as a whole.
        self.day.insert(day).set(*tint, [false; 2])
    }

    /// Uploads the disc's vertex and index bytes.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::upload`].
    pub fn upload(&self, vertices: &[u8], indices: &[u8]) -> Result<SkyMesh, RenderError> {
        let decoded = validate_shell(self.desc, SHELL_DIFFUSE_OFFSET, vertices, indices)?;
        let index_count = u32::try_from(decoded.len()).unwrap_or(u32::MAX);
        let vertex_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices.iter().copied(),
            "allocate the cloud sheet vertex buffer",
        )?;
        let index_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            decoded,
            "allocate the cloud sheet index buffer",
        )?;
        Ok(SkyMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count,
        })
    }

    /// Loads one cloud's texture and cut; returns its [`SheetFrame::slot`].
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`].
    pub fn add_sheet(&mut self, images: SheetImages<'_>) -> Result<usize, RenderError> {
        let (width, height, pixels) = images.texture;
        let mips = texture::MipChain::Generated;
        let texture = upload_sky_texture(&self.device, (width, height), pixels, mips)?;
        let cut = match images.cut {
            Some((w, h, a)) => upload_sky_texture(&self.device, (w, h), a, mips)?,
            None => Arc::clone(&self.no_cut),
        };
        let set = sheet_descriptor_set(
            &self.device,
            &self.layout,
            (&self.sampler, &texture),
            (&self.cut_sampler, &cut),
        )?;
        let canopy = images.canopy;
        self.slots.push(Slot { set, canopy });
        Ok(self.slots.len().saturating_sub(1))
    }

    /// Records the sheet draws of `frames` in order; a slot with no loaded
    /// cloud, or an alpha of zero, draws nothing.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::draw`].
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frames: &SheetFrames,
    ) -> Result<(), RenderError> {
        for frame in frames.iter().flatten() {
            self.draw_one(builder, extent, mesh, frame)?;
        }
        Ok(())
    }

    fn draw_one<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        frame: &SheetFrame,
    ) -> Result<(), RenderError> {
        let Some(slot) = self.slots.get(frame.slot) else {
            return Ok(());
        };
        let day = self.day.as_ref();
        if frame.alpha <= 0.0 || day.is_some_and(|day| !day.tint.shows(slot.canopy)) {
            return Ok(());
        }
        let pass = Bound {
            pipeline: &self.pipeline,
            layout: &self.layout,
            set: &slot.set,
            day: day.map(|day| {
                let [sheet] = &day.passes;
                sheet
            }),
        };
        pass.draw(builder, extent, mesh, frame.push())
    }
}

/// One of the sky's draws: its own pipeline and set, or the day's form of the
/// first with the tint beside the second.
struct Bound<'a> {
    pipeline: &'a crate::antialias::WorldPipeline,
    layout: &'a Arc<PipelineLayout>,
    set: &'a Arc<DescriptorSet>,
    day: Option<&'a tint::Tinted>,
}

impl Bound<'_> {
    /// Records `mesh` over the whole of a target of `extent`.
    fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &SkyMesh,
        push: impl BufferContents,
    ) -> Result<(), RenderError> {
        let (pipeline, layout) = match self.day {
            Some(day) => (&day.pipeline, &day.layout),
            None => (self.pipeline, self.layout),
        };
        let sets: Vec<_> = std::iter::once(self.set)
            .chain(self.day.map(|day| &day.set))
            .cloned()
            .collect();
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the sky viewport"))?
            .bind_pipeline_graphics(Arc::clone(pipeline))
            .map_err(RenderError::vulkan("bind a sky pipeline"))?
            .bind_descriptor_sets(PipelineBindPoint::Graphics, Arc::clone(layout), 0, sets)
            .map_err(RenderError::vulkan("bind a sky descriptor set"))?
            .push_constants(Arc::clone(layout), 0, push)
            .map_err(RenderError::vulkan("push the sky constants"))?
            .bind_vertex_buffers(0, mesh.vertices.clone())
            .map_err(RenderError::vulkan("bind the sky vertices"))?
            .bind_index_buffer(mesh.indices.clone())
            .map_err(RenderError::vulkan("bind the sky indices"))?;
        // SAFETY: `validate_shell` proved every index is inside the vertex
        // count the same descriptor declares, and that the vertex buffer is
        // long enough for that count at that stride.
        unsafe { builder.draw_indexed(mesh.index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record a sky draw"))?;
        Ok(())
    }
}

fn sheet_descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    (sampler, texture): (&Arc<Sampler>, &Arc<ImageView>),
    (cut_sampler, cut): (&Arc<Sampler>, &Arc<ImageView>),
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the cloud sheet descriptor set layout",
        source: "the cloud sheet pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::image_view_sampler(0, Arc::clone(texture), Arc::clone(sampler)),
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(cut), Arc::clone(cut_sampler)),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the cloud sheet descriptor set"))
}

fn sun_descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    sampler: &Arc<Sampler>,
    texture: &Arc<ImageView>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the sun descriptor set layout",
        source: "the sun pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [WriteDescriptorSet::image_view_sampler(
            0,
            Arc::clone(texture),
            Arc::clone(sampler),
        )],
        [],
    )
    .map_err(RenderError::vulkan("create the sun descriptor set"))
}

/// Uploads one RGBA8 image, submitted and waited on.
///
/// Extracted from [`SkyPass::upload_texture`] so [`SunPass`] uses the same
/// path rather than a second copy of it — the mip chain and the submission are
/// both easy to get subtly different, and `SkyPass`'s own docs record that the
/// sampler's `lod` range and `MipChain::Generated` are two halves of one fix.
pub(crate) fn upload_sky_texture(
    device: &RenderDevice,
    (width, height): (u32, u32),
    pixels: &[u8],
    mips: texture::MipChain,
) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the sky texture upload"),
        |builder| texture::upload_rgba8(device, builder, width, height, pixels, mips),
    )
}

/// The fallback for an absent texture name: a `1x1` solid transparent-black
/// texture.
///
/// With it in both slots the pixel shader's ramp term is `0 * 0` and its cloud
/// term contributes nothing at `alpha = 0`, so the output is the fog blend
/// alone.
fn solid_texture(device: &RenderDevice) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the sky fallback upload"),
        |builder| {
            texture::upload_rgba8(
                device,
                builder,
                1,
                1,
                &[0, 0, 0, 0],
                texture::MipChain::Single,
            )
        },
    )
}

fn descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    sampler: &Arc<Sampler>,
    ramp: &[Arc<ImageView>; 2],
    cloud: &[Arc<ImageView>; 2],
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the sky descriptor set layout",
        source: "the sky pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::image_view_sampler(0, Arc::clone(&ramp[0]), Arc::clone(sampler)),
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(&cloud[0]), Arc::clone(sampler)),
            // `sky.frag`'s second sky.
            WriteDescriptorSet::image_view_sampler(2, Arc::clone(&ramp[1]), Arc::clone(sampler)),
            WriteDescriptorSet::image_view_sampler(3, Arc::clone(&cloud[1]), Arc::clone(sampler)),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the sky descriptor set"))
}

/// A full-target viewport, in the same shape [`crate::offscreen`] uses.
pub(crate) fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the sky viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(extent[0])?, side(extent[1])?],
        depth_range: 0.0..=1.0,
    })
}

/// One binding at the shell's stride, and three attributes.
///
/// The diffuse is `B8G8R8A8_UNORM` because a packed `D3DCOLOR` is
/// `0xAARRGGBB`, which is B, G, R, A in memory once written little-endian.
/// Only `.r` is read and all three colour channels are equal in a shell
/// vertex, so the choice is unobservable — it is made correctly anyway,
/// because the next format to reuse this code may not have that property.
fn vertex_input_state(
    desc: MeshDesc,
    diffuse_offset: u16,
) -> Result<VertexInputState, RenderError> {
    let texcoord = check_layout(desc, diffuse_offset)?;
    let mut state = VertexInputState::new().binding(
        0,
        VertexInputBindingDescription {
            stride: u32::from(desc.stride.get()),
            input_rate: VertexInputRate::Vertex,
            ..Default::default()
        },
    );
    for (location, format, offset) in [
        (0, Format::R32G32B32_SFLOAT, desc.position_offset),
        (1, Format::B8G8R8A8_UNORM, diffuse_offset),
        (2, Format::R32G32_SFLOAT, texcoord),
    ] {
        state = state.attribute(
            location,
            VertexInputAttributeDescription {
                binding: 0,
                format,
                offset: u32::from(offset),
                ..Default::default()
            },
        );
    }
    Ok(state)
}

/// Checks the three attributes fit the stride and returns the texcoord offset.
///
/// Each attribute is checked against **its own width**: the diffuse is four
/// bytes and the texcoord eight, so folding either into a `VEC3_BYTES` test
/// would refuse a legal layout whose last attribute ends exactly at the
/// stride — which the game's own `0x109` nearly does at `16 + 8 = 24`.
fn check_layout(desc: MeshDesc, diffuse_offset: u16) -> Result<u16, RenderError> {
    let texcoord = desc
        .texcoord0_offset
        .map(NonZeroU16::get)
        .ok_or(RenderError::EmptyMesh { what: "texcoords" })?;
    let stride = desc.stride.get();
    for (offset, width) in [
        (desc.position_offset, VEC3_BYTES),
        (diffuse_offset, COLOR_BYTES),
        (texcoord, VEC2_BYTES),
    ] {
        if offset.checked_add(width).is_none_or(|end| end > stride) {
            return Err(RenderError::AttributePastStride { offset, stride });
        }
    }
    Ok(texcoord)
}

/// Checks a shell descriptor against its bytes and decodes the indices.
///
/// Separate from the upload, and pure, so every refusal has a CPU test that
/// runs in CI rather than only where a GPU exists —
/// [`mesh`](crate::mesh)'s `validate_mesh` and this one are the same shape for
/// the same reason.
fn validate_shell(
    desc: MeshDesc,
    diffuse_offset: u16,
    vertices: &[u8],
    indices: &[u8],
) -> Result<Vec<u16>, RenderError> {
    if desc.index_width != 2 {
        return Err(RenderError::UnsupportedIndexWidth {
            width: desc.index_width,
        });
    }
    check_layout(desc, diffuse_offset)?;

    crate::mesh::u16_mesh_buffers(desc, vertices, indices)
}

#[cfg(test)]
mod tests;
