//! The eight block formats an ATEX container can hold, and the
//! renderer-neutral descriptor that crosses out of `eden-assets`.
//!
//! Nothing here names a graphics API. There is deliberately **no**
//! `From<TextureFormat>` for any `vulkano` type in this crate, and there must
//! never be one: such an impl is a dependency even though it reads as a table,
//! and it is the easiest way to break the parser / renderer boundary by accident.
//! The mapping belongs in `eden-render`, which is the only crate allowed to
//! name it.

use crate::composite::SlotFormat;

/// Bytes in one 32-bit word of a decoded block. The whole ATEX decode path is
/// word-granular: every literal is a `u32`, and a block is two or four of them.
pub const WORD_BYTES: usize = 4;

/// Texels along one edge of a block, both axes.
pub const BLOCK_DIM: u32 = 4;

/// The eight block formats an ATEX/ATTX container can hold.
///
/// **Closed set, deliberately not `#[non_exhaustive]`.** The client accepts
/// exactly these eight subformat `FourCC`s, all four bytes compared, so a
/// ninth `FourCC` is not a forward-compatibility case — it is a corrupt file.
/// An unrecognised `FourCC` becomes [`super::AtexError::UnknownSubformat`],
/// never a variant.
///
/// That is the opposite choice from
/// [`ChunkTag::Unknown`](crate::map::ChunkTag::Unknown), which carries an
/// unrecognised id forward. The rule that reconciles them: **carry forward
/// where retail carries forward, refuse where retail refuses.** Retail refuses
/// here.
///
/// Deliberately absent: `has_alpha()` and `is_srgb()`. Whether a texel carries
/// alpha is a property of the client's decode per format, which lives in
/// [`rgba`](super::rgba) (`DXTL` and `DXTN` come out opaque, `DXT1` only on
/// its punch-through index), and sRGB-ness is not known.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TextureFormat {
    /// `DXT1`. Pixel format 15, 4 bits/texel, 8-byte blocks.
    Dxt1,
    /// `DXT2`. Pixel format 16, 8 bits/texel, 16-byte blocks.
    ///
    /// The client distinguishes this from [`Dxt3`](Self::Dxt3).
    Dxt2,
    /// `DXT3`. Pixel format 17, 8 bits/texel, 16-byte blocks.
    Dxt3,
    /// `DXT4`. Pixel format 18, 8 bits/texel, 16-byte blocks.
    ///
    /// The client distinguishes this from [`Dxt5`](Self::Dxt5).
    Dxt4,
    /// `DXT5`. Pixel format 19, 8 bits/texel, 16-byte blocks.
    Dxt5,
    /// `DXTA`. Pixel format 20, 4 bits/texel, 8-byte blocks.
    ///
    /// A single interpolated-endpoint half, BC4-shaped, with no colour half at
    /// all — [`block_layout`](Self::block_layout) reports exactly that, and it
    /// is why the block is 8 bytes.
    Dxta,
    /// `DXTL`. Pixel format 21, 8 bits/texel, 16-byte blocks.
    ///
    /// The leading half is `BC4`-shaped luminance `L`, which the client folds
    /// into the colour: `rgb = (c * L + 0x80) / 255`, alpha `255`. See
    /// [`rgba`](super::rgba) for the client read.
    Dxtl,
    /// `DXTN`. Pixel format 22, 8 bits/texel, 16-byte blocks.
    ///
    /// A swizzled normal map: the client decodes it as `DXT5` and moves the
    /// leading half's value into red, alpha `255`. See [`rgba`](super::rgba)
    /// for the client read.
    Dxtn,
}

impl TextureFormat {
    /// Every variant, in pixel format order. Exists so a test can sweep
    /// the closed set without restating it.
    pub const ALL: [Self; 8] = [
        Self::Dxt1,
        Self::Dxt2,
        Self::Dxt3,
        Self::Dxt4,
        Self::Dxt5,
        Self::Dxta,
        Self::Dxtl,
        Self::Dxtn,
    ];

