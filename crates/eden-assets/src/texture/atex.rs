//! The ATEX/ATTX container: header, mip-level record chain, and the literal
//! decode.
//!
//! Parsing is zero-copy and allocates a bounded, tiny index; decoding is a
//! separate, explicit call that allocates nothing at all. The two phases are
//! deliberately not fused — see the [module docs](super) for why, and for the
//! three parser questions this file's behaviour answers.

use eden_core::{Cursor, CursorError};

use super::format::{TextureDesc, TextureFormat, WORD_BYTES};
use super::subcode;

/// The container magic for an ordinary texture record.
pub const ATEX_MAGIC: [u8; 4] = *b"ATEX";

/// The container magic for a terrain-atlas texture record.
pub const ATTX_MAGIC: [u8; 4] = *b"ATTX";

/// Bytes of fixed header before the first level record: magic, subformat,
/// `u16` width, `u16` height.
pub const HEADER_LEN: usize = 12;

/// Bytes of prologue in every level record: `u32 size`, `u32 flags`. `size`
/// counts these eight, so a record is self-delimiting.
pub const LEVEL_PROLOGUE_LEN: usize = 8;

/// The smallest input [`AtexImage::parse`] will look at: `0x14`.
///
/// The client refuses anything shorter: the 12-byte header plus one level
/// record's 8-byte prologue.
pub const MIN_INPUT_LEN: usize = HEADER_LEN + LEVEL_PROLOGUE_LEN;

/// The smallest `size` a level record may declare. `size < 9 ⇒ refuse`, i.e.
/// the 8-byte prologue plus at least one payload byte.
pub const MIN_LEVEL_SIZE: u32 = 9;

/// The largest `flags` a level record may declare. `flags > 0x1F ⇒ refuse`,
/// validated before any decode runs. The five bits are the sub-code mask the
/// decoder dispatches on.
pub const MAX_LEVEL_FLAGS: u32 = 0x1F;

/// The most level records any ATEX file can carry.
///
/// Not a policy limit — a consequence of the format. Dimensions are `u16`, and
/// the walk stops as soon as both `width >> n` and `height >> n` are zero, so
/// `n` cannot exceed 16. This is what bounds [`AtexImage::parse`]'s only
/// allocation.
pub const MAX_LEVELS: usize = 16;

/// The dimension cap [`AtexImage::parse`] is normally given.
///
/// The largest texture the client ships is the 2048x2048 terrain atlas, so this
/// is three doublings of headroom. It is a *suggestion*: the cap is a parameter
/// because the budget belongs to the caller, and [`TextureDesc::decoded_len`]
/// is the real defence.
pub const DEFAULT_DIMENSION_CAP: u16 = 8192;

/// Which of the two container magics a file carries.
///
/// Both reach the same parser, which treats them identically from that point on
/// — but they are distinct on disk and the distinction is free to keep. `ATTX`
/// marks the terrain atlas class, which is also the only class the 256x256
/// sub-code gate (`flags & 0x10`) applies to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AtexMagic {
    /// `ATEX`.
    Atex,
    /// `ATTX`.
    Attx,
}

impl AtexMagic {
    /// The magic a leading word names, or `None` for anything else.
    #[must_use]
    pub const fn from_bytes(magic: [u8; 4]) -> Option<Self> {
        match &magic {
            b"ATEX" => Some(Self::Atex),
            b"ATTX" => Some(Self::Attx),
            _ => None,
        }
    }

    /// The four bytes this magic is spelled with.
    #[must_use]
    pub const fn as_bytes(self) -> [u8; 4] {
        match self {
            Self::Atex => ATEX_MAGIC,
            Self::Attx => ATTX_MAGIC,
        }
    }
}

/// One mip level's record: its sub-code flags and its still-encoded payload.
///
/// The payload is borrowed from the input and is `size - 8` bytes — at least
/// one. Nothing has been decoded; see [`AtexImage::decode_level_into`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AtexLevel<'a> {
    /// The record's `flags` word, validated `<= `[`MAX_LEVEL_FLAGS`] at parse.
    ///
    /// Zero means the payload is a plain literal stream, which is the only
    /// case this module decodes. Each set bit selects a sub-code — see the
    /// [module docs](super).
    pub flags: u32,
    /// The record's payload, borrowed from the input.
    pub payload: &'a [u8],
}

