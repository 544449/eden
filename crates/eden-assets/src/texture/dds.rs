//! `DDS ` textures, read the way the client reads them.
//!
//! Some of the client's UI textures are `DDS ` rather than `ATEX`. An archive record
//! whose first four bytes are `DDS ` is this module's; `ATEX`/`ATTX` is
//! [`super::atex`]'s. [`DdsImage::parse`] validates the header and borrows mip level
//! 0; [`DdsImage::decode_level0_into`] expands it to straight `R8G8B8A8`, row-major,
//! top row first.
//!
//! # What the client accepts, and so what this accepts
//!
//! The client's checks, in order:
//!
//! 1. At least [`MIN_INPUT_LEN`] (`0x80`) bytes, and the magic `DDS `.
//! 2. `dwSize` is at least `0x7c` or exactly `0x78`, and **the texels start
//!    at `dwSize + 4`**: the offset comes from the field, not an assumed 128.
//! 3. `dwFlags` has `HEIGHT | WIDTH | PIXELFORMAT` (`0x1006`); `CAPS` is not
//!    checked. `MIPMAPCOUNT` with a zero count is refused.
//! 4. `ddspf.dwSize == 32`, and `DDPF_FOURCC` is set exactly when `dwFourCC`
//!    is non-zero.
//! 5. `dwCaps2`: a cube map must carry all six faces, and a volume is flagged.
//!    **This module refuses both** (see "Narrower than the client").
//! 6. The pixel format, three ways:
//!    - `DDPF_FOURCC`: one of the eight `TextureFormat` codes, compared as
//!      four bytes (pixel format 15–22, [`super::TextureFormat`]).
//!    - `DDPF_BUMPDUDV` (`0x80000`): only `dwRGBBitCount == 16`, R mask
//!      `0xff`, G mask `0xff00`, which is `VU 88` (pixel format 14).
//!      **This is the "16-bit two-channel" format** (`157020`).
//!    - Otherwise the masks, as `[B, G, R, A]`, are looked up, with the
//!      `DDPF_LUMINANCE` bit.
//!      `DDPF_ALPHA` or `DDPF_LUMINANCE` zeroes B and G, `DDPF_ALPHA` zeroes R,
//!      and A is read only under `DDPF_ALPHAPIXELS` or `DDPF_ALPHA`. The result
//!      is the **first** eligible format whose masks match exactly.
//!      **`dwRGBBitCount` is never compared**; the bit count comes from the
//!      format.
//! 7. Level count: `dwMipMapCount` under `MIPMAPCOUNT`, else 1. While the
//!    levels do not fit between the texel offset and the end of the input, one
//!    is dropped; none fitting is a refusal. The count is then clamped to
//!    [`level_count`].
//!
//! Level sizes: each axis is `dim >> level` rounded up to the block size (4 for
//! the eight block formats, 1 otherwise; 0 becomes one block), then
//! `w * bits * h >> 3`. Rows are tightly packed.
//!
//! ## The mask walks, and the formats they can never return
//!
//! The masks are not stored: each format's channel widths are packed from
//! bit 0 in the order B, G, R, A (the reversed formats read their colour
//! widths `R, G, B`), and `AL 8` gives A the same mask as R. The walks take
//! the eligible formats in ordinal order:
//!
//! | pixel format | name | walk | reachable |
//! |---|---|---|---|
//! | 0 | `ARGB 8888` | RGB | yes |
//! | 1 | `XRGB 8888` | RGB | yes |
//! | 2 | `ARGB 4444` | RGB | yes |
//! | 3 | `ARGB 1555` | RGB | yes |
//! | 4 | `RGB 888` | RGB | **no**: format 1 has the same masks and comes first |
//! | 5 | `RGB 565` | RGB | yes |
//! | 6 | `RGB 555` | RGB | yes |
//! | 12 | `A 8` | RGB | yes |
//! | 24, 25 | `ABGR 8888`, `BGR 888` | RGB | **no**: all widths 8, so 0 and 1 match first |
//! | 8 | `AL 88` | luminance | yes |
//! | 9 | `AL 44` | luminance | yes |
//! | 10 | `AL 8` | luminance | yes |
//! | 11 | `L 8` | luminance | yes |
//!
//! So **a 24-bit `R8G8B8` file is read as `X8R8G8B8`, four bytes a texel**,
//! exactly as the client reads it. No retail UI texture is 24-bit.
//!
//! ## What the texels mean
//!
//! Each level's texels are used verbatim as that pixel format; DDS texels are
//! never converted on the CPU. So the meaning of a texel is its D3D format's,
//! and this module reproduces what a sampler returns:
//!
//! - Every channel is unsigned-normalized: `round(x * 255 / max)`. For the
//!   8-bit and 4-bit channels (`A8R8G8B8`, `A4R4G4B4`) that is exact: `x` and
//!   `x * 17`. Assumed for the 5- and 6-bit channels: round-to-nearest is the D3D
//!   conversion rule and no UI texture uses them.
//! - A missing alpha channel reads 255; missing colour channels read 0 (`A 8`
//!   is black with alpha).
//! - Luminance replicates into R, G and B. `AL 8` is one byte that is both
//!   luminance and alpha (its two masks are the same `0xff`): assumed from the
//!   mask table; no UI texture uses it.
//! - **Straight alpha.** Nothing is premultiplied, and a texel with alpha 0
//!   keeps its colour.
//! - Block formats go through [`super::expand_into`], which already follows
//!   the client for all eight (`DXT2`/`DXT4` un-premultiplied, `DXTL` opaque).
//! - **`VU 88` parses but refuses to decode** ([`DdsError::NotColour`]). It is
//!   a signed bump format (`D3DFMT_V8U8`); the sampler returns signed
//!   `(u, v, 1, 1)`, which has no straight-`RGBA8` reading, and its one UI
//!   file's consumer is not known. A caller that needs it gets the raw texels
//!   in [`DdsImage::level0`].
//!
//! ## Narrower than the client
//!
//! Deliberate refusals where retail would accept, each because the input is
//! not a flat 2-D image or is only reachable by a corrupt or hostile file:
//!
//! - **Cube maps and volumes** ([`DdsError::NotFlat`]). The client loads
//!   them; no UI texture is either, and "level 0" of one is not an image.
//! - **Zero dimensions** ([`DdsError::DegenerateDimensions`]). The client's
//!   level count requires both dimensions non-zero, so they are a contract
//!   violation there too.
//! - **Dimensions above the cap** ([`DdsError::DimensionsOverCap`]).
//! - **A `dwSize` whose `dwSize + 4` wraps** ([`DdsError::DataOffset`]).
//!
//! # The parser questions
//!
//! 1. **Minimum valid input.** [`MIN_INPUT_LEN`] = 128 bytes, the client's
//!    first guard, which the header needs anyway. The smallest input that
//!    parses is 129 — the header plus a 1x1 level of an 8-bit format — or
//!    128 with `dwSize = 0x78`, whose texels start at `0x7c`, over the unused
//!    `dwReserved2`.
//! 2. **Maximum allocation.** Parsing allocates **nothing**: every field is
//!    read into a local and `level0` is a borrow. Decoding writes into a
//!    caller-supplied slice, which must be exactly [`rgba8_len`]`(width,
//!    height)` bytes, at most 256 MiB at [`DEFAULT_DIMENSION_CAP`] (8192²);
//!    the block path is [`super::expand_into`], which allocates nothing
//!    either. Level 0 must be present in full, so the decoded size is at most
//!    8x the input for `DXT1`, 4x for the rest, and bounded by the declared
//!    dimensions besides.
//! 3. **Truncation, unknown version, invalid offset.** Truncation of the
//!    header is [`DdsError::TooShort`]; a level 0 that does not fit is
//!    [`DdsError::Truncated`], never a partial image. A truncated mip *tail*
//!    is not an error: the client drops the levels that do not fit, and
//!    [`DdsImage::levels`] reports what is left. There is no version field;
//!    the discriminators are the magic, `dwSize` and the pixel format, and an
//!    unrecognised one of each is its own error. The one offset, `dwSize +
//!    4`, is checked against the input before any borrow.
//!
//! The level-fit loop is computed over at most [`level_count`] levels rather
//! than the declared count. The result is the same — level sizes are
//! positive, so the fitting prefixes are a down-set and clamping before or
//! after the walk gives the same minimum — and a `dwMipMapCount` of
//! `u32::MAX` then costs only 14 iterations.
//!
//! Source: the header layout is Microsoft's published `DDS_HEADER`.

