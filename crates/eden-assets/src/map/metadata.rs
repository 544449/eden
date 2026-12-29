//! Three small map **metadata** chunks: `Mission` (`baseId` 7), `Locations`
//! (`baseId` 10) and `MapParameters` (`baseId` 12).
//!
//! They share a module because they share a role, not a layout: none of them
//! carries geometry, all three are present in every retail map container at
//! variant 0, and all three are read by the map type 2 reduced simulation map.
//! They are simulation-side data.
//!
//! Their layouts have nothing in common and the three headers disagree on
//! every axis a shared header struct would need:
//!
//! | | [`Mission`] | [`Locations`] | [`MapParameters`] |
//! |---|---|---|---|
//! | Magic | `0x4001_0020` | `0x0909_23F8` | `0x5943_EEEF` |
//! | Version field | **`u8`**, must be 10 | `u32`, must be 0 | **`u8`**, must be 2 |
//! | Body | three counted lists | tagged sub-records | nine fixed dwords |
//! | Retail payload | 56 … 1,226 B | **13 B or 9 B, always empty** | **41 B, fixed** |
//!
//! **There is no shared chunk-payload header in this format**: a reader that
//! factors one out gets [`Mission`]'s version width wrong by three bytes.
//!
//! # Sub-record framing is the **caller's** choice
//!
//! A mode word, sharing the map load stage values, selects the framing:
//! `mode == 0 || mode == 2` reads `u8 tag` + `u32 size`; **any other value
//! reads a bare `u8` tag with no size field at all**.
//!
//! The framing is therefore not a property of the tag, of the format, or
//! reliably of the container — and retail holds both forms of the *same* chunk
//! on disk: `Locations` ships as **13 bytes at stage 2** (sized framing) and
//! **9 bytes at stage 1** (bare tag), with identical headers. Nothing inside the
//! payload distinguishes them; only the caller does. [`Locations::parse`]
//! therefore takes a [`LocationsFraming`], and [`LocationsFraming::from_mode`]
//! is the selector rule.
//!
//! # ⚠ [`Locations`]' record path has **no retail data**
//!
//! `Locations` carries **zero records in every retail map container**, so the
//! record loop is never entered by any shipped byte, and the tests of the
//! 16-byte record layout run on synthetic input only. Two consequences were
//! taken deliberately:
//!
//! - The synthetic tests are **adversarial rather than confirmatory**: forged
//!   counts, forged sizes, a repeated tag, a size that disagrees with its
//!   count, both framings, and a missing terminator.
//! - Where two readings are open, this parser **refuses the ambiguous input**
//!   instead of picking one. See [`LocationsError::RecordSizeMismatch`] and
//!   [`LocationsError::DuplicateSet`].
//!
//! # The three parser questions
//!
//! ## 1. Minimum valid input
//!
//! | Chunk | Eden |
//! |---|---|
//! | [`Mission`] | [`MISSION_MIN_PAYLOAD_LEN`] = **35 B** — header, both vectors, three zero counts |
//! | [`Locations`] | [`LOCATIONS_MIN_SIZED_PAYLOAD_LEN`] = **13 B** sized, [`LOCATIONS_MIN_PAYLOAD_LEN`] = **9 B** bare-tag — header plus terminator, exactly what retail ships |
//! | [`MapParameters`] | [`MAP_PARAMETERS_LEN`] = **41 B**, the whole chunk. 40 is truncation; **16 is rejected before the magic is even read** ([`MapParametersError::RejectedSize16`]) |
//!
//! ## 2. Maximum allocation
//!
//! Every start point is **16 bytes decoded** whatever its on-disk form. A
//! reader that reserves from a count before checking it against the bytes left
//! could be made to ask for [`MISSION_CLIENT_MAX_ALLOC_BYTES`] by a 33-byte
//! `Mission` chunk, and [`LOCATIONS_CLIENT_MAX_ALLOC_BYTES`] by one 7-byte
//! forged `Locations` sub-record.
//!
//! Eden's bound is the payload, in one rule applied to all four counted lists:
//! **no count is ever reserved from; it is spent through
//! [`Cursor::bounded_count`] against the bytes actually remaining first.** So
//!
//! - [`Mission`]: every start record consumes at least 8 disk bytes and
//!   occupies 16, so peak heap is at most **2x the payload length**.
//!   `thirty_three_bytes_cannot_induce_two_megabytes` pins it.
//! - [`Locations`]: 16 disk bytes become 16 in memory, so peak heap is at most
//!   **1x the payload length**, and in the sized framing the count must
//!   additionally agree with the declared size before it is used at all.
//! - [`MapParameters`]: zero, structurally — the type holds no `Vec`.
//!
//! No *count* ceiling is invented: it would read as a format fact.
//!
//! ## 3. Truncation, unknown version, invalid offset
//!
//! Truncation is a hard [`eden_core::CursorError`] in all three, with no
//! partial value, including a `Mission` payload cut mid-list: otherwise a
//! corrupt file would be indistinguishable from a map with fewer start points.
//! `a_truncated_list_is_rejected_where_the_client_succeeds_partially` pins it.
//!
//! Every version is an **exact equality** — 10, 0 and 2 — so there is no
//! version-gated layout to fall back to. The `Locations` version is **not** the
//! framing selector.
//!
//! **There are no file-relative offsets in any of the three.** The only
//! positional field is `Locations`' declared sub-record size. What a hostile
//! file can lie about is counts, and section 2 is that answer.
//!
//! # What is carried undecoded, and why
//!
//! - **[`StartPoint::label`]** is a `u32` written as a multi-character constant
//!   — `'next'`, `'town'`, `'att1'`. Some retail records carry four ASCII digits
//!   instead, which are possibly mission ids (assumed), so it is **not**
//!   promoted to a decoded index. [`StartPoint::label_chars`] exists for
//!   diagnostics and is a byte view, not a decode.
//! - **[`Mission::view`]**: two nearly-vertically-separated points (`|dx| < 2`,
//!   `|dy| < 2`); a camera *(target, eye)* pair is the obvious reading and it is
//!   not named as one here.
//! - **[`MapParameters::stamp`]** dwords 0, 2 and 3: all distinct across maps,
//!   no structure found. Only `stamp[1]` is identified.
//! - **[`LocationPoint::unknown_08`] / `unknown_0c`**: retail carries no
//!   records, so there is nothing to characterise them against.

