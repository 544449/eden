//! OURS, beyond the client: a cleared slot's scene drawn
//! **off the UI pass**, so it can take the world's MSAA and render scale.
//!
//! A mechanism-A slot draws inside the one-sample UI pass, at the window's
//! pixels. A slot with a colour clear (the pregame world: character select
//! and create, which fill their rect) can instead render into its own target
//! — `samples` colour and depth resolved to one sample, at the slot's size
//! times the render scale — before the UI pass, and the UI pass draws that
//! image at the slot's place in the paint order, opaque (the slot's clear
//! made it opaque), linear-filtered down to the window's pixels. A slot
//! without a clear (a paper doll over a panel) stays in the UI pass: a
//! target's alpha is not coverage (module docs, mechanism B).

use std::sync::Arc;

use vulkano::{
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, SampleCount, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use crate::{
    antialias::SampleOps, device::RenderDevice, error::RenderError, offscreen::OFFSCREEN_FORMAT,
    ui::UiTextureId, untracked::SampleResolve,
};

/// A slot set offscreen ([`super::UiViewports::set_slot_offscreen`]).
#[derive(Debug)]
pub(super) struct Offscreen {
    /// The id the UI pass samples the target under.
    pub(super) texture: UiTextureId,
    /// `None` while the switches ask for one sample at 100 %.
    pub(super) target: Option<SlotTarget>,
    /// The slot's scene draws in `target`'s subpass (false: the UI pass's).
    pub(super) on_target: bool,
    /// This frame's `prepare_slots` drew it.
    pub(super) drawn: bool,
}

impl Offscreen {
    pub(super) const fn new(texture: UiTextureId) -> Self {
        Self {
            texture,
            target: None,
            on_target: false,
            drawn: false,
        }
    }
}

/// One slot's target: its size and samples, the pass it draws in, and the
/// one-sample image the UI pass samples.
#[derive(Debug)]
pub(super) struct SlotTarget {
    pub(super) extent: [u32; 2],
    pub(super) samples: SampleCount,
    pub(super) subpass: Subpass,
    pub(super) framebuffer: Arc<Framebuffer>,
    /// The samples into `resolved`, recorded after the pass; `None` at one
    /// sample, which draws into `resolved` itself.
    pub(super) resolve: Option<SampleResolve>,
    pub(super) resolved: Arc<ImageView>,
    /// The UI pass samples `resolved` (false for a new target).
    pub(super) bound: bool,
}

/// An image of `extent` at `samples` for `usage`.
fn image(
    device: &RenderDevice,
    (format, extent, samples): (vulkano::format::Format, [u32; 2], SampleCount),
    usage: ImageUsage,
    what: &'static str,
) -> Result<Arc<ImageView>, RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format,
            extent: [extent[0], extent[1], 1],
            samples,
            usage,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan(what))?;
    ImageView::new_default(image).map_err(RenderError::vulkan(what))
}

impl SlotTarget {
    /// A target of `extent` texels at `samples`: colour and depth cleared,
    /// the colour resolved after the pass (at one sample, stored as it is).
    /// The pass itself resolves nothing, as the world's: the scene's pipelines
    /// draw in the water's reflection too, whose passes have that shape.
    /// `old`'s render pass is kept when it has the same samples (a resized
    /// slot), so the scene's pipelines stay valid.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or a pass the device refuses.
    pub(super) fn new(
        device: &RenderDevice,
        extent: [u32; 2],
        samples: SampleCount,
        old: Option<&Self>,
    ) -> Result<Self, RenderError> {
        let depth_format = crate::scene::DepthAttachment::new(device)?.format();
        // Written by the samples' resolve by a copy, too.
        let usage = ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST;
        let resolved = image(
            device,
            (OFFSCREEN_FORMAT, extent, SampleCount::Sample1),
            usage,
            "allocate a pregame slot image",
        )?;
        let kept = old
            .filter(|t| t.samples == samples)
            .map(|t| Arc::clone(t.subpass.render_pass()));
        let (render_pass, attachments, resolve) = if samples == SampleCount::Sample1 {
            // One sample (a render scale alone): no resolve.
            let pass = match kept {
                Some(pass) => pass,
                None => one_sample_pass(device, depth_format)?,
            };
            let depth = image(
                device,
                (depth_format, extent, SampleCount::Sample1),
                ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                "allocate a pregame slot depth",
            )?;
            (pass, vec![Arc::clone(&resolved), depth], None)
        } else {
            let of = |ops, resolve| {
                let formats = (OFFSCREEN_FORMAT, depth_format);
                crate::antialias::resolving_pass(device, formats, samples, ops, resolve)
            };
            let pass = match kept {
                Some(pass) => pass,
                None => of(SampleOps::Kept, None)?,
            };
            let colour = image(
                device,
                (OFFSCREEN_FORMAT, extent, samples),
                ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
                "allocate a pregame slot's samples",
            )?;
            let depth = image(
                device,
                (depth_format, extent, samples),
                ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                "allocate a pregame slot's depth samples",
            )?;
            let resolve = SampleResolve::new(
                &of(SampleOps::Resumed, Some(false))?,
                [&colour, &depth],
                &resolved,
                None,
            )?;
            (pass, vec![colour, depth], Some(resolve))
        };
        let framebuffer = Framebuffer::new(
            Arc::clone(&render_pass),
            FramebufferCreateInfo {
                attachments,
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create a pregame slot framebuffer"))?;
        let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
            context: "take a pregame slot subpass",
            source: "the render pass has no subpass 0".into(),
        })?;
        Ok(Self {
            extent,
            samples,
            subpass,
            framebuffer,
            resolve,
            resolved,
            bound: false,
        })
    }
}

/// The one-sample slot pass (a render scale alone): colour cleared and
/// stored, depth cleared and dropped.
fn one_sample_pass(
    device: &RenderDevice,
    depth_format: vulkano::format::Format,
) -> Result<Arc<RenderPass>, RenderError> {
    vulkano::single_pass_renderpass!(
        Arc::clone(device.device()),
        attachments: {
            color: {
                format: OFFSCREEN_FORMAT,
                samples: 1,
                load_op: Clear,
                store_op: Store,
            },
            depth: {
                format: depth_format,
                samples: 1,
                load_op: Clear,
                store_op: DontCare,
            },
        },
        pass: { color: [color], depth_stencil: {depth} },
    )
    .map_err(RenderError::vulkan("create a pregame slot pass"))
}
