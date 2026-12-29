//! Uploading RGBA8 texels to a sampled image.
//!
//! Shared by the offscreen quad and the UI pass, which is the whole reason it
//! is a module rather than a private helper on either.
//!
//! This is deliberately **not** `to_vk_format` against the neutral `Texture`.
//! That is a separate crate boundary; what is here is the narrow case both
//! passes need -- straight, uncompressed, premultiplied `R8G8B8A8_UNORM`,
//! staged through a host-visible buffer.
//!
//! # Why `UNORM` and not `SRGB`
//!
//! The UI pass writes `epaint`'s colours through unchanged, and the offscreen
//! test asserts on exact byte values. An `_SRGB` image would apply an
//! electro-optical transfer function on sample and again on store, so the bytes
//! read back would not be the bytes written and the assertion would encode a
//! gamma curve rather than a render. Every render target in this crate is
//! therefore a non-sRGB `UNORM` format, and [`crate::swapchain`] selects one.
//!
//! **That argument is about the UI pass and the offscreen quad, and it does
//! NOT reach the 3D mesh atlas.** It plainly does not apply to a 3D albedo
//! texture, so it is no permission to switch that to `_SRGB`. The mesh
//! atlas's reason is a separate one and it is the client's:
//!
//! **The client applies no transfer function anywhere in its shading, so neither does
//! Eden.** It multiplies **sRGB-encoded texels by its light values in encoded space**
//! and writes the product out unconverted. Its gamma slider is a display ramp and
//! changes no arithmetic.
//!
//! **This is a behaviour-compatibility rule, not a claim that it is
//! physically right.** Sampling `_SRGB`, lighting in linear and encoding on
//! output is correct for a renderer that is not imitating a 2005 title, and it
//! is what a reader arrives with. Measured on this crate, it moves
//! a mid-grey texel under a half-strength light from **64 to 92** and lifts the
//! whole frame with it. The contract is asserted
//! by
//! `mesh_picture_tests::texels::a_texel_reaches_the_frame_with_no_transfer_function_applied`,
//! which carries the full sweep; this paragraph deliberately does not restate
//! it, so the two cannot drift.
//!
//! # Mip chains are GENERATED here, not carried across the seam
//!
//! Two sources of mip data exist and they are not equivalent, because two
//! different kinds of image arrive through one call. **Environment base
//! textures** are whole ATEX images uploaded one for one, and the ATEX carries
//! The publisher's own chain — six to ten levels, measured. **Character atlases** are composites
//! that `eden_assets::composite` blits together, and *a composite's mips are
//! not its sources' mips*: filling atlas level *N* would mean re-running the
//! blit plan at half scale, with every rect halving exactly, on a layout that
//! already tracks a clipped case.
//!
//! **Eden generates the chain on the device from the level-0 texels it already
//! receives**, with successive halving `vkCmdBlitImage`s. The reasons, in the
//! order they decided it:
//!
//! * **It is one mechanism for both kinds.** The composite half has no authored
//!   chain to carry, so passing the authored chain across the seam would still
//!   leave generation to write — two mechanisms where one suffices.
//! * **The seam does not move.** `upload_atlas` stays three scalars and a
//!   slice, and the seam set stays at `TextureDesc`, `TextureFormat`
//!   and `MeshDesc`. Carrying levels would grow it, which is a seam
//!   decision and not this module's.
//! * **It is not a fork in the road.** Whichever source the levels come from,
//!   the image needs `mip_levels` above 1 and the sampler needs a LOD range;
//!   that machinery is what is built here. A later change that fills levels
//!   `1..` from the ATEX instead of from a blit replaces the *filling* and
//!   nothing else.
//!
//! What is given up is stated rather than argued away: for an environment
//! texture the generated chain is a box filter over the decoded level 0, not
//! the publisher's own downsample, so it can differ from what the retail client
//! samples. That difference is unmeasured.
//!
//! **Block textures differ.** A `DXTn` world texture reaches [`upload_blocks`]
//! as its own blocks and **its file's own levels** (`BC1`/`BC2`/`BC3`, nothing
//! generated: a block format is no blit destination). The RGBA8 path and its
//! generated chain remain for composites, the UI, `DXTL`/uncompressed `DDS`
//! sources, a device without `textureCompressionBC`
//! ([`RenderDevice::supports_bc_textures`]), and a block texture whose file
//! carries fewer levels than the full chain (the client's chain is full;
//! Eden's 2:1 chain stands in).
//!
//! # A device may refuse to blit, and it degrades rather than fails
//!
//! Generation needs `BLIT_SRC`, `BLIT_DST` and `SAMPLED_IMAGE_FILTER_LINEAR` on
//! `R8G8B8A8_UNORM` with optimal tiling.
//! [`RenderDevice::can_generate_rgba8_mipmaps`] asks the device rather than
//! assuming a desktop GPU, and a device that says no gets **single-level images
//! and one `WARN`** — not an error. Refusing to draw at all because the GPU
//! cannot improve a texture's minification would turn a quality gain into a
//! hard regression on exactly the constrained devices `crate::capability`
//! exists to keep Eden running on.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{
        AutoCommandBufferBuilder, BlitImageInfo, BufferImageCopy, CopyBufferToImageInfo, ImageBlit,
        PrimaryAutoCommandBuffer,
    },
    format::Format,
    image::{
        Image, ImageCreateInfo, ImageSubresourceLayers, ImageType, ImageUsage, max_mip_levels,
        mip_level_extent,
        sampler::{Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
};

use crate::{device::RenderDevice, error::RenderError};

/// Bytes per texel of `R8G8B8A8_UNORM`.
pub(crate) const RGBA8_TEXEL_SIZE: usize = 4;

/// "Texture Quality" (`crate::switches`; High 0, Medium 1, Low 2): the levels a
/// mipmapped texture drops from the top of its chain, as the client does for
/// every texture (the dropped levels stay out of the sampled image), the
/// terrain's tile array included. Read at upload; the map view uploads the
/// shown map again when it changes.
pub const TEXTURE_LOD_SWITCH: &str = "EDEN_TEXTURE_LOD";

/// The client's largest "Texture Quality" level.
const MAX_TEXTURE_LOD: u32 = 2;

/// [`TEXTURE_LOD_SWITCH`]'s level, `0` when unset or unreadable, at most
/// `MAX_TEXTURE_LOD`.
#[must_use]
pub fn texture_lod() -> u32 {
    crate::switches::var(TEXTURE_LOD_SWITCH)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .map_or(0, |lod| lod.min(MAX_TEXTURE_LOD))
}

/// The top levels a texture of `levels` levels drops at `lod`: `lod`, but
/// never its last level (`min(lod, levels - 1)`; a one-level texture keeps
/// it).
pub(crate) const fn skipped_levels(lod: u32, levels: u32) -> u32 {
    let last = levels.saturating_sub(1);
    if lod < last { lod } else { last }
}

/// `pixels` (`width` x `height` RGBA8) halved `times` times, each texel the
/// rounded mean of its 2x2 block (an odd edge repeats its last texel): the
/// level a generated chain would hold there.
pub(crate) fn halve_rgba8(
    (mut width, mut height): (u32, u32),
    pixels: &[u8],
    times: u32,
) -> (u32, u32, Vec<u8>) {
    let mut out = pixels.to_vec();
    for _ in 0..times {
        let (w, h) = ((width >> 1).max(1), (height >> 1).max(1));
        let src = std::mem::take(&mut out);
        let row = usize::try_from(width).unwrap_or(usize::MAX);
        let at = |x: u32, y: u32, c: usize| -> u32 {
            let clamp = |v: u32, n: u32| usize::try_from(v.min(n.saturating_sub(1))).unwrap_or(0);
            let texel = clamp(y, height)
                .saturating_mul(row)
                .saturating_add(clamp(x, width));
            src.get(texel.saturating_mul(RGBA8_TEXEL_SIZE).saturating_add(c))
                .copied()
                .map_or(0, u32::from)
        };
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (x << 1, y << 1);
                for c in 0..RGBA8_TEXEL_SIZE {
                    let sum = [(sx, sy), (sx | 1, sy), (sx, sy | 1), (sx | 1, sy | 1)]
                        .into_iter()
                        .fold(2_u32, |sum, (x, y)| sum.saturating_add(at(x, y, c)));
                    out.push(u8::try_from(sum >> 2).unwrap_or(u8::MAX));
                }
            }
        }
        (width, height) = (w, h);
    }
    (width, height, out)
}

