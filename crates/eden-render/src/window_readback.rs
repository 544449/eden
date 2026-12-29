//! One presented window frame read back to the host, for the map viewer's
//! triage capture (`eden-cli`'s `triage` module). A debugging aid only.
//!
//! The swapchain images carry `TRANSFER_SRC` when the surface allows it
//! ([`crate::SwapchainTarget::can_read_back`]). `record` appends the copy
//! after the frame's render pass; vulkano's auto command buffer moves the
//! image back to `PresentSrc` itself before the command buffer ends. The
//! buffer is read after [`crate::SwapchainTarget::present`] has waited on the
//! frame's fence, so no second wait is needed.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{AutoCommandBufferBuilder, CopyImageToBufferInfo, PrimaryAutoCommandBuffer},
    format::Format,
    image::{ImageLayout, view::ImageView},
};

use crate::{device::RenderDevice, error::RenderError};

/// A window frame as straight `R8G8B8A8`, top row first, alpha forced to 255.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    /// Width and height in pixels.
    pub extent: [u32; 2],
    /// `extent[0] * extent[1] * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Records a copy of `view`'s whole image into a new host-visible buffer.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if the buffer cannot be allocated or the copy
/// cannot be recorded.
pub(crate) fn record(
    device: &RenderDevice,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    view: &Arc<ImageView>,
    extent: [u32; 2],
) -> Result<Subbuffer<[u8]>, RenderError> {
    let bytes = u64::from(extent[0])
        .saturating_mul(u64::from(extent[1]))
        .saturating_mul(4);
    let buffer = crate::host_buffer::read_back::<u8>(
        device.memory_allocator(),
        bytes,
        "allocate the window readback buffer",
    )?;
    let mut info = CopyImageToBufferInfo::image_buffer(Arc::clone(view.image()), buffer.clone());
    info.src_image_layout = ImageLayout::TransferSrcOptimal;
    builder
        .copy_image_to_buffer(info)
        .map_err(RenderError::vulkan("record the window readback copy"))?;
    Ok(buffer)
}

/// Reads a finished copy. `None` while the GPU still owns the buffer, or for
/// a format [`to_rgba8`] does not convert.
pub(crate) fn read(
    buffer: &Subbuffer<[u8]>,
    format: Format,
    extent: [u32; 2],
) -> Option<Screenshot> {
    let bytes = buffer.read().ok()?.to_vec();
    Some(Screenshot {
        extent,
        rgba: to_rgba8(format, bytes)?,
    })
}

/// A swapchain image's texels as straight `R8G8B8A8` with alpha 255 — the
/// present ignores alpha, so an image viewer should too. `None` for a format
/// other than the two `swapchain::ACCEPTED_FORMATS`.
#[must_use]
pub fn to_rgba8(format: Format, mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let swap_red_blue = match format {
        Format::B8G8R8A8_UNORM => true,
        Format::R8G8B8A8_UNORM => false,
        _ => return None,
    };
    for texel in bytes.as_chunks_mut::<4>().0 {
        if swap_red_blue {
            texel.swap(0, 2);
        }
        if let Some(alpha) = texel.get_mut(3) {
            *alpha = u8::MAX;
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use vulkano::format::Format;

    use super::to_rgba8;

    #[test]
    fn a_bgra_frame_reads_back_as_opaque_rgba() {
        assert_eq!(
            to_rgba8(Format::B8G8R8A8_UNORM, vec![1, 2, 3, 0, 5, 6, 7, 9]),
            Some(vec![3, 2, 1, 255, 7, 6, 5, 255])
        );
        assert_eq!(
            to_rgba8(Format::R8G8B8A8_UNORM, vec![1, 2, 3, 0]),
            Some(vec![1, 2, 3, 255])
        );
        assert_eq!(to_rgba8(Format::R16G16B16A16_SFLOAT, vec![0; 8]), None);
    }
}
