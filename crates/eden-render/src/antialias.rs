//! Anti-aliasing: the client's Options row (None, FXAA, MSAA 2x/3x/4x/8x) and
//! what each costs the world pass.
//!
//! # The client
//!
//! In the graphics options, drop-list kinds 2..=5 set MSAA and kind 1 sets
//! FXAA; the two are exclusive, and a change recreates the post chain at once.
//! MSAA covers every draw on the back buffer.
//!
//! # Eden
//!
//! - [`AntiAlias::from_client_row`] reads the same six rows. Vulkan sample
//!   counts are powers of two, so **3x draws at 4x** (OURS), and every count
//!   is clamped to what the device's colour AND depth attachments take
//!   ([`samples_for`], OURS, logged once).
//! - MSAA renders the world (terrain to the post grey) at N samples and
//!   resolves before the UI, which stays one sample (OURS: the client's UI is
//!   on the multisampled back buffer; its quads are axis-aligned).
//! - FXAA is the client's own pass ([`crate::fxaa`]) over the world, before
//!   the UI (the post-process render runs it before its end; the UI draws after).
//! - Every world pipeline's [`MultisampleState`] comes from its subpass
//!   ([`multisample`]), and a [`WorldPipeline`] keeps its create info so a
//!   change of the row rebuilds it for the new count without a restart.
//!
//! Eden-original glue; the row semantics are the client's (above).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use vulkano::{
    Validated, VulkanError,
    device::Device,
    image::{SampleCount, SampleCounts},
    pipeline::{
        GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo, multisample::MultisampleState, subpass::PipelineSubpassType,
        },
    },
    render_pass::Subpass,
};

use crate::device::RenderDevice;

/// The anti-aliasing row as the client's drop list numbers it
/// (kinds 0..=5), read every frame (`crate::switches`).
pub const AA_SWITCH: &str = "EDEN_ANTIALIAS";

/// The client's anti-aliasing modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AntiAlias {
    /// Row 0 (`0x550` "None").
    #[default]
    None,
    /// Row 1 (`0x136f7` "FXAA"): the post pass ([`crate::fxaa`]).
    Fxaa,
    /// Rows 2..=5 (`0x551` 2x, `0x552` 3x, `0x553` 4x, `0x187ac` 8x), as the
    /// Vulkan sample count drawn.
    Msaa(MsaaLevel),
}

/// The MSAA counts Eden draws: the client's 2x, 4x and 8x, and its 3x at 4x.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsaaLevel {
    /// 2 samples.
    X2,
    /// 4 samples (the client's 3x and 4x).
    X4,
    /// 8 samples.
    X8,
}

/// The client's drop-list kinds.
mod row {
    pub(super) const FXAA: u32 = 1;
    pub(super) const MSAA_2X: u32 = 2;
    pub(super) const MSAA_3X: u32 = 3;
    pub(super) const MSAA_4X: u32 = 4;
    pub(super) const MSAA_8X: u32 = 5;
}

impl MsaaLevel {
    /// The Vulkan sample count.
    #[must_use]
    pub const fn sample_count(self) -> SampleCount {
        match self {
            Self::X2 => SampleCount::Sample2,
            Self::X4 => SampleCount::Sample4,
            Self::X8 => SampleCount::Sample8,
        }
    }
}

impl AntiAlias {
    /// The mode for the client's row `kind`; an unknown row is None.
    /// `3` (MSAA 3x) is 4x: Vulkan has no 3-sample count (OURS).
    #[must_use]
    pub const fn from_client_row(kind: u32) -> Self {
        match kind {
            row::FXAA => Self::Fxaa,
            row::MSAA_2X => Self::Msaa(MsaaLevel::X2),
            row::MSAA_3X | row::MSAA_4X => Self::Msaa(MsaaLevel::X4),
            row::MSAA_8X => Self::Msaa(MsaaLevel::X8),
            // Row 0 (None), and a row the client never writes.
            _ => Self::None,
        }
    }

    /// The samples the world is asked for: 1 but under MSAA.
    #[must_use]
    pub const fn sample_count(self) -> SampleCount {
        match self {
            Self::Msaa(level) => level.sample_count(),
            Self::None | Self::Fxaa => SampleCount::Sample1,
        }
    }

    /// Whether the world draws into its own sampled image that a post pass
    /// (FXAA) reads into the frame before the UI.
    #[must_use]
    pub const fn post_pass(self) -> bool {
        matches!(self, Self::Fxaa)
    }

