//! One depth texel read back from the frame — the map explorer's double-click
//! camera aid.
//!
//! # What this is, and what it is NOT
//!
//! **An explorer camera aid, not picking.** This reads back what EDEN drew,
//! through Eden's projection, so a developer can double-click the ground and have
//! the camera glide there. Nothing on a gameplay seam may consume it.
//!
//! # The shape: request, then a result a frame or more later
//!
//! A frame's depth exists only on the GPU, and only after the frame's command
//! buffer has run. So [`DepthPick::request`] records a pixel,
//! [`DepthPick::record`] appends a one-texel `copy_image_to_buffer` after the
//! render pass of the next frame, and [`DepthPick::poll`] hands the value back
//! once the host can read the buffer — which vulkano refuses with
//! `AccessConflict` while the GPU still owns it, so polling early is safe and
//! costs nothing. There is no fence and no wait: the window never stalls for a
//! pick.
//!
//! One copy in flight at a time. A request that arrives while one is in flight
//! waits for it; a second request before the first is recorded replaces it,
//! because the user double-clicked somewhere else.
//!
//! # The depth image lives here, not in `scene::DepthAttachment`
//!
//! A readback needs `TRANSFER_SRC` on the image and `store_op: Store` on the
//! render pass. The window's render pass is `compose.rs`'s; this image is the
//! window's depth attachment when [`crate::WindowUi`] has a scene. Same format
//! query ([`RenderDevice::depth_format`]) as `DepthAttachment`, so the render
//! pass's declared format and this image's agree by construction.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{
        AutoCommandBufferBuilder, BufferImageCopy, CopyImageToBufferInfo, PrimaryAutoCommandBuffer,
    },
    format::{Format, FormatFeatures},
    image::{
        Image, ImageAspects, ImageCreateInfo, ImageLayout, ImageSubresourceLayers, ImageType,
        ImageUsage, view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
};

use crate::{device::RenderDevice, error::RenderError};

/// A depth sample for a requested pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthSample {
    /// The pixel it was read at, in framebuffer texels, origin top-left.
    pub pixel: [u32; 2],
    /// The framebuffer extent the frame was drawn at.
    pub extent: [u32; 2],
    /// Normalised depth, `0` at the near plane and `1` at the far plane and
    /// wherever nothing wrote depth (the buffer clears to `1.0`; the sky and
    /// water write none).
    pub depth: f32,
}

/// The window's depth attachment, readable one texel at a time.
#[derive(Debug)]
pub struct DepthPick {
    device: RenderDevice,
    format: Format,
    /// Whether the device can copy out of this format. When it cannot, the
    /// attachment still works and every pick is dropped.
    readable: bool,
    held: Option<([u32; 2], Arc<Image>, Arc<ImageView>)>,
    buffer: Subbuffer<[u8]>,
    pending: Option<[u32; 2]>,
    in_flight: Option<([u32; 2], [u32; 2])>,
}