use eden_core::{Cursor, CursorError};

use super::{DEFAULT_DIMENSION_CAP, RgbaError, TextureFormat, expand_into, rgba8_len};

/// The file magic, `DDS ` with a trailing space.
pub const DDS_MAGIC: [u8; 4] = *b"DDS ";

/// The client refuses anything shorter.
pub const MIN_INPUT_LEN: usize = 0x80;

/// The smallest `dwSize` accepted besides [`LEGACY_HEADER_SIZE`].
pub const HEADER_SIZE: u32 = 0x7c;

/// The one `dwSize` below [`HEADER_SIZE`] the client accepts.
pub const LEGACY_HEADER_SIZE: u32 = 0x78;

/// `DDSD_HEIGHT | DDSD_WIDTH | DDSD_PIXELFORMAT`, all required.
const DDSD_REQUIRED: u32 = 0x1006;
const DDSD_MIPMAPCOUNT: u32 = 0x2_0000;

const DDPF_ALPHAPIXELS: u32 = 0x1;
const DDPF_ALPHA: u32 = 0x2;
const DDPF_FOURCC: u32 = 0x4;
const DDPF_LUMINANCE: u32 = 0x2_0000;
const DDPF_BUMPDUDV: u32 = 0x8_0000;

/// `ddspf.dwSize`, the only value accepted.
const PIXEL_FORMAT_SIZE: u32 = 32;

