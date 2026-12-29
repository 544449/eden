//! The `Water` chunk (`baseId 6`) and the `Shore` chunk (`baseId 16`).
//!
//! Two top-level map chunks that do not share a vocabulary: `Water` has no
//! magic, no sub-records and no geometry, while `Shore` has all three. What
//! they share, above the payload, is the path-load filename table that both of
//! them index into. That shared part is [`FileId`] and the table walk below;
//! the two payload parsers are disjoint.
//!
//! # ⚠ The numeral `6` names two unrelated things
//!
//! **The chunk called `Water` carries no water.** Its data payload is five
//! bytes — a version word and one boolean — and its sibling table holds 32
//! texture ids that are byte-identical in all 370 retail maps. The water
//! plane, its height, and all 13 shading parameters live in the
//! **`Environment` chunk (`baseId 9`), sub-record tag 6**, which
//! `crate::map::sky` already owns.
//!
//! So there are two different sixes:
//!
//! | | |
//! |---|---|
//! | `baseId 6` | **this module** — a reflection-detail flag and 32 noise textures |
//! | `Environment` (`baseId 9`) sub-record tag **6** | the 57-byte `water` record — the actual water — in `crate::map::sky` |
//!
//! The water record is `Environment` (`0x2000_0009`) tag 6, **not** this chunk;
//! reading this chunk as the water is the single easiest way to get water
//! wrong.
//!
//! Nothing in this module reads or belongs in `sky`.
//!
//! # Sub-record framing
//!
//! [`ShoreChunk`]'s one sub-record — the `0xFF` terminator — is `u8 tag` +
//! `u32 size`, [`SUBRECORD_HEADER_LEN`] bytes. [`WaterChunk`] has **no
//! sub-record framing at all**; it is a flat five-byte struct.
//!
//! ⚠ **No declared size is trusted anywhere in this module.** The
//! terminator's `u32 size` is spent through [`eden_core::Cursor::skip`], which
//! bounds it against the payload. GWToolbox's `FindChunk` trusts `chunk_size`
//! and can step past the allocation; a bounds-checked cursor is what makes that
//! unrepresentable.
//!
//! # The three parser questions — [`WaterChunk`]
//!
//! 1. **Minimum valid input.** The data payload's minimum is **0 bytes**: an
//!    empty or absent chunk is well-formed and means
//!    `high_detail_reflection = true`, which is the default and *not* `false`.
//!    The noise table's minimum is [`WATER_NOISE_TABLE_MIN_LEN`] = **197
//!    bytes**, and that is also its exact size in retail data: a 5-byte header
//!    plus 32 names of 6 bytes each.
//!
//! 2. **Maximum allocation: zero heap bytes, and a fixed 128-byte decoded
//!    form.** [`WaterChunk::parse`] makes **no heap allocation at all**. The
//!    32 names are decoded straight into an inline
//!    `[FileId; NOISE_TEXTURE_COUNT]` — [`NOISE_TABLE_DECODED_BYTES`] = 128
//!    bytes, inside the returned value.
//!
//!    ⚠ **That is the whole reason they are ids and not `String`s.** They are
//!    encoded `(n0, n1)` pairs, never text. Decoding a table of `N` bytes into
//!    owned `String`s would cost up to `1.5·N` (two UTF-16 bytes can become
//!    three UTF-8 bytes) **plus 24 bytes of `String` header each** —
//!    `1.5·N + 768` — for a value nothing wants as text, since every consumer
//!    turns it straight back into a `.dat` file id.
//!
//! 3. **Truncation, unknown version, invalid offset.** There are no
//!    file-relative offsets in either chunk, only lengths relative to the
//!    cursor. A truncated or wrong-version *data* payload is **not an error**
//!    — see the choices below. A truncated *noise table* is
//!    [`WaterError::Cursor`]; a bad signature, bad version, a name that is not
//!    a two-unit pair, or fewer than 32 names are all named errors, because the
//!    game needs all 32.
//!
//! # The three parser questions — [`ShoreChunk`]
//!
//! 1. **Minimum valid input: [`MIN_PAYLOAD_LEN`] = 17 bytes** — magic,
//!    version, a `chain_count` of zero, and the five-byte `0xFF` terminator.
//!    Many retail maps ship exactly that: the chunk carrying no chains at all.
//!
//! 2. **Maximum allocation — the most dangerous answer in the map format, and
//!    it has to be stated as a formula.**
//!
//!    `chain_count` is an **uncapped `u32`**. A naive
//!    `Vec::with_capacity(chain_count)` off a 12-byte header requests
//!    `4G × 48 ≈` **192 GiB**. A `point_count * 8` done as a **32-bit multiply
//!    wraps**: `count = 0x2000_0000` gives `0`.
//!
//!    ⚠ **No invented chain cap (such as 4,096) is adopted.** *An invented
//!    bound is worse than a missing one, because it reads as a fact*.
//!
//!    The bound taken here is structural instead, and it is exact. The
//!    smallest chain the format admits is [`MIN_CHAIN_LEN`] = 32 bytes
//!    (`n = 1`; `n = 0` is refused), so a payload of `N` bytes holds at most
//!    `(N − 17) / 32` chains. With **borrowed** points — which is what
//!    [`ShoreChain`] does — the per-chain descriptor is about 40 bytes and the
//!    points cost nothing:
//!
//!    ```text
//!    decoded  ≲  40 · (N − 17)/32              ≈  1.25 · N   (borrowed points)
//!    decoded  ≲  48 · (N − 17)/32 + 8 · points ≈  1.75 · N   (owned points)
//!    ```
//!
//!    **Quoting `N` itself would be low by 25 % here and by 75 % for an owned
//!    decode.** The formula is the answer, not a measured maximum: the risk
//!    lives in what the parser *accepts*.
//!    Mechanically: `chain_count` is refused against the remaining payload
//!    with [`eden_core::Cursor::bounded_count`] at [`MIN_CHAIN_LEN`] *before*
//!    the `Vec` is sized, `point_count * 8` is a `checked_mul` on `usize`, and
//!    every record's extent is bounds-checked by [`eden_core::Cursor::take`]
//!    before the chain exists. No allocation is ever sized from a raw `u32`
//!    read out of the file.
//!
//! 3. **Truncation, unknown version, invalid offset.** No file-relative
//!    offsets exist; the one attacker-controlled *index* is `texture_index`,
//!    which is range-checked against the foam table. The version must be
//!    exactly [`SHORE_VERSION`], and there is no version-gated layout branch to
//!    get wrong. Truncation is [`ShoreError::Cursor`].
//!
//! # Deliberate choices
//!
//! - **A truncated `Shore` record is a structured error.**
//!
//! - **A malformed `Water` *data header* is NOT an error — deliberately.** A
//!   short payload, no payload and a wrong version all load, with the default
//!   flag. **Any chunk load failure rejects the whole map**, so a `WaterError`
//!   for a short header would refuse a map the game loads, which is the one
//!   direction of behaviour difference this project exists to avoid.
//!
//!   Instead, the malformedness is **named in the value** rather than
//!   discarded. [`WaterChunk::header`] carries [`WaterHeader::IgnoredShort`] or
//!   [`WaterHeader::IgnoredVersion`], so a caller that wants strictness has
//!   everything it needs to reject.
//!
//! # Consumer-side traps, recorded because they are invisible from the format
//!
//! - **`foam_rate == 0.0` in many retail chains.** An animation period of
//!   `1.0f / wave_speed` is a division by zero on real retail data. Treat
//!   [`ShoreChain::foam_rate`] `== 0.0` as *no animation*; never invert it
//!   unchecked.
//! - **A chain's bounding box is derived from the points, not stored.** It is
//!   offered here as [`ShoreChain::bounds`] — a method, so that nothing invents
//!   four fields the file does not have.
//! - **Resolving [`ShoreChain::texture`] to content is the caller's to
//!   schedule.** Nothing in the parse forces it to happen at load.
//!
//! # What is deliberately *not* here
//!
//! - **The heightmap is not consulted.** A shore chain's height comes only from
//!   its own [`ShoreChain::land_z`], and the water plane's from the
//!   `Environment` chunk. The three surfaces are authored independently and are
//!   not reconciled at load.
//! - **No sub-region cull or translation is applied.** (Contrast
//!   `crate::map::zones`, where an import-origin translation *is* live.)
//! - **31 of the 32 `flags` bits are discarded** (`flags & 1`). Retail uses
//!   only `0` and `1`.
//!
//! # Names
//!
//! The *names* `land_height`, `max_alpha`, `wave_speed` and "closed loop" are
//! assumed: the format fixes the field types, their order and the `[0, 1]`
//! domain, and names none of them.
//! They appear below only in doc comments, never as identifiers; the fields are
//! [`ShoreChain::land_z`], [`ShoreChain::alpha`] and [`ShoreChain::foam_rate`].

