//! [`DepthAttachment`]: the window's depth image, reallocated when the extent
//! changes.

use std::sync::Arc;

use vulkano::{
    format::Format,
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, view::ImageView},
    memory::allocator::AllocationCreateInfo,
};

use crate::{device::RenderDevice, error::RenderError};

/// A depth image sized to the framebuffer, reallocated when that size changes.
///
/// # Why the extent is checked at *use* and not at resize
///
/// The obvious shape is a `resize` method beside
/// [`SwapchainTarget::recreate`](crate::SwapchainTarget::recreate), and it has
/// a failure mode this one cannot have: a path that recreates the swapchain
/// without also calling it leaves a stale depth image bound, and the result is
/// a frame rendered against the wrong rectangle rather than a crash. The
/// swapchain reports its own extent, so [`DepthAttachment::view_for`] takes
/// that number at the moment the framebuffer is built and compares. There is
/// no second call site to forget.
#[derive(Debug)]
pub struct DepthAttachment {
    device: RenderDevice,
    format: Format,
    /// The extent the held view was allocated at, and the view. `None` before
    /// the first frame.
    held: Option<([u32; 2], Arc<ImageView>)>,
}

impl DepthAttachment {
    /// Chooses a depth format for `device`. No image is allocated yet: the
    /// first extent is not known until a swapchain exists.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthFormat`] if the device supports no depth-only
    /// format.
    pub fn new(device: &RenderDevice) -> Result<Self, RenderError> {
        Ok(Self {
            device: device.clone(),
            format: device.depth_format()?,
            held: None,
        })
    }

    /// The format the render pass must declare for its depth attachment.
    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }

    /// A depth view of exactly `extent`, allocating one if the held view is
    /// missing or was made for a different size.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the image or its view cannot be created.
    pub fn view_for(&mut self, extent: [u32; 2]) -> Result<Arc<ImageView>, RenderError> {
        if let Some((held, view)) = &self.held
            && *held == extent
        {
            return Ok(Arc::clone(view));
        }

        let image = Image::new(
            self.device.memory_allocator(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: self.format,
                extent: [extent[0], extent[1], 1],
                usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(RenderError::vulkan("allocate the frame depth attachment"))?;

        let view = ImageView::new_default(image).map_err(RenderError::vulkan(
            "create the frame depth attachment view",
        ))?;

        self.held = Some((extent, Arc::clone(&view)));
        Ok(view)
    }
}