const DDSCAPS2_CUBEMAP: u32 = 0x200;
const DDSCAPS2_VOLUME: u32 = 0x20_0000;

/// A `DDS ` texture's pixel format.
///
/// Named after the `D3DFMT_*` each one is; [`Self::gr_pixel_format`] gives the
/// ordinals of the module docs' table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(clippy::upper_case_acronyms, reason = "the D3DFMT names")]
pub enum DdsFormat {
    /// `ARGB 8888`, pixel format 0.
    A8R8G8B8,
    /// `XRGB 8888`, 1: alpha reads 255. Also every 24-bit `R8G8B8` file.
    X8R8G8B8,
    /// `ARGB 4444`, 2.
    A4R4G4B4,
    /// `ARGB 1555`, 3.
    A1R5G5B5,
    /// `RGB 565`, 5.
    R5G6B5,
    /// `RGB 555`, 6.
    X1R5G5B5,
    /// `AL 88`, 8: luminance and alpha.
    A8L8,
    /// `AL 44`, 9.
    A4L4,
    /// `AL 8`, 10: one byte serving as both luminance and alpha.
    Al8,
    /// `L 8`, 11.
    L8,
    /// `A 8`, 12: black with alpha.
    A8,
    /// `VU 88`, 14: a signed bump map. Parses; does not decode to colour.
    V8U8,
    /// One of the eight block formats, 15–22.
    Block(TextureFormat),
}

/// One pixel format of the client's list, by ordinal.
struct FormatRow {
    /// Eden's format for a row that decodes texel by texel; `None` for the
    /// rest (block, palette, float, depth and the never-returned rows).
    format: Option<DdsFormat>,
    /// Channel widths, `[B, G, R, A]`.
    widths: [u8; 4],
    /// Eligible for the RGB walk.
    rgb: bool,
    /// Eligible for the luminance walk.
    luminance: bool,
    /// Packs with the colour widths reversed (`R, G, B`).
    reversed: bool,
}

const fn row(format: Option<DdsFormat>, widths: [u8; 4], walk: u8) -> FormatRow {
    FormatRow {
        format,
        widths,
        rgb: walk & WALK_RGB != 0,
        luminance: walk & WALK_LUMINANCE != 0,
        reversed: walk & REVERSED != 0,
    }
}

/// [`FormatRow::rgb`].
const WALK_RGB: u8 = 1;
/// [`FormatRow::luminance`].
const WALK_LUMINANCE: u8 = 2;
/// [`FormatRow::reversed`].
const REVERSED: u8 = 4;