use std::fmt;

use eden_core::{Cursor, CursorError};

// ---------------------------------------------------------------------------
// The path-load filename table, shared by both chunks
// ---------------------------------------------------------------------------

/// One of the two accepted path-load table signatures. Retail water and foam
/// tables use this one.
pub const PATH_TABLE_SIGNATURE_A: u32 = 0x2993_9830;

/// The other accepted path-load table signature. Anything else is rejected; no
/// retail map uses it for either of these two tags.
pub const PATH_TABLE_SIGNATURE_B: u32 = 0x7698_1124;

/// The only accepted path-load table version, a `u8`.
pub const PATH_TABLE_VERSION: u8 = 1;

/// `u32` signature plus `u8` version.
///
/// ⚠ A caller that reads a variant-1 chunk as bare UTF-16 gets **zero
/// strings**, because these five bytes come first. That is a five-byte offset
/// error.
pub const PATH_TABLE_HEADER_LEN: usize = 5;

/// Bytes one encoded name occupies: two UTF-16 code units and a NUL.
///
/// Every name in both of this module's tables is exactly this long, because
/// none of them is text — see [`FileId`].
pub const ENCODED_NAME_LEN: usize = 6;

/// A `.dat` file id, decoded from a path-load table entry.
///
/// # These entries are not filenames
///
/// A path-load table is a run of NUL-terminated UTF-16LE strings, and for
/// most tags they really are paths. For the `Water` and `Shore` tables they
/// are **two-`u16` encoded id pairs** `(n0, n1)` that resolve through
/// the path-to-id conversion:
///
/// ```text
/// id = n0 + n1 * 0xff00 - 0xff00ff,   valid iff n0 > 0xff && n1 > 0xff
/// ```
///
/// Decoding at parse time is what makes both tables allocation-free, and is the reason this type
/// exists rather than a `String`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct FileId(u32);

