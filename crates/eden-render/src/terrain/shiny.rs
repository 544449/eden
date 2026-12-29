//! Terrain shiny on the GPU: the terrain set's bindings
//! 8-11 (`terrain.vert` / `terrain.frag`), the client's additive cube-map pass
//! folded into the terrain draw.
//!
//! * 8: [`ShinyBlock`], the height, strength, scale and normal scale, and the
//!   arm;
//! * 9: every cube the chunks name, six faces each, as one 2-D array (the
//!   shader picks the face as a cube sampler would; no cube-array feature);
//! * 10: the bump plate (repeat), or the client's solid-texture
//!   flat normal `(0, 0, 1)`;
//! * 11: per chunk (lightmap slice order), its cube or `-1`.
//!
//! Eden-original plumbing; the arithmetic is the shader's.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage, CopyBufferToImageInfo},
    descriptor_set::WriteDescriptorSet,
    format::Format,
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
        view::{ImageView, ImageViewCreateInfo, ImageViewType},
    },
    memory::allocator::AllocationCreateInfo,
    sync::GpuFuture as _,
};

use crate::submit::Submit as _;
use crate::{device::RenderDevice, error::RenderError};

/// `terrain.frag`'s `SHINY_BLOCK_BINDING` .. `SHINY_CHUNKS_BINDING`.
pub(crate) const SHINY_BLOCK_BINDING: u32 = 8;
const SHINY_CUBES_BINDING: u32 = 9;
const SHINY_BUMP_BINDING: u32 = 10;
const SHINY_CHUNKS_BINDING: u32 = 11;

/// Faces per cube.
const FACES: usize = 6;

/// A solid texture of `0xff0000ff`: blue 0xff, so RGBA (0, 0, 255).
const FLAT_NORMAL: [u8; 4] = [0, 0, 255, 255];

/// The client's texture quality at which the shiny material takes the bump
/// program pair (the hi-res one: `quality >= 3`). Eden is the high-quality
/// client (quality 3).
const SHINY_QUALITY_BUMP: bool = true;

/// Set 0 binding 8.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct ShinyBlock {
    /// `x = -1 / (2 height)`, `y = strength`, `z = 1 / scale`, `w = nscale`.
    pub shiny: [f32; 4],
    /// `x` armed, `y` the bump program pair, `z` a bump plate bound.
    pub opt: [f32; 4],
}

/// A map's shiny pass as the renderer takes it.
#[derive(Debug, Clone, Default)]
pub struct TerrainShinyDesc {
    /// [`ShinyBlock::shiny`].
    pub params: [f32; 4],
    /// The bump plate, `(width, height, RGBA8)`.
    pub bump: Option<(u32, u32, Vec<u8>)>,
    /// Each cube's side and six `R8G8B8A8` faces (+X, -X, +Y, -Y, +Z, -Z).
    pub cubes: Vec<(u32, Vec<Vec<u8>>)>,
    /// Per chunk (lightmap slice order), its index in `cubes`, or `-1`.
    pub chunk_cube: Vec<i32>,
}

/// The four bindings.
#[derive(Debug, Clone)]
pub(crate) struct ShinyBindings {
    block: Subbuffer<ShinyBlock>,
    cubes: Arc<ImageView>,
    cube_sampler: Arc<Sampler>,
    bump: Arc<ImageView>,
    bump_sampler: Arc<Sampler>,
    chunks: Subbuffer<[i32]>,
}

impl ShinyBindings {
    /// No shiny pass: unarmed, a 1x1 black cube, the flat normal, no chunk.
    pub(crate) fn placeholder(device: &RenderDevice) -> Result<Self, RenderError> {
        Self::upload(device, &TerrainShinyDesc::default())
    }