/// The pixel formats `0 ..= 26` in the client's order: what the two walks
/// read. The masks are not stored; [`FormatRow::masks`] packs them.
const FORMAT_ROWS: [FormatRow; 27] = {
    use DdsFormat::{A1R5G5B5, A4L4, A4R4G4B4, A8, A8L8, A8R8G8B8, Al8, L8, R5G6B5, X1R5G5B5};
    use DdsFormat::{V8U8, X8R8G8B8};
    const NONE: u8 = 0;
    [
        row(Some(A8R8G8B8), [8, 8, 8, 8], WALK_RGB), // 0 ARGB 8888
        row(Some(X8R8G8B8), [8, 8, 8, 0], WALK_RGB), // 1 XRGB 8888
        row(Some(A4R4G4B4), [4, 4, 4, 4], WALK_RGB), // 2 ARGB 4444
        row(Some(A1R5G5B5), [5, 5, 5, 1], WALK_RGB), // 3 ARGB 1555
        row(None, [8, 8, 8, 0], WALK_RGB),           // 4 RGB 888
        row(Some(R5G6B5), [5, 6, 5, 0], WALK_RGB),   // 5 RGB 565
        row(Some(X1R5G5B5), [5, 5, 5, 0], WALK_RGB), // 6 RGB 555
        row(None, [0, 0, 32, 0], NONE),              // 7 R 32F
        row(Some(A8L8), [0, 0, 8, 8], WALK_LUMINANCE), // 8 AL 88
        row(Some(A4L4), [0, 0, 4, 4], WALK_LUMINANCE), // 9 AL 44
        row(Some(Al8), [0, 0, 8, 0], WALK_LUMINANCE), // 10 AL 8
        row(Some(L8), [0, 0, 8, 0], WALK_LUMINANCE), // 11 L 8
        row(Some(A8), [0, 0, 0, 8], WALK_RGB),       // 12 A 8
        row(None, [0; 4], NONE),                     // 13 P 8
        row(Some(V8U8), [0; 4], NONE),               // 14 VU 88
        row(None, [0; 4], NONE),                     // 15 DXT1
        row(None, [0; 4], NONE),                     // 16 DXT2
        row(None, [0; 4], NONE),                     // 17 DXT3
        row(None, [0; 4], NONE),                     // 18 DXT4
        row(None, [0; 4], NONE),                     // 19 DXT5
        row(None, [0; 4], NONE),                     // 20 DXTA
        row(None, [0; 4], NONE),                     // 21 DXTL
        row(None, [0; 4], NONE),                     // 22 DXTN
        row(None, [24, 8, 0, 0], NONE),              // 23 INTZ
        row(None, [8, 8, 8, 8], WALK_RGB | REVERSED), // 24 ABGR 8888
        row(None, [8, 8, 8, 0], WALK_RGB | REVERSED), // 25 BGR 888
        row(None, [8, 8, 0, 0], NONE),               // 26 UV 88
    ]
};

/// `AL 8`'s ordinal: its alpha mask is its R (luminance) mask.
const AL8_ORDINAL: usize = 10;

impl FormatRow {
    /// The `[B, G, R, A]` masks: the widths packed from bit 0 in the order
    /// B, G, R, A (the colour widths read `R, G, B` when reversed); `AL 8`'s
    /// alpha takes its R mask.
    fn masks(&self, ordinal: usize) -> [u32; 4] {
        let [b, g, r, a] = self.widths;
        let widths = if self.reversed {
            [r, g, b, a]
        } else {
            [b, g, r, a]
        };
        let mut shift = 0_u32;
        let mut out = widths.map(|w| {
            let ones = 1_u64
                .checked_shl(u32::from(w))
                .map_or(u64::MAX, |v| v.wrapping_sub(1));
            let mask = ones.checked_shl(shift).unwrap_or(0);
            shift = shift.saturating_add(u32::from(w));
            u32::try_from(mask & u64::from(u32::MAX)).unwrap_or(0)
        });
        if ordinal == AL8_ORDINAL {
            out[3] = out[2];
        }
        out
    }
}

impl DdsFormat {
    /// The walk over the formats eligible for the RGB (`luminance` false) or
    /// luminance lookup, in ordinal order: each row's format and masks.
    fn walk(luminance: bool) -> impl Iterator<Item = (Option<Self>, [u32; 4])> {
        FORMAT_ROWS
            .iter()
            .enumerate()
            .filter(move |(_, r)| if luminance { r.luminance } else { r.rgb })
            .map(|(i, r)| (r.format, r.masks(i)))
    }