/// `image` past its top `skip` levels: the next level is its level 0.
pub(crate) fn skip_block_levels<'a>(image: &BlockImage<'a>, skip: u32) -> BlockImage<'a> {
    let at = usize::try_from(skip)
        .unwrap_or(usize::MAX)
        .min(image.levels.len());
    BlockImage {
        format: image.format,
        width: (image.width >> skip.min(31)).max(1),
        height: (image.height >> skip.min(31)).max(1),
        levels: image.levels.get(at..).unwrap_or_default(),
    }
}

/// Process-wide texture upload totals (measurement only): images made,
/// bytes staged, device bytes the images asked for, and how many were block
/// compressed. Covers every image this module and the tile array make; the UI
/// pass's `epaint` atlas is not counted.
static STATS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// A snapshot of the texture upload totals since the process started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextureStats {
    /// Images created.
    pub images: u64,
    /// Bytes copied through staging buffers.
    pub staged_bytes: u64,
    /// Device memory the images require (`vkGetImageMemoryRequirements`).
    pub device_bytes: u64,
    /// Images created in a BC format.
    pub compressed_images: u64,
}

impl TextureStats {
    /// The totals since `earlier`.
    #[must_use]
    pub const fn since(self, earlier: Self) -> Self {
        Self {
            images: self.images.saturating_sub(earlier.images),
            staged_bytes: self.staged_bytes.saturating_sub(earlier.staged_bytes),
            device_bytes: self.device_bytes.saturating_sub(earlier.device_bytes),
            compressed_images: self
                .compressed_images
                .saturating_sub(earlier.compressed_images),
        }
    }
}