/// A parsed ATEX/ATTX container: header fields plus a borrowed index of its
/// per-mip level records.
///
/// Parsing decodes nothing and copies nothing. The only allocation is the
/// level index, which the format bounds at [`MAX_LEVELS`] entries regardless
/// of how large the input is.
#[derive(Clone, Debug)]
pub struct AtexImage<'a> {
    magic: AtexMagic,
    format: TextureFormat,
    width: u16,
    height: u16,
    levels: Vec<AtexLevel<'a>>,
}

impl<'a> AtexImage<'a> {
    /// Walks `input` as an ATEX/ATTX container: the 12-byte header, then every
    /// level record.
    ///
    /// `cap` bounds both dimensions, and is checked **before any buffer
    /// exists** — that is the whole reason it is a parameter rather than a
    /// later concern. Pass [`DEFAULT_DIMENSION_CAP`] unless you have a reason
    /// not to.
    ///
    /// The walk reproduces the client's termination conditions exactly. It
    /// stops when the dimensions are exhausted (`width >> n == 0 && height >>
    /// n == 0`), **or** when a record ends exactly at the end of the input.
    /// The second case is not a truncation: retail returns success for it, so
    /// a file may legitimately carry fewer records than its dimensions imply,
    /// and [`TextureDesc::levels`] therefore counts records rather than
    /// implied levels.
    ///
    /// # Errors
    ///
    /// - [`AtexError::TooShort`] if `input` is under [`MIN_INPUT_LEN`].
    /// - [`AtexError::BadMagic`] / [`AtexError::UnknownSubformat`] for a
    ///   leading word or `FourCC` outside the closed sets.
    /// - [`AtexError::DegenerateDimensions`] for a zero axis. Retail accepts
    ///   this and reports zero levels; a zero-level texture is not a texture,
    ///   so Eden refuses it. This is the one deliberate divergence in the
    ///   walk.
    /// - [`AtexError::DimensionsTooLarge`] past `cap`.
    /// - [`AtexError::LevelSizeTooSmall`] / [`AtexError::LevelFlagsOutOfRange`]
    ///   for a malformed record.
    /// - [`AtexError::Cursor`] if any read runs past the end of `input`.
    pub fn parse(input: &'a [u8], cap: u16) -> Result<Self, AtexError> {
        if input.len() < MIN_INPUT_LEN {
            return Err(AtexError::TooShort { len: input.len() });
        }

        let mut cur = Cursor::new(input);
        let magic_bytes = cur.array::<4>()?;
        let magic =
            AtexMagic::from_bytes(magic_bytes).ok_or(AtexError::BadMagic { magic: magic_bytes })?;
        let subformat = cur.array::<4>()?;
        let format = TextureFormat::from_fourcc(subformat)
            .ok_or(AtexError::UnknownSubformat { subformat })?;
        let width = cur.u16_le()?;
        let height = cur.u16_le()?;

        if width == 0 || height == 0 {
            return Err(AtexError::DegenerateDimensions { width, height });
        }
        if width > cap || height > cap {
            return Err(AtexError::DimensionsTooLarge { width, height, cap });
        }

        let mut levels = Vec::new();
        loop {
            let index = u8::try_from(levels.len()).unwrap_or(u8::MAX);
            if exhausted(width, index) && exhausted(height, index) {
                break;
            }

            // The order of the checks: the prologue must be readable, then
            // `size >= 9`, then the record must fit, then `flags <= 0x1F`. Every one
            // is a hard refusal, so only which error surfaces depends on the order.
            let size = cur.u32_le()?;
            let flags = cur.u32_le()?;
            if size < MIN_LEVEL_SIZE {
                return Err(AtexError::LevelSizeTooSmall { level: index, size });
            }
            // `size` counts the prologue this cursor has already consumed, so
            // the payload is `size - 8`; the subtraction cannot underflow
            // because `size >= 9`. `Cursor::take` bounds-checks the length
            // against what remains.
            let payload_len =
                usize::try_from(size.saturating_sub(4).saturating_sub(4)).unwrap_or(usize::MAX);
            let payload = cur.take(payload_len)?;
            if flags > MAX_LEVEL_FLAGS {
                return Err(AtexError::LevelFlagsOutOfRange {
                    level: index,
                    flags,
                });
            }

            levels.push(AtexLevel { flags, payload });

            // Retail's `offset == bytes ⇒ success` exit. A record chain that
            // lands exactly on the end of the buffer is complete even if the
            // dimensions imply more levels.
            if cur.is_empty() {
                break;
            }
        }

        Ok(Self {
            magic,
            format,
            width,
            height,
            levels,
        })
    }