    /// The client's pixel format ordinal.
    pub const fn gr_pixel_format(self) -> u32 {
        match self {
            Self::A8R8G8B8 => 0,
            Self::X8R8G8B8 => 1,
            Self::A4R4G4B4 => 2,
            Self::A1R5G5B5 => 3,
            Self::R5G6B5 => 5,
            Self::X1R5G5B5 => 6,
            Self::A8L8 => 8,
            Self::A4L4 => 9,
            Self::Al8 => 10,
            Self::L8 => 11,
            Self::A8 => 12,
            Self::V8U8 => 14,
            Self::Block(format) => format.gr_pixel_format(),
        }
    }

    /// Bits per texel.
    pub const fn bits_per_texel(self) -> u32 {
        match self {
            Self::A8R8G8B8 | Self::X8R8G8B8 => 32,
            Self::A4R4G4B4
            | Self::A1R5G5B5
            | Self::R5G6B5
            | Self::X1R5G5B5
            | Self::A8L8
            | Self::V8U8 => 16,
            Self::A4L4 | Self::Al8 | Self::L8 | Self::A8 => 8,
            Self::Block(format) => format.bits_per_texel(),
        }
    }

    /// The block edge: 4 for the block formats, 1 for the rest.
    const fn block_dim(self) -> u32 {
        match self {
            Self::Block(_) => 4,
            _ => 1,
        }
    }

    /// `[B, G, R, A]` masks and whether R is luminance, for the formats that
    /// decode texel by texel.
    fn texel_masks(self) -> Option<([u32; 4], bool)> {
        FORMAT_ROWS
            .iter()
            .enumerate()
            .find(|(_, r)| (r.rgb || r.luminance) && r.format == Some(self))
            .map(|(i, r)| (r.masks(i), r.luminance))
    }

    /// The format lookup from masks: the first eligible format whose masks
    /// equal `masks` (`[B, G, R, A]`); `None` when none does, or when the
    /// first match is a format Eden does not decode.
    fn from_masks(masks: [u32; 4], luminance: bool) -> Option<Self> {
        Self::walk(luminance)
            .find(|&(_, m)| m == masks)
            .and_then(|(f, _)| f)
    }
}

/// Why a `DDS ` file was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DdsError {
    /// Shorter than [`MIN_INPUT_LEN`].
    #[error("{len} bytes, below the {MIN_INPUT_LEN}-byte DDS minimum")]
    TooShort {
        /// The input length.
        len: usize,
    },
    /// A header read ran out of input. Unreachable past [`Self::TooShort`];
    /// kept so the cursor's error has a home.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The first four bytes are not `DDS `.
    #[error("magic {found:02x?} is not \"DDS \"")]
    BadMagic {
        /// What was there.
        found: [u8; 4],
    },
    /// `dwSize` is below `0x7c` and not `0x78`.
    #[error("header size {size:#x} is neither >= 0x7c nor 0x78")]
    HeaderSize {
        /// The declared size.
        size: u32,
    },
    /// `dwFlags` lacks one of `HEIGHT`, `WIDTH`, `PIXELFORMAT`.
    #[error("header flags {flags:#x} lack HEIGHT | WIDTH | PIXELFORMAT")]
    MissingFlags {
        /// The declared flags.
        flags: u32,
    },
    /// `MIPMAPCOUNT` is set and the count is zero.
    #[error("the mip count flag is set with a count of zero")]
    ZeroMipCount,
    /// `ddspf.dwSize` is not 32.
    #[error("pixel format size {size} is not 32")]
    PixelFormatSize {
        /// The declared size.
        size: u32,
    },
    /// `DDPF_FOURCC` and a non-zero `dwFourCC` disagree.
    #[error("pixel format flags {flags:#x} disagree with fourCC {fourcc:02x?}")]
    FourccFlagMismatch {
        /// `ddspf.dwFlags`.
        flags: u32,
        /// `ddspf.dwFourCC`.
        fourcc: [u8; 4],
    },
    /// A cube map or a volume texture (`dwCaps2`).
    #[error("caps2 {caps2:#x} marks a cube map or volume, not a flat image")]
    NotFlat {
        /// `dwCaps2`.
        caps2: u32,
    },
    /// A `dwFourCC` outside the client's eight.
    #[error("fourCC {fourcc:02x?} is not one of the client's eight")]
    UnknownFourcc {
        /// `ddspf.dwFourCC`.
        fourcc: [u8; 4],
    },
    /// `DDPF_BUMPDUDV` with anything but 16 bits and `VU 88`'s masks.
    #[error("bump format {bits} bits, masks {masks:x?} is not VU 88")]
    BumpFormat {
        /// `dwRGBBitCount`.
        bits: u32,
        /// R and G masks.
        masks: [u32; 2],
    },
    /// No client format has these masks.
    #[error("masks [B, G, R, A] {masks:x?} (luminance {luminance}) match no client format")]
    UnknownMasks {
        /// `[B, G, R, A]` after the flag gating.
        masks: [u32; 4],
        /// Whether the luminance table was searched.
        luminance: bool,
    },
    /// A zero width or height.
    #[error("dimensions {width}x{height} are degenerate")]
    DegenerateDimensions {
        /// Declared width.
        width: u32,
        /// Declared height.
        height: u32,
    },
    /// A side above the dimension cap.
    #[error("dimensions {width}x{height} exceed the {cap}-texel cap")]
    DimensionsOverCap {
        /// Declared width.
        width: u32,
        /// Declared height.
        height: u32,
        /// The cap in force.
        cap: u16,
    },
    /// The texels would start at or past the end of the input.
    #[error("texels at header size {header_size:#x} + 4 lie outside the {len}-byte input")]
    DataOffset {
        /// `dwSize`.
        header_size: u32,
        /// The input length.
        len: usize,
    },
    /// Level 0 does not fit in the input.
    #[error("level 0 needs {needed} bytes, {available} remain")]
    Truncated {
        /// Level 0's size.
        needed: u64,
        /// Bytes after the header.
        available: usize,
    },
    /// The format has no straight-`RGBA8` reading (`VU 88`).
    #[error("{format:?} is not a colour format")]
    NotColour {
        /// The format.
        format: DdsFormat,
    },
    /// The destination is not exactly `4 * width * height` bytes.
    #[error("destination is {given} bytes, level 0 decodes to {expected}")]
    DestinationSize {
        /// The bytes level 0 decodes to.
        expected: usize,
        /// The slice given.
        given: usize,
    },
    /// The block expander refused.
    #[error(transparent)]
    Rgba(#[from] RgbaError),
}