impl FileId {
    /// Decodes one encoded `(n0, n1)` pair.
    ///
    /// Returns `None` unless both units clear the encoding floor
    /// (`n0 > 0xff && n1 > 0xff`), which is the validity rule
    /// the path-to-id conversion itself applies. A pair below the floor is
    /// rejected here rather than passed to the id arithmetic.
    #[must_use]
    pub fn from_encoded_pair(n0: u16, n1: u16) -> Option<Self> {
        if n0 <= 0xff || n1 <= 0xff {
            return None;
        }
        let id = u32::from(n1)
            .checked_mul(0xff00)?
            .checked_add(u32::from(n0))?
            .checked_sub(0x00ff_00ff)?;
        Some(Self(id))
    }

    /// The `.dat` file id.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Why a path-load table walk failed.
///
/// Internal on purpose. There is **one error type per format**, and they must not be merged, so
/// each public enum below flattens this into its own variants rather than
/// nesting it. That also keeps every enum's mandated first variant,
/// `Cursor(#[from] CursorError)`, genuinely reachable.
///
/// `pub(super)` rather than private because the table is a **per-tag, general
/// mechanism** rather than this module's own: [`super::terrain_textures`] walks
/// the `Terrain` tag's variant-1 sibling with the same code. Sharing the walk
/// is deliberate — two copies of one format is an un-instrumented drift,
/// and no checker in this repository would see it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TableFault {
    /// A read ran off the end of the table payload.
    Cursor(CursorError),
    /// The signature is neither accepted value.
    BadSignature { found: u32 },
    /// The version byte is not [`PATH_TABLE_VERSION`].
    BadVersion { found: u8 },
    /// An entry is not two UTF-16 code units, so it cannot be an encoded pair.
    NotAnEncodedPair { index: usize, units: u32 },
    /// An entry is a pair, but below the encoding floor.
    Unencodable { index: usize, n0: u16, n1: u16 },
}

impl From<CursorError> for TableFault {
    fn from(err: CursorError) -> Self {
        Self::Cursor(err)
    }
}

/// A cursor over a path-load table, positioned past its header.
///
/// The table has **no count field**, so the entry count is bounded only by the
/// payload length. Both callers bound it further: [`WaterChunk`] reads exactly
/// [`NOISE_TEXTURE_COUNT`] and stops, and [`ShoreChunk`]
/// pushes into a `Vec` whose growth is bounded by the table payload at
/// `4 / ENCODED_NAME_LEN` of its length.
pub(super) struct PathTableWalk<'a> {
    cur: Cursor<'a>,
}

impl<'a> PathTableWalk<'a> {
    /// Validates the 5-byte header and positions at the first name.
    pub(super) fn open(payload: &'a [u8]) -> Result<Self, TableFault> {
        let mut cur = Cursor::new(payload);
        let signature = cur.u32_le()?;
        if signature != PATH_TABLE_SIGNATURE_A && signature != PATH_TABLE_SIGNATURE_B {
            return Err(TableFault::BadSignature { found: signature });
        }
        let version = cur.u8()?;
        if version != PATH_TABLE_VERSION {
            return Err(TableFault::BadVersion { found: version });
        }
        Ok(Self { cur })
    }

    /// Reads the next NUL-terminated name and decodes it to a [`FileId`].
    ///
    /// `Ok(None)` marks the end of the table: either the payload is spent or
    /// an empty string was met. A table whose last name ends flush with the
    /// payload is normal and ends the walk the same way.
    pub(super) fn next_id(&mut self, index: usize) -> Result<Option<FileId>, TableFault> {
        if self.cur.remaining() < 2 {
            return Ok(None);
        }
        let n0 = self.cur.u16_le()?;
        if n0 == 0 {
            return Ok(None);
        }
        let n1 = self.cur.u16_le()?;
        if n1 == 0 {
            return Err(TableFault::NotAnEncodedPair { index, units: 1 });
        }
        if self.cur.u16_le()? != 0 {
            // Consume the rest of the name so the reported width is the real
            // one, then report. A name of any width but two is not an encoded
            // pair, and these two tables hold nothing else.
            let mut units = 3_u32;
            loop {
                if self.cur.u16_le()? == 0 {
                    break;
                }
                units = units.saturating_add(1);
            }
            return Err(TableFault::NotAnEncodedPair { index, units });
        }
        FileId::from_encoded_pair(n0, n1)
            .map(Some)
            .ok_or(TableFault::Unencodable { index, n0, n1 })
    }
}