    /// [`AA_SWITCH`]'s mode, None when unset or unreadable.
    #[must_use]
    pub fn requested() -> Self {
        crate::switches::var(AA_SWITCH)
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(Self::None, Self::from_client_row)
    }
}

/// The highest count at or under `wanted` that `counts` holds (1 always is).
#[must_use]
pub fn clamp_samples(wanted: SampleCount, counts: SampleCounts) -> SampleCount {
    [
        SampleCount::Sample8,
        SampleCount::Sample4,
        SampleCount::Sample2,
    ]
    .into_iter()
    .find(|&count| count as u32 <= wanted as u32 && counts.contains_enum(count))
    .unwrap_or(SampleCount::Sample1)
}

/// Qualcomm's PCI vendor id (Adreno).
const VENDOR_QUALCOMM: u32 = 0x5143;

/// OURS: `1` resolves an MSAA target's colour by a copy
/// (`vkCmdResolveImage`) after its pass, `0` by a resolve attachment of the
/// resolve pass; unset, by a copy on Adreno (Qualcomm) and by the pass
/// elsewhere. The resolve pass then resolves only the depth, when it does.
pub const RESOLVE_COPY_SWITCH: &str = "EDEN_MSAA_RESOLVE_COPY";

/// OURS: `0` keeps the MSAA world's depth unresolved (the pick then reads
/// after the frame); default on where the device can ([`resolves_depth`]).
pub const DEPTH_RESOLVE_SWITCH: &str = "EDEN_MSAA_DEPTH_RESOLVE";

/// Whether a device of `vendor` resolves colour by a copy, `switch` being
/// [`RESOLVE_COPY_SWITCH`]'s value.
fn copy_resolve(vendor: u32, switch: Option<&str>) -> bool {
    match switch.map(str::trim) {
        Some("0") => false,
        Some(_) => true,
        None => vendor == VENDOR_QUALCOMM,
    }
}

/// Whether `device` resolves MSAA colour by a copy ([`RESOLVE_COPY_SWITCH`]).
#[must_use]
pub fn resolves_colour_by_copy(device: &RenderDevice) -> bool {
    copy_resolve(
        device.device().physical_device().properties().vendor_id,
        crate::switches::var(RESOLVE_COPY_SWITCH).as_deref(),
    )
}

/// Logs, once, at WARN, what `device` reports for multisampling: the
/// attachments' counts, each candidate format's, the depth/stencil resolve
/// modes and the resolve path Eden takes.
fn log_limits(device: &RenderDevice) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        use vulkano::format::Format;
        use vulkano::image::{ImageFormatInfo, ImageUsage};
        let physical = device.device().physical_device();
        let p = physical.properties();
        let format_counts = |format: Format, usage: ImageUsage| {
            physical
                .image_format_properties(ImageFormatInfo {
                    format,
                    usage,
                    ..Default::default()
                })
                .ok()
                .flatten()
                .map(|properties| properties.sample_counts)
        };
        let colour = ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC;
        let formats: Vec<_> = [
            Format::R8G8B8A8_UNORM,
            Format::R8G8B8A8_SRGB,
            Format::B8G8R8A8_UNORM,
            Format::B8G8R8A8_SRGB,
            Format::R16G16B16A16_SFLOAT,
        ]
        .into_iter()
        .map(|format| (format, format_counts(format, colour)))
        .collect();
        let depth = device.depth_format().ok().map(|format| {
            (
                format,
                format_counts(
                    format,
                    ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                ),
            )
        });
        tracing::warn!(
            device = %p.device_name,
            vendor = format_args!("{:#x}", p.vendor_id),
            driver = format_args!("{:#x}", p.driver_version),
            api = ?device.device().api_version(),
            colour_counts = ?p.framebuffer_color_sample_counts,
            depth_counts = ?p.framebuffer_depth_sample_counts,
            stencil_counts = ?p.framebuffer_stencil_sample_counts,
            ?formats,
            ?depth,
            depth_resolve_modes = ?p.supported_depth_resolve_modes,
            stencil_resolve_modes = ?p.supported_stencil_resolve_modes,
            independent_resolve = ?p.independent_resolve,
            independent_resolve_none = ?p.independent_resolve_none,
            colour_by_copy = resolves_colour_by_copy(device),
            resolves_depth = resolves_depth(device),
            "anti-aliasing: the device's multisample limits"
        );
    });
}