impl std::fmt::Display for TextureStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const MIB: f64 = 1024.0 * 1024.0;
        #[allow(clippy::cast_precision_loss, reason = "a log line in MiB")]
        let (staged, device) = (
            self.staged_bytes as f64 / MIB,
            self.device_bytes as f64 / MIB,
        );
        write!(
            f,
            "{} images ({} BC), {staged:.2} MiB staged, {device:.2} MiB device",
            self.images, self.compressed_images
        )
    }
}

/// The texture upload totals so far.
#[must_use]
pub fn texture_stats() -> TextureStats {
    let [images, staged_bytes, device_bytes, compressed_images] = STATS
        .each_ref()
        .map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
    TextureStats {
        images,
        staged_bytes,
        device_bytes,
        compressed_images,
    }
}

/// Adds one image to [`texture_stats`].
pub(crate) fn count_image(image: &Image, staged_bytes: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let device_bytes = image
        .memory_requirements()
        .iter()
        .map(|r| r.layout.size())
        .sum::<u64>();
    let compressed = u64::from(image.format().compression().is_some());
    for (slot, n) in STATS
        .iter()
        .zip([1, staged_bytes, device_bytes, compressed])
    {
        slot.fetch_add(n, Relaxed);
    }
}

/// Checks that `pixels` really is `width * height` RGBA8 texels.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] on any disagreement, including the
/// overflow case: a `width * height` that would wrap is reported as a mismatch
/// rather than silently truncating into a short copy the GPU would read past,
/// and a zero extent: its empty staging buffer would panic in vulkano before
/// any image could refuse the extent.
pub(crate) fn check_rgba8_len(width: u32, height: u32, pixels: &[u8]) -> Result<(), RenderError> {
    let expected = usize::try_from(width)
        .ok()
        .zip(usize::try_from(height).ok())
        .filter(|&(w, h)| w != 0 && h != 0)
        .and_then(|(w, h)| w.checked_mul(h))
        .and_then(|texels| texels.checked_mul(RGBA8_TEXEL_SIZE));

    match expected {
        Some(expected) if expected == pixels.len() => Ok(()),
        _ => Err(RenderError::TextureSizeMismatch {
            width,
            height,
            expected: expected.unwrap_or(usize::MAX),
            actual: pixels.len(),
        }),
    }
}

/// Whether an upload gets a mip chain.
///
/// A parameter rather than a property of the module because the two callers
/// want opposite answers and both are right. The 3D mesh pass **minifies**: a
/// 256-texel atlas covering forty screen pixels is the shimmering the chain
/// exists to remove. The UI pass and the offscreen quad **magnify** — `epaint`
/// draws its atlas at one texel per pixel, and the offscreen quad blows a 2x2 texture
/// across a whole target — so for them every level above 0 is memory nothing
/// samples, and a LOD that drifted above 0 would blur text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MipChain {
    /// One level: the image exactly as supplied.
    Single,
    /// A full chain down to `1x1`, filled on the device by halving blits.
    Generated,
}

/// How many mip levels an image of this extent can hold: the level count that
/// ends at `1x1`, which is `floor(log2(max(width, height))) + 1`.
///
/// Delegated to vulkano's own `max_mip_levels` rather than rewritten, and given
/// a name here because two things in this crate depend on the answer and one of
/// them is a test. The depth of `1` is what makes a degenerate extent safe: a
/// `0`-sized image answers `1` instead of `0`, so the count is never empty even
/// though [`Image::new`] would reject the extent a moment later anyway.
///
/// The cases that break a naive `while extent > 1 { extent /= 2 }` are `1xN`
/// and `Nx1`, where one axis is already at the floor. They are covered by
/// `the_chain_terminates_on_a_single_texel_axis` below.
pub(crate) fn mip_level_count(width: u32, height: u32) -> u32 {
    max_mip_levels([width, height, 1])
}