use eden_core::{Cursor, CursorError};

// ---------------------------------------------------------------------------
// Mission -- baseId 7
// ---------------------------------------------------------------------------

/// The `Mission` payload's 4-byte magic, read as a little-endian `u32` and
/// tested for exact equality.
pub const MISSION_MAGIC: u32 = 0x4001_0020;

/// The value `Mission`'s version byte must hold, exactly.
///
/// ⚠ **One byte, not four.** The three bytes after it are already the first
/// vector. A `u32` read here swallows them.
pub const MISSION_VERSION: u8 = 10;

/// `Mission`'s fixed header: [`MISSION_MAGIC`] then the one-byte version.
pub const MISSION_HEADER_LEN: usize = 5;

/// The number of start-point lists.
pub const MISSION_START_TYPES: usize = 3;

/// On-disk size of one start record in lists 0 and 1:
/// `{i32 x, i32 y, i8 angle, u32 label}`.
///
/// ⚠ The `u32` is **unaligned**, at `+9`. Sequential cursor reads make that a
/// non-issue; a struct overlay would misread every record after the first.
pub const MISSION_ORIENTED_RECORD_LEN: usize = 13;

/// On-disk size of one start record in list 2: `{f32 x, f32 y}`.
pub const MISSION_PLAIN_RECORD_LEN: usize = 8;

/// Size of a start point **decoded**, in all three lists:
/// `{f32 x, f32 y, f32 radians, u32 label}`.
///
/// This, not the on-disk stride, is what memory is counted in.
pub const MISSION_RUNTIME_RECORD_LEN: usize = 16;

/// The smallest `Mission` payload [`Mission::parse`] accepts: **35 bytes** —
/// the 5-byte header, both 12-byte vectors, and three `u16` counts of zero.
///
/// Derived from the strides rather than written down, so it cannot drift from
/// them. **Three bytes larger than the header and vectors alone** — see
/// [`MISSION_CLIENT_MIN_PAYLOAD_LEN`] and the module docs' section 3.
pub const MISSION_MIN_PAYLOAD_LEN: usize = MISSION_HEADER_LEN + 2 * 12 + MISSION_START_TYPES * 2;

/// The payload that holds only the header and both vectors: **29 bytes**.
///
/// Eden treats the missing counts as truncation; the constant keeps the
/// difference a number in the code.
pub const MISSION_CLIENT_MIN_PAYLOAD_LEN: usize = MISSION_HEADER_LEN + 2 * 12;

/// The most memory a **33-byte** `Mission` payload could ask for if counts were
/// reserved before being checked: `2 * 65,535 * 16` bytes.
///
/// Eden's ceiling for the same input is zero bytes — see the module docs'
/// section 2 and `thirty_three_bytes_cannot_induce_two_megabytes`.
pub const MISSION_CLIENT_MAX_ALLOC_BYTES: usize = 2 * 65_535 * MISSION_RUNTIME_RECORD_LEN;

