//! Drawing tessellated immediate-mode UI meshes into a render target.
//!
//! # This module does not name `egui`, and that is the open question
//!
//! The UI takes `egui-winit` input in `eden-platform`, runs `egui::Context::run`,
//! uploads `epaint`'s tessellated meshes and font atlas and draws into the
//! swapchain image; egui's only backend is vulkano, through `eden-render`.
//! The crate-boundary check permits `egui` in `eden-ui`,
//! `eden-platform` and `eden-cli` only: `eden-render` is not one of them, and
//! `eden-ui` is forbidden from naming `vulkano` or `eden-render`.
//!
//! So the adapter's two halves meet in `eden-cli`. This module implements
//! **everything on the GPU side of that
//! adapter** against neutral types, so the missing piece is a translation from
//! `epaint::ClippedPrimitive` to [`UiMesh`] and from `epaint::ImageDelta` to
//! [`UiTextureUpload`], not a renderer.
//!
//! The neutral types are not a workaround dressed as a design. They are the
//! same argument that confines `egui` in the first place: a 0.x crate shipping
//! breaking releases several times a year must not have its types inside the
//! renderer, where every pass would then depend on them.
//!
//! # No text crosses this seam, and it is structural
//!
//! The glyph rule confines `CharacterName::as_str_for_glyph` to
//! call sites under `crates/eden-ui/`, and the adapter's home makes that
//! sharper: `eden-cli` will hold an `egui::Context`, and it is the one crate
//! that can **never** join `GLYPH_DRAWING_CRATES`, because it owns subscriber
//! init.
//!
//! So the rule is satisfied here by construction rather than by discipline:
//! **no type in this module's surface can carry text.** [`UiVertex`],
//! [`UiMesh`], [`UiRect`], [`UiTextureId`] and [`UiTextureUpload`] are
//! positions, indices, scissor rectangles, an integer id and RGBA bytes; `str`
//! and `String` appear nowhere in this module or in the private `vertex`
//! module. A
//! character name reaches the screen only as texels in a font atlas that
//! `eden-ui` tessellated.
//!
//! That is the boundary. An adapter that finds itself wanting a `&str` in
//! `eden-cli` to draw something is a **design change**, not a convenience, and
//! it has to be argued rather than added.
//!
//! # Vertex format
//!
//! [`UiVertex`] is `epaint::Vertex` laid out identically -- two `f32` for
//! position in **framebuffer pixels, origin top-left**, two `f32` for the
//! texture coordinate, and four `u8` of **premultiplied** sRGB. That makes the
//! adapter a cheap field-by-field copy; it is **not** licence to reinterpret
//! the slice -- see `ui_vertex_matches_epaint_s_layout` for the `unity` feature
//! that reorders the fields without changing the size.
//!
//! # Colour space
//!
//! `epaint` produces premultiplied values already in the space it wants
//! written, so the fragment shader converts nothing and the pipeline blends with
//! `ONE / ONE_MINUS_SRC_ALPHA`. This is why [`crate::swapchain`] refuses an
//! `_SRGB` surface format: an sRGB target would apply a transfer function on
//! store and darken every glyph.
//!
//! That is [`UiBlend::Premultiplied`], one of nine pipelines. The other eight
//! are the game layer's: straight texels and
//! colours, an alpha test and a premultiply chosen per key by a push constant.
//! [`UiBlend`] has the table. The `ui::gpu` tests hold each key to a
//! texel-identity fixture with α ≠ 255 on a real device.
//!
//! # Bounds
//!
//! Indices are dereferenced by the GPU with no check of its own, so an
//! out-of-range index is undefined behaviour rather than a wrong picture.
//! [`UiPass::record`] validates every mesh before recording a draw and returns
//! [`RenderError::MeshIndexOutOfRange`]. Clip rectangles are clamped to the
//! framebuffer for the same reason, one level less severe: Vulkan requires a
//! scissor to lie inside the framebuffer.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
};

use vulkano::{
    buffer::{
        BufferUsage, Subbuffer,
        allocator::{SubbufferAllocator, SubbufferAllocatorCreateInfo},
    },
    command_buffer::{
        AutoCommandBufferBuilder, BufferImageCopy, CopyBufferToImageInfo, PrimaryAutoCommandBuffer,
        RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::{ClearValue, Format},
    image::{
        Image, ImageAspects, ImageCreateInfo, ImageSubresourceLayers, ImageType, ImageUsage,
        sampler::Sampler, view::ImageView,
    },
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
            },
            depth_stencil::DepthStencilState,
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::RasterizationState,
            vertex_input::{Vertex, VertexDefinition},
            viewport::{Scissor, Viewport, ViewportState},
        },
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{
    device::RenderDevice,
    error::RenderError,
    shaders::{UI_FRAG, UI_VERT, entry_point},
    texture::{check_rgba8_len, linear_clamped_sampler, nearest_clamped_sampler},
    untracked::{Recorder, TwinPhase, UiDraw},
};

pub use crate::vertex::UiVertex;

/// Identifies a UI texture across upload and draw.
///
/// Opaque on purpose: `egui::TextureId` is an enum of two variants with
/// different index spaces, and the adapter is responsible for flattening them
/// into one `u64` however it likes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiTextureId(pub u64);

/// A vertex of a UI mesh. Layout-compatible with `epaint::Vertex`.
/// A clip rectangle in framebuffer pixels, origin top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiRect {
    /// Top-left corner.
    pub min: [f32; 2],
    /// Bottom-right corner.
    pub max: [f32; 2],
}

impl UiRect {
    /// A rectangle covering a framebuffer of `extent` pixels.
    #[must_use]
    pub fn covering(extent: [u32; 2]) -> Self {
        Self {
            min: [0.0, 0.0],
            max: [pixels_to_f32(extent[0]), pixels_to_f32(extent[1])],
        }
    }