/// Records the halving blits that fill levels `1..` of `image` from level 0.
///
/// One `vkCmdBlitImage` per level, each reading the level above it, which is
/// the standard chain and not a Eden invention: the driver's linear filter for
/// an exact 2:1 reduction samples at the boundary between two source texels in
/// each axis, so each destination texel is the average of a 2x2 source block.
///
/// **The layout transitions are vulkano's, not hand-written barriers.**
/// `AutoCommandBufferBuilder` tracks image state per *subresource range*, so
/// level `n-1` moving to `TRANSFER_SRC_OPTIMAL` while level `n` moves to
/// `TRANSFER_DST_OPTIMAL` is two disjoint ranges of one image and needs no
/// `unsafe` here. The final transition to `SHADER_READ_ONLY_OPTIMAL` is the
/// image's own `final_layout_requirement`, which vulkano applies when the
/// command buffer is built — the same mechanism the single-level upload has
/// always relied on.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if a blit fails validation, which on a device that
/// lacks `BLIT_SRC`/`BLIT_DST`/`SAMPLED_IMAGE_FILTER_LINEAR` is the second line
/// of defence behind [`RenderDevice::can_generate_rgba8_mipmaps`].
pub(crate) fn record_mip_chain(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    image: &Arc<Image>,
) -> Result<(), RenderError> {
    let extent = image.extent();

    for level in 1..image.mip_levels() {
        // Unreachable by construction -- `mip_levels` never exceeds
        // `mip_level_count`, which is `max_mip_levels` -- and spelled rather
        // than unwrapped, because the alternative to an error here is a panic
        // inside a frame on a production path.
        let (Some(src), Some(dst)) = (
            mip_level_extent(extent, level.saturating_sub(1)),
            mip_level_extent(extent, level),
        ) else {
            return Err(RenderError::Vulkan {
                context: "size a mipmap level",
                source: "the image claims more mip levels than its extent allows".into(),
            });
        };

        let region = ImageBlit {
            src_subresource: ImageSubresourceLayers {
                mip_level: level.saturating_sub(1),
                ..image.subresource_layers()
            },
            src_offsets: [[0; 3], src],
            dst_subresource: ImageSubresourceLayers {
                mip_level: level,
                ..image.subresource_layers()
            },
            dst_offsets: [[0; 3], dst],
            ..Default::default()
        };

        builder
            .blit_image(BlitImageInfo {
                regions: [region].into(),
                filter: Filter::Linear,
                ..BlitImageInfo::images(Arc::clone(image), Arc::clone(image))
            })
            .map_err(RenderError::vulkan("record a mipmap blit"))?;
    }

    Ok(())
}

/// An image made and its texels staged, its upload not recorded yet
/// ([`stage_rgba8`], [`stage_blocks`]). Its view exists, so a descriptor can
/// name it at once; [`StagedImage::record`] puts the copy (and the generated
/// levels) into a command buffer that runs before anything samples it. Cheap
/// to clone (handles), so a caller can record it again when the command
/// buffer it went into was never submitted.
#[derive(Debug, Clone)]
pub(crate) struct StagedImage {
    staging: Subbuffer<[u8]>,
    image: Arc<Image>,
    /// The copy's regions; `None`: level 0 whole, the rest generated.
    regions: Option<Vec<BufferImageCopy>>,
    view: Arc<ImageView>,
}

impl StagedImage {
    /// The image's view (every level).
    pub(crate) const fn view(&self) -> &Arc<ImageView> {
        &self.view
    }

    /// Records the copy into `builder`, and the halving blits of a
    /// generated chain.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any recording failure.
    pub(crate) fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), RenderError> {
        let whole =
            CopyBufferToImageInfo::buffer_image(self.staging.clone(), Arc::clone(&self.image));
        let copy = match self.regions.as_ref() {
            Some(regions) => CopyBufferToImageInfo {
                regions: regions.iter().cloned().collect(),
                ..whole
            },
            None => whole,
        };
        builder
            .copy_buffer_to_image(copy)
            .map_err(RenderError::vulkan("record the texture upload"))?;
        if self.regions.is_none() && self.image.mip_levels() > 1 {
            record_mip_chain(builder, &self.image)?;
        }
        Ok(())
    }
}

/// Creates a sampled `R8G8B8A8_UNORM` image and records its upload.
///
/// The copy is *recorded* into `builder` rather than submitted, so a caller can
/// batch several uploads with the work that consumes them into one submission.
/// With [`MipChain::Generated`] the halving blits are recorded into the same
/// builder, so one submission still covers the whole image.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if `pixels` does not match the extent,
/// and [`RenderError::Vulkan`] for any allocation or recording failure.
pub(crate) fn upload_rgba8(
    device: &RenderDevice,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    width: u32,
    height: u32,
    pixels: &[u8],
    mips: MipChain,
) -> Result<Arc<ImageView>, RenderError> {
    let staged = stage_rgba8(device, (width, height, pixels), mips)?;
    staged.record(builder)?;
    Ok(staged.view)
}

/// [`upload_rgba8`]'s image and staging, the upload left to
/// [`StagedImage::record`].
///
/// # Errors
///
/// As [`upload_rgba8`], less the recording.
pub(crate) fn stage_rgba8(
    device: &RenderDevice,
    (width, height, pixels): (u32, u32, &[u8]),
    mips: MipChain,
) -> Result<StagedImage, RenderError> {
    check_rgba8_len(width, height, pixels)?;

    // "Texture Quality": a generated chain starts at the level the skip
    // leaves (`TEXTURE_LOD_SWITCH`).
    let skip = match mips {
        MipChain::Generated if device.can_generate_rgba8_mipmaps() => {
            skipped_levels(texture_lod(), mip_level_count(width, height))
        }
        MipChain::Generated | MipChain::Single => 0,
    };
    let halved;
    let (width, height, pixels) = if skip > 0 {
        halved = halve_rgba8((width, height), pixels, skip);
        (halved.0, halved.1, halved.2.as_slice())
    } else {
        (width, height, pixels)
    };

    // A device that cannot blit gets one level rather than an error -- see the
    // module docs. `Generated` on a `1x1` image is also one level, by
    // arithmetic rather than by a special case.
    let mip_levels = match mips {
        MipChain::Generated if device.can_generate_rgba8_mipmaps() => {
            mip_level_count(width, height)
        }
        MipChain::Generated | MipChain::Single => 1,
    };

    let mut usage = ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED;
    if mip_levels > 1 || cfg!(test) {
        // Only when something reads the image back (the halving blits, or a
        // test): a usage flag nothing exercises is a claim the driver has to
        // honour for nothing.
        usage |= ImageUsage::TRANSFER_SRC;
    }

    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        pixels.iter().copied(),
        "allocate the texture staging buffer",
    )?;

    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent: [width, height, 1],
            mip_levels,
            usage,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the texture image"))?;
    count_image(&image, u64::try_from(pixels.len()).unwrap_or(u64::MAX));

    // The default view spans `0..mip_levels`, which is what a sampler needs to
    // reach anything below level 0.
    let view = ImageView::new_default(Arc::clone(&image))
        .map_err(RenderError::vulkan("create the texture view"))?;
    Ok(StagedImage {
        staging,
        image,
        regions: None,
        view,
    })
}