    /// The `FourCC` this format is spelled with on disk.
    #[must_use]
    pub const fn fourcc(self) -> [u8; 4] {
        match self {
            Self::Dxt1 => *b"DXT1",
            Self::Dxt2 => *b"DXT2",
            Self::Dxt3 => *b"DXT3",
            Self::Dxt4 => *b"DXT4",
            Self::Dxt5 => *b"DXT5",
            Self::Dxta => *b"DXTA",
            Self::Dxtl => *b"DXTL",
            Self::Dxtn => *b"DXTN",
        }
    }

    /// The format an ATEX `subformat` word names, or `None` if it names none
    /// of the eight.
    ///
    /// **All four bytes are compared.**
    #[must_use]
    pub const fn from_fourcc(subformat: [u8; 4]) -> Option<Self> {
        match &subformat {
            b"DXT1" => Some(Self::Dxt1),
            b"DXT2" => Some(Self::Dxt2),
            b"DXT3" => Some(Self::Dxt3),
            b"DXT4" => Some(Self::Dxt4),
            b"DXT5" => Some(Self::Dxt5),
            b"DXTA" => Some(Self::Dxta),
            b"DXTL" => Some(Self::Dxtl),
            b"DXTN" => Some(Self::Dxtn),
            _ => None,
        }
    }

    /// The pixel format ordinal this format has in the client, `15..=22`.
    ///
    /// The client's number for the format. Same
    /// convention as
    /// [`SlotFormat::gr_pixel_format`](crate::composite::SlotFormat::gr_pixel_format).
    #[must_use]
    pub const fn gr_pixel_format(self) -> u32 {
        match self {
            Self::Dxt1 => 15,
            Self::Dxt2 => 16,
            Self::Dxt3 => 17,
            Self::Dxt4 => 18,
            Self::Dxt5 => 19,
            Self::Dxta => 20,
            Self::Dxtl => 21,
            Self::Dxtn => 22,
        }
    }

    /// Bits per texel, the quantity a level's size multiplies by.
    #[must_use]
    pub const fn bits_per_texel(self) -> u32 {
        match self {
            Self::Dxt1 | Self::Dxta => 4,
            Self::Dxt2 | Self::Dxt3 | Self::Dxt4 | Self::Dxt5 | Self::Dxtl | Self::Dxtn => 8,
        }
    }

    /// Bytes one decoded 4x4 block occupies.
    ///
    /// `block_bytes_agrees_with_bits_per_texel` and
    /// `block_bytes_agrees_with_block_layout` pin it.
    #[must_use]
    pub const fn block_bytes(self) -> u32 {
        match self {
            Self::Dxt1 | Self::Dxta => 8,
            Self::Dxt2 | Self::Dxt3 | Self::Dxt4 | Self::Dxt5 | Self::Dxtl | Self::Dxtn => 16,
        }
    }

    /// Which of a decoded block's two 8-byte halves this format has.
    ///
    /// See [`BlockLayout`] for what the halves are.
    #[must_use]
    pub const fn block_layout(self) -> BlockLayout {
        match self {
            Self::Dxt1 => BlockLayout {
                leading: false,
                trailing: true,
            },
            Self::Dxt2 | Self::Dxt3 | Self::Dxt4 | Self::Dxt5 | Self::Dxtl | Self::Dxtn => {
                BlockLayout {
                    leading: true,
                    trailing: true,
                }
            }
            Self::Dxta => BlockLayout {
                leading: true,
                trailing: false,
            },
        }
    }
}

impl From<SlotFormat> for TextureFormat {
    /// A composite slot's destination format, named in this module's
    /// vocabulary.
    ///
    /// [`SlotFormat`] describes the two formats the *compositor's* atlases
    /// are built in; [`TextureFormat`] describes the eight an *archive record*
    /// can hold. They are different questions with an overlapping answer, so
    /// this is a widening, not a parallel type — a caller that has planned a
    /// composite (`crate::composite::plan`) and now needs to size or decode
    /// its work texture crosses here rather than re-deriving block sizes.
    fn from(slot: SlotFormat) -> Self {
        match slot {
            SlotFormat::Dxt1 => Self::Dxt1,
            SlotFormat::Dxt5 => Self::Dxt5,
        }
    }
}