    /// Clamps to `extent` and rounds outwards, yielding a valid Vulkan scissor.
    ///
    /// Rounds the minimum down and the maximum up so a rectangle never loses a
    /// partially covered pixel, then clamps, so the result is inside the
    /// framebuffer even for a `NaN` or negative input -- both of which reach
    /// here as zero, since a `NaN` comparison is false and the clamp keeps the
    /// initial value.
    #[must_use]
    pub fn to_scissor(self, extent: [u32; 2]) -> Scissor {
        let min_x = clamp_to_pixels(self.min[0].floor(), extent[0]);
        let min_y = clamp_to_pixels(self.min[1].floor(), extent[1]);
        let max_x = clamp_to_pixels(self.max[0].ceil(), extent[0]);
        let max_y = clamp_to_pixels(self.max[1].ceil(), extent[1]);

        Scissor {
            offset: [min_x, min_y],
            extent: [max_x.saturating_sub(min_x), max_y.saturating_sub(min_y)],
        }
    }
}

/// How a mesh's fragments meet the target: one pipeline each.
///
/// [`UiBlend::Premultiplied`] is egui's, and every egui mesh uses it. The rest
/// are the client's texture ops as `eden_ui::game::Blend` names them.
/// Game texels and vertex colours
/// arrive **straight**. Only [`UiBlend::Alpha`] (op 7) and
/// [`UiBlend::AddAlpha`] (op 4) weight by alpha, and they premultiply in the
/// fragment shader, which is the client's `SRCALPHA` source factor. The
/// other game keys use the stored colour with no alpha term, so a faded
/// [`UiBlend::Mod2x`] hover does not darken.
///
/// Target alpha is never displayed. `Premultiplied` and `Alpha` accumulate
/// coverage (`a + d·(1 − a)`); the keys without blending write the fragment's
/// alpha, as D3D9 does with blending off; `Add`, `AddAlpha`, `Multiply`,
/// `Mod2x` and `Darken` keep the target's alpha. That last choice is Eden's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiBlend {
    /// egui: `ONE / ONE_MINUS_SRC_ALPHA` over premultiplied colour.
    Premultiplied,
    /// Op 0: blending off.
    Opaque,
    /// Op 1: blending off, alpha test `α ≥ 0x80`.
    CutOut,
    /// Op 2: blending off, alpha test `α ≤ 0x7f`.
    CutOutInverse,
    /// Op 3: `ONE / ONE`.
    Add,
    /// Op 4: `SRCALPHA / ONE`, alpha test `α ≥ 1`.
    AddAlpha,
    /// Op 7: `SRCALPHA / INVSRCALPHA`, alpha test `α ≥ 1`.
    Alpha,
    /// Op 13: `DESTCOLOR / ZERO`.
    Multiply,
    /// Op 14: `DESTCOLOR / SRCCOLOR`, which is `2 · src · dst`.
    Mod2x,
    /// Op 15: `ZERO / INVSRCCOLOR`, which is `dst · (1 − src)`.
    Darken,
}

/// Fragment `mode` bits. Must match `shaders/ui.frag`.
const MODE_TEST_ALPHA_NONZERO: u32 = 1;
const MODE_TEST_ALPHA_HIGH: u32 = 2;
const MODE_TEST_ALPHA_LOW: u32 = 3;
const MODE_PREMULTIPLY: u32 = 4;

impl UiBlend {
    /// Every key, in pipeline order.
    pub const ALL: [Self; 10] = [
        Self::Premultiplied,
        Self::Opaque,
        Self::CutOut,
        Self::CutOutInverse,
        Self::Add,
        Self::AddAlpha,
        Self::Alpha,
        Self::Multiply,
        Self::Mod2x,
        Self::Darken,
    ];

    /// The pipeline slot.
    const fn index(self) -> usize {
        self as usize
    }

    /// The fragment shader's alpha test and premultiply switch.
    const fn mode(self) -> u32 {
        match self {
            Self::Premultiplied
            | Self::Opaque
            | Self::Add
            | Self::Multiply
            | Self::Mod2x
            | Self::Darken => 0,
            Self::CutOut => MODE_TEST_ALPHA_HIGH,
            Self::CutOutInverse => MODE_TEST_ALPHA_LOW,
            Self::AddAlpha | Self::Alpha => MODE_TEST_ALPHA_NONZERO | MODE_PREMULTIPLY,
        }
    }

    /// The fixed-function blend, `None` for blending off.
    fn attachment(self) -> Option<AttachmentBlend> {
        let blend = |src, dst, src_alpha, dst_alpha| AttachmentBlend {
            src_color_blend_factor: src,
            dst_color_blend_factor: dst,
            color_blend_op: BlendOp::Add,
            src_alpha_blend_factor: src_alpha,
            dst_alpha_blend_factor: dst_alpha,
            alpha_blend_op: BlendOp::Add,
        };
        let keep = (BlendFactor::Zero, BlendFactor::One);
        match self {
            Self::Premultiplied => Some(premultiplied_alpha_blend()),
            Self::Opaque | Self::CutOut | Self::CutOutInverse => None,
            Self::Add | Self::AddAlpha => {
                Some(blend(BlendFactor::One, BlendFactor::One, keep.0, keep.1))
            }
            Self::Alpha => Some(blend(
                BlendFactor::One,
                BlendFactor::OneMinusSrcAlpha,
                BlendFactor::One,
                BlendFactor::OneMinusSrcAlpha,
            )),
            Self::Multiply => Some(blend(
                BlendFactor::DstColor,
                BlendFactor::Zero,
                keep.0,
                keep.1,
            )),
            Self::Mod2x => Some(blend(
                BlendFactor::DstColor,
                BlendFactor::SrcColor,
                keep.0,
                keep.1,
            )),
            Self::Darken => Some(blend(
                BlendFactor::Zero,
                BlendFactor::OneMinusSrcColor,
                keep.0,
                keep.1,
            )),
        }
    }
}