/// A validated `DDS ` texture, borrowing its level-0 texels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DdsImage<'a> {
    /// Level-0 width, `1..=`[`DEFAULT_DIMENSION_CAP`].
    pub width: u32,
    /// Level-0 height, `1..=`[`DEFAULT_DIMENSION_CAP`].
    pub height: u32,
    /// The pixel format, as classified from the header.
    pub format: DdsFormat,
    /// Levels present, `1..=`[`level_count`]`(width, height)`: the declared
    /// count less any that do not fit, clamped like the client's.
    pub levels: u32,
    /// Level 0's texels in the file's layout, exactly one level long.
    pub level0: &'a [u8],
}

impl<'a> DdsImage<'a> {
    /// Validates `bytes` as a `DDS ` texture at [`DEFAULT_DIMENSION_CAP`].
    ///
    /// # Errors
    ///
    /// Every [`DdsError`] but the decode-side ones; see the module docs for
    /// which check each mirrors.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DdsError> {
        Self::parse_capped(bytes, DEFAULT_DIMENSION_CAP)
    }

    /// [`Self::parse`] with an explicit dimension cap.
    ///
    /// # Errors
    ///
    /// As [`Self::parse`].
    pub fn parse_capped(bytes: &'a [u8], cap: u16) -> Result<Self, DdsError> {
        if bytes.len() < MIN_INPUT_LEN {
            return Err(DdsError::TooShort { len: bytes.len() });
        }
        let mut cur = Cursor::new(bytes);
        let magic = cur.array::<4>()?;
        if magic != DDS_MAGIC {
            return Err(DdsError::BadMagic { found: magic });
        }
        let header_size = cur.u32_le()?;
        let flags = cur.u32_le()?;
        let height = cur.u32_le()?;
        let width = cur.u32_le()?;
        cur.skip(8)?; // dwPitchOrLinearSize, dwDepth
        let mip_count = cur.u32_le()?;
        cur.skip(44)?; // dwReserved1[11]
        let pf_size = cur.u32_le()?;
        let pf_flags = cur.u32_le()?;
        let fourcc = cur.array::<4>()?;
        let bits = cur.u32_le()?;
        let [r_mask, g_mask, b_mask, a_mask] =
            [cur.u32_le()?, cur.u32_le()?, cur.u32_le()?, cur.u32_le()?];
        cur.skip(4)?; // dwCaps
        let caps2 = cur.u32_le()?;

        if header_size < HEADER_SIZE && header_size != LEGACY_HEADER_SIZE {
            return Err(DdsError::HeaderSize { size: header_size });
        }
        if flags & DDSD_REQUIRED != DDSD_REQUIRED {
            return Err(DdsError::MissingFlags { flags });
        }
        let has_mips = flags & DDSD_MIPMAPCOUNT != 0;
        if has_mips && mip_count == 0 {
            return Err(DdsError::ZeroMipCount);
        }
        if pf_size != PIXEL_FORMAT_SIZE {
            return Err(DdsError::PixelFormatSize { size: pf_size });
        }
        if (pf_flags & DDPF_FOURCC != 0) != (fourcc != [0; 4]) {
            return Err(DdsError::FourccFlagMismatch {
                flags: pf_flags,
                fourcc,
            });
        }
        if caps2 & (DDSCAPS2_CUBEMAP | DDSCAPS2_VOLUME) != 0 {
            return Err(DdsError::NotFlat { caps2 });
        }

        let format = classify(pf_flags, fourcc, bits, [r_mask, g_mask, b_mask, a_mask])?;

        if width == 0 || height == 0 {
            return Err(DdsError::DegenerateDimensions { width, height });
        }
        if width > u32::from(cap) || height > u32::from(cap) {
            return Err(DdsError::DimensionsOverCap { width, height, cap });
        }

        let data_at = header_size
            .checked_add(4)
            .and_then(|at| usize::try_from(at).ok())
            .filter(|&at| at <= bytes.len())
            .ok_or(DdsError::DataOffset {
                header_size,
                len: bytes.len(),
            })?;
        let data = bytes.get(data_at..).unwrap_or_default();
        // Widening: the length of a slice fits in a u64 on every target.
        let available = data.len() as u64;

        let declared = if has_mips { mip_count } else { 1 };
        let mut levels = declared.min(level_count(width, height));
        while levels > 0 && chain_bytes(format, width, height, levels) > available {
            levels = levels.saturating_sub(1);
        }
        let first_len = level_bytes(format, width, height, 0);
        let truncated = DdsError::Truncated {
            needed: first_len,
            available: data.len(),
        };
        if levels == 0 {
            return Err(truncated);
        }
        // Fits: `first_len <= available`, which is a usize.
        let first = usize::try_from(first_len)
            .ok()
            .and_then(|len| data.get(..len))
            .ok_or(truncated)?;

        Ok(Self {
            width,
            height,
            format,
            levels,
            level0: first,
        })
    }

    /// Expands level 0 to straight `R8G8B8A8`, row-major, top row first.
    ///
    /// `dst` must be exactly [`rgba8_len`]`(width, height)` bytes.
    ///
    /// # Errors
    ///
    /// [`DdsError::DestinationSize`] for a wrongly sized `dst`;
    /// [`DdsError::NotColour`] for `VU 88`; [`DdsError::Rgba`] if the block
    /// expander refuses.
    pub fn decode_level0_into(&self, dst: &mut [u8]) -> Result<(), DdsError> {
        let expected = rgba8_len(self.width, self.height).ok_or(DdsError::DestinationSize {
            expected: usize::MAX,
            given: dst.len(),
        })?;
        if dst.len() != expected {
            return Err(DdsError::DestinationSize {
                expected,
                given: dst.len(),
            });
        }
        if let DdsFormat::Block(format) = self.format {
            return Ok(expand_into(
                format,
                self.width,
                self.height,
                self.level0,
                dst,
            )?);
        }
        let (masks, luminance) = self.format.texel_masks().ok_or(DdsError::NotColour {
            format: self.format,
        })?;
        let [b_mask, g_mask, r_mask, a_mask] = masks;
        // 8, 16 or 32 bits: whole bytes.
        let texel_bytes = usize::try_from(self.format.bits_per_texel() >> 3).unwrap_or(4);
        // `parse` sized `level0` as `width * height * texel_bytes` and `dst`
        // is `width * height * 4`, so the two zips visit the same texels.
        for (src, px) in self
            .level0
            .chunks_exact(texel_bytes)
            .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        {
            let word = src
                .iter()
                .rev()
                .fold(0u32, |acc, &byte| acc.wrapping_shl(8) | u32::from(byte));
            let red = unorm(word, r_mask).unwrap_or(0);
            let (green, blue) = if luminance {
                (red, red)
            } else {
                (
                    unorm(word, g_mask).unwrap_or(0),
                    unorm(word, b_mask).unwrap_or(0),
                )
            };
            let alpha = unorm(word, a_mask).unwrap_or(u8::MAX);
            px.copy_from_slice(&[red, green, blue, alpha]);
        }
        Ok(())
    }
}