// ---------------------------------------------------------------------------
// Water -- `baseId 6`
// ---------------------------------------------------------------------------

/// The only version word honoured, `u32` at `+0x00`. Retail holds `1`.
///
/// A different value is **ignored**, not rejected — see
/// [`WaterHeader::IgnoredVersion`].
pub const WATER_VERSION: u32 = 1;

/// The data payload's size: a `u32` version and a `u8` flag. Retail holds only
/// two distinct payloads, `0100000000` and `0100000001`.
pub const WATER_PAYLOAD_LEN: usize = 5;

/// How many noise textures the `0x2100_0006` table holds: exactly 32. A short
/// table is an error, not a degraded load.
pub const NOISE_TEXTURE_COUNT: usize = 32;

/// The `0x2100_0006` table's size: `5 + 32 * 6`, **197 bytes** in retail data,
/// holding the same 32 ids in every map (`.dat` ids 10052 … 10114 step 2).
pub const WATER_NOISE_TABLE_MIN_LEN: usize =
    PATH_TABLE_HEADER_LEN + NOISE_TEXTURE_COUNT * ENCODED_NAME_LEN;

/// The decoded noise table's whole cost: 128 bytes, inline in [`WaterChunk`],
/// so **not a heap allocation**. See the module docs' question 2.
pub const NOISE_TABLE_DECODED_BYTES: usize = NOISE_TEXTURE_COUNT * size_of::<FileId>();

/// What the flag is when the chunk does not set it.
///
/// **`true`, not `false`.** An absent chunk and a zero-length payload both
/// leave the default.
pub const WATER_DEFAULT_HIGH_DETAIL: bool = true;

/// How the five-byte data payload was read — or not read.
///
/// Three of the four states leave [`WaterChunk::high_detail_reflection`] at
/// [`WATER_DEFAULT_HIGH_DETAIL`];
/// none of them is an error. See the module docs' choices for why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaterHeader {
    /// A well-formed header: [`WATER_VERSION`] and a flag byte were read, and
    /// the flag is what [`WaterChunk::high_detail_reflection`] holds. The
    /// retail case.
    Read,
    /// The payload was empty. Well-formed, and equivalent to the chunk being
    /// absent.
    Empty,
    /// The payload was 1..=4 bytes, so no flag was read. **Silently ignored.**
    IgnoredShort {
        /// The payload length, `1..=4`.
        len: u8,
    },
    /// The version word is not [`WATER_VERSION`], so no flag was read.
    /// **Silently ignored.**
    IgnoredVersion {
        /// The version word actually present.
        found: u32,
    },
}

/// The decoded `Water` chunk (`baseId 6`) and its `0x2100_0006` sibling.
///
/// Carries no water: the surface, its height and every shading parameter are
/// in the `Environment` chunk (`baseId 9`) tag 6. See the module docs.
///
/// `Copy`, and 136 bytes: there is nothing on the heap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct WaterChunk {
    /// How the data payload was read, including the two states that are
    /// silently ignored. A caller wanting strictness rejects on those.
    pub header: WaterHeader,
    /// Requests the larger water-reflection render target: `1` doubles both
    /// dimensions of the target and is downgraded to `0` at runtime when the
    /// device reports under 64 MiB of video memory. The stored domain is
    /// exactly `{0, 1}`; any non-zero byte maps onto `1`.
    ///
    /// **It does not mean "this map has water."**
    ///
    /// Treat the value as opaque beyond its `{0, 1}` domain.
    pub high_detail_reflection: bool,
    /// The 32 noise/bump textures from the `0x2100_0006` table, in file order.
    /// The same in every retail map: `.dat` ids 10052 … 10114 step 2.
    ///
    /// ⚠ The `Environment` chunk also names default water textures, and which
    /// of the two wins is not known.
    pub noise_textures: [FileId; NOISE_TEXTURE_COUNT],
}

/// What can go wrong decoding a [`WaterChunk`].
///
/// ⚠ **Every variant here comes from the `0x2100_0006` filename table.** The
/// five-byte data chunk has **no failure mode at all**, which is deliberate —
/// see the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WaterError {
    /// A read ran past the end of the noise table.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The noise table's signature is neither accepted value.
    #[error(
        "water noise table signature {found:#010x}, expected \
         {PATH_TABLE_SIGNATURE_A:#010x} or {PATH_TABLE_SIGNATURE_B:#010x}"
    )]
    BadNoiseTableSignature {
        /// The signature actually present.
        found: u32,
    },
    /// The noise table's version byte is not [`PATH_TABLE_VERSION`].
    #[error("water noise table version {found}, expected {PATH_TABLE_VERSION}")]
    BadNoiseTableVersion {
        /// The version actually present.
        found: u8,
    },
    /// A noise table entry is not a two-code-unit encoded pair.
    #[error("water noise table entry {index} is {units} UTF-16 code units, not an encoded pair")]
    NoiseNameNotEncodedPair {
        /// Which entry, counting from zero.
        index: usize,
        /// Its width in UTF-16 code units, excluding the NUL.
        units: u32,
    },
    /// A noise table entry is a pair, but below the `n > 0xff` encoding floor,
    /// so it names no `.dat` file.
    #[error("water noise table entry {index} encodes ({n0:#06x}, {n1:#06x}), which is no file id")]
    UnencodableNoiseName {
        /// Which entry, counting from zero.
        index: usize,
        /// The first code unit.
        n0: u16,
        /// The second code unit.
        n1: u16,
    },
    /// The noise table ended before the 32nd name. A short table is an error.
    #[error(
        "water noise table holds {found} names, the client reads exactly {NOISE_TEXTURE_COUNT}"
    )]
    TooFewNoiseTextures {
        /// How many names the walk yielded before the table ended.
        found: usize,
    },
}