/// One tessellated mesh, with the texture and clip rectangle it draws under.
#[derive(Debug, Clone, Copy)]
pub struct UiMesh<'a> {
    /// Which uploaded texture the mesh samples.
    pub texture: UiTextureId,
    /// The scissor rectangle for this mesh.
    pub clip_rect: UiRect,
    /// The vertices.
    pub vertices: &'a [UiVertex],
    /// Indices into `vertices`. Every value must be less than `vertices.len()`.
    pub indices: &'a [u32],
    /// Which pipeline draws it. Every egui mesh is [`UiBlend::Premultiplied`].
    pub blend: UiBlend,
}

/// One piece of a UI frame in paint order: UI meshes, or a 3D scene slot drawn
/// between them.
///
/// The renderer records `Meshes` through [`UiPass::record`] and hands each
/// `Scene` to the caller's scene callback, which draws into the same colour
/// target after a depth clear limited to `clip`. Later segments draw over it:
/// nothing depth-sorts the UI against the scene.
#[derive(Debug, Clone, Copy)]
pub enum UiSegment<'a> {
    /// UI meshes, recorded in order.
    Meshes(&'a [UiMesh<'a>]),
    /// A cached run of meshes, rendered into texture `id` by
    /// [`UiPass::prepare_layers`] when `generation` changes, drawn here as one
    /// premultiplied quad.
    Layer {
        /// Its texture.
        id: UiTextureId,
        /// Changes whenever `meshes` do.
        generation: u64,
        /// The quad's top-left, framebuffer pixels (it may lie
        /// off the framebuffer, a run built with a margin).
        origin: [i32; 2],
        /// The target's texels.
        size: [u32; 2],
        /// What of the quad shows, framebuffer pixels.
        clip: UiRect,
        /// The quad's opacity.
        alpha: u8,
        /// The run, target pixels.
        meshes: &'a [UiMesh<'a>],
    },
    /// A scene slot.
    Scene {
        /// The composition root's scene id (`eden_ui::game::ViewportId`'s value).
        id: u32,
        /// The viewport, framebuffer pixels, already snapped outward to whole
        /// pixels; the scene's aspect comes from it.
        viewport: UiRect,
        /// The scissor and depth-clear rect: the frame's aligned clip ∩
        /// `viewport`, framebuffer pixels.
        clip: UiRect,
    },
}

/// A full or partial RGBA8 texture upload.
///
/// `epaint` emits both: a whole new font atlas, and a small patch when a glyph
/// is rasterised into an existing one. `offset` of `[0, 0]` with a texture that
/// does not exist yet **creates** it at `size`; any other combination patches an
/// existing texture.
#[derive(Debug, Clone, Copy)]
pub struct UiTextureUpload<'a> {
    /// Which texture to create or patch.
    pub id: UiTextureId,
    /// Destination offset in texels.
    pub offset: [u32; 2],
    /// Extent of `pixels`, in texels.
    pub size: [u32; 2],
    /// `size[0] * size[1] * 4` bytes of RGBA8: premultiplied from egui,
    /// straight from the game layer. The drawing mesh's [`UiBlend`] says which;
    /// nothing is converted at upload.
    pub pixels: &'a [u8],
    /// The whole texture, possibly at a new size (egui's `ImageDelta::pos ==
    /// None`): replaces any texture under `id` rather than patching it. egui
    /// grows its font atlas this way.
    pub whole: bool,
    /// Sampled nearest, not linear (a whole upload only): one hard-edged
    /// square per texel (the Vanquish overlay's fog cells, crisp).
    pub nearest: bool,
}

/// Push constants: the framebuffer extent the vertex shader maps against, and
/// the fragment shader's [`UiBlend::mode`]. Both stages declare the whole block.
#[derive(Debug, Clone, Copy, vulkano::buffer::BufferContents)]
#[repr(C)]
struct UiPushConstants {
    framebuffer_size: [f32; 2],
    mode: u32,
}

/// A texture the pass holds, with its descriptor set already built.
#[derive(Debug)]
struct UiTexture {
    image: Arc<Image>,
    descriptor_set: Arc<DescriptorSet>,
    /// Bound by [`UiPass::bind_view`] (a render target), not uploaded: an
    /// upload patch cannot write it (no `TRANSFER_DST`).
    bound: bool,
}

/// Draws [`UiMesh`]es into a render pass the caller has already begun.
#[derive(Debug)]
pub struct UiPass {
    device: RenderDevice,
    layout: Arc<PipelineLayout>,
    /// One per [`UiBlend`], indexed by [`UiBlend::index`].
    pipelines: Vec<Arc<GraphicsPipeline>>,
    sampler: Arc<Sampler>,
    /// [`UiTextureUpload::nearest`]'s sampler.
    nearest_sampler: Arc<Sampler>,
    textures: HashMap<UiTextureId, UiTexture>,
    /// Those whose last upload no submitted frame has sampled by a tracked draw
    /// yet, and those the frame being recorded so samples
    /// ([`UiPass::record_in`]).
    pub(crate) uploaded: HashSet<UiTextureId>,
    sampled: Mutex<BTreeSet<UiTextureId>>,
    /// Per-call vertex and index slices. Arenas are reused once the GPU drops
    /// a frame's slices, so a steady UI allocates no new memory (a
    /// `Buffer` per mesh per frame cost up to 120 ms on a new memory block).
    geometry: SubbufferAllocator<crate::device_memory::DeviceMemoryAllocator>,
    /// The layers' colour-only pass and its pipelines, built on
    /// the first layer.
    layer_pass: Option<(Arc<RenderPass>, Vec<Arc<GraphicsPipeline>>)>,
    /// Each layer's target and the generation recorded in it.
    layers: HashMap<UiTextureId, LayerTarget>,
}

/// A [`UiSegment::Layer`]'s target.
#[derive(Debug)]
struct LayerTarget {
    generation: u64,
    /// The frame that recorded `generation` was submitted
    /// ([`UiPass::frame_submitted`]).
    drawn: bool,
    size: [u32; 2],
    framebuffer: Arc<Framebuffer>,
}

/// Up to this many meshes are recorded into the pass as it is: the break costs
/// more than vulkano's tracking of them (measured: even near 16; the HUD's 30
/// gain a quarter).
const INLINE_MESHES: usize = 16;