/// One decoded start point, in its 16-byte form.
///
/// **Owned, not borrowed, because decoding transforms**.
/// Lists 0 and 1 widen two `i32`s
/// to `f32` and turn a signed byte into radians; list 2 zero-fills two fields
/// the file does not contain. There is no run of bytes in the payload that is
/// a `StartPoint`, in either layout.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StartPoint {
    /// World `x`. Widened from the file's `i32` in lists 0 and 1, read as an
    /// `f32` in list 2.
    ///
    /// Every retail start point lies inside its own map's [`MapParameters`]
    /// rect.
    pub x: f32,
    /// World `y`, same treatment as [`StartPoint::x`].
    pub y: f32,
    /// Facing, in radians: `angle * PI / 127.0` over the file's `i8`.
    ///
    /// **Always `0.0` for list 2**, which the file does not give an
    /// orientation.
    pub facing: f32,
    /// The raw `u32` label, a multi-character constant.
    ///
    /// Carried **undecoded**: see the module docs on why the four-digit
    /// mission-id reading is not applied here. `0` in some retail records, and
    /// **always `0` for list 2**, which carries no label field.
    pub label: u32,
}

impl StartPoint {
    /// The label's four bytes **in file order**, so `'next'` reads as
    /// `b"next"`.
    ///
    /// A byte view for diagnostics, not a decode: the `u32` is stored
    /// little-endian, so its file bytes run backwards against the literal an
    /// author wrote. A few retail values are not printable ASCII at all and are
    /// authored noise rather than a second encoding.
    #[must_use]
    pub const fn label_chars(self) -> [u8; 4] {
        let [a, b, c, d] = self.label.to_le_bytes();
        [d, c, b, a]
    }
}

/// A decoded `Mission` chunk (`baseId` 7) — the map's mission.
///
/// See [`super::ChunkTag::Mission`].
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Mission {
    /// The two 12-byte vectors at payload `+0x05` and `+0x11`.
    ///
    /// Meaning unknown — see the module docs. Component 2 is negative in every
    /// retail map.
    pub view: [[f32; 3]; 2],
    /// The three start-point lists, by mission start type.
    ///
    /// **The roles of 0, 1 and 2 are unknown**, so they are an array rather
    /// than three fields with invented names. What *is* known is that they
    /// differ on disk: 0 and 1 are [`MISSION_ORIENTED_RECORD_LEN`]-byte records
    /// with an angle and a label, 2 is [`MISSION_PLAIN_RECORD_LEN`] bytes of
    /// coordinates.
    ///
    /// Retail: lists 0 and 2 are present in every map, list 1 is absent in some;
    /// at most 16, 54 and 131 records.
    pub starts: [Vec<StartPoint>; MISSION_START_TYPES],
    /// How many bytes of the payload the walk consumed.
    ///
    /// `consumed_bytes == payload.len()` in every retail map. Anything after the
    /// third list is ignored; this is how a caller can tell it was there.
    pub consumed_bytes: usize,
}

impl Mission {
    /// Decodes a `Mission` chunk payload.
    ///
    /// # Errors
    ///
    /// [`MissionError::BadMagic`], [`MissionError::UnsupportedVersion`], or
    /// [`MissionError::Cursor`] for a truncated payload or a list count the
    /// payload could not hold. **A payload cut mid-list is an error.**
    pub fn parse(payload: &[u8]) -> Result<Self, MissionError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != MISSION_MAGIC {
            return Err(MissionError::BadMagic { found: magic });
        }
        // One byte; reading four would eat the first vector's `x`.
        let version = cur.u8()?;
        if version != MISSION_VERSION {
            return Err(MissionError::UnsupportedVersion { found: version });
        }

        let view = [vec3(&mut cur)?, vec3(&mut cur)?];

        // Left-to-right evaluation, so the three lists are read in file order.
        // Lists 0 and 1 share a layout; list 2 does not.
        let starts = [
            read_oriented_starts(&mut cur)?,
            read_oriented_starts(&mut cur)?,
            read_plain_starts(&mut cur)?,
        ];

        Ok(Self {
            view,
            starts,
            consumed_bytes: cur.position(),
        })
    }

    /// Total start points across all three lists.
    ///
    /// The most in retail is 201 (`16 + 54 + 131`, over three different maps),
    /// 3,216 bytes decoded.
    #[must_use]
    pub fn start_count(&self) -> usize {
        self.starts.iter().map(Vec::len).sum()
    }
}