/// A block-compressed texture's GPU format: the D3D9 `DXTn` matching the
/// source. `UNORM`, never `SRGB` (module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockFormat {
    /// `DXT1`, with D3D9's 1-bit alpha: `BC1_RGBA_UNORM_BLOCK`.
    Bc1,
    /// `DXT2`/`DXT3`: `BC2_UNORM_BLOCK` (`DXT2` sampled as stored,
    /// premultiplied).
    Bc2,
    /// `DXT4`/`DXT5` (and `DXTN`, `DXTA`): `BC3_UNORM_BLOCK`. `DXTN` samples
    /// as stored, `(0x80, G, B, X)`.
    Bc3,
}

impl BlockFormat {
    const fn vk(self) -> Format {
        match self {
            Self::Bc1 => Format::BC1_RGBA_UNORM_BLOCK,
            Self::Bc2 => Format::BC2_UNORM_BLOCK,
            Self::Bc3 => Format::BC3_UNORM_BLOCK,
        }
    }

    /// Bytes per 4x4 block.
    const fn block_bytes(self) -> u64 {
        match self {
            Self::Bc1 => 8,
            Self::Bc2 | Self::Bc3 => 16,
        }
    }
}

/// One block-compressed texture as its file carries it: every level's blocks,
/// level 0 first, each exactly `ceil(w/4) * ceil(h/4)` blocks. Sampled
/// through the identity view: the blocks are the file's, unchanged.
#[derive(Debug, Clone, Copy)]
pub struct BlockImage<'a> {
    /// The GPU format.
    pub format: BlockFormat,
    /// Level 0 texels across.
    pub width: u32,
    /// Level 0 texels down.
    pub height: u32,
    /// The levels, level 0 first: the **full chain** down to `1x1`
    /// ([`BlockImage::full_chain`]). A caller holding a short one uploads RGBA8
    /// with the generated chain instead.
    pub levels: &'a [Vec<u8>],
}

impl BlockImage<'_> {
    /// Whether `levels` reaches `1x1`.
    #[must_use]
    pub fn full_chain(&self) -> bool {
        u32::try_from(self.levels.len())
            .is_ok_and(|n| n >= mip_level_count(self.width, self.height))
    }
}

/// Creates a sampled block-compressed image from `image`'s own levels and
/// records their upload. No level is generated: a block format cannot be a
/// blit destination, and the file's levels are the publisher's own.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if a level's length is not its block
/// count times the block size, or the chain is short
/// ([`BlockImage::full_chain`]), and [`RenderError::Vulkan`] for any
/// allocation or recording failure.
pub(crate) fn upload_blocks(
    device: &RenderDevice,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    image: &BlockImage<'_>,
) -> Result<Arc<ImageView>, RenderError> {
    let staged = stage_blocks(device, image)?;
    staged.record(builder)?;
    Ok(staged.view)
}