/// The meshes of one call that draw, with their scissors, and their geometry
/// in the same order.
type Drawn<'m, 'a> = (Vec<(&'m UiMesh<'a>, Scissor)>, Packed);

/// First arena size for [`UiPass`]'s geometry; an arena grows to twice a
/// larger request.
const GEOMETRY_ARENA_BYTES: u64 = 1 << 20;

impl UiPass {
    /// Builds the pass for `subpass`.
    ///
    /// `subpass` is the caller's -- typically the one whose colour attachment is
    /// a swapchain image from [`crate::swapchain`], but an offscreen subpass
    /// works identically and is how the pass is tested without a window.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any shader, layout or pipeline failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = ui_stages(vk)?;
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the UI pipeline layout",
                "create the UI pipeline layout",
            ],
        )?;
        let pipelines = ui_pipelines(vk, &layout, subpass)?;

        Ok(Self {
            device: device.clone(),
            layout,
            pipelines,
            sampler: linear_clamped_sampler(device)?,
            nearest_sampler: nearest_clamped_sampler(device)?,
            textures: HashMap::new(),
            uploaded: HashSet::new(),
            sampled: Mutex::default(),
            geometry: SubbufferAllocator::new(
                device.sized_memory_allocator(),
                SubbufferAllocatorCreateInfo {
                    arena_size: GEOMETRY_ARENA_BYTES,
                    buffer_usage: BufferUsage::VERTEX_BUFFER | BufferUsage::INDEX_BUFFER,
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                        | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
            ),
            layer_pass: None,
            layers: HashMap::new(),
        })
    }

    /// Renders each [`UiSegment::Layer`] of `segments` whose
    /// target lacks its generation into its texture, each in its own pass,
    /// before any render pass begins; forgets the layers not in `segments`.
    /// The caller tells [`UiPass::frame_submitted`] once the frame is
    /// submitted; without it the next call renders them again.
    ///
    /// # Errors
    ///
    /// As [`UiPass::record`]; [`RenderError::Vulkan`] for a target or pass
    /// that cannot be made.
    pub fn prepare_layers(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        segments: &[UiSegment<'_>],
    ) -> Result<(), RenderError> {
        // A frame begins: what a failed one sampled does not count.
        self.sampled().clear();
        let shown = |id: &UiTextureId| {
            segments
                .iter()
                .any(|s| matches!(s, UiSegment::Layer { id: i, .. } if i == id))
        };
        let gone: Vec<UiTextureId> = self
            .layers
            .keys()
            .filter(|id| !shown(id))
            .copied()
            .collect();
        for id in gone {
            self.layers.remove(&id);
            self.textures.remove(&id);
        }
        for segment in segments {
            let UiSegment::Layer {
                id,
                generation,
                size,
                meshes,
                ..
            } = *segment
            else {
                continue;
            };
            let held = self.layers.get(&id).filter(|l| l.size == size);
            if held.is_some_and(|l| l.drawn && l.generation == generation) {
                continue;
            }
            // Drawn again in place: safe with two frames in flight, since a
            // frame is submitted only after the previous one finished
            // (`WindowUi::render_segments`' `wait_in_flight`).
            let framebuffer = match held {
                Some(l) => Arc::clone(&l.framebuffer),
                None => self.new_layer(id, size)?,
            };
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![Some(ClearValue::Float([0.0; 4]))],
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(&framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin a UI layer pass"))?;
            let pipelines = self.layer_pass.as_ref().map_or(&self.pipelines, |p| &p.1);
            if let Some(drawn) = self.drawn(size, meshes)? {
                self.record_inline(builder, size, &drawn, pipelines)?;
            }
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end a UI layer pass"))?;
            self.layers.insert(
                id,
                LayerTarget {
                    generation,
                    drawn: false,
                    size,
                    framebuffer,
                },
            );
        }
        Ok(())
    }

    /// The frame [`UiPass::prepare_layers`] recorded into was submitted: its
    /// layers hold what was recorded. A frame that failed ran none of it.
    pub fn frame_submitted(&mut self) {
        for id in std::mem::take(self.sampled()) {
            self.uploaded.remove(&id);
        }
        for layer in self.layers.values_mut() {
            layer.drawn = true;
        }
    }

    fn sampled(&mut self) -> &mut BTreeSet<UiTextureId> {
        self.sampled
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A layer's target of `size` texels, sampled as `id`.
    fn new_layer(
        &mut self,
        id: UiTextureId,
        size: [u32; 2],
    ) -> Result<Arc<Framebuffer>, RenderError> {
        let max = self.device.max_texture_side();
        if size.iter().any(|&e| e == 0 || e > max) {
            return Err(RenderError::Vulkan {
                context: "size a UI layer",
                source: format!("extent {size:?} is outside 1..={max}").into(),
            });
        }
        if self.layer_pass.is_none() {
            let vk = self.device.device();
            let render_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
                Arc::clone(vk),
                attachments: {
                    color: {
                        format: crate::offscreen::OFFSCREEN_FORMAT,
                        samples: 1,
                        load_op: Clear,
                        store_op: Store,
                    },
                },
                pass: { color: [color], depth_stencil: {} },
            )
            .map_err(RenderError::vulkan("create the UI layer pass"))?;
            let subpass =
                Subpass::from(Arc::clone(&render_pass), 0).ok_or(RenderError::Vulkan {
                    context: "take the UI layer subpass",
                    source: "the render pass has no subpass 0".into(),
                })?;
            let pipelines = ui_pipelines(vk, &self.layout, &subpass)?;
            self.layer_pass = Some((render_pass, pipelines));
        }
        let Some((render_pass, _)) = self.layer_pass.as_ref() else {
            return Err(RenderError::Vulkan {
                context: "take the UI layer pass",
                source: "not built".into(),
            });
        };
        let image = Image::new(
            self.device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: crate::offscreen::OFFSCREEN_FORMAT,
                extent: [size[0], size[1], 1],
                usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate a UI layer"))?;
        let view =
            ImageView::new_default(image).map_err(RenderError::vulkan("create a UI layer view"))?;
        let framebuffer = Framebuffer::new(
            Arc::clone(render_pass),
            FramebufferCreateInfo {
                attachments: vec![Arc::clone(&view)],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create a UI layer framebuffer"))?;
        self.bind_view(id, view)?;
        Ok(framebuffer)
    }
}

/// The UI shaders' stages.
fn ui_stages(
    vk: &Arc<vulkano::device::Device>,
) -> Result<[PipelineShaderStageCreateInfo; 2], RenderError> {
    Ok([
        PipelineShaderStageCreateInfo::new(entry_point(vk, "ui.vert", UI_VERT)?),
        PipelineShaderStageCreateInfo::new(entry_point(vk, "ui.frag", UI_FRAG)?),
    ])
}

/// One pipeline per [`UiBlend`] for `subpass`, on `layout`.
fn ui_pipelines(
    vk: &Arc<vulkano::device::Device>,
    layout: &Arc<PipelineLayout>,
    subpass: &Subpass,
) -> Result<Vec<Arc<GraphicsPipeline>>, RenderError> {
    let stages = ui_stages(vk)?;
    let [vertex, _] = &stages;
    let vertex_input_state = UiVertex::per_vertex()
        .definition(&vertex.entry_point)
        .map_err(RenderError::vulkan("match the UI vertex layout"))?;
    UiBlend::ALL
        .into_iter()
        .map(|blend| {
            GraphicsPipeline::new(
                Arc::clone(vk),
                crate::pipeline_cache::of(vk),
                GraphicsPipelineCreateInfo {
                    stages: stages.iter().cloned().collect(),
                    vertex_input_state: Some(vertex_input_state.clone()),
                    input_assembly_state: Some(InputAssemblyState::default()),
                    viewport_state: Some(ViewportState::default()),
                    rasterization_state: Some(RasterizationState::default()),
                    depth_stencil_state: ui_depth_state(subpass),
                    multisample_state: Some(MultisampleState::default()),
                    color_blend_state: Some(ColorBlendState::with_attachment_states(
                        subpass.num_color_attachments(),
                        ColorBlendAttachmentState {
                            blend: blend.attachment(),
                            ..Default::default()
                        },
                    )),
                    dynamic_state: [DynamicState::Viewport, DynamicState::Scissor]
                        .into_iter()
                        .collect(),
                    subpass: Some(subpass.clone().into()),
                    ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
                },
            )
            .map_err(RenderError::vulkan("create a UI pipeline"))
        })
        .collect()
}

/// `pipelines`' one for `blend`.
fn pipeline(
    pipelines: &[Arc<GraphicsPipeline>],
    blend: UiBlend,
) -> Result<&Arc<GraphicsPipeline>, RenderError> {
    pipelines.get(blend.index()).ok_or(RenderError::Vulkan {
        context: "take a UI pipeline",
        source: "a UiBlend has no pipeline".into(),
    })
}

impl UiPass {
    /// Records a texture creation or patch into `builder`.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `pixels` does not match `size`,
    /// [`RenderError::UnknownUiTexture`] for a patch of a texture that does not
    /// exist, and [`RenderError::Vulkan`] for any GPU failure.
    pub fn upload_texture(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        upload: &UiTextureUpload<'_>,
    ) -> Result<(), RenderError> {
        check_rgba8_len(upload.size[0], upload.size[1], upload.pixels)?;

        let held = self.textures.get(&upload.id);
        let is_patch = !upload.whole && held.is_some();
        // A render target bound by `bind_view` is not an upload's to patch.
        if (!is_patch && upload.offset != [0, 0]) || (is_patch && held.is_some_and(|t| t.bound)) {
            return Err(RenderError::UnknownUiTexture(upload.id.0));
        }

        let staging = crate::host_buffer::staged(
            self.device.memory_allocator(),
            upload.pixels.iter().copied(),
            "allocate the UI texture staging buffer",
        )?;

        let image = if is_patch {
            let existing = self
                .textures
                .get(&upload.id)
                .ok_or(RenderError::UnknownUiTexture(upload.id.0))?;
            Arc::clone(&existing.image)
        } else {
            Image::new(
                self.device.memory_allocator(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format: Format::R8G8B8A8_UNORM,
                    extent: [upload.size[0], upload.size[1], 1],
                    usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .map_err(RenderError::vulkan("allocate the UI texture image"))?
        };

        builder
            .copy_buffer_to_image(CopyBufferToImageInfo {
                regions: [BufferImageCopy {
                    image_subresource: ImageSubresourceLayers {
                        aspects: ImageAspects::COLOR,
                        mip_level: 0,
                        array_layers: 0..1,
                    },
                    image_offset: [upload.offset[0], upload.offset[1], 0],
                    image_extent: [upload.size[0], upload.size[1], 1],
                    ..Default::default()
                }]
                .into(),
                ..CopyBufferToImageInfo::buffer_image(staging, Arc::clone(&image))
            })
            .map_err(RenderError::vulkan("record the UI texture upload"))?;
        self.uploaded.insert(upload.id);

        if !is_patch {
            let view = ImageView::new_default(Arc::clone(&image))
                .map_err(RenderError::vulkan("create the UI texture view"))?;
            let sampler = if upload.nearest {
                &self.nearest_sampler
            } else {
                &self.sampler
            };
            let descriptor_set = self.descriptor_set_with(view, Arc::clone(sampler))?;
            self.textures.insert(
                upload.id,
                UiTexture {
                    image,
                    descriptor_set,
                    bound: false,
                },
            );
        }

        Ok(())
    }

    /// The set-0 descriptor set sampling `view` through the pass's sampler.
    fn descriptor_set(&self, view: Arc<ImageView>) -> Result<Arc<DescriptorSet>, RenderError> {
        self.descriptor_set_with(view, Arc::clone(&self.sampler))
    }

    /// The set-0 descriptor set sampling `view` through `sampler`.
    fn descriptor_set_with(
        &self,
        view: Arc<ImageView>,
        sampler: Arc<Sampler>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let set_layout = self
            .layout
            .set_layouts()
            .first()
            .ok_or(RenderError::Vulkan {
                context: "take the UI pipeline's descriptor set layout",
                source: "the UI pipeline layout has no set 0".into(),
            })?;
        DescriptorSet::new(
            self.device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            [WriteDescriptorSet::image_view_sampler(0, view, sampler)],
            [],
        )
        .map_err(RenderError::vulkan("create the UI texture descriptor set"))
    }

    /// Samples an image the caller renders into (a UI render target)
    /// under `id`, replacing whatever
    /// `id` held. The pass draws it like an upload (linear, clamped); an
    /// upload **patch** to `id` is then refused. [`UiPass::free_texture`]
    /// forgets it. The view must be `SAMPLED`; the caller keeps its contents
    /// and its layout (vulkano tracks the latter per command buffer).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the descriptor set cannot be built (a view
    /// that is not sampleable).
    pub fn bind_view(&mut self, id: UiTextureId, view: Arc<ImageView>) -> Result<(), RenderError> {
        let image = Arc::clone(view.image());
        let descriptor_set = self.descriptor_set(view)?;
        self.textures.insert(
            id,
            UiTexture {
                image,
                descriptor_set,
                bound: true,
            },
        );
        Ok(())
    }

    /// Whether `id` names a texture the pass holds (uploaded or bound).
    #[must_use]
    pub fn has_texture(&self, id: UiTextureId) -> bool {
        self.textures.contains_key(&id)
    }

    /// Forgets a texture, releasing its image on the last reference.
    pub fn free_texture(&mut self, id: UiTextureId) {
        self.uploaded.remove(&id);
        self.textures.remove(&id);
    }

    /// How many textures the pass currently holds.
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Records draws for `meshes` into a render pass `builder` has begun.
    ///
    /// `extent` is the framebuffer's, in pixels; it sets both the viewport and
    /// the push constant the vertex shader divides by.
    ///
    /// # Errors
    ///
    /// [`RenderError::MeshIndexOutOfRange`] if any index does not address a
    /// vertex, [`RenderError::UnknownUiTexture`] if a mesh names a texture that
    /// was never uploaded, and [`RenderError::Vulkan`] for any GPU failure.
    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        meshes: &[UiMesh<'_>],
    ) -> Result<(), RenderError> {
        self.record_in(builder, extent, meshes, None)
    }

    /// [`UiPass::record`]; many meshes go through an untracked secondary in
    /// `twin`, the LOAD twin of the pass `builder` has begun, which is left
    /// begun: vulkano's tracking costs about 3 us a mesh.
    ///
    /// `crate::untracked`'s I3 and I4: at an image's first use in a command
    /// buffer vulkano puts a barrier for all that came before, and its layout
    /// change. A texture that needs them is sampled by a tracked draw of no area
    /// before the break: a render target (a layer, a 3D slot, another
    /// [`UiPass::bind_view`]) always, an uploaded one until a submitted frame did
    /// so, be it the frame of its upload or a later one. Every other rests in
    /// the layout its set names, visible since that draw.
    ///
    /// # Errors
    ///
    /// As [`UiPass::record`].
    pub(crate) fn record_in(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        meshes: &[UiMesh<'_>],
        twin: Option<&mut TwinPhase>,
    ) -> Result<(), RenderError> {
        use crate::oit::OitPhase as _;
        let Some(drawn) = self.drawn(extent, meshes)? else {
            return Ok(());
        };
        // Not on Android: a tiled GPU stores and loads the whole screen at each
        // break, which nobody has measured there.
        let Some(twin) =
            twin.filter(|_| drawn.0.len() > INLINE_MESHES && !cfg!(target_os = "android"))
        else {
            return self.record_inline(builder, extent, &drawn, &self.pipelines);
        };
        let (meshes, (vertices, indices)) = drawn;
        let nowhere = [UiVertex {
            position: [0.0; 2],
            tex_coord: [0.0; 2],
            color: [0; 4],
        }];
        let first: BTreeSet<UiTextureId> = meshes
            .iter()
            .map(|(mesh, _)| mesh.texture)
            .filter(|id| {
                self.uploaded.contains(id) || self.textures.get(id).is_some_and(|t| t.bound)
            })
            .collect();
        self.sampled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(&first);
        let first: Vec<UiMesh<'_>> = first
            .into_iter()
            .map(|texture| UiMesh {
                texture,
                clip_rect: UiRect::covering(extent),
                vertices: &nowhere,
                indices: &[0; 3],
                blend: UiBlend::Premultiplied,
            })
            .collect();
        if let Some(first) = self.drawn(extent, &first)? {
            self.record_inline(builder, extent, &first, &self.pipelines)?;
        }

        let framebuffer_size = extent.map(pixels_to_f32);
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: framebuffer_size,
            depth_range: 0.0..=1.0,
        };
        let mut out = Recorder::new(&self.device, &twin.subpass, viewport)?;
        out.bind_ui_meshes(vertices.as_bytes(), &indices)?;
        let (mut first_index, mut vertex_offset) = (0_u32, 0_i32);
        for (mesh, scissor) in meshes {
            let (index_count, vertex_count) = mesh_counts(mesh)?;
            out.draw_ui(&UiDraw {
                pipeline: pipeline(&self.pipelines, mesh.blend)?,
                layout: &self.layout,
                set: &self.texture(mesh.texture)?.descriptor_set,
                push: &UiPushConstants {
                    framebuffer_size,
                    mode: mesh.blend.mode(),
                },
                scissor,
                first_index,
                index_count,
                vertex_offset,
            })?;
            first_index = first_index.saturating_add(index_count);
            vertex_offset = vertex_offset.saturating_add(vertex_count);
        }
        twin.execute_untracked(builder, out.finish()?)
    }

    fn texture(&self, id: UiTextureId) -> Result<&UiTexture, RenderError> {
        self.textures
            .get(&id)
            .ok_or(RenderError::UnknownUiTexture(id.0))
    }

    /// Checks `meshes` and packs what of them draws; `None` when nothing does.
    fn drawn<'m, 'a>(
        &self,
        extent: [u32; 2],
        meshes: &'m [UiMesh<'a>],
    ) -> Result<Option<Drawn<'m, 'a>>, RenderError> {
        // Validate every mesh before recording anything. A partially recorded
        // command buffer whose later draw is rejected is harder to reason about
        // than one that was never started.
        for mesh in meshes {
            validate_mesh(mesh)?;
            if !self.textures.contains_key(&mesh.texture) {
                return Err(RenderError::UnknownUiTexture(mesh.texture.0));
            }
        }

        // Only what draws is packed: a mesh clipped to nothing or with no
        // indices records no draw and takes no space.
        let meshes: Vec<(&UiMesh<'_>, Scissor)> = meshes
            .iter()
            .filter(|mesh| !mesh.indices.is_empty())
            .filter_map(|mesh| {
                let scissor = mesh.clip_rect.to_scissor(extent);
                (scissor.extent[0] != 0 && scissor.extent[1] != 0).then_some((mesh, scissor))
            })
            .collect();
        let packed = self.pack(meshes.iter().map(|(mesh, _)| *mesh))?;
        Ok(packed.map(|packed| (meshes, packed)))
    }

    /// Records `drawn` into the pass `builder` has begun, with `pipelines` (the
    /// window's or a layer's).
    fn record_inline(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        (meshes, (vertices, indices)): &Drawn<'_, '_>,
        pipelines: &[Arc<GraphicsPipeline>],
    ) -> Result<(), RenderError> {
        builder
            .bind_vertex_buffers(0, vertices.clone())
            .map_err(RenderError::vulkan("bind the UI vertex buffer"))?
            .bind_index_buffer(indices.clone())
            .map_err(RenderError::vulkan("bind the UI index buffer"))?;

        let framebuffer_size = [pixels_to_f32(extent[0]), pixels_to_f32(extent[1])];

        // Bound lazily, on the first drawn mesh and on every change of key, so
        // an all-egui frame binds exactly the one pipeline it always did.
        let mut bound: Option<UiBlend> = None;
        // Where this mesh starts in the packed slices, in `pack`'s order.
        let (mut first_index, mut vertex_offset) = (0_u32, 0_i32);
        for &(mesh, scissor) in meshes {
            if bound != Some(mesh.blend) {
                builder
                    .bind_pipeline_graphics(Arc::clone(pipeline(pipelines, mesh.blend)?))
                    .map_err(RenderError::vulkan("bind the UI pipeline"))?;
                if bound.is_none() {
                    builder
                        .set_viewport(
                            0,
                            [Viewport {
                                offset: [0.0, 0.0],
                                extent: framebuffer_size,
                                depth_range: 0.0..=1.0,
                            }]
                            .into_iter()
                            .collect(),
                        )
                        .map_err(RenderError::vulkan("set the UI viewport"))?;
                }
                builder
                    .push_constants(
                        Arc::clone(&self.layout),
                        0,
                        UiPushConstants {
                            framebuffer_size,
                            mode: mesh.blend.mode(),
                        },
                    )
                    .map_err(RenderError::vulkan("set the UI push constants"))?;
                bound = Some(mesh.blend);
            }

            let texture = self.texture(mesh.texture)?;
            let (index_count, vertex_count) = mesh_counts(mesh)?;

            builder
                .set_scissor(0, [scissor].into_iter().collect())
                .map_err(RenderError::vulkan("set the UI scissor"))?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    0,
                    Arc::clone(&texture.descriptor_set),
                )
                .map_err(RenderError::vulkan("bind the UI texture"))?;

            // SAFETY: `draw_indexed` requires every index read, plus
            // `vertex_offset`, to address a vertex in the bound vertex buffer,
            // the read range to lie in the bound index buffer, and each index
            // to be no greater than `max_draw_indexed_index_value`. `pack`
            // wrote the drawn meshes back to back in this loop's order, so
            // this mesh's indices sit at `first_index..first_index +
            // index_count` and its vertices at `vertex_offset..vertex_offset +
            // mesh.vertices.len()`; `validate_mesh` rejected this whole call if
            // any index is `>= mesh.vertices.len()`, so every index plus the
            // offset lands inside this mesh's own vertices. The index limit is
            // at least 2^24-1 on every Vulkan 1.0 implementation and a mesh
            // with that many vertices would have failed `pack`'s allocation.
            // The shader safety requirements hold as in `shaders::entry_point`,
            // and the pipeline's one descriptor -- set 0 binding 0, a combined
            // image sampler -- is bound above.
            unsafe { builder.draw_indexed(index_count, 1, first_index, vertex_offset, 0) }
                .map_err(RenderError::vulkan("record the UI draw"))?;
            first_index = first_index.saturating_add(index_count);
            vertex_offset = vertex_offset.saturating_add(vertex_count);
        }

        Ok(())
    }

    /// Copies `meshes` back to back into one vertex and one index slice from
    /// the pass's arenas; `None` when there is nothing to copy.
    fn pack<'m, 'a: 'm>(
        &self,
        meshes: impl Iterator<Item = &'m UiMesh<'a>> + Clone,
    ) -> Result<Option<Packed>, RenderError> {
        let vertex_total: usize = meshes.clone().map(|mesh| mesh.vertices.len()).sum();
        let index_total: usize = meshes.clone().map(|mesh| mesh.indices.len()).sum();
        if vertex_total == 0 || index_total == 0 {
            return Ok(None);
        }
        let vertices = self
            .geometry
            .allocate_slice::<UiVertex>(u64::from(count_u32(
                vertex_total,
                "count the UI vertices",
            )?))
            .map_err(RenderError::vulkan("allocate the UI vertex slice"))?;
        let indices = self
            .geometry
            .allocate_slice::<u32>(u64::from(count_u32(index_total, "count the UI indices")?))
            .map_err(RenderError::vulkan("allocate the UI index slice"))?;
        {
            let mut vertex_write = vertices
                .write()
                .map_err(RenderError::vulkan("write the UI vertices"))?;
            let mut index_write = indices
                .write()
                .map_err(RenderError::vulkan("write the UI indices"))?;
            let (mut vertex_rest, mut index_rest) = (&mut vertex_write[..], &mut index_write[..]);
            for mesh in meshes {
                let (vertex_head, vertex_tail) = vertex_rest
                    .split_at_mut_checked(mesh.vertices.len())
                    .ok_or_else(pack_overrun)?;
                vertex_head.copy_from_slice(mesh.vertices);
                vertex_rest = vertex_tail;
                let (index_head, index_tail) = index_rest
                    .split_at_mut_checked(mesh.indices.len())
                    .ok_or_else(pack_overrun)?;
                index_head.copy_from_slice(mesh.indices);
                index_rest = index_tail;
            }
        }
        Ok(Some((vertices, indices)))
    }
}

/// One `record` call's vertices and indices, meshes back to back.
type Packed = (Subbuffer<[UiVertex]>, Subbuffer<[u32]>);

/// `pack` sized its slices from the same meshes it copies, so this is
/// unreachable unless the iterator yields differently on a second pass.
fn pack_overrun() -> RenderError {
    RenderError::Vulkan {
        context: "pack the UI meshes",
        source: "the meshes outgrew the slices sized for them".into(),
    }
}

/// A mesh's index and vertex counts, as a draw takes them.
fn mesh_counts(mesh: &UiMesh<'_>) -> Result<(u32, i32), RenderError> {
    let indices = count_u32(mesh.indices.len(), "count the mesh indices")?;
    let vertices = i32::try_from(mesh.vertices.len()).map_err(|_| RenderError::Vulkan {
        context: "count the mesh vertices",
        source: format!("{} vertices exceeds i32", mesh.vertices.len()).into(),
    })?;
    Ok((indices, vertices))
}

/// A length as the `u32` a draw takes.
fn count_u32(len: usize, context: &'static str) -> Result<u32, RenderError> {
    u32::try_from(len).map_err(|_| RenderError::Vulkan {
        context,
        source: format!("{len} exceeds u32").into(),
    })
}

/// The UI pipeline's depth state: **`None` when the subpass has no depth
/// attachment, and a state with the test and the write both OFF when it has.**
///
/// The condition this is written against is a
/// **runtime** one that no amount of clean compiling detects. Vulkan requires
/// `pDepthStencilState` to be a valid pointer whenever the subpass uses a
/// depth/stencil attachment (`VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`,
/// which vulkano 0.35.2 enforces); it equally rejects a state naming a depth
/// test on a subpass that has no such attachment. So neither answer is right
/// unconditionally, and the pipeline is built against *the caller's* subpass —
/// an offscreen one today, a window one with depth the moment a 3D pass is
/// composited under the UI.
///
/// **Test and write off, not on:** the UI is on top because it is recorded
/// second, and it must not depth-test against the character behind it or
/// z-fight with it. `depth: None` is vulkano's `depthTestEnable = false` with
/// `depthWriteEnable = false`, which is the whole of what is wanted; the outer
/// `Some` is only the non-null pointer the VUID asks for.
fn ui_depth_state(subpass: &Subpass) -> Option<DepthStencilState> {
    subpass
        .subpass_desc()
        .depth_stencil_attachment
        .is_some()
        .then(DepthStencilState::default)
}

/// `epaint`'s blend: premultiplied colour over, alpha accumulated.
fn premultiplied_alpha_blend() -> AttachmentBlend {
    AttachmentBlend {
        src_color_blend_factor: BlendFactor::One,
        dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
        color_blend_op: BlendOp::Add,
        // Not `SrcAlpha`: the colour is already multiplied by it, so using it
        // again would apply the alpha twice. This pair accumulates coverage
        // instead, which is what lets UI drawn into a transparent target
        // composite correctly.
        src_alpha_blend_factor: BlendFactor::OneMinusDstAlpha,
        dst_alpha_blend_factor: BlendFactor::One,
        alpha_blend_op: BlendOp::Add,
    }
}

/// Rejects a mesh whose indices do not all address a vertex.
fn validate_mesh(mesh: &UiMesh<'_>) -> Result<(), RenderError> {
    let vertex_count = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    for index in mesh.indices {
        if *index >= vertex_count {
            return Err(RenderError::MeshIndexOutOfRange {
                index: *index,
                vertex_count,
            });
        }
    }
    Ok(())
}

/// A pixel count as an `f32`.
///
/// Via `u16` so the conversion is a lossless `From` rather than an `as` cast.
/// Vulkan's `maxFramebufferWidth`/`Height` floor is 4096 and no real framebuffer
/// reaches 65 536, so the saturation is unreachable in practice; it is here so
/// this function has no failure path for a caller to handle.
fn pixels_to_f32(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

/// Clamps a float pixel coordinate into `0..=limit`.
///
/// `NaN` lands on `0`: the comparison chain below is false for `NaN` at every
/// step, so the initial `0` survives. That is the safe direction -- a zero-sized
/// scissor draws nothing, where an unclamped one is a validation error.
fn clamp_to_pixels(value: f32, limit: u32) -> u32 {
    // `is_nan` first and then `<=`, rather than a negated `>`: the negation
    // reads as "not positive" but also swallows `NaN`, and clippy refuses it on
    // a partially ordered type for exactly that reason.
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    let limit_f = pixels_to_f32(limit);
    if value >= limit_f {
        return limit;
    }
    // In `0.0 < value < limit_f <= 65535.0`, so the truncation is exact for the
    // integral value `floor`/`ceil` already produced.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "guarded to 0.0 < value < 65536.0 immediately above"
    )]
    {
        value as u32
    }
}

#[cfg(test)]
mod tests;

/// Texel identity on a real device: one fixture per blend, texels with α ≠ 255.
#[cfg(test)]
mod gpu;
