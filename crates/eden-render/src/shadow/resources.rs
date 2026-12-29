//! The shadow map's device resources: its depth format, image, clear,
//! compare sampler and uniform.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::ClearDepthStencilImageInfo,
    format::{Format, FormatFeatures},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{BorderColor, Filter, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::{ImageView, ImageViewCreateInfo, ImageViewType},
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::graphics::depth_stencil::CompareOp,
};

use super::uniform::ShadowUniform;
use crate::{device::RenderDevice, error::RenderError};

/// The shadow map's depth format and whether it filters linearly: the first of
/// `D32_SFLOAT`, `D16_UNORM` that is a sampleable depth attachment.
pub(super) fn shadow_format(device: &RenderDevice) -> Result<(Format, bool), RenderError> {
    let physical = device.device().physical_device();
    for format in [Format::D32_SFLOAT, Format::D16_UNORM] {
        if let Ok(properties) = physical.format_properties(format) {
            let features = properties.optimal_tiling_features;
            if features.contains(FormatFeatures::DEPTH_STENCIL_ATTACHMENT)
                && features.contains(FormatFeatures::SAMPLED_IMAGE)
            {
                let linear = features.contains(FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR);
                return Ok((format, linear));
            }
        }
    }
    Err(RenderError::NoDepthFormat {
        device: physical.properties().device_name.clone(),
    })
}

/// Vulkan's constant depth-bias unit on `D16_UNORM`: `2^-16` of the range.
const D16_BIAS_UNIT_EXP: i32 = -16;
/// ... and the largest on `D32_SFLOAT`: `2^(e-23)` with `e = -1` for depths
/// in `[0.5, 1)`, so `2^-24`.
const D32_BIAS_UNIT_EXP_MAX: i32 = -24;

/// The caster's `depthBiasConstantFactor` on `format`, for a
/// `depth_bias` tuned on a float map. The same 300 would push a D16 caster
/// `2^(-16 - -24)` = 256x as far: ~50-70 world units over the fitted box's
/// depth range, wide enough to detach every prop's shadow from its base.
/// Scaled by the two units' ratio, D16 keeps D32's largest offset. The slope
/// term is format-independent.
pub(super) fn caster_constant_bias(format: Format, depth_bias: f32) -> f32 {
    if format == Format::D16_UNORM {
        depth_bias * 2.0_f32.powi(D32_BIAS_UNIT_EXP_MAX - D16_BIAS_UNIT_EXP)
    } else {
        depth_bias
    }
}

/// The shadow map: `layers` depth layers of `side²` (one per cascade),
/// copyable out when `readback` (the occlusion map).
/// Returns the whole image as a 2D-array view, what the receivers sample
/// (`sampler2DArrayShadow`), and each layer as a 2D view, what a cascade's pass renders
/// into and a single-map reader samples (not a 2x2
/// atlas copied into a second array every frame).
pub(super) fn depth_layers(
    device: &RenderDevice,
    format: Format,
    (side, layers): (u32, u32),
    readback: bool,
) -> Result<(Arc<ImageView>, Vec<Arc<ImageView>>), RenderError> {
    let layers = layers.max(1);
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format,
            extent: [side, side, 1],
            array_layers: layers,
            // The occlusion map is copied out for the CPU.
            usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT
                | ImageUsage::SAMPLED
                | ImageUsage::TRANSFER_DST
                | if readback {
                    ImageUsage::TRANSFER_SRC
                } else {
                    ImageUsage::empty()
                },
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the shadow map"))?;
    let array = ImageView::new(
        Arc::clone(&image),
        ImageViewCreateInfo {
            view_type: ImageViewType::Dim2dArray,
            ..ImageViewCreateInfo::from_image(&image)
        },
    )
    .map_err(RenderError::vulkan("create the shadow map view"))?;
    let each = (0..layers)
        .map(|layer| {
            let mut info = ImageViewCreateInfo::from_image(&image);
            info.view_type = ImageViewType::Dim2d;
            info.subresource_range.array_layers = layer..layer.saturating_add(1);
            ImageView::new(Arc::clone(&image), info)
                .map_err(RenderError::vulkan("create a shadow map layer view"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((array, each))
}

/// The prepass normal target's format: a world normal `* 0.5 + 0.5`
/// and coverage, as `prepass_nrm.frag` writes it.
pub(super) const NORMAL_FORMAT: Format = Format::R8G8B8A8_UNORM;

/// The prepass normal target, `side²`.
pub(super) fn normal_image(
    device: &RenderDevice,
    side: u32,
) -> Result<Arc<ImageView>, RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: NORMAL_FORMAT,
            extent: [side, side, 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the prepass normal target"))?;
    ImageView::new_default(image).map_err(RenderError::vulkan("create the prepass normal view"))
}

/// Clears a never-rendered map to 1.0 (far), so binding it is defined.
pub(super) fn clear_once(device: &RenderDevice, view: &Arc<ImageView>) -> Result<(), RenderError> {
    clear_depth(device, view, 1.0)
}

/// `view`'s image cleared to `depth`, waited on.
pub(super) fn clear_depth(
    device: &RenderDevice,
    view: &Arc<ImageView>,
    depth: f32,
) -> Result<(), RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the shadow clear"),
        |builder| {
            builder
                .clear_depth_stencil_image(ClearDepthStencilImageInfo {
                    clear_value: vulkano::format::ClearDepthStencilValue { depth, stencil: 0 },
                    ..ClearDepthStencilImageInfo::image(Arc::clone(view.image()))
                })
                .map_err(RenderError::vulkan("record the shadow clear"))?;
            Ok(())
        },
    )
}

/// `LESS_OR_EQUAL` compare, border white (outside = lit), linear when the
/// format filters (`COMPARISON_MIN_MAG_LINEAR_MIP_POINT`).
pub(super) fn compare_sampler(
    device: &RenderDevice,
    linear: bool,
) -> Result<Arc<Sampler>, RenderError> {
    let filter = if linear {
        Filter::Linear
    } else {
        Filter::Nearest
    };
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: filter,
            min_filter: filter,
            address_mode: [SamplerAddressMode::ClampToBorder; 3],
            border_color: BorderColor::FloatOpaqueWhite,
            compare: Some(CompareOp::LessOrEqual),
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the shadow sampler"))
}

pub(super) fn uniform_buffer(
    device: &RenderDevice,
    value: &ShadowUniform,
) -> Result<Subbuffer<ShadowUniform>, RenderError> {
    crate::host_buffer::written_one(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        *value,
        "allocate the shadow uniform",
    )
}

pub(crate) fn extent_f32(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

/// A host-written uniform buffer holding `value`.
pub(super) fn host_uniform<T: vulkano::buffer::BufferContents>(
    device: &RenderDevice,
    value: T,
) -> Result<Subbuffer<T>, RenderError> {
    crate::host_buffer::written_one(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        value,
        "allocate a uniform",
    )
}

/// Nearest, clamped, no compare: the mask (and its placeholder).
pub(super) fn plain_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Nearest,
            min_filter: Filter::Nearest,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the contact sampler"))
}