    /// Which of the two container magics this file carried.
    #[must_use]
    pub const fn magic(&self) -> AtexMagic {
        self.magic
    }

    /// The block format every level is encoded in.
    #[must_use]
    pub const fn format(&self) -> TextureFormat {
        self.format
    }

    /// Texel width of level 0. Never zero.
    #[must_use]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Texel height of level 0. Never zero.
    #[must_use]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Every level record, in file order.
    #[must_use]
    pub fn levels(&self) -> &[AtexLevel<'a>] {
        &self.levels
    }

    /// One level record, or `None` past the end of the chain.
    #[must_use]
    pub fn level(&self, level: u8) -> Option<&AtexLevel<'a>> {
        self.levels.get(usize::from(level))
    }

    /// The renderer-neutral descriptor for this image.
    ///
    /// `levels` is the number of records actually present, which the parse
    /// bounds at [`MAX_LEVELS`], so the `u8` cannot saturate.
    #[must_use]
    pub fn desc(&self) -> TextureDesc {
        TextureDesc {
            width: self.width,
            height: self.height,
            format: self.format,
            levels: u8::try_from(self.levels.len()).unwrap_or(u8::MAX),
        }
    }

    /// Decodes one level into `dst`, which must be exactly
    /// [`TextureDesc::level_bytes`] long.
    ///
    /// `dst` is caller-supplied, copied from `eden-compress::decompress_into`
    /// and for the same reason its module docs give: a decoder that never
    /// allocates has "maximum induced allocation: none" as a *structural*
    /// property rather than a promise. Size `dst` from [`Self::desc`], having
    /// already checked [`TextureDesc::decoded_len`] against your budget.
    ///
    /// # What is decoded
    ///
    /// **All five sub-code stages, plus the literal fill.** Bits `0x01`,
    /// `0x02`, `0x04`, `0x08` and `0x10` are implemented; see [`subcode`] for
    /// what each one is. `0x10`, the terrain atlas's block-mirroring pass,
    /// runs only when retail would run it (`DXT2`/`DXT3` at exactly 256x256 on
    /// the level's own size); outside that gate the bit is ignored, as retail
    /// ignores it.
    ///
    /// The output is the client's own in-memory block layout, which for
    /// `DXT1`..`DXT5` and `DXTA` coincides with the published DDS block
    /// layout. It is still block-compressed: this is not an RGBA expansion,
    /// and deliberately so — the blocks are what a GPU consumes, and
    /// expanding them here would quadruple the bound. The expansion is
    /// [`super::rgba`].
    ///
    /// # Allocation
    ///
    /// A literal level (`flags == 0`) allocates **nothing**. A level with
    /// sub-codes allocates the two per-block bitmaps, at most
    /// `dst.len() / 32 + 8` bytes — bounded by the destination the caller
    /// already holds, never by anything the file declares on its own. See
    /// [`subcode`]'s "Allocation".
    ///
    /// # The returned [`PayloadUse`], and why it is not `()`
    ///
    /// The sub-code stages share one bit stream, and the format carries **no
    /// checksum, no per-block length and no terminator**. A wrong code length,
    /// a dropped payload bit or a wrong format gate therefore does not fail —
    /// it desynchronises the stream, and every later symbol still decodes to
    /// something block-shaped.
    ///
    /// What the format does supply is a budget: the encoder sizes each
    /// payload to exactly the literal words the stages leave unclaimed. So a
    /// decode that claims the wrong number of blocks finishes at the wrong
    /// offset, and [`PayloadUse::residue`] is non-zero. It is the only
    /// integrity signal this format has, it costs nothing, and returning it is
    /// the reason a caller can tell a plausible decode from a correct one.
    ///
    /// A residue of zero is what every retail record produces. A non-zero
    /// residue on a record that came from the archive means the decoder is wrong;
    /// on a record from the network it means the record is.
    ///
    /// # Errors
    ///
    /// - [`AtexError::NoSuchLevel`] past the end of the chain.
    /// - [`AtexError::DestinationSize`] if `dst` is not exactly the right
    ///   length. It is not resized, and a short `dst` is not partially
    ///   filled.
    ///
    /// There is no sub-code refusal. All five stages are implemented, and the
    /// dimensions are passed down because the fifth needs them: the terrain
    /// gate is on the **level's** size, not the file's, and 4,096 blocks is
    /// 256x256 or 512x128 with no way to tell from the count.
    pub fn decode_level_into(&self, level: u8, dst: &mut [u8]) -> Result<PayloadUse, AtexError> {
        let present = u8::try_from(self.levels.len()).unwrap_or(u8::MAX);
        let record = self.level(level).ok_or(AtexError::NoSuchLevel {
            level,
            levels: present,
        })?;

        let desc = self.desc();
        let expected = desc.level_bytes(level);
        let given = u64::try_from(dst.len()).unwrap_or(u64::MAX);
        if given != expected {
            return Err(AtexError::DestinationSize {
                level,
                expected,
                given,
            });
        }

        let (width, height) = desc.level_dimensions(level);
        let blocks = usize::try_from(desc.level_blocks(level)).unwrap_or(usize::MAX);
        let (literal_start, read) = subcode::decode_level_into(
            self.format,
            record.flags,
            record.payload,
            blocks,
            width,
            height,
            dst,
        );
        Ok(PayloadUse::new(record.payload.len(), literal_start, read))
    }
}