/// [`upload_blocks`]'s image and staging, the upload left to
/// [`StagedImage::record`].
///
/// # Errors
///
/// As [`upload_blocks`], less the recording.
pub(crate) fn stage_blocks(
    device: &RenderDevice,
    image: &BlockImage<'_>,
) -> Result<StagedImage, RenderError> {
    // "Texture Quality": the file's top levels skipped (`TEXTURE_LOD_SWITCH`).
    let skip = if image.full_chain() {
        skipped_levels(texture_lod(), mip_level_count(image.width, image.height))
    } else {
        0
    };
    let skipped = skip_block_levels(image, skip);
    let image = &skipped;
    let extent = [image.width, image.height, 1];
    let mismatch = |level: u32, actual: usize, expected: u64| RenderError::TextureSizeMismatch {
        width: image.width >> level.min(31),
        height: image.height >> level.min(31),
        expected: usize::try_from(expected).unwrap_or(usize::MAX),
        actual,
    };
    let level_count = mip_level_count(image.width, image.height);
    if !image.full_chain() {
        return Err(RenderError::TextureSizeMismatch {
            width: image.width,
            height: image.height,
            expected: usize::try_from(level_count).unwrap_or(usize::MAX),
            actual: image.levels.len(),
        });
    }
    let mut regions = Vec::new();
    let mut staged = Vec::new();
    let mut offset = 0_u64;
    for (level, bytes) in (0..level_count).zip(image.levels) {
        let Some([w, h, _]) = mip_level_extent(extent, level) else {
            return Err(mismatch(level, bytes.len(), 0));
        };
        let expected = u64::from(w.div_ceil(4))
            .saturating_mul(u64::from(h.div_ceil(4)))
            .saturating_mul(image.format.block_bytes());
        if u64::try_from(bytes.len()).ok() != Some(expected) {
            return Err(mismatch(level, bytes.len(), expected));
        }
        regions.push(BufferImageCopy {
            buffer_offset: offset,
            image_subresource: ImageSubresourceLayers {
                mip_level: level,
                ..ImageSubresourceLayers::from_parameters(image.format.vk(), 1)
            },
            image_extent: [w, h, 1],
            ..Default::default()
        });
        offset = offset.saturating_add(expected);
        staged.extend_from_slice(bytes);
    }

    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        staged,
        "allocate the block texture staging buffer",
    )?;

    let gpu = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: image.format.vk(),
            extent,
            mip_levels: level_count,
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the block texture image"))?;
    count_image(&gpu, offset);

    let view = ImageView::new_default(Arc::clone(&gpu))
        .map_err(RenderError::vulkan("create the block texture view"))?;
    Ok(StagedImage {
        staging,
        image: gpu,
        regions: Some(regions),
        view,
    })
}

/// Creates a sampled `R8G8B8A8_UNORM` image from `levels` (level 0 first, the
/// full chain to `1x1`, each level its own texels rather than a filtered copy
/// of the one above) and records their upload. No level is skipped or
/// generated.
///
/// # Errors
///
/// [`RenderError::TextureSizeMismatch`] if the chain is short or a level's
/// length is not its extent's, and [`RenderError::Vulkan`] for any allocation
/// or recording failure.
pub(crate) fn upload_rgba8_levels(
    device: &RenderDevice,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    (width, height): (u32, u32),
    levels: &[Vec<u8>],
) -> Result<Arc<ImageView>, RenderError> {
    let extent = [width, height, 1];
    let level_count = mip_level_count(width, height);
    if u32::try_from(levels.len()).ok() != Some(level_count) {
        return Err(RenderError::TextureSizeMismatch {
            width,
            height,
            expected: usize::try_from(level_count).unwrap_or(usize::MAX),
            actual: levels.len(),
        });
    }
    let mut regions = Vec::new();
    let mut staged = Vec::new();
    let mut offset = 0_u64;
    for (level, bytes) in (0..level_count).zip(levels) {
        let [w, h, _] = mip_level_extent(extent, level).unwrap_or([0; 3]);
        check_rgba8_len(w, h, bytes)?;
        regions.push(BufferImageCopy {
            buffer_offset: offset,
            image_subresource: ImageSubresourceLayers {
                mip_level: level,
                ..ImageSubresourceLayers::from_parameters(Format::R8G8B8A8_UNORM, 1)
            },
            image_extent: [w, h, 1],
            ..Default::default()
        });
        offset = offset.saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        staged.extend_from_slice(bytes);
    }
    let staging = crate::host_buffer::staged(
        device.memory_allocator(),
        staged,
        "allocate the texture staging buffer",
    )?;
    let mut usage = ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED;
    if cfg!(test) {
        usage |= ImageUsage::TRANSFER_SRC;
    }
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent,
            mip_levels: level_count,
            usage,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the texture image"))?;
    count_image(&image, offset);
    let view = ImageView::new_default(Arc::clone(&image))
        .map_err(RenderError::vulkan("create the texture view"))?;
    StagedImage {
        staging,
        image,
        regions: Some(regions),
        view: Arc::clone(&view),
    }
    .record(builder)?;
    Ok(view)
}

/// The sampler the UI pass and the offscreen quad use.
///
/// Linear filtering, clamp to edge, **no mip LOD bias, and a LOD range pinned
/// to level 0**.
///
/// **Those are two separate facts, and the capability floor does not forbid
/// mipmapping:**
///
/// * **The zero bias is a capability constraint and it stands unchanged.** A
///   non-zero `mip_lod_bias` requires the portability capability
///   `samplerMipLodBias`, which
///   [`CapabilityProfile::floor`](crate::CapabilityProfile) does not grant.
///   Every sampler in this crate leaves it at `0.0`, which is how these passes
///   stay inside the floor without an opt-in check.
/// * **Mipmapping is core Vulkan 1.0 and needs no capability.**
///   `SamplerMipmapMode::Linear`, an image `mip_levels` above 1 and
///   `vkCmdBlitImage` are all core. [`linear_repeat_sampler`] therefore
///   mipmaps; this one does not, and the reason is its callers rather than the
///   floor.
///
/// This sampler stays at one level because both its callers **magnify**:
/// `epaint` draws its atlas at one texel per pixel, and the offscreen quad
/// blows a 2x2 texture across a whole target. Levels below 0 would be memory
/// nothing samples, and a LOD that drifted above 0 would blur UI text. See
/// [`MipChain`].
///
/// # Errors
///
/// [`RenderError::Vulkan`] if sampler creation fails.
pub(crate) fn linear_clamped_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            // vulkano's default, written out because the doc above makes a
            // claim about it: a reader must not have to know the default to
            // check the sentence.
            lod: 0.0..=0.0,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the sampler"))
}