impl WaterError {
    /// Flattens a table walk failure into this format's own vocabulary.
    fn from_table(fault: TableFault) -> Self {
        match fault {
            TableFault::Cursor(err) => Self::Cursor(err),
            TableFault::BadSignature { found } => Self::BadNoiseTableSignature { found },
            TableFault::BadVersion { found } => Self::BadNoiseTableVersion { found },
            TableFault::NotAnEncodedPair { index, units } => {
                Self::NoiseNameNotEncodedPair { index, units }
            }
            TableFault::Unencodable { index, n0, n1 } => {
                Self::UnencodableNoiseName { index, n0, n1 }
            }
        }
    }
}

impl WaterChunk {
    /// Decodes the `Water` data payload together with its `0x2100_0006`
    /// noise-texture table.
    ///
    /// Both chunks are present in every retail map. `payload` may be
    /// empty — that is the well-formed "no data" case and means
    /// [`WATER_DEFAULT_HIGH_DETAIL`]. `noise_table` is the sibling chunk's
    /// **raw payload**, signature and version included.
    ///
    /// # Errors
    ///
    /// [`WaterError`], always from the noise table. A malformed *data* payload
    /// is never an error; it is reported in [`WaterChunk::header`].
    pub fn parse(payload: &[u8], noise_table: &[u8]) -> Result<Self, WaterError> {
        let (header, high_detail_reflection) = read_water_header(payload);
        Ok(Self {
            header,
            high_detail_reflection,
            noise_textures: read_noise_table(noise_table)?,
        })
    }
}

/// Reads the five-byte header: no data, a length under 4, a version other than
/// 1 and a length under 5 all leave the flag at its default.
fn read_water_header(payload: &[u8]) -> (WaterHeader, bool) {
    if payload.is_empty() {
        return (WaterHeader::Empty, WATER_DEFAULT_HIGH_DETAIL);
    }
    // Reached only for a length of 1..=4: 0 is handled above, and 5 or more
    // reads cleanly below.
    let short = |n: usize| {
        (
            WaterHeader::IgnoredShort {
                len: u8::try_from(n).unwrap_or(u8::MAX),
            },
            WATER_DEFAULT_HIGH_DETAIL,
        )
    };

    let mut cur = Cursor::new(payload);
    let Ok(version) = cur.u32_le() else {
        return short(payload.len());
    };
    if version != WATER_VERSION {
        return (
            WaterHeader::IgnoredVersion { found: version },
            WATER_DEFAULT_HIGH_DETAIL,
        );
    }
    let Ok(flag) = cur.u8() else {
        return short(payload.len());
    };
    // Any non-zero byte maps onto 1.
    (WaterHeader::Read, flag != 0)
}

/// Reads exactly [`NOISE_TEXTURE_COUNT`] ids.
///
/// Names past the 32nd are ignored rather than rejected. No heap allocation —
/// the ids land directly in the returned array.
fn read_noise_table(table: &[u8]) -> Result<[FileId; NOISE_TEXTURE_COUNT], WaterError> {
    let mut walk = PathTableWalk::open(table).map_err(WaterError::from_table)?;
    // Placeholders, every one of which is overwritten below or discarded with
    // the whole array on the error path.
    let mut ids = [FileId(0); NOISE_TEXTURE_COUNT];
    for (index, slot) in ids.iter_mut().enumerate() {
        match walk.next_id(index).map_err(WaterError::from_table)? {
            Some(id) => *slot = id,
            None => return Err(WaterError::TooFewNoiseTextures { found: index }),
        }
    }
    Ok(ids)
}

// ---------------------------------------------------------------------------
// Shore -- `baseId 16`
// ---------------------------------------------------------------------------

/// The payload's magic, read as a little-endian `u32`.
///
/// ⚠ **This is the bytes `52 4f 48 53` in the file** — ASCII `ROHS`, i.e.
/// `SHOR` byte-reversed. Recording only the integer, or only the string
/// `"SHOR"`, loses the byte order; the raw run on disk is `524f4853`.
pub const SHORE_MAGIC: u32 = 0x5348_4f52;

/// The only accepted version word. `3` in retail data, and there is no
/// version-gated layout branch.
pub const SHORE_VERSION: u32 = 3;