/// Which of a decoded block's two 8-byte halves a format has, and therefore
/// where each lands in the decoded buffer.
///
/// A decoded block is one or two 8-byte halves, always in this order:
///
/// | half | present when | at |
/// |---|---|---|
/// | leading | [`BlockLayout::leading`] | byte 0 |
/// | trailing | [`BlockLayout::trailing`] | byte 0 or 8, depending on the leading half |
///
/// # What the halves are
///
/// Assumed: the trailing half is the **colour** half — the endpoint pair and
/// index word of a BC1-shaped block. [`TextureFormat::Dxt1`] has only the
/// trailing half and a DXT1 block is exactly that, and DXT3/DXT5 place their
/// alpha half first on disk, which is where the leading half sits here. So for
/// [`TextureFormat::Dxt1`] through [`TextureFormat::Dxt5`] and
/// [`TextureFormat::Dxta`] the decoded layout coincides with the published DDS
/// block layout.
///
/// For [`TextureFormat::Dxtl`] the leading half is luminance, and for
/// [`TextureFormat::Dxtn`] it is the normal map's red channel; see
/// [`rgba`](super::rgba).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BlockLayout {
    /// The block has a leading 8-byte half at byte 0.
    pub leading: bool,
    /// The block has a trailing 8-byte half, at byte 8 if [`Self::leading`]
    /// is set and byte 0 otherwise.
    pub trailing: bool,
}

impl BlockLayout {
    /// Byte offset of the trailing half within a block. Meaningless unless
    /// [`Self::trailing`] is set.
    #[must_use]
    pub const fn trailing_offset(self) -> usize {
        if self.leading { 8 } else { 0 }
    }

    /// Bytes one block occupies under this layout.
    #[must_use]
    pub const fn block_bytes(self) -> usize {
        let leading: usize = if self.leading { 8 } else { 0 };
        let trailing: usize = if self.trailing { 8 } else { 0 };
        leading.saturating_add(trailing)
    }
}

/// Renderer-neutral description of a decoded texture: no pixels, no lifetime,
/// no graphics-API type.
///
/// This is the type the `eden-assets` → `eden-render` boundary is about. It is
/// plain `Copy` data on purpose: a renderer can hold it, hash it, or put it in
/// a cache key without borrowing anything this crate owns.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextureDesc {
    /// Texel width of level 0, `1..=u16::MAX`. Never zero — see
    /// [`super::AtexError::DegenerateDimensions`].
    pub width: u16,
    /// Texel height of level 0, `1..=u16::MAX`. Never zero.
    pub height: u16,
    /// The block format every level is encoded in.
    pub format: TextureFormat,
    /// Mip levels actually present, `1..=`[`MAX_LEVELS`](super::MAX_LEVELS).
    ///
    /// This is **not** always the full chain: the client accepts a file whose
    /// records stop exactly at the end of the buffer even when the dimensions
    /// call for more levels, so this counts records present rather than
    /// levels implied. Compare against [`full_level_count`].
    pub levels: u8,
}

impl TextureDesc {
    /// Texel dimensions of `level`, floored at 1 in each axis.
    ///
    /// A level is `dim >> level`, with `0` treated as `1`. Levels
    /// beyond 31 cannot arise here (a `u16` dimension exhausts at 16) but are
    /// handled rather than shifted, because a shift past the width is UB in C
    /// and a panic in Rust, and neither is an acceptable answer to a
    /// file-controlled level index.
    #[must_use]
    pub fn level_dimensions(&self, level: u8) -> (u32, u32) {
        (shrink(self.width, level), shrink(self.height, level))
    }

    /// Number of 4x4 blocks in `level`.
    #[must_use]
    pub fn level_blocks(&self, level: u8) -> u64 {
        let (w, h) = self.level_dimensions(level);
        // Both operands are at most `u16::MAX`, so `div_ceil` cannot overflow
        // and the product is at most `16384 * 16384`.
        u64::from(w.div_ceil(BLOCK_DIM)).saturating_mul(u64::from(h.div_ceil(BLOCK_DIM)))
    }