/// Reads three consecutive little-endian `f32`. Rust evaluates array elements
/// left to right, so the components are read in file order.
fn vec3(cur: &mut Cursor<'_>) -> Result<[f32; 3], CursorError> {
    Ok([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?])
}

/// Reads one of the two 13-byte-record start lists (types 0 and 1).
///
/// The count is refused against the bytes actually remaining **before**
/// anything is reserved.
fn read_oriented_starts(cur: &mut Cursor<'_>) -> Result<Vec<StartPoint>, MissionError> {
    let count = usize::from(cur.u16_le()?);
    let count = cur.bounded_count(count, MISSION_ORIENTED_RECORD_LEN)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let x = cur.i32_le()?;
        let y = cur.i32_le()?;
        let angle = cur.i8()?;
        // Unaligned on disk, at record +9.
        let label = cur.u32_le()?;
        out.push(StartPoint {
            x: widen(x),
            y: widen(y),
            facing: radians(angle),
            label,
        });
    }
    Ok(out)
}

/// Reads the 8-byte-record start list (type 2), zero-filling the two fields
/// the file does not carry. Its count is bounded as the others are.
fn read_plain_starts(cur: &mut Cursor<'_>) -> Result<Vec<StartPoint>, MissionError> {
    let count = usize::from(cur.u16_le()?);
    let count = cur.bounded_count(count, MISSION_PLAIN_RECORD_LEN)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(StartPoint {
            x: cur.f32_le()?,
            y: cur.f32_le()?,
            // Zero-filled, not read from the file.
            facing: 0.0,
            label: 0,
        });
    }
    Ok(out)
}

/// Widens an on-disk `i32` coordinate to `f32`.
#[allow(
    clippy::cast_precision_loss,
    reason = "the client's own i32 -> f32 widening; above 2^24 it rounds there too, and \
              reproducing that is the point"
)]
fn widen(v: i32) -> f32 {
    v as f32
}

/// Turns the on-disk `i8` angle into radians: `angle * PI / 127.0`.
///
/// The multiply happens before the divide.
fn radians(angle: i8) -> f32 {
    f32::from(angle) * std::f32::consts::PI / 127.0
}

/// What can go wrong decoding a [`Mission`] chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MissionError {
    /// A read ran past the end of the payload, or a list count could not fit
    /// in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`MISSION_MAGIC`].
    #[error("bad mission magic: expected {MISSION_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version byte is not [`MISSION_VERSION`]; there is no layout to fall
    /// back to.
    #[error("unsupported mission version {found}: must be {MISSION_VERSION}")]
    UnsupportedVersion {
        /// The byte actually present.
        found: u8,
    },
}

// ---------------------------------------------------------------------------
// Locations -- baseId 10
// ---------------------------------------------------------------------------

/// The `Locations` payload's 4-byte magic, read as a little-endian `u32`.
///
/// The first `u32` of the payload.
pub const LOCATIONS_MAGIC: u32 = 0x0909_23F8;

/// The value `Locations`' version word must hold, exactly. **Four bytes wide**,
/// unlike [`MISSION_VERSION`].
///
/// ⚠ **This field does not select the sub-record framing.** See
/// [`LocationsFraming`].
pub const LOCATIONS_VERSION: u32 = 0;

/// `Locations`' fixed header: [`LOCATIONS_MAGIC`] then a `u32` version.
pub const LOCATIONS_HEADER_LEN: usize = 8;

/// On-disk **and in-memory** size of one location record: four `f32`.
///
/// The one chunk of the three with no expansion — memory holds 16-byte elements
/// and the file holds 16-byte records.
pub const LOCATIONS_RECORD_LEN: usize = 16;

/// How many location sets exist: tags `0` and `1`, and nothing else.
///
/// Any tag above 1 that is not the terminator is refused.
pub const LOCATIONS_SETS: usize = 2;

/// The smallest `Locations` payload in the **bare-tag** framing: **9 bytes** —
/// the header and a lone `0xFF`.
///
/// This is not a theoretical floor. It is the exact stage-1 payload, byte for
/// byte, in half of the retail containers.
pub const LOCATIONS_MIN_PAYLOAD_LEN: usize = LOCATIONS_HEADER_LEN + 1;