/// [`linear_clamped_sampler`] with nearest filtering: a UI texture whose
/// texels are meant as hard-edged squares (`UiTextureUpload::nearest`; the
/// Vanquish overlay's fog cells).
///
/// # Errors
///
/// [`RenderError::Vulkan`] if sampler creation fails.
pub(crate) fn nearest_clamped_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Nearest,
            min_filter: Filter::Nearest,
            lod: 0.0..=0.0,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the nearest sampler"))
}

/// The sampler the 3D mesh pass uses: linear, **repeating**, **mipmapped**, no
/// mip bias.
///
/// `Repeat` and not `ClampToEdge`, and the difference is not cosmetic. D3D9's
/// default address mode is `D3DTADDRESS_WRAP`, and the game's per-layer
/// [`TexFlags`](eden_assets::material::TexFlags) `0x80` / `0x100` clamp U / V
/// ([`linear_addressed_sampler`]). Clamping a UV that legitimately exceeds `0..=1` smears the edge
/// texel across a whole surface, which reads as a decode failure; repeating a UV that should have
/// clamped tiles it, which reads as tiling. The second is legible, and it is also the client's
/// default.
///
/// # Where this one diverges from [`linear_clamped_sampler`], and where it does
/// not
///
/// **The mipmap mode and the LOD range differ; only the bias is shared.**
///
/// * `mipmap_mode: Linear` and `lod: 0.0..=LOD_CLAMP_NONE`, so a minified
///   sample reads the chain [`upload_rgba8`] generates. Without both of these
///   an image with `mip_levels > 1` still samples level 0 and nothing changes:
///   vulkano's default `lod` is `0.0..=0.0`, which clamps every sample to the
///   top level however many levels the image has. **The image and the sampler
///   are two halves of one fix.**
/// * `mip_lod_bias` stays `0.0`, and that half is unchanged and stays for its
///   original reason: a non-zero bias would need the portability capability
///   `samplerMipLodBias`, which
///   [`CapabilityProfile::floor`](crate::CapabilityProfile) does not grant.
///   Mipmapping itself is core Vulkan 1.0 and asks for nothing.
/// * **Anisotropic at the device's client level**
///   ([`RenderDevice::sampler_anisotropy`]): the client uses it on every world
///   texture (`anisotropy` module). The clamped sampler above magnifies only,
///   so it stays without.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if sampler creation fails.
#[cfg(test)]
pub(crate) fn linear_repeat_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    linear_addressed_sampler(device, [SamplerAddressMode::Repeat; 2])
}

/// [`linear_repeat_sampler`] with U and V addressed as `[u, v]`: a stage
/// whose texFlags carry `0x80` / `0x100` clamps that axis.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if sampler creation fails.
pub(crate) fn linear_addressed_sampler(
    device: &RenderDevice,
    modes: [SamplerAddressMode; 2],
) -> Result<Arc<Sampler>, RenderError> {
    addressed_sampler(device, modes, LOD_CLAMP_NONE)
}

/// [`linear_addressed_sampler`] that reads level 0 alone, however small the
/// texture is drawn: what a texture without a mip chain gives.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if sampler creation fails.
pub(crate) fn top_level_sampler(
    device: &RenderDevice,
    modes: [SamplerAddressMode; 2],
) -> Result<Arc<Sampler>, RenderError> {
    addressed_sampler(device, modes, 0.0)
}

/// The two samplers above, reading levels `0.0..=last_level`.
fn addressed_sampler(
    device: &RenderDevice,
    [u, v]: [SamplerAddressMode; 2],
    last_level: f32,
) -> Result<Arc<Sampler>, RenderError> {
    // The world sampler rule for a stage with no
    // sampler bits (`anisotropy::stage_sampling`). Its users' stages carry
    // none: the model layers' own bias goes through the shader
    // (`StageProgram::with_stage_tex_flags`).
    let stage = device.stage_sampling(0);
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: stage.mipmap_mode(),
            lod: 0.0..=last_level,
            anisotropy: stage.anisotropy,
            address_mode: [u, v, SamplerAddressMode::Repeat],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the repeating sampler"))
}

#[cfg(test)]
mod tests {
    use super::{check_rgba8_len, mip_level_count};