    /// Bytes one decoded level occupies, block-aligned.
    ///
    /// A level takes `align_up(max(w >> level, 1), 4) * bits *
    /// align_up(max(h >> level, 1), 4) >> 3` bytes, in 64 bits. A 1x1
    /// block-compressed mip therefore occupies a full block, which is the
    /// non-obvious part and the reason this is not `w * h * bits / 8`.
    ///
    /// `u64` throughout, and that width is the point: the widest input the
    /// format can express — 65535 x 65535 at 16-byte blocks — is about
    /// 4.3 GB, a number that *fits* and can be compared against a budget
    /// rather than wrapping into a small one.
    #[must_use]
    pub fn level_bytes(&self, level: u8) -> u64 {
        self.level_blocks(level)
            .saturating_mul(u64::from(self.format.block_bytes()))
    }

    /// Bytes the whole present chain occupies. **Call this before
    /// allocating.**
    ///
    /// This is the number a caller compares against its own budget. Nothing in
    /// this module enforces a byte budget itself: [`super::AtexImage::parse`]
    /// bounds the *dimensions* (which is what stops a 20-byte file from
    /// describing an 18 GB decode), and
    /// [`super::AtexImage::decode_level_into`] writes into a caller-supplied
    /// slice, so the decoder has no allocation to bound.
    #[must_use]
    pub fn decoded_len(&self) -> u64 {
        let mut total = 0u64;
        let mut level = 0u8;
        while level < self.levels {
            total = total.saturating_add(self.level_bytes(level));
            level = level.saturating_add(1);
        }
        total
    }
}

/// The number of mip levels `width` x `height` implies: levels run until both
/// `width >> n` and `height >> n` are zero.
///
/// This is the termination condition of the client's walk, i.e.
/// `max(bit_width(width), bit_width(height))`. 512x512 gives 10 and 256x256
/// gives 9.
///
/// A file may legitimately carry **fewer** records than this — see
/// [`TextureDesc::levels`].
#[must_use]
pub fn full_level_count(width: u16, height: u16) -> u8 {
    let bits =
        |v: u16| u8::try_from(u16::BITS.saturating_sub(v.leading_zeros())).unwrap_or(u8::MAX);
    bits(width).max(bits(height))
}