/// The smallest `Locations` payload in the **sized** framing: **13 bytes** —
/// the header, then `tag 0xFF` with a declared size of 0.
///
/// Also the exact stage-2 payload in the other 370 retail containers, all 370
/// byte-identical:
///
/// ```text
/// f8 23 09 09  00 00 00 00  ff 00 00 00 00
/// |- magic --| |- version -| |- tag 0xFF, size 0 -|
/// ```
pub const LOCATIONS_MIN_SIZED_PAYLOAD_LEN: usize = LOCATIONS_HEADER_LEN + 5;

/// The most memory **one 7-byte forged sub-record** could ask for, on top of
/// the payload, if counts were reserved before being checked: `65,535 * 16`
/// bytes.
///
/// `u8 tag`, `u32 size`, `u16 count = 0xFFFF`. Eden's ceiling for the same
/// input is zero; `one_forged_sub_record_cannot_reserve_a_megabyte` pins it in
/// both framings.
pub const LOCATIONS_CLIENT_MAX_ALLOC_BYTES: usize = 65_535 * LOCATIONS_RECORD_LEN;

/// The sub-record tag that ends the walk. Nothing follows it.
const TAG_TERMINATOR: u8 = 0xFF;

/// Which of the two sub-record framings a caller is reading with.
///
/// **The caller gives this, never the chunk.** The selector reuses the map load
/// stage values, and neither the tag, the format, nor reliably the container
/// determines it — Sound (18) and `CubeMap` (19) use mode `1` *inside a stage-2
/// container*, and retail ships both framings of `Locations` itself. See the
/// module docs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LocationsFraming {
    /// `u8 tag` + `u32 size`, the size bounds-checked against the payload end.
    /// Selected by `mode` 0 and 2. **This is what a map load uses** for
    /// `Locations`.
    Sized,
    /// `u8 tag` alone, with **no size field at all**. Selected by every other
    /// `mode`, including `1` = `MAP_STAGE_STRIP`.
    BareTag,
}

impl LocationsFraming {
    /// The selector rule: `mode == 0 || mode == 2` gives
    /// [`LocationsFraming::Sized`], anything else gives
    /// [`LocationsFraming::BareTag`].
    #[must_use]
    pub const fn from_mode(mode: u32) -> Self {
        if mode == 0 || mode == 2 {
            Self::Sized
        } else {
            Self::BareTag
        }
    }

    /// Bytes of sub-record header this framing reads before a record body:
    /// 5 for [`LocationsFraming::Sized`], 1 for [`LocationsFraming::BareTag`].
    #[must_use]
    pub const fn header_len(self) -> usize {
        match self {
            Self::Sized => 5,
            Self::BareTag => 1,
        }
    }
}

/// One record of a location set: four `f32`, copied verbatim.
///
/// ⚠ **No retail map carries one.** The layout below has no retail data behind
/// it — see the module docs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LocationPoint {
    /// `+0x00`. A world `x`.
    pub x: f32,
    /// `+0x04`. A world `y`.
    pub y: f32,
    /// `+0x08`. Meaning unknown: nothing in retail exercises it.
    pub unknown_08: f32,
    /// `+0x0c`. Meaning unknown, as [`LocationPoint::unknown_08`].
    pub unknown_0c: f32,
}

/// A decoded `Locations` chunk (`baseId` 10) — the map's locations.
///
/// See [`super::ChunkTag::Locations`]. **Empty in every retail container**:
/// place names do not come from this chunk.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Locations {
    /// The two sets, indexed by their sub-record tag.
    ///
    /// **What either set means is unknown**, and no retail map carries a record
    /// of either, so nothing can be inferred from the data.
    pub sets: [Vec<LocationPoint>; LOCATIONS_SETS],
    /// How many bytes of the payload the walk consumed, up to and including
    /// the terminator.
    pub consumed_bytes: usize,
}