    /// `desc` on the GPU; an empty `cubes` is unarmed.
    pub(crate) fn upload(
        device: &RenderDevice,
        desc: &TerrainShinyDesc,
    ) -> Result<Self, RenderError> {
        let armed = !desc.cubes.is_empty();
        let side = desc.cubes.first().map_or(1, |(side, _)| (*side).max(1));
        let mut faces: Vec<u8> = Vec::new();
        let texels = usize::try_from(side).unwrap_or(1).pow(2).saturating_mul(4);
        let mut layers = 0_u32;
        for (cube_side, cube) in &desc.cubes {
            // One extent per array: a cube of another side is not drawn.
            for face in cube.iter().take(FACES) {
                if *cube_side == side && face.len() == texels {
                    faces.extend_from_slice(face);
                } else {
                    faces.extend(std::iter::repeat_n(0_u8, texels));
                }
                layers = layers.saturating_add(1);
            }
        }
        if layers == 0 {
            faces = vec![0; texels];
            layers = 1;
        }
        let cubes = upload_array(device, side, layers, &faces)?;
        let plate = desc.bump.clone().filter(|(w, h, px)| {
            *w > 0 && *h > 0 && crate::texture::check_rgba8_len(*w, *h, px).is_ok()
        });
        let bump_bound = plate.is_some();
        let (bump_w, bump_h, bump_texels) = plate.unwrap_or((1, 1, FLAT_NORMAL.to_vec()));
        let bump = upload_2d(device, bump_w, bump_h, &bump_texels)?;
        let block = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            ShinyBlock {
                shiny: desc.params,
                opt: [
                    if armed { 1.0 } else { 0.0 },
                    if SHINY_QUALITY_BUMP { 1.0 } else { 0.0 },
                    if bump_bound { 1.0 } else { 0.0 },
                    0.0,
                ],
            },
            "allocate the terrain shiny block",
        )?;
        let chunk_cube = if desc.chunk_cube.is_empty() {
            vec![-1]
        } else {
            desc.chunk_cube.clone()
        };
        let chunks = crate::host_buffer::written(
            device.memory_allocator(),
            BufferUsage::STORAGE_BUFFER,
            chunk_cube,
            "allocate the terrain shiny chunk table",
        )?;
        let sampler = |address: SamplerAddressMode| {
            Sampler::new(
                Arc::clone(device.device()),
                SamplerCreateInfo {
                    mag_filter: Filter::Linear,
                    min_filter: Filter::Linear,
                    mipmap_mode: SamplerMipmapMode::Nearest,
                    address_mode: [address; 3],
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create a terrain shiny sampler"))
        };
        Ok(Self {
            block,
            cubes,
            cube_sampler: sampler(SamplerAddressMode::ClampToEdge)?,
            bump,
            bump_sampler: sampler(SamplerAddressMode::Repeat)?,
            chunks,
        })
    }

    /// The four writes.
    pub(crate) fn writes(&self) -> [WriteDescriptorSet; 4] {
        [
            WriteDescriptorSet::buffer(SHINY_BLOCK_BINDING, self.block.clone()),
            WriteDescriptorSet::image_view_sampler(
                SHINY_CUBES_BINDING,
                Arc::clone(&self.cubes),
                Arc::clone(&self.cube_sampler),
            ),
            WriteDescriptorSet::image_view_sampler(
                SHINY_BUMP_BINDING,
                Arc::clone(&self.bump),
                Arc::clone(&self.bump_sampler),
            ),
            WriteDescriptorSet::buffer(SHINY_CHUNKS_BINDING, self.chunks.clone()),
        ]
    }
}

/// `layers` `side x side` RGBA8 layers as a 2-D array view; `side` 0 is an
/// error.
fn upload_array(
    device: &RenderDevice,
    side: u32,
    layers: u32,
    texels: &[u8],
) -> Result<Arc<ImageView>, RenderError> {
    upload_image(
        device,
        [side, side],
        layers,
        texels,
        ImageViewType::Dim2dArray,
    )
}

/// `layers` RGBA8 layers of `extent` as a 2-D array view (the footprints'
/// style array).
pub(crate) fn upload_array_extent(
    device: &RenderDevice,
    extent: [u32; 2],
    layers: u32,
    texels: &[u8],
) -> Result<Arc<ImageView>, RenderError> {
    upload_image(device, extent, layers, texels, ImageViewType::Dim2dArray)
}

/// One RGBA8 image as a 2-D view.
pub(crate) fn upload_2d(
    device: &RenderDevice,
    width: u32,
    height: u32,
    texels: &[u8],
) -> Result<Arc<ImageView>, RenderError> {
    upload_image(device, [width, height], 1, texels, ImageViewType::Dim2d)
}

/// Uploads `layers` layers of `extent` RGBA8 and waits.
fn upload_image(
    device: &RenderDevice,
    [width, height]: [u32; 2],
    layers: u32,
    texels: &[u8],
    view_type: ImageViewType,
) -> Result<Arc<ImageView>, RenderError> {
    let expected = usize::try_from(
        u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4)
            .saturating_mul(u64::from(layers)),
    )
    .unwrap_or(usize::MAX);
    if width == 0 || height == 0 || layers == 0 || texels.len() != expected {
        return Err(RenderError::TextureSizeMismatch {
            width,
            height,
            expected,
            actual: texels.len(),
        });
    }
    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        texels.iter().copied(),
        "allocate the terrain shiny staging buffer",
    )?;
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent: [width, height, 1],
            array_layers: layers,
            mip_levels: 1,
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate a terrain shiny image"))?;
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .map_err(RenderError::vulkan("begin the terrain shiny upload"))?;
    builder
        .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
            staging,
            Arc::clone(&image),
        ))
        .map_err(RenderError::vulkan("record the terrain shiny upload"))?;
    let command_buffer = builder
        .build()
        .map_err(RenderError::vulkan("build the terrain shiny upload"))?;
    // The frame gate's queued host writes first.
    device.frame_gate().apply()?;
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), command_buffer)
        .map_err(RenderError::vulkan("submit the terrain shiny upload"))?
        .finished("finish the terrain shiny upload")?;
    ImageView::new(
        Arc::clone(&image),
        ImageViewCreateInfo {
            view_type,
            ..ImageViewCreateInfo::from_image(&image)
        },
    )
    .map_err(RenderError::vulkan("create a terrain shiny view"))
}