/// `max(v >> level, 1)`, with a level past the width of the type yielding 1
/// rather than panicking.
fn shrink(v: u16, level: u8) -> u32 {
    u32::from(v)
        .checked_shr(u32::from(level))
        .unwrap_or(0)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::{TextureDesc, TextureFormat, full_level_count};
    use crate::composite::SlotFormat;

    fn desc(width: u16, height: u16, format: TextureFormat) -> TextureDesc {
        TextureDesc {
            width,
            height,
            format,
            levels: full_level_count(width, height),
        }
    }

    #[test]
    fn fourcc_round_trips_for_every_format() {
        for format in TextureFormat::ALL {
            assert_eq!(TextureFormat::from_fourcc(format.fourcc()), Some(format));
        }
    }

    #[test]
    fn the_format_set_is_closed_at_eight() {
        // Masking to `TXD` and switching on the high byte would accept these;
        // the client does not, and neither do we.
        for bad in [*b"DXT0", *b"DXT6", *b"DXTB", *b"DXTZ", *b"dxt1", *b"ATEX"] {
            assert_eq!(TextureFormat::from_fourcc(bad), None, "{bad:02x?}");
        }
    }

    #[test]
    fn gr_pixel_formats_are_contiguous_fifteen_to_twenty_two() {
        let ordinals: Vec<u32> = TextureFormat::ALL
            .iter()
            .map(|f| f.gr_pixel_format())
            .collect();
        assert_eq!(ordinals, (15..=22).collect::<Vec<_>>());
    }

    #[test]
    fn block_bytes_agrees_with_bits_per_texel() {
        for format in TextureFormat::ALL {
            assert_eq!(
                format.block_bytes(),
                format.bits_per_texel().saturating_mul(2),
                "{format:?}"
            );
        }
    }

    #[test]
    fn block_bytes_agrees_with_block_layout() {
        for format in TextureFormat::ALL {
            assert_eq!(
                usize::try_from(format.block_bytes()).unwrap(),
                format.block_layout().block_bytes(),
                "{format:?}"
            );
        }
    }

    #[test]
    fn only_dxt1_lacks_a_leading_half_and_only_dxta_lacks_a_trailing_one() {
        for format in TextureFormat::ALL {
            let layout = format.block_layout();
            assert_eq!(
                layout.leading,
                format != TextureFormat::Dxt1,
                "leading half, {format:?}"
            );
            assert_eq!(
                layout.trailing,
                format != TextureFormat::Dxta,
                "trailing half, {format:?}"
            );
        }
    }

    #[test]
    fn level_count_matches_the_shipped_textures() {
        assert_eq!(full_level_count(512, 512), 10);
        assert_eq!(full_level_count(256, 256), 9);
    }

    #[test]
    fn level_count_takes_the_larger_axis() {
        assert_eq!(full_level_count(1, 1), 1);
        assert_eq!(full_level_count(512, 1), 10);
        assert_eq!(full_level_count(1, 256), 9);
        assert_eq!(full_level_count(u16::MAX, u16::MAX), 16);
        // Not a power of two: 640 needs 10 bits.
        assert_eq!(full_level_count(640, 480), 10);
    }

    #[test]
    fn a_one_by_one_mip_still_occupies_a_whole_block() {
        let d = desc(512, 512, TextureFormat::Dxt1);
        // Levels 7..9 are 4x4, 2x2 and 1x1 texels; all three cost one block.
        for level in 7..=9 {
            assert_eq!(d.level_bytes(level), 8, "level {level}");
        }
    }

    #[test]
    fn level_dimensions_floor_at_one() {
        let d = desc(8, 2, TextureFormat::Dxt5);
        assert_eq!(d.level_dimensions(0), (8, 2));
        assert_eq!(d.level_dimensions(1), (4, 1));
        assert_eq!(d.level_dimensions(2), (2, 1));
        assert_eq!(d.level_dimensions(3), (1, 1));
        // Past the chain, and past the width of the type: still 1, no panic.
        assert_eq!(d.level_dimensions(31), (1, 1));
        assert_eq!(d.level_dimensions(u8::MAX), (1, 1));
    }

    #[test]
    fn non_multiple_of_four_dimensions_round_up_to_whole_blocks() {
        let d = desc(5, 3, TextureFormat::Dxt1);
        // 5x3 texels is 2x1 blocks, not 1x1.
        assert_eq!(d.level_blocks(0), 2);
        assert_eq!(d.level_bytes(0), 16);
    }

    /// The bound the module docs quote for the shipped cap. Stated as an
    /// exact number so it cannot drift silently.
    #[test]
    fn decoded_len_at_the_default_cap_is_ninety_megabytes() {
        let d = desc(8192, 8192, TextureFormat::Dxt5);
        assert_eq!(d.levels, 14);
        assert_eq!(d.level_bytes(0), 64 * 1024 * 1024);
        assert_eq!(d.decoded_len(), 89_478_512);
    }

    /// The bound the module docs quote for the widest input the *format* can
    /// express, which is what matters when the cap is raised.
    #[test]
    fn decoded_len_at_the_widest_representable_input_fits_in_u64() {
        let d = desc(u16::MAX, u16::MAX, TextureFormat::Dxt5);
        assert_eq!(d.levels, 16);
        assert_eq!(d.level_bytes(0), 4_294_967_296);
        assert_eq!(d.decoded_len(), 5_726_623_072);
        // The whole point of the 64-bit width: it fits, so it can be
        // compared against a budget rather than having already wrapped.
        assert!(d.decoded_len() < u64::from(u32::MAX).saturating_mul(2));
    }

    #[test]
    fn slot_formats_widen_into_texture_formats() {
        assert_eq!(TextureFormat::from(SlotFormat::Dxt1), TextureFormat::Dxt1);
        assert_eq!(TextureFormat::from(SlotFormat::Dxt5), TextureFormat::Dxt5);
        for slot in [SlotFormat::Dxt1, SlotFormat::Dxt5] {
            assert_eq!(
                TextureFormat::from(slot).gr_pixel_format(),
                slot.gr_pixel_format(),
                "{slot:?}"
            );
        }
    }
}