/// The world pass's sample count for `mode` on `device`: its colour and depth
/// attachments must both take it (`framebufferColorSampleCounts` &
/// `framebufferDepthSampleCounts`; a format's own counts are never fewer
/// for a format that takes attachments). The limits are logged once, a
/// clamp once per count.
#[must_use]
pub fn samples_for(device: &RenderDevice, mode: AntiAlias) -> SampleCount {
    static LOGGED: AtomicU32 = AtomicU32::new(0);
    log_limits(device);
    let properties = device.device().physical_device().properties();
    let counts =
        properties.framebuffer_color_sample_counts & properties.framebuffer_depth_sample_counts;
    let wanted = mode.sample_count();
    let got = clamp_samples(wanted, counts);
    if got != wanted && LOGGED.fetch_or(wanted as u32, Ordering::Relaxed) & wanted as u32 == 0 {
        tracing::info!(
            ?wanted,
            ?got,
            ?counts,
            "anti-aliasing: the device's attachments take fewer samples; clamped"
        );
    }
    got
}

/// Whether `device` resolves a multisampled depth to sample 0 in a render
/// pass (Vulkan 1.2 `depthStencilResolve`; `SAMPLE_ZERO` is required when
/// any mode is): the depth pick's texel under MSAA. Off with
/// [`DEPTH_RESOLVE_SWITCH`] `0`.
#[must_use]
pub fn resolves_depth(device: &RenderDevice) -> bool {
    let physical = device.device().physical_device();
    crate::switches::on(DEPTH_RESOLVE_SWITCH)
        && device.device().api_version() >= vulkano::Version::V1_2
        && physical
            .properties()
            .supported_depth_resolve_modes
            .is_some_and(|modes| modes.contains(vulkano::render_pass::ResolveModes::SAMPLE_ZERO))
}

/// `subpass`'s sample count, 1 when it declares no attachment.
#[must_use]
pub fn subpass_samples(subpass: &Subpass) -> SampleCount {
    subpass.num_samples().unwrap_or(SampleCount::Sample1)
}

/// A world pipeline's multisample state for `subpass`: its sample count, and
/// alpha-to-coverage when `coverage` asks and the subpass is multisampled
/// (OURS: it is what smooths a foliage card's edge, which MSAA alone does
/// not).
#[must_use]
pub fn multisample(subpass: &Subpass, coverage: bool) -> MultisampleState {
    let samples = subpass_samples(subpass);
    MultisampleState {
        rasterization_samples: samples,
        alpha_to_coverage_enable: coverage && samples != SampleCount::Sample1,
        ..MultisampleState::default()
    }
}

/// What a [`resolving_pass`] does with its N-sample colour and depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleOps {
    /// Cleared, then dropped after the resolve: one pass per frame.
    Fresh,
    /// Cleared and kept: a later [`SampleOps::Resumed`] pass loads them.
    Kept,
    /// Loaded and kept: a pass resuming one the frame ended.
    Resumed,
    /// The colour loaded and kept, the depth cleared: the water reflection's
    /// per-frame pass (the client's render-to-texture clears depth only).
    DepthCleared,
    /// The colour cleared and kept, the depth loaded and kept: another picture
    /// against the world's depth (`crate::marker_layer`).
    ColourCleared,
}

/// A one-subpass render pass of `colour` and `depth` at `samples` that,
/// with `resolve` `Some(depth)`, resolves its colour into a one-sample
/// attachment, and with `depth` its depth to sample 0 (Vulkan 1.2,
/// [`resolves_depth`]); `None` resolves nothing (the
/// world's breaks keep their samples and resolve once, at the end).
/// Attachments, in order: colour (N), depth (N), resolved colour, resolved
/// depth; a [`SampleOps::Resumed`] resolve pass whose colour
/// [`resolves_colour_by_copy`] has neither colour. The resolved ones are
/// written whole (`DONT_CARE` load); `crate::untracked::SampleResolve`
/// builds the matching framebuffer.
///
/// # Errors
///
/// [`crate::RenderError::Vulkan`] if the device refuses the pass.
pub fn resolving_pass(
    device: &RenderDevice,
    formats: (vulkano::format::Format, vulkano::format::Format),
    samples: SampleCount,
    ops: SampleOps,
    resolve: Option<bool>,
) -> Result<Arc<vulkano::render_pass::RenderPass>, crate::RenderError> {
    let copy = resolves_colour_by_copy(device);
    resolving_pass_copying(device, formats, samples, (ops, resolve), copy)
}