/// Step 6 of the module docs: the pixel format from `ddspf`. `masks` is the
/// file's `[R, G, B, A]`.
fn classify(
    pf_flags: u32,
    fourcc: [u8; 4],
    bits: u32,
    masks: [u32; 4],
) -> Result<DdsFormat, DdsError> {
    let [r_mask, g_mask, b_mask, a_mask] = masks;
    if pf_flags & DDPF_FOURCC != 0 {
        return TextureFormat::from_fourcc(fourcc)
            .map(DdsFormat::Block)
            .ok_or(DdsError::UnknownFourcc { fourcc });
    }
    if pf_flags & DDPF_BUMPDUDV != 0 {
        if bits != 16 || r_mask != 0xff || g_mask != 0xff00 {
            return Err(DdsError::BumpFormat {
                bits,
                masks: [r_mask, g_mask],
            });
        }
        return Ok(DdsFormat::V8U8);
    }
    let alpha_only = pf_flags & DDPF_ALPHA != 0;
    let luminance = pf_flags & DDPF_LUMINANCE != 0;
    let colour = !alpha_only && !luminance;
    let gated = [
        if colour { b_mask } else { 0 },
        if colour { g_mask } else { 0 },
        if alpha_only { 0 } else { r_mask },
        if pf_flags & (DDPF_ALPHAPIXELS | DDPF_ALPHA) != 0 {
            a_mask
        } else {
            0
        },
    ];
    DdsFormat::from_masks(gated, luminance).ok_or(DdsError::UnknownMasks {
        masks: gated,
        luminance,
    })
}