impl Locations {
    /// Decodes a `Locations` chunk payload read with `framing`.
    ///
    /// **`framing` is not discoverable from the payload** — the 13-byte and
    /// 9-byte retail payloads have byte-identical headers and differ only in
    /// how their sub-records are framed. Pass the call site's mode: a map load
    /// uses `2`, so [`LocationsFraming::Sized`]. Use
    /// [`LocationsFraming::from_mode`] if the caller holds a mode word.
    /// # Errors
    ///
    /// [`LocationsError::BadMagic`], [`LocationsError::UnsupportedVersion`],
    /// [`LocationsError::UnknownTag`], [`LocationsError::DuplicateSet`],
    /// [`LocationsError::DeclaredSizeOverrunsPayload`],
    /// [`LocationsError::RecordSizeMismatch`], or [`LocationsError::Cursor`]
    /// for a truncated payload — including a payload that ends without a
    /// terminator.
    pub fn parse(payload: &[u8], framing: LocationsFraming) -> Result<Self, LocationsError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != LOCATIONS_MAGIC {
            return Err(LocationsError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != LOCATIONS_VERSION {
            return Err(LocationsError::UnsupportedVersion { found: version });
        }

        // `Option` rather than `Vec` so a repeated tag is distinguishable from
        // a set that was authored empty.
        let mut sets: [Option<Vec<LocationPoint>>; LOCATIONS_SETS] = [None, None];

        loop {
            let offset = cur.position();
            let tag = cur.u8()?;

            // The size is read and validated for every record, the terminator
            // included, before the tag is looked at.
            let declared = match framing {
                LocationsFraming::Sized => {
                    let size = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
                    if size > cur.remaining() {
                        return Err(LocationsError::DeclaredSizeOverrunsPayload {
                            tag,
                            offset,
                            declared: saturating_u32(size),
                            available: saturating_u32(cur.remaining()),
                        });
                    }
                    Some(size)
                }
                LocationsFraming::BareTag => None,
            };

            if tag == TAG_TERMINATOR {
                break;
            }

            // Tags 0 and 1 are the whole vocabulary; anything else is refused,
            // not skipped.
            let Some(slot) = sets.get_mut(usize::from(tag)) else {
                return Err(LocationsError::UnknownTag { tag, offset });
            };
            if slot.is_some() {
                return Err(LocationsError::DuplicateSet { tag, offset });
            }

            let count = usize::from(cur.u16_le()?);

            // The declared size and the count are two readings of the same
            // record length. They agree exactly when `size == 2 + count * 16`;
            // anything else is refused. Checked before the count is used.
            if let Some(size) = declared {
                let implied = count
                    .checked_mul(LOCATIONS_RECORD_LEN)
                    .and_then(|body| body.checked_add(2));
                if implied != Some(size) {
                    return Err(LocationsError::RecordSizeMismatch {
                        tag,
                        offset,
                        declared: saturating_u32(size),
                        count: saturating_u32(count),
                    });
                }
            }

            let count = cur.bounded_count(count, LOCATIONS_RECORD_LEN)?;
            let mut points = Vec::with_capacity(count);
            for _ in 0..count {
                points.push(LocationPoint {
                    x: cur.f32_le()?,
                    y: cur.f32_le()?,
                    unknown_08: cur.f32_le()?,
                    unknown_0c: cur.f32_le()?,
                });
            }
            *slot = Some(points);
        }

        Ok(Self {
            sets: sets.map(Option::unwrap_or_default),
            consumed_bytes: cur.position(),
        })
    }

    /// Whether both sets are empty — true for every retail map container.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sets.iter().all(Vec::is_empty)
    }
}

/// What can go wrong decoding a [`Locations`] chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LocationsError {
    /// A read ran past the end of the payload — a missing terminator
    /// included — or a record count could not fit in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`LOCATIONS_MAGIC`].
    #[error("bad locations magic: expected {LOCATIONS_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`LOCATIONS_VERSION`].
    #[error("unsupported locations version {found}: must be {LOCATIONS_VERSION}")]
    UnsupportedVersion {
        /// The word actually present.
        found: u32,
    },
    /// A sub-record tag is neither `0`, `1` nor the terminator.
    #[error("unknown locations sub-record tag {tag} at offset {offset}")]
    UnknownTag {
        /// The tag byte read.
        tag: u8,
        /// Where it was read from, relative to the payload.
        offset: usize,
    },
    /// The same set tag appeared twice.
    ///
    /// **Refused deliberately**: whether a second record for one tag appends to
    /// the set or replaces it is unknown. See the module docs.
    #[error("locations set {tag} appears twice, the second at offset {offset}")]
    DuplicateSet {
        /// The repeated tag.
        tag: u8,
        /// Where the second occurrence was read from.
        offset: usize,
    },
    /// A sub-record's declared size runs past the end of the payload.
    #[error(
        "locations sub-record {tag} at offset {offset} declares {declared} bytes, \
         {available} remain"
    )]
    DeclaredSizeOverrunsPayload {
        /// The tag whose record declared it.
        tag: u8,
        /// Where the record header began, relative to the payload.
        offset: usize,
        /// The declared size.
        declared: u32,
        /// Bytes actually left in the payload.
        available: u32,
    },
    /// A sub-record's declared size does not equal `2 + count * 16`, the size
    /// its own record count implies.
    ///
    /// **Refused deliberately**: the two readings of the declared size differ
    /// only here. See the module docs.
    #[error(
        "locations sub-record {tag} at offset {offset} declares {declared} bytes \
         but counts {count} records"
    )]
    RecordSizeMismatch {
        /// The tag whose record declared it.
        tag: u8,
        /// Where the record header began, relative to the payload.
        offset: usize,
        /// The declared size.
        declared: u32,
        /// The `u16` count read from the record body.
        count: u32,
    },
}