/// [`resolving_pass`] with the colour resolved by a copy when `copy`.
pub(crate) fn resolving_pass_copying(
    device: &RenderDevice,
    (colour, depth): (vulkano::format::Format, vulkano::format::Format),
    samples: SampleCount,
    (ops, resolve): (SampleOps, Option<bool>),
    copy: bool,
) -> Result<Arc<vulkano::render_pass::RenderPass>, crate::RenderError> {
    use vulkano::image::ImageLayout;
    use vulkano::render_pass::{
        AttachmentDescription, AttachmentLoadOp, AttachmentReference, AttachmentStoreOp,
        RenderPass, RenderPassCreateInfo, ResolveMode, SubpassDescription,
    };
    let resolve_depth = resolve == Some(true);
    // A resumed pass's colour resolved by a copy after it
    // ([`RESOLVE_COPY_SWITCH`]) takes no resolve attachment; a pass that
    // draws (Fresh) resolves in the pass.
    let resolve_colour = resolve.is_some() && !(ops == SampleOps::Resumed && copy);
    let (load_op, store_op) = match ops {
        SampleOps::Fresh => (AttachmentLoadOp::Clear, AttachmentStoreOp::DontCare),
        SampleOps::Kept | SampleOps::ColourCleared => {
            (AttachmentLoadOp::Clear, AttachmentStoreOp::Store)
        }
        SampleOps::Resumed | SampleOps::DepthCleared => {
            (AttachmentLoadOp::Load, AttachmentStoreOp::Store)
        }
    };
    let depth_ops = match ops {
        SampleOps::DepthCleared => (AttachmentLoadOp::Clear, AttachmentStoreOp::Store),
        SampleOps::ColourCleared => (AttachmentLoadOp::Load, AttachmentStoreOp::Store),
        SampleOps::Fresh | SampleOps::Kept | SampleOps::Resumed => (load_op, store_op),
    };
    let colour_layout = ImageLayout::ColorAttachmentOptimal;
    let depth_layout = ImageLayout::DepthStencilAttachmentOptimal;
    let attachment = |format, samples, (load_op, store_op), layout| AttachmentDescription {
        format,
        samples,
        load_op,
        store_op,
        initial_layout: layout,
        final_layout: layout,
        ..Default::default()
    };
    let resolved = (AttachmentLoadOp::DontCare, AttachmentStoreOp::Store);
    // A resolve pass whose colour is copied leaves the colour samples out:
    // the pass touches only the depth.
    let has_colour = resolve.is_none() || resolve_colour;
    let mut attachments = Vec::new();
    let mut push = |description: AttachmentDescription, layout| {
        attachments.push(description);
        AttachmentReference {
            attachment: u32::try_from(attachments.len().saturating_sub(1)).unwrap_or(u32::MAX),
            layout,
            ..Default::default()
        }
    };
    let colour_ref = has_colour.then(|| {
        push(
            attachment(colour, samples, (load_op, store_op), colour_layout),
            colour_layout,
        )
    });
    let depth_ref = push(
        attachment(depth, samples, depth_ops, depth_layout),
        depth_layout,
    );
    let colour_resolve_ref = resolve_colour.then(|| {
        push(
            attachment(colour, SampleCount::Sample1, resolved, colour_layout),
            colour_layout,
        )
    });
    let depth_resolve_ref = resolve_depth.then(|| {
        push(
            attachment(depth, SampleCount::Sample1, resolved, depth_layout),
            depth_layout,
        )
    });
    let subpass = SubpassDescription {
        color_attachments: colour_ref.into_iter().map(Some).collect(),
        color_resolve_attachments: colour_resolve_ref.into_iter().map(Some).collect(),
        depth_stencil_attachment: Some(depth_ref),
        depth_stencil_resolve_attachment: depth_resolve_ref,
        depth_resolve_mode: resolve_depth.then_some(ResolveMode::SampleZero),
        // Without `independentResolveNone` (Adreno) both modes must be given
        // and equal; vulkano asks it of a depth-only format too. SAMPLE_ZERO
        // is always a supported stencil mode.
        stencil_resolve_mode: resolve_depth.then_some(ResolveMode::SampleZero),
        ..Default::default()
    };
    RenderPass::new(
        Arc::clone(device.device()),
        RenderPassCreateInfo {
            attachments,
            subpasses: vec![subpass],
            ..Default::default()
        },
    )
    .map_err(crate::RenderError::vulkan(
        "create a multisampled world pass",
    ))
}