/// The game's level count: for `m = max(width, height)`, the high bit's
/// position plus one, plus one more when `m` is not a power of two and the bit
/// below the high bit is set. So `3` gives 3 and `6` gives 4 — one more than
/// the halving chain has. 0 for a zero side.
pub fn level_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return 0;
    }
    let m = width.max(height);
    let high = u32::BITS
        .saturating_sub(1)
        .saturating_sub(m.leading_zeros());
    let round_up = high != 0 && !m.is_power_of_two() && (m >> high.saturating_sub(1)) & 1 != 0;
    high.saturating_add(1).saturating_add(u32::from(round_up))
}

/// Bytes of `level` of a `format` texture, in `u64`.
fn level_bytes(format: DdsFormat, width: u32, height: u32, level: u32) -> u64 {
    let block = format.block_dim();
    let axis = |dim: u32| -> u64 {
        let v = dim.checked_shr(level).unwrap_or(0);
        // Align up to the block; 0 becomes a block.
        u64::from(v.max(1))
            .div_ceil(u64::from(block))
            .saturating_mul(u64::from(block))
    };
    axis(width)
        .saturating_mul(u64::from(format.bits_per_texel()))
        .saturating_mul(axis(height))
        >> 3
}

/// Bytes the first `levels` levels occupy.
fn chain_bytes(format: DdsFormat, width: u32, height: u32, levels: u32) -> u64 {
    (0..levels).fold(0u64, |sum, level| {
        sum.saturating_add(level_bytes(format, width, height, level))
    })
}

/// The unsigned-normalized value of `mask`'s bits of `v` at 8 bits,
/// round-to-nearest; `None` for an absent channel.
#[allow(
    clippy::integer_division,
    reason = "round-to-nearest integer rescale; max is non-zero"
)]
fn unorm(v: u32, mask: u32) -> Option<u8> {
    if mask == 0 {
        return None;
    }
    let shift = mask.trailing_zeros();
    let max = u64::from(mask >> shift);
    let x = u64::from((v & mask) >> shift);
    // x <= max < 2^32, so nothing saturates and the quotient is at most 255.
    let scaled = x.saturating_mul(255).saturating_add(max / 2);
    u8::try_from(scaled.checked_div(max)?).ok()
}

#[cfg(test)]
mod tests;