/// Magic, version and `chain_count`.
pub const SHORE_HEADER_LEN: usize = 12;

/// Bytes of sub-record header before the terminator: a tag byte and a `u32`
/// size.
///
/// This is the **5-byte framing**. It is not a constant of the record stream —
/// see the module docs.
pub const SUBRECORD_HEADER_LEN: usize = 5;

/// The smallest well-formed payload: [`SHORE_HEADER_LEN`] with a `chain_count`
/// of zero, then the terminator. **17 bytes**.
pub const MIN_PAYLOAD_LEN: usize = SHORE_HEADER_LEN + SUBRECORD_HEADER_LEN;

/// A chain record's fixed head: `flags`, three `f32`, `point_count`.
pub const CHAIN_HEAD_LEN: usize = 20;

/// One polyline point: two `f32`, world `(x, y)`.
pub const POINT_LEN: usize = 8;

/// A chain record's fixed tail: the `u32` texture index.
pub const CHAIN_TAIL_LEN: usize = 4;

/// The smallest a chain record can be: one point. `n = 0` is refused, so a
/// chain always carries at least one point, and this is the stride that bounds
/// `chain_count` before anything is allocated.
pub const MIN_CHAIN_LEN: usize = CHAIN_HEAD_LEN + POINT_LEN + CHAIN_TAIL_LEN;

/// The record tag that ends the walk. Its declared size is `0` in retail
/// payloads; it is bounds-checked rather than trusted.
const TAG_TERMINATOR: u8 = 0xFF;

/// One shoreline polyline.
///
/// The points are **borrowed**: they are a contiguous run of `f32` pairs
/// already inside the caller's buffer, and copying them is the difference
/// between a 1.25× and a 1.75× worst-case expansion (module docs, question 2).
/// `points` is private, so a `ShoreChain` can only come from
/// [`ShoreChunk::parse`] — which is what makes [`ShoreChain::alpha`]'s `[0, 1]`
/// domain and the "never empty" rule invariants rather than hopes.
#[derive(Clone, PartialEq)]
pub struct ShoreChain<'a> {
    /// Disk `+0x00` bit 0. **The other 31 bits are discarded.** Retail uses `0`
    /// and `1` and nothing else.
    ///
    /// Assumed: bit 0 means "closed loop".
    pub closed: bool,
    /// Disk `+0x04`. Always `<= 0.0` in retail (`-30.0 ..= -0.0`), consistent
    /// with the game's negated-height convention.
    ///
    /// Assumed: it is a land height.
    pub land_z: f32,
    /// Disk `+0x08`. **In `[0.0, 1.0]` by construction**: a value outside it
    /// rejects the *whole chunk* in [`ShoreChunk::parse`]. Retail
    /// `0.25 ..= 1.0`.
    ///
    /// Assumed, from that range check: a maximum alpha.
    pub alpha: f32,
    /// Disk `+0x0c`. Assumed: a rate in cycles per second. Retail `0.0 ..=
    /// 0.21`.
    ///
    /// ⚠ **`0.0` in many retail chains.** Treat zero as "no animation";
    /// `1.0f / wave_speed` faults on real retail data.
    pub foam_rate: f32,
    /// Index into [`ShoreChunk::foam_textures`], range-checked at parse.
    ///
    /// The check is kept as a `Result` rather than a panic. Retail range
    /// `0 ..= 4`.
    pub texture: u32,
    /// `point_count * 8` bytes of world `(x, y)` pairs, read on access. Never
    /// empty.
    points: &'a [u8],
}

impl fmt::Debug for ShoreChain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShoreChain")
            .field("closed", &self.closed)
            .field("land_z", &self.land_z)
            .field("alpha", &self.alpha)
            .field("foam_rate", &self.foam_rate)
            .field("texture", &self.texture)
            .field("point_count", &self.point_count())
            .finish()
    }
}

impl ShoreChain<'_> {
    /// How many points the polyline has. At least 1.
    #[must_use]
    pub fn point_count(&self) -> usize {
        self.points.len().checked_div(POINT_LEN).unwrap_or(0)
    }

    /// World-space point `i`, or `None` past the end.
    ///
    /// `f32::from_le_bytes` at any alignment: no `unsafe`, and no transmute of
    /// the caller's buffer.
    #[must_use]
    pub fn point(&self, i: usize) -> Option<[f32; 2]> {
        let at = i.checked_mul(POINT_LEN)?;
        let end = at.checked_add(POINT_LEN)?;
        let bytes = self.points.get(at..end)?;
        Some([
            f32::from_le_bytes(*bytes.first_chunk::<4>()?),
            f32::from_le_bytes(*bytes.last_chunk::<4>()?),
        ])
    }

    /// Every point, in file order.
    pub fn points(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.points
            .as_chunks::<POINT_LEN>()
            .0
            .iter()
            .filter_map(|p| {
                Some([
                    f32::from_le_bytes(*p.first_chunk::<4>()?),
                    f32::from_le_bytes(*p.last_chunk::<4>()?),
                ])
            })
    }

    /// The axis-aligned bounding box, `{min_x, min_y, max_x, max_y}`.
    ///
    /// **Derived, not stored.** It has no on-disk counterpart; it is seeded
    /// `{+INF, +INF, -INF, -INF}` and expanded over the points. Offering it as
    /// a method is what stops a parser inventing four fields the file does not
    /// have.
    ///
    /// `f32::min` / `f32::max` ignore a `NaN` operand. No retail chain carries
    /// a non-finite coordinate.
    #[must_use]
    pub fn bounds(&self) -> [f32; 4] {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for [x, y] in self.points() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        [min_x, min_y, max_x, max_y]
    }
}