// ---------------------------------------------------------------------------
// Map Parameters -- baseId 12
// ---------------------------------------------------------------------------

/// The `MapParameters` payload's 4-byte magic, read as a little-endian `u32`.
///
/// The first `u32` of the payload, exact equality.
pub const MAP_PARAMETERS_MAGIC: u32 = 0x5943_EEEF;

/// The value `MapParameters`' version byte must hold, exactly. **One byte**,
/// like [`MISSION_VERSION`] and unlike [`LOCATIONS_VERSION`].
pub const MAP_PARAMETERS_VERSION: u8 = 2;

/// The `MapParameters` payload length: **exactly 41 bytes**, the magic, the
/// version byte and nine dwords — and the only size retail uses, 370/370.
///
/// The decode is straight-line, with no loop and **no allocation at all**.
/// The dwords start at `+0x05` and are therefore **unaligned on disk**;
/// sequential cursor reads make that a non-issue.
pub const MAP_PARAMETERS_LEN: usize = 41;

/// The one payload size rejected **before looking at the magic**: 16 bytes.
///
/// Not `<`, not `<=`; equality. Purpose unknown and unreachable in retail.
/// Returned as [`MapParametersError::RejectedSize16`].
pub const MAP_PARAMETERS_REJECTED_LEN: usize = 0x10;

/// The constant XOR key the last 16 bytes are obfuscated with. Decrypted with
/// it, [`MapParameters::build_time`] is a plausible Unix timestamp.
pub const MAP_PARAMETERS_STAMP_KEY: u32 = 0x0DB5_4F00;

/// One terrain block in world units: `32 cells * 96` = 3,072.
///
/// **Documentation only; nothing here uses it or enforces it.** Nearly every
/// retail world-rect value is an exact multiple of it, which agrees with the
/// terrain's 32x32 block size.
///
/// It is not a parse rule: a few retail values are not multiples of it.
pub const WORLD_BLOCK_SIZE: f32 = 3072.0;

/// The map's world-space bounding rect.
///
/// Every [`Mission`] start-point coordinate lies inside its own map's rect.
///
/// Carried exactly as authored. `min < max` holds on both axes in every retail
/// map, and neither that nor NaN is enforced here — a parser is not the place to
/// refuse bytes the game loads.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WorldRect {
    /// Range over retail: `[-36864, 0]`.
    pub min_x: f32,
    /// Range over retail: `[-49152, 0]`.
    pub min_y: f32,
    /// Range over retail: `[3072, 36864]`.
    pub max_x: f32,
    /// Range over retail: `[3072, 49152]`.
    pub max_y: f32,
}

impl WorldRect {
    /// Whether `(x, y)` lies within the rect, bounds inclusive.
    ///
    /// `false` for a NaN coordinate, which is what the comparisons give
    /// without a special case.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.min_x <= x && x <= self.max_x && self.min_y <= y && y <= self.max_y
    }
}

/// A decoded `MapParameters` chunk (`baseId` 12) — the map parameters.
///
/// See [`super::ChunkTag::MapParameters`]. Fixed size, no allocation, and the
/// only one of the three chunks whose decode applies a **construction-pipeline
/// transform** the file does not contain: the flag normalisation and the XOR.
#[derive(Clone, Copy, PartialEq, Debug)]
#[non_exhaustive]
pub struct MapParameters {
    /// The map's world rect, file dwords 0–3.
    pub rect: WorldRect,
    /// File dword 4, **normalised on load**: a level byte (chunk byte `0x13`,
    /// the dword's top byte) of 0 becomes 1 (`flags |= 0x01000000`), and a level
    /// of 3 or more sets `0x20`.
    ///
    /// So this is **not always the dword on disk** — it differs on the retail
    /// maps whose level byte is 0 — and [`MapParameters::flags_on_disk`] carries
    /// the authored value.
    ///
    /// Bits set on disk outside the level byte: `{0x00, 0x01, 0x08, 0x10,
    /// 0x20}` in combination. Their meanings are unknown.
    pub flags: u32,
    /// File dword 4 exactly as authored, before the two rewrites above.
    pub flags_on_disk: u32,
    /// File dwords 5–8, **already XOR-decrypted** with
    /// [`MAP_PARAMETERS_STAMP_KEY`].
    ///
    /// A 16-byte per-map identity stamp, GUID-shaped, distinct in every retail
    /// map. Only `stamp[1]` is identified — see
    /// [`MapParameters::build_time`]. Dwords 0, 2 and 3: meaning unknown.
    pub stamp: [u32; 4],
}