impl DepthPick {
    /// Chooses the depth format and allocates the 4-byte readback buffer. The
    /// image is allocated at the first [`DepthPick::view_for`].
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthFormat`] if the device supports no depth-only
    /// format, [`RenderError::Vulkan`] if the buffer cannot be allocated.
    pub fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        let format = device.depth_format()?;
        let readable = device
            .device()
            .physical_device()
            .format_properties(format)
            .is_ok_and(|p| {
                p.optimal_tiling_features
                    .contains(FormatFeatures::TRANSFER_SRC)
            });
        let buffer = crate::host_buffer::read_back_of(
            device.memory_allocator(),
            [0u8; 4],
            "allocate the depth pick buffer",
        )?;
        Ok(Self {
            device: device.clone(),
            format,
            readable,
            held: None,
            buffer,
            pending: None,
            in_flight: None,
        })
    }

    /// The format the render pass must declare for its depth attachment.
    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }

    /// A depth view of exactly `extent`, reallocated when the extent changes
    /// — `DepthAttachment::view_for`'s rule, for its reason.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the image or its view cannot be created.
    pub fn view_for(&mut self, extent: [u32; 2]) -> Result<Arc<ImageView>, RenderError> {
        if let Some((held, _, view)) = &self.held
            && *held == extent
        {
            return Ok(Arc::clone(view));
        }
        let mut usage = ImageUsage::DEPTH_STENCIL_ATTACHMENT;
        if self.readable {
            usage |= ImageUsage::TRANSFER_SRC;
        }
        let image = Image::new(
            self.device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: self.format,
                extent: [extent[0], extent[1], 1],
                usage,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the frame depth attachment"))?;
        let view = ImageView::new_default(Arc::clone(&image)).map_err(RenderError::vulkan(
            "create the frame depth attachment view",
        ))?;
        self.held = Some((extent, image, Arc::clone(&view)));
        Ok(view)
    }

    /// Asks for the depth at `pixel` (framebuffer texels, origin top-left) of
    /// the next recorded frame. Replaces a request not yet recorded.
    pub fn request(&mut self, pixel: [u32; 2]) {
        self.pending = Some(pixel);
    }

    /// Whether a request is waiting to be recorded or read back — a caller
    /// that sleeps between frames must keep drawing while this holds.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.pending.is_some() || self.in_flight.is_some()
    }

    /// Appends the one-texel copy for a pending request, **after the render
    /// pass has ended** on `builder`. Nothing is recorded without a request,
    /// while a previous copy is still unread, or on a device that cannot read
    /// this format; a request outside `extent` is dropped.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the copy cannot be recorded.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        self.record_scaled(builder, [extent, extent])
    }

    /// [`DepthPick::record`] for a depth of `world` texels drawn
    /// under a frame of `frame` pixels (`crate::render_scale`): the request
    /// is a frame pixel, the copy reads the world texel under its centre
    /// ([`crate::render_scale::world_pixel`]), and the sample names the
    /// frame pixel and extent, as at one scale.
    ///
    /// # Errors
    ///
    /// As [`DepthPick::record`].
    pub fn record_scaled(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        [extent, world]: [[u32; 2]; 2],
    ) -> Result<(), RenderError> {
        if self.in_flight.is_some() {
            return Ok(());
        }
        let Some(pixel) = self.pending.take() else {
            return Ok(());
        };
        let Some((held, image, _)) = self.held.as_ref() else {
            return Ok(());
        };
        if !self.readable || *held != world || pixel[0] >= extent[0] || pixel[1] >= extent[1] {
            return Ok(());
        }
        let texel = crate::render_scale::world_pixel(pixel, extent, world);
        let region = BufferImageCopy {
            image_subresource: ImageSubresourceLayers {
                aspects: ImageAspects::DEPTH,
                mip_level: 0,
                array_layers: 0..1,
            },
            image_offset: [texel[0], texel[1], 0],
            image_extent: [1, 1, 1],
            ..Default::default()
        };
        let mut info = CopyImageToBufferInfo::image_buffer(Arc::clone(image), self.buffer.clone());
        info.src_image_layout = ImageLayout::TransferSrcOptimal;
        info.regions = [region].into_iter().collect();
        builder
            .copy_image_to_buffer(info)
            .map_err(RenderError::vulkan("record the depth pick copy"))?;
        self.in_flight = Some((pixel, extent));
        Ok(())
    }

    /// The sample for the copy in flight, once the GPU has finished with it;
    /// `None` before then and when nothing is in flight.
    pub fn poll(&mut self) -> Option<DepthSample> {
        let (pixel, extent) = self.in_flight?;
        let bytes: [u8; 4] = {
            let guard = self.buffer.read().ok()?;
            guard.get(..4)?.try_into().ok()?
        };
        self.in_flight = None;
        let depth = decode_depth(self.format, bytes)?;
        Some(DepthSample {
            pixel,
            extent,
            depth,
        })
    }
}

/// One depth texel's bytes as it lands in a buffer, normalised to `0..=1`.
///
/// `None` for a format this does not decode — `RenderDevice::depth_format`
/// only ever picks the three below.
#[must_use]
pub fn decode_depth(format: Format, bytes: [u8; 4]) -> Option<f32> {
    let depth = match format {
        Format::D32_SFLOAT => f32::from_le_bytes(bytes),
        // The upper 8 bits are undefined on a copy; mask them off.
        Format::X8_D24_UNORM_PACK32 => {
            let raw = u32::from_le_bytes(bytes) & 0x00FF_FFFF;
            #[allow(
                clippy::cast_precision_loss,
                reason = "a 24-bit integer is exact in f32"
            )]
            let raw = raw as f32;
            raw / 16_777_215.0
        }
        Format::D16_UNORM => f32::from(u16::from_le_bytes([bytes[0], bytes[1]])) / 65_535.0,
        _ => return None,
    };
    depth.is_finite().then_some(depth)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::float_cmp)]

    use std::sync::Arc;

    use vulkano::{
        command_buffer::{
            AutoCommandBufferBuilder, ClearAttachment, ClearRect, CommandBufferUsage,
            RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
        },
        format::{ClearValue, Format},
        render_pass::{Framebuffer, FramebufferCreateInfo},
        sync::GpuFuture,
    };

    use super::{DepthPick, DepthSample, decode_depth};

    #[test]
    fn each_depth_format_decodes_to_the_unit_range() {
        assert_eq!(
            decode_depth(Format::D32_SFLOAT, 0.25f32.to_le_bytes()),
            Some(0.25)
        );
        // D24: 0xFFFFFF is 1.0 whatever the undefined top byte holds.
        assert_eq!(
            decode_depth(Format::X8_D24_UNORM_PACK32, [0xFF, 0xFF, 0xFF, 0xAB]),
            Some(1.0)
        );
        assert_eq!(
            decode_depth(Format::D16_UNORM, [0xFF, 0xFF, 0x12, 0x34]),
            Some(1.0)
        );
        assert_eq!(decode_depth(Format::D16_UNORM, [0, 0, 9, 9]), Some(0.0));
        assert_eq!(decode_depth(Format::R8G8B8A8_UNORM, [0; 4]), None);
        assert_eq!(
            decode_depth(Format::D32_SFLOAT, f32::NAN.to_le_bytes()),
            None
        );
    }

    /// Clears a real depth attachment to `clear`, then its RIGHT HALF to
    /// `right`, records the pick after the pass, waits, and polls.
    fn clear_and_pick(
        device: &crate::RenderDevice,
        pick: &mut DepthPick,
        extent: [u32; 2],
        depths: [f32; 2],
        pixel: [u32; 2],
    ) -> Option<DepthSample> {
        clear_and_pick_scaled(device, pick, [extent, extent], depths, pixel)
    }

    /// [`clear_and_pick`] with the depth at `world` texels under a frame of
    /// `extent` pixels (`DepthPick::record_scaled`).
    fn clear_and_pick_scaled(
        device: &crate::RenderDevice,
        pick: &mut DepthPick,
        [frame, extent]: [[u32; 2]; 2],
        [clear, right]: [f32; 2],
        pixel: [u32; 2],
    ) -> Option<DepthSample> {
        let render_pass = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                depth: {
                    format: pick.format(),
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                },
            },
            pass: { color: [], depth_stencil: {depth} },
        )
        .expect("a depth-only render pass");
        let view = pick.view_for(extent).expect("the depth view");
        let framebuffer = Framebuffer::new(
            render_pass,
            FramebufferCreateInfo {
                attachments: vec![view],
                ..Default::default()
            },
        )
        .expect("a framebuffer");
        let mut builder = AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a command buffer");
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some(ClearValue::Depth(clear))],
                    ..RenderPassBeginInfo::framebuffer(framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..SubpassBeginInfo::default()
                },
            )
            .expect("begin")
            .clear_attachments(
                [ClearAttachment::Depth(right)].into_iter().collect(),
                [ClearRect {
                    offset: [extent[0] >> 1, 0],
                    extent: [extent[0] >> 1, extent[1]],
                    array_layers: 0..1,
                }]
                .into_iter()
                .collect(),
            )
            .expect("clear the right half")
            .end_render_pass(SubpassEndInfo::default())
            .expect("end");
        pick.request(pixel);
        pick.record_scaled(&mut builder, [frame, extent])
            .expect("record the pick");
        let command_buffer = builder.build().expect("build");
        let future = vulkano::sync::now(Arc::clone(device.device()))
            .then_execute(Arc::clone(device.queue()), command_buffer)
            .expect("submit")
            .then_signal_fence_and_flush()
            .expect("flush");
        future.wait(None).expect("wait");
        drop(future);
        pick.poll()
    }

    /// **The readback reads the frame's depth, at the pixel asked for, at every
    /// render scale**, through ONE `DepthPick`, frame after frame. The
    /// depth is drawn at the world's extent (1x, 1.5x, 2x of a 16 x 8 frame),
    /// its right half nearer; the frame pixels either side of the middle and at
    /// the corners read their own half, and the sample names the frame pixel
    /// and extent. Fails on reading the frame pixel's own texel at a scale (2x:
    /// pixel 15 reads texel 15, the left half), a copy from the wrong texel, a
    /// stale buffer, a copy never recorded, the wrong aspect, or a second
    /// request refused because the first stayed "in flight". A pixel outside
    /// the extent must record nothing.
    #[test]
    fn a_frame_pixel_picks_the_same_depth_at_every_render_scale() {
        use crate::render_scale::RenderScale;
        let Some(device) = crate::gpu_tests::device_or_skip("the scaled depth pick") else {
            return;
        };
        let mut pick = DepthPick::new(&device).expect("a depth pick");
        if !pick.readable {
            eprintln!("SKIPPED -- NOT A PASS: this device cannot copy out of its depth format");
            return;
        }
        let frame = [16, 8];
        let [left, right] = [0.75_f32, 0.25];
        for scale in [RenderScale::Off, RenderScale::X150, RenderScale::X200] {
            let world = scale.world_extent(frame, 4096);
            for (pixel, want) in [
                ([0, 0], left),
                ([7, 3], left),
                ([8, 3], right),
                ([15, 7], right),
            ] {
                let sample =
                    clear_and_pick_scaled(&device, &mut pick, [frame, world], [left, right], pixel)
                        .expect("a sample after the frame completed");
                assert_eq!((sample.pixel, sample.extent), (pixel, frame), "{scale:?}");
                assert!(
                    (sample.depth - want).abs() < 1e-3,
                    "{scale:?} pixel {pixel:?}: wanted {want}, read {}",
                    sample.depth
                );
                assert!(!pick.is_busy());
            }
        }
        assert_eq!(
            clear_and_pick(&device, &mut pick, frame, [0.5, 0.5], [16, 0]),
            None
        );
        assert!(!pick.is_busy(), "an out-of-range request is dropped");
    }
}