/// The decoded `Shore` chunk (`baseId 16`) and its `0x2100_0010` sibling.
///
/// Empty in many retail maps. **An empty chunk and an absent chunk behave the
/// same**, so an empty [`ShoreChunk::chains`] is a normal map, not a degraded
/// one.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct ShoreChunk<'a> {
    /// The chains, in file order.
    pub chains: Vec<ShoreChain<'a>>,
    /// The `0x2100_0010` foam-texture table, decoded. In retail data it is
    /// present exactly when `chain_count > 0`. Empty when the caller passed
    /// `None`.
    ///
    /// Retail tables hold 1..=5 entries drawn from just a few `.dat` ids.
    pub foam_textures: Vec<FileId>,
    /// Bytes consumed, up to and including the terminator and its declared
    /// size.
    ///
    /// The payload is consumed **exactly** — `consumed_bytes == payload.len()`
    /// — in retail data. Anything after the terminator is ignored; this field
    /// is how a caller can tell.
    pub consumed_bytes: usize,
}

/// What can go wrong decoding a [`ShoreChunk`].
///
/// Not `Eq`: [`ShoreError::AlphaOutOfRange`] carries the offending `f32`,
/// because a diagnostic carries the number as a field
/// rather than formatted into a message string.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ShoreError {
    /// A read ran past the end of the payload or the foam table.
    ///
    /// ⚠ This is where a **truncated chain record** lands. See the module
    /// docs.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`SHORE_MAGIC`] (bytes `52 4f 48 53`).
    #[error("shore magic {found:#010x}, expected {SHORE_MAGIC:#010x} (bytes 52 4f 48 53)")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`SHORE_VERSION`].
    #[error("unsupported shore version {found}: only {SHORE_VERSION} is known")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A chain's alpha is outside `[0, 1]`. This fails the **whole chunk**, not
    /// just the chain.
    #[error("shore chain {index} alpha {found} outside [0, 1]")]
    AlphaOutOfRange {
        /// Which chain, counting from zero.
        index: usize,
        /// The value actually present. `NaN` fails the test too.
        found: f32,
    },
    /// A chain declares zero points.
    #[error("shore chain {index} has zero points")]
    EmptyChain {
        /// Which chain, counting from zero.
        index: usize,
    },
    /// `point_count * 8` does not fit in a `usize`.
    #[error("shore chain {index} point count {count} overflows")]
    PointCountOverflow {
        /// Which chain, counting from zero.
        index: usize,
        /// The count actually present.
        count: u32,
    },
    /// A chain's texture index is not in the foam table. Kept as a `Result`.
    #[error("shore chain {index} texture index {texture} >= {len} foam names")]
    TextureIndexOutOfRange {
        /// Which chain, counting from zero.
        index: usize,
        /// The index actually present.
        texture: u32,
        /// How many names the foam table holds. `0` when there is no table.
        len: u32,
    },
    /// The record after the last chain is not the `0xFF` terminator, which
    /// means the walk desynchronised.
    #[error("shore chunk ended on tag {tag} rather than the {TAG_TERMINATOR:#04x} terminator")]
    MissingTerminator {
        /// The tag byte actually read.
        tag: u8,
    },
    /// The foam table's signature is neither accepted value.
    #[error(
        "shore foam table signature {found:#010x}, expected \
         {PATH_TABLE_SIGNATURE_A:#010x} or {PATH_TABLE_SIGNATURE_B:#010x}"
    )]
    BadFoamTableSignature {
        /// The signature actually present.
        found: u32,
    },
    /// The foam table's version byte is not [`PATH_TABLE_VERSION`].
    #[error("shore foam table version {found}, expected {PATH_TABLE_VERSION}")]
    BadFoamTableVersion {
        /// The version actually present.
        found: u8,
    },
    /// A foam table entry is not a two-code-unit encoded pair.
    #[error("shore foam table entry {index} is {units} UTF-16 code units, not an encoded pair")]
    FoamNameNotEncodedPair {
        /// Which entry, counting from zero.
        index: usize,
        /// Its width in UTF-16 code units, excluding the NUL.
        units: u32,
    },
    /// A foam table entry is a pair, but below the `n > 0xff` encoding floor.
    #[error("shore foam table entry {index} encodes ({n0:#06x}, {n1:#06x}), which is no file id")]
    UnencodableFoamName {
        /// Which entry, counting from zero.
        index: usize,
        /// The first code unit.
        n0: u16,
        /// The second code unit.
        n1: u16,
    },
}