/// `info` with its fragment stage's specialization constant `id` at `value`.
///
/// # Errors
///
/// A stage that will not specialise.
pub(crate) fn specialised_info(
    info: &GraphicsPipelineCreateInfo,
    id: u32,
    value: i32,
) -> Result<GraphicsPipelineCreateInfo, crate::RenderError> {
    let mut info = info.clone();
    if let Some(stage) = info.stages.get_mut(1) {
        let entry = &stage.entry_point;
        let mut constants = entry.module().specialization_info().clone();
        constants.insert(id, vulkano::shader::SpecializationConstant::I32(value));
        let module = entry
            .module()
            .base_module()
            .specialize(constants)
            .map_err(|error| crate::RenderError::Vulkan {
                context: "specialise a world fragment stage",
                source: error.to_string().into(),
            })?;
        if let Some(specialised) = module.entry_point(entry.info().name.as_str()) {
            stage.entry_point = specialised;
        }
    }
    Ok(info)
}

/// A pipeline and the create info it was built from, so a change of the
/// anti-aliasing row builds it again for the new subpass
/// ([`WorldPipeline::rebuilt`]). Derefs to the pipeline.
#[derive(Debug, Clone)]
pub struct WorldPipeline {
    pipeline: Arc<GraphicsPipeline>,
    info: GraphicsPipelineCreateInfo,
}

impl WorldPipeline {
    /// Builds `info` with its multisample state from its subpass
    /// ([`multisample`]; `alpha_to_coverage_enable` in `info`'s state asks
    /// for coverage), through the device's pipeline cache.
    ///
    /// # Errors
    ///
    /// vulkano's, as `GraphicsPipeline::new`.
    pub fn new(
        device: &Arc<Device>,
        mut info: GraphicsPipelineCreateInfo,
    ) -> Result<Self, Validated<VulkanError>> {
        if let Some(PipelineSubpassType::BeginRenderPass(subpass)) = info.subpass.as_ref() {
            let coverage = info
                .multisample_state
                .as_ref()
                .is_some_and(|state| state.alpha_to_coverage_enable);
            info.multisample_state = Some(multisample(subpass, coverage));
        }
        let pipeline = GraphicsPipeline::new(
            Arc::clone(device),
            crate::pipeline_cache::of(device),
            info.clone(),
        )?;
        Ok(Self { pipeline, info })
    }

    /// The same pipeline for `subpass` (another sample count).
    ///
    /// # Errors
    ///
    /// As [`WorldPipeline::new`].
    pub fn rebuilt(&self, subpass: &Subpass) -> Result<Self, Validated<VulkanError>> {
        let mut info = self.info.clone();
        info.subpass = Some(subpass.clone().into());
        Self::new(self.pipeline.device(), info)
    }

    /// The same pipeline with other `stages`, vertex and fragment, whose
    /// `layout` that is.
    ///
    /// # Errors
    ///
    /// As [`WorldPipeline::new`].
    pub(crate) fn with_stages(
        &self,
        stages: [PipelineShaderStageCreateInfo; 2],
        layout: &Arc<PipelineLayout>,
    ) -> Result<Self, Validated<VulkanError>> {
        let mut info = self.info.clone();
        info.stages = stages.into_iter().collect();
        info.layout = Arc::clone(layout);
        Self::new(self.pipeline.device(), info)
    }

    /// The same pipeline with its fragment stage's
    /// specialization constant `id` at `value` (`surface.glsl`'s
    /// `GAME_SURFACE`).
    ///
    /// # Errors
    ///
    /// As [`WorldPipeline::new`]; a stage that will not specialise.
    pub fn specialised(&self, id: u32, value: i32) -> Result<Self, crate::RenderError> {
        let info = specialised_info(&self.info, id, value)?;
        Self::new(self.pipeline.device(), info).map_err(crate::RenderError::vulkan(
            "build a specialised world pipeline",
        ))
    }

    /// The pipeline.
    #[must_use]
    pub const fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
    }
}

impl std::ops::Deref for WorldPipeline {
    type Target = Arc<GraphicsPipeline>;

    fn deref(&self) -> &Self::Target {
        &self.pipeline
    }
}

#[cfg(test)]
mod tests;

/// On a real device: the world passes build at every count, and the
/// resolve and the FXAA pass each leave an edge pixel between its two
/// colours.
#[cfg(test)]
mod gpu_tests;