    /// **"Texture Quality" drops the client's levels**: High (0) none, Medium
    /// (1) one, Low (2) two, never a texture's last level; a block image
    /// past the skip starts at the next level with its extent halved.
    #[test]
    fn texture_quality_drops_the_clients_top_levels() {
        use super::{BlockFormat, BlockImage, skip_block_levels, skipped_levels};
        let levels = mip_level_count(256, 64);
        assert_eq!(levels, 9);
        let row: Vec<u32> = (0..=2).map(|lod| skipped_levels(lod, levels)).collect();
        assert_eq!(row, [0, 1, 2], "High, Medium, Low");
        assert_eq!(skipped_levels(2, 1), 0, "a one-level texture keeps it");
        assert_eq!(skipped_levels(2, 2), 1, "the last level stays");
        let chain: Vec<Vec<u8>> = (0..9_u32)
            .map(|l| {
                let (w, h) = ((256_u32 >> l).max(1), (64_u32 >> l).max(1));
                let blocks = w
                    .div_ceil(4)
                    .saturating_mul(h.div_ceil(4))
                    .saturating_mul(8);
                vec![u8::try_from(l).unwrap_or(0); usize::try_from(blocks).unwrap_or(0)]
            })
            .collect();
        let image = BlockImage {
            format: BlockFormat::Bc1,
            width: 256,
            height: 64,
            levels: &chain,
        };
        let low = skip_block_levels(&image, skipped_levels(2, levels));
        assert_eq!((low.width, low.height, low.levels.len()), (64, 16, 7));
        assert_eq!(low.levels[0][0], 2, "level 2 is the new level 0");
        assert!(low.full_chain());
    }

    /// A generated chain's skipped base is the 2x2 mean, rounded, an odd
    /// edge repeating its last texel.
    #[test]
    fn a_skipped_generated_base_is_the_halved_level() {
        use super::halve_rgba8;
        let px = |v: u8| [v, v, v, 255];
        let pixels: Vec<u8> = [0, 10, 20, 30, 40, 50].into_iter().flat_map(px).collect();
        // 3 x 2: halves to 1 x 1 from the top-left 2x2 block (0, 10, 30, 40).
        assert_eq!(halve_rgba8((3, 2), &pixels, 1), (1, 1, px(20).to_vec()));
        let column: Vec<u8> = [0, 10].into_iter().flat_map(px).collect();
        assert_eq!(
            halve_rgba8((1, 2), &column, 1),
            (1, 1, px(5).to_vec()),
            "a one-texel axis repeats its texel"
        );
        let flat: Vec<u8> = (0..16).flat_map(|_| px(7)).collect();
        assert_eq!(halve_rgba8((4, 4), &flat, 2), (1, 1, px(7).to_vec()));
    }

    #[test]
    fn only_the_exact_length_of_a_real_extent_is_accepted() {
        for (width, height, len, ok) in [
            (2, 3, 24, true),
            (2, 3, 23, false),
            (2, 3, 25, false),
            // 2^31 * 2^31 * 4 overflows: an error, never a truncated length
            // that a copy would read past.
            (u32::MAX, u32::MAX, 16, false),
            // An empty staging buffer panics in vulkano; the check refuses
            // first.
            (0, 0, 0, false),
            (0, 4, 0, false),
            (4, 0, 0, false),
            (0, 0, 4, false),
        ] {
            let got = check_rgba8_len(width, height, &vec![0_u8; len]);
            assert_eq!(got.is_ok(), ok, "{width}x{height}, {len} bytes");
        }
    }

    /// The chain ends at one texel, by the LONGER axis.
    ///
    /// Fails on a count off by one in either direction (`floor(log2(max))`
    /// without the `+ 1` gives 9 for 512, and so does a chain that stops at
    /// `2x2`); a count from the shorter axis (1 for `1x512`, 6 for `64x32`) or
    /// from `width` alone (1 for `1x512`); and `width | height` alone, which
    /// gives a zero extent no level at all, an image Vulkan rejects.
    #[test]
    fn the_level_count_ends_at_one_texel() {
        for (width, height, levels) in [
            (1, 1, 1),
            (2, 2, 2),
            // The measured backdrop extents.
            (512, 512, 10),
            (256, 256, 9),
            (128, 128, 8),
            (64, 32, 7),
            // A one-texel axis.
            (1, 512, 10),
            (512, 1, 10),
            (1, 2, 2),
            (2, 1, 2),
            // Not a power of two: the odd axis reaching 1 first must not end
            // the chain early.
            (5, 3, 3),
            (3, 5, 3),
            (300, 70, 9),
            // A degenerate extent.
            (0, 0, 1),
            (0, 8, 4),
        ] {
            assert_eq!(mip_level_count(width, height), levels, "{width}x{height}");
        }
    }

    /// The prop/mesh sampler takes the device's client anisotropy. Fails with
    /// the level dropped (trilinear). On a device without the feature both are
    /// `None`.
    #[test]
    fn the_repeating_sampler_is_anisotropic_at_the_client_level() {
        let Some(device) = crate::gpu_tests::device_or_skip("inspect the repeating sampler") else {
            return;
        };
        let sampler = super::linear_repeat_sampler(&device);
        assert_eq!(
            sampler.map(|s| s.anisotropy()).ok(),
            Some(device.sampler_anisotropy())
        );
    }
}