/// How much of a level's payload a decode read.
///
/// See [`AtexImage::decode_level_into`] for why this is returned rather than
/// discarded: it is the only integrity signal the ATEX payload format has.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PayloadUse {
    /// Whole 32-bit words the level's payload holds. A trailing 1..3 bytes
    /// that cannot form a word are not counted: the stream end rounds down.
    pub words: usize,
    /// Whole words the decode read: the bit stream, then the literal fill.
    pub words_read: usize,
    /// How many of [`Self::words_read`] the literal fill took, i.e. how many
    /// block halves no sub-code stage claimed.
    ///
    /// Zero means every half was predicted, which is the one case in which a
    /// well-formed record leaves a residue — see [`Self::residue`].
    pub literal_words: usize,
}

impl PayloadUse {
    /// Counts whole words from three byte offsets.
    #[allow(
        clippy::integer_division,
        reason = "WORD_BYTES is a non-zero constant; whole words is the unit"
    )]
    const fn new(payload_len: usize, literal_start: usize, read: usize) -> Self {
        Self {
            words: payload_len / WORD_BYTES,
            words_read: read / WORD_BYTES,
            literal_words: read.saturating_sub(literal_start) / WORD_BYTES,
        }
    }

    /// Whole payload words the decode never read.
    ///
    /// **Zero for every well-formed record, with exactly one exception:** a
    /// level whose sub-codes claim *every* block half leaves **one** word. The
    /// bit reader always holds one word of look-ahead, and the literal stream
    /// begins one word behind it; when there is no literal data at all, that
    /// look-ahead word is past the end of the payload, so the reader stops
    /// early and the step-back lands one word short. Retail does the same
    /// thing and never notices, because it reads nothing from there.
    ///
    /// So the invariant a caller can rely on is
    /// `residue() == 0 || (residue() == 1 && literal_words == 0)`. Anything
    /// else means the bit stream and the literal fill disagree about where one
    /// ends and the other begins, which is what a desynchronised decode looks
    /// like.
    #[must_use]
    pub const fn residue(self) -> usize {
        self.words.saturating_sub(self.words_read)
    }

    /// Whether this decode consumed its payload exactly, allowing the single
    /// look-ahead word a fully-predicted level leaves. See [`Self::residue`].
    #[must_use]
    pub const fn is_exact(self) -> bool {
        self.residue() == 0 || (self.residue() == 1 && self.literal_words == 0)
    }
}