impl MapParameters {
    /// Decodes a `MapParameters` chunk payload.
    ///
    /// Trailing bytes past [`MAP_PARAMETERS_LEN`] are ignored; retail never
    /// ships any.
    ///
    /// # Errors
    ///
    /// [`MapParametersError::RejectedSize16`] for a 16-byte payload,
    /// [`MapParametersError::BadMagic`],
    /// [`MapParametersError::UnsupportedVersion`], or
    /// [`MapParametersError::Cursor`] for a payload under 41 bytes. Nothing
    /// partial is ever returned.
    pub fn parse(payload: &[u8]) -> Result<Self, MapParametersError> {
        // Checked before the magic is even looked at.
        if payload.len() == MAP_PARAMETERS_REJECTED_LEN {
            return Err(MapParametersError::RejectedSize16);
        }

        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != MAP_PARAMETERS_MAGIC {
            return Err(MapParametersError::BadMagic { found: magic });
        }
        let version = cur.u8()?;
        if version != MAP_PARAMETERS_VERSION {
            return Err(MapParametersError::UnsupportedVersion { found: version });
        }

        let rect = WorldRect {
            min_x: cur.f32_le()?,
            min_y: cur.f32_le()?,
            max_x: cur.f32_le()?,
            max_y: cur.f32_le()?,
        };

        let flags_on_disk = cur.u32_le()?;
        let flags = normalise_flags(flags_on_disk);

        // Left-to-right evaluation keeps the four dwords in file order.
        let stamp = [
            cur.u32_le()? ^ MAP_PARAMETERS_STAMP_KEY,
            cur.u32_le()? ^ MAP_PARAMETERS_STAMP_KEY,
            cur.u32_le()? ^ MAP_PARAMETERS_STAMP_KEY,
            cur.u32_le()? ^ MAP_PARAMETERS_STAMP_KEY,
        ];

        Ok(Self {
            rect,
            flags,
            flags_on_disk,
            stamp,
        })
    }

    /// The normalised level byte, `flags >> 24` — `1..=5` across retail (an
    /// authored 0 becomes 1).
    ///
    /// Its meaning is unknown; it is a small level or kind.
    #[must_use]
    pub const fn level(self) -> u8 {
        // Shifted right by 24, so at most eight bits remain and the narrowing
        // cannot lose anything.
        (self.flags >> 24) as u8
    }

    /// The authoring timestamp: `stamp[1]`, a Unix time in seconds.
    ///
    /// Plausible in every retail map once decrypted. Span 2004-01-17 …
    /// 2012-07-01.
    #[must_use]
    pub const fn build_time(self) -> u32 {
        self.stamp[1]
    }
}

/// Applies the two flag rewrites.
///
/// The second test reads the level byte **after** the first has run; the first
/// can only produce `1`, which is below `3`.
const fn normalise_flags(on_disk: u32) -> u32 {
    let mut flags = on_disk;
    if flags >> 24 == 0 {
        flags |= 0x0100_0000;
    }
    if flags >> 24 >= 3 {
        flags |= 0x20;
    }
    flags
}

/// What can go wrong decoding a [`MapParameters`] chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MapParametersError {
    /// The payload is shorter than [`MAP_PARAMETERS_LEN`].
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload is exactly [`MAP_PARAMETERS_REJECTED_LEN`] bytes, which is
    /// rejected before reading the magic. Purpose unknown.
    #[error(
        "map parameters payload is {MAP_PARAMETERS_REJECTED_LEN} bytes, \
         which the client rejects outright"
    )]
    RejectedSize16,
    /// The payload does not begin with [`MAP_PARAMETERS_MAGIC`].
    #[error("bad map parameters magic: expected {MAP_PARAMETERS_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version byte is not [`MAP_PARAMETERS_VERSION`].
    #[error("unsupported map parameters version {found}: must be {MAP_PARAMETERS_VERSION}")]
    UnsupportedVersion {
        /// The byte actually present.
        found: u8,
    },
}

/// Saturating `usize` -> `u32` for the counters carried in [`LocationsError`],
/// which is `Copy` and allocation-free. Every caller is bounded by a payload
/// far under 4 GiB, so saturation is defensive rather than a real path.
fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
