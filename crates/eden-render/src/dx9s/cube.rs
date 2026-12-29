//! Cube textures for translated programs' `dcl_cube` samplers: a model layer
//! the client loads as a cube (the model's texture load: the `0x80` texture
//! flag selects a cube load) from a six-face
//! `DDS ` cube map (`eden_assets::material::dx9s::dds::decode_cube_level0`).
//!
//! A file that is not a six-face `DDS ` cube fails the client's load, which
//! then holds a 4x4 `DXT1` cube of one block `FF FF FF FF FF FF FF FF` (a
//! client constant): equal endpoints, every index 3 — transparent black.
//! [`placeholder_faces`] is that cube decoded.
//!
//! One level per face (Eden-original: the program samples the cube by
//! direction; a mip chain is not built).

use std::sync::Arc;

use vulkano::{
    command_buffer::CopyBufferToImageInfo,
    format::Format,
    image::{
        Image, ImageCreateFlags, ImageCreateInfo, ImageType, ImageUsage,
        view::{ImageView, ImageViewCreateInfo, ImageViewType},
    },
    memory::allocator::AllocationCreateInfo,
};

use crate::{device::RenderDevice, error::RenderError};

/// A cube map's faces.
pub const FACES: usize = 6;

/// The client's failed-load cube side (`4 x 4`).
pub const PLACEHOLDER_SIDE: u32 = 4;

/// An uploaded cube texture, by upload order in its [`super::draw::Dx9sPass`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CubeId(pub(crate) usize);

/// The client's failed-load cube, decoded: six `4 x 4` faces of transparent
/// black (`R8G8B8A8`).
#[must_use]
pub fn placeholder_faces() -> Vec<Vec<u8>> {
    let texels = usize::try_from(PLACEHOLDER_SIDE * PLACEHOLDER_SIDE * 4).unwrap_or(0);
    vec![vec![0_u8; texels]; FACES]
}

/// Uploads six `width x height` `R8G8B8A8` faces (+X, -X, +Y, -Y, +Z, -Z) as
/// a sampled cube image and waits for the copy.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] when a face's length is not the
/// extent's, [`RenderError::Vulkan`] for an allocation, recording or submit
/// failure.
pub(crate) fn upload(
    device: &RenderDevice,
    width: u32,
    height: u32,
    faces: &[Vec<u8>],
) -> Result<Arc<ImageView>, RenderError> {
    if faces.len() != FACES {
        return Err(RenderError::Vulkan {
            context: "upload a cube texture",
            source: format!("{} faces, not {FACES}", faces.len()).into(),
        });
    }
    for face in faces {
        crate::texture::check_rgba8_len(width, height, face)?;
    }
    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        faces.concat(),
        "allocate the cube staging buffer",
    )?;
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            flags: ImageCreateFlags::CUBE_COMPATIBLE,
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent: [width, height, 1],
            array_layers: u32::try_from(FACES).unwrap_or(1),
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the cube image"))?;
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the cube upload"),
        |builder| {
            builder
                .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
                    staging,
                    Arc::clone(&image),
                ))
                .map_err(RenderError::vulkan("record the cube upload"))?;
            Ok(())
        },
    )?;
    let info = ImageViewCreateInfo {
        view_type: ImageViewType::Cube,
        ..ImageViewCreateInfo::from_image(&image)
    };
    ImageView::new(image, info).map_err(RenderError::vulkan("create the cube view"))
}