/// Whether `dim >> level` is zero, i.e. whether this axis has run out of mip
/// levels.
///
/// The test is `(width >> level) == 0`. A `u16` axis exhausts by level
/// 16, but the shift is done through `checked_shr` anyway, so a level index
/// that somehow grew past 31 yields "exhausted" rather than a panic.
fn exhausted(dim: u16, level: u8) -> bool {
    u32::from(dim).checked_shr(u32::from(level)).unwrap_or(0) == 0
}

/// Why an ATEX parse or decode failed.
///
/// `#[non_exhaustive]` on the error but **not** on
/// [`TextureFormat`]: the set of ways to be wrong is
/// open, the set of formats is closed. That asymmetry is deliberate.
///
/// Every variant carries its numbers as named fields rather than formatted
/// into a message. The two record defects are separate variants rather than
/// one `MalformedLevel { level, reason: &str }`, so the offending `size` and
/// `flags` survive into the diagnostic.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AtexError {
    /// A read ran past the end of the input.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The input is shorter than [`MIN_INPUT_LEN`]. The client's own first
    /// guard, kept as its own variant because it is a distinct check from a
    /// truncation discovered mid-walk.
    #[error("not an ATEX container: {len} bytes, need at least {MIN_INPUT_LEN}")]
    TooShort {
        /// How long the input actually was.
        len: usize,
    },

    /// The leading word was neither [`ATEX_MAGIC`] nor [`ATTX_MAGIC`].
    #[error("not an ATEX container (magic {magic:02x?})")]
    BadMagic {
        /// The four bytes actually present.
        magic: [u8; 4],
    },

    /// A `FourCC` outside the closed set of eight. Retail refuses this; so do
    /// we.
    #[error("unknown ATEX subformat {subformat:02x?}")]
    UnknownSubformat {
        /// The four bytes actually present.
        subformat: [u8; 4],
    },

    /// Zero width or height. Retail accepts this and yields zero levels; Eden
    /// does not, because a zero-level texture is not a texture.
    #[error("degenerate dimensions {width}x{height}")]
    DegenerateDimensions {
        /// Declared width.
        width: u16,
        /// Declared height.
        height: u16,
    },

    /// Dimensions past the caller's cap, refused before any buffer exists.
    #[error("dimensions {width}x{height} exceed the {cap}px cap")]
    DimensionsTooLarge {
        /// Declared width.
        width: u16,
        /// Declared height.
        height: u16,
        /// The cap that was passed to [`AtexImage::parse`].
        cap: u16,
    },

    /// A level record declared a `size` below [`MIN_LEVEL_SIZE`], which would
    /// make the chain fail to advance.
    #[error("level {level} declares size {size}, below the {MIN_LEVEL_SIZE}-byte minimum")]
    LevelSizeTooSmall {
        /// Which record in file order.
        level: u8,
        /// The size it declared.
        size: u32,
    },

    /// A level record declared `flags` above [`MAX_LEVEL_FLAGS`], i.e. bits
    /// outside the five-bit sub-code mask.
    #[error(
        "level {level} declares flags {flags:#x}, above the {MAX_LEVEL_FLAGS:#x} sub-code mask"
    )]
    LevelFlagsOutOfRange {
        /// Which record in file order.
        level: u8,
        /// The flags word it declared.
        flags: u32,
    },

    /// A decode was asked for a level the file does not carry.
    #[error("no level {level}: the chain has {levels}")]
    NoSuchLevel {
        /// The level asked for.
        level: u8,
        /// How many records the chain actually has.
        levels: u8,
    },

    /// The destination slice is not exactly
    /// [`TextureDesc::level_bytes`] long.
    #[error("level {level} needs a {expected}-byte destination, got {given}")]
    DestinationSize {
        /// Which level was being decoded.
        level: u8,
        /// Bytes the level occupies decoded.
        expected: u64,
        /// Bytes the caller supplied.
        given: u64,
    },
}

#[cfg(test)]
mod tests;