impl ShoreError {
    /// Flattens a table walk failure into this format's own vocabulary.
    fn from_table(fault: TableFault) -> Self {
        match fault {
            TableFault::Cursor(err) => Self::Cursor(err),
            TableFault::BadSignature { found } => Self::BadFoamTableSignature { found },
            TableFault::BadVersion { found } => Self::BadFoamTableVersion { found },
            TableFault::NotAnEncodedPair { index, units } => {
                Self::FoamNameNotEncodedPair { index, units }
            }
            TableFault::Unencodable { index, n0, n1 } => {
                Self::UnencodableFoamName { index, n0, n1 }
            }
        }
    }
}

impl<'a> ShoreChunk<'a> {
    /// Decodes a `Shore` payload together with its `0x2100_0010` foam-texture
    /// table.
    ///
    /// `foam_table` is `None` when the sibling chunk is absent, which is the
    /// retail shape for every map with no chains. An absent table with chains
    /// present makes every chain's texture index out of range.
    ///
    /// # Errors
    ///
    /// [`ShoreError`] on a bad magic or version, a chain that violates one of
    /// the format's rules, a missing terminator, a malformed foam table,
    /// or any short read.
    pub fn parse(payload: &'a [u8], foam_table: Option<&[u8]>) -> Result<Self, ShoreError> {
        let foam_textures = match foam_table {
            Some(table) => read_foam_table(table)?,
            None => Vec::new(),
        };
        let texture_count = u32::try_from(foam_textures.len()).unwrap_or(u32::MAX);

        let mut cur = Cursor::new(payload);
        let magic = cur.u32_le()?;
        if magic != SHORE_MAGIC {
            return Err(ShoreError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != SHORE_VERSION {
            return Err(ShoreError::UnsupportedVersion { found: version });
        }

        let chain_count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
        // The 192 GiB question. Refuse a count the payload cannot hold, at the
        // smallest legal record size, *before* reserving for it; nothing here
        // is ever sized from the raw `u32`.
        let capacity = cur.bounded_count(chain_count, MIN_CHAIN_LEN)?;
        let mut chains = Vec::with_capacity(capacity);
        for index in 0..chain_count {
            chains.push(read_chain(&mut cur, index, texture_count)?);
        }

        // The terminator, in the 5-byte framing. Its declared size is 0 in
        // every retail payload; it is spent through the cursor anyway, which
        // bounds it.
        let tag = cur.u8()?;
        if tag != TAG_TERMINATOR {
            return Err(ShoreError::MissingTerminator { tag });
        }
        let declared = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
        cur.skip(declared)?;

        Ok(Self {
            chains,
            foam_textures,
            consumed_bytes: cur.position(),
        })
    }
}

/// Reads one `24 + 8n` chain record.
///
/// `+0x00` and `+0x10` of the record are integers; `+0x04`, `+0x08` and `+0x0c` are
/// floats.
fn read_chain<'a>(
    cur: &mut Cursor<'a>,
    index: usize,
    texture_count: u32,
) -> Result<ShoreChain<'a>, ShoreError> {
    let flags = cur.u32_le()?;
    let land_z = cur.f32_le()?;
    let alpha = cur.f32_le()?;
    let foam_rate = cur.f32_le()?;

    // The only value validation, and it fails the whole chunk.
    if !(0.0..=1.0).contains(&alpha) {
        return Err(ShoreError::AlphaOutOfRange {
            index,
            found: alpha,
        });
    }

    let point_count = cur.u32_le()?;
    if point_count == 0 {
        return Err(ShoreError::EmptyChain { index });
    }
    let bytes = usize::try_from(point_count)
        .ok()
        .and_then(|n| n.checked_mul(POINT_LEN))
        .ok_or(ShoreError::PointCountOverflow {
            index,
            count: point_count,
        })?;
    // `take` bounds the extent against the payload before the chain exists.
    let points = cur.take(bytes)?;

    let texture = cur.u32_le()?;
    if texture >= texture_count {
        return Err(ShoreError::TextureIndexOutOfRange {
            index,
            texture,
            len: texture_count,
        });
    }

    Ok(ShoreChain {
        // 31 of the 32 bits are discarded.
        closed: flags & 1 != 0,
        land_z,
        alpha,
        foam_rate,
        texture,
        points,
    })
}

/// Reads every name in the `0x2100_0010` table. Unlike the water table there
/// is no fixed count, so the walk runs to the end of the payload and the
/// payload's own length is what bounds the result.
fn read_foam_table(table: &[u8]) -> Result<Vec<FileId>, ShoreError> {
    let mut walk = PathTableWalk::open(table).map_err(ShoreError::from_table)?;
    let mut ids = Vec::new();
    let mut index = 0_usize;
    while let Some(id) = walk.next_id(index).map_err(ShoreError::from_table)? {
        ids.push(id);
        index = index.saturating_add(1);
    }
    Ok(ids)
}

#[cfg(test)]
pub(crate) mod tests;
